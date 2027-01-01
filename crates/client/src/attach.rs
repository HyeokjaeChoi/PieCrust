//! The files that wait in the composer to go with the next prompt. The user's act of naming one is
//! the permission, for that file only: no link is followed, and what looks like a secret goes only
//! after the user said so once more.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use piecrust_core::{Access, FilePath, PathDenial, PathFlavor, Policy, Text};
pub use piecrust_protocol::attach::{
    ATTACHED_MARK, MAX_ATTACHED, MAX_ATTACHED_BYTES, Upload, image_type, listed, written,
};
use piecrust_protocol::{POLICY_FILE, Places};

use crate::standing::Standing;

mod reader;
pub use reader::{Done, Read as ReadFile, Reader, SHOWN_AFTER, STILL_READING, Waiting};

/// How long a secret has to be in the tray, to be seen, before a press or a naming is a yes to it.
pub const SEEN: Duration = Duration::from_millis(500);
/// A file is read in pieces of this size, and between two of them the read can be stopped.
const PIECE: u64 = 256 << 10;

/// One file, read when it was named. A later change of it changes nothing.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub bytes: Arc<[u8]>,
    /// It looks like a secret, and the user has not said yet that it may go.
    pub secret: bool,
}

impl std::fmt::Debug for Attachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (name, length) = (&self.name, self.bytes.len());
        write!(
            f,
            "Attachment({name:?}, {length} bytes, secret: {})",
            self.secret
        )
    }
}

impl Attachment {
    /// An image from the clipboard, or other bytes that no file had.
    pub fn new(name: String, bytes: Vec<u8>) -> Self {
        let secret = secret_name(Path::new(&name)) || holds_key(&bytes);
        let bytes = bytes.into();
        Self {
            name,
            bytes,
            secret,
        }
    }

    pub fn is_image(&self) -> bool {
        image_type(&self.bytes).is_some()
    }

    /// The name and the size, on one line. Draw it through [`Text`](piecrust_core::Text).
    pub fn label(&self) -> String {
        let size = crate::kept::size(self.bytes.len() as u64);
        format!("{} · {size}", self.name)
    }
}

/// What a path that the user named stands for.
#[derive(Debug, PartialEq, Eq)]
pub enum Picked {
    /// A file of the workspace: the prompt names it, and the sandbox reads it itself. These are
    /// the words for [`FilePath::mention`].
    Mention(String),
    File(Attachment),
}

/// Where the sandbox of a session writes, and so where code inside can put links. The policy is
/// read when a UI attaches: a folder that the user has taken out of it since the session started
/// is not among these, though the sandbox still writes there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// Its path as it is on the disk, and empty before a session is open.
    pub workspace: PathBuf,
    /// The folder that the user chose. It is another one if `workspace` was made for the session.
    pub chosen: PathBuf,
    /// If it was: the branch that it is on.
    pub branch: Option<Text>,
    /// Those of the policy, or why they are not known.
    listed: Result<Vec<PathBuf>, String>,
}

impl Folders {
    /// `apart` is the folder that the user chose and the branch, if `workspace` was made from it.
    pub fn new(home: &Path, workspace: PathBuf, apart: Option<(PathBuf, Text)>) -> Self {
        let (chosen, branch) = match apart {
            Some((chosen, branch)) => (chosen, Some(branch)),
            None => (workspace.clone(), None),
        };
        Self {
            listed: write_paths(&Places::new(home), &chosen),
            workspace,
            chosen,
            branch,
        }
    }
}

/// With a policy that opens nothing.
impl<P: Into<PathBuf>> From<P> for Folders {
    fn from(workspace: P) -> Self {
        let workspace = workspace.into();
        Self {
            chosen: workspace.clone(),
            workspace,
            branch: None,
            listed: Ok(Vec::new()),
        }
    }
}

impl Default for Folders {
    fn default() -> Self {
        PathBuf::new().into()
    }
}

/// Reads what the user named. A relative path starts at the workspace. An image goes as a file
/// wherever it is, so that the model sees it.
pub fn pick(path: &Path, folders: &Folders) -> Result<Picked, String> {
    pick_stopped(path, folders, open_named, &AtomicBool::new(false))
}

#[cfg(all(test, unix))]
fn pick_with(
    path: &Path,
    folders: &Folders,
    open: impl FnOnce(&Path) -> io::Result<File>,
) -> Result<Picked, String> {
    pick_stopped(path, folders, open, &AtomicBool::new(false))
}

/// What is judged and read is what `open` gave, whatever the path says before or after.
fn pick_stopped(
    path: &Path,
    folders: &Folders,
    open: impl FnOnce(&Path) -> io::Result<File>,
    stop: &AtomicBool,
) -> Result<Picked, String> {
    let workspace = folders.workspace.as_path();
    let listed = folders.listed.as_ref().map_err(String::clone)?;
    let path = workspace.join(path);
    let unreadable = |_| "파일을 읽을 수 없습니다".to_owned();
    // One that is known and cannot be found would leave nothing to hold the path against.
    let root = (!workspace.as_os_str().is_empty()).then(|| {
        folder_place(workspace)
            .ok_or_else(|| "워크스페이스 폴더를 확인할 수 없어 첨부하지 않습니다".to_owned())
    });
    let root = root.transpose()?;
    let link = || "링크는 첨부하지 않습니다. 원본 파일을 고르세요".to_owned();
    let kind = || "일반 파일만 첨부할 수 있습니다".to_owned();
    let linked = || fs::symlink_metadata(&path).is_ok_and(|named| named.file_type().is_symlink());
    // Elsewhere than on Unix the open follows a link and fails on a folder, so look first.
    if cfg!(not(unix)) {
        if linked() {
            return Err(link());
        }
        if !fs::symlink_metadata(&path).map_err(unreadable)?.is_file() {
            return Err(kind());
        }
    }
    let mut file = open(&path).map_err(|error| match linked() {
        true => link(),
        false => unreadable(error),
    })?;
    if !file.metadata().map_err(unreadable)?.is_file() {
        return Err(kind());
    }
    // A folder on the way may be a link that code inside has made.
    let real = place(&file, &path).map_err(unreadable)?;
    let inside = root
        .as_deref()
        .and_then(|root| real.strip_prefix(root).ok());
    // Chosen through the workspace, under whatever spelling or other name of it.
    if inside.is_none() && root.as_deref().is_some_and(|root| through(&path, root)) {
        return Err("링크를 따라 워크스페이스 밖으로 나가는 경로입니다".to_owned());
    }
    // What is not there is on no way, and `through` would take it for a yes.
    let mut listed = listed.iter().filter(|listed| listed.exists());
    let is_in = |listed: &PathBuf| folder_place(listed).is_some_and(|it| real.starts_with(it));
    if inside.is_none() && listed.clone().any(|listed| through(&path, listed)) && !listed.any(is_in)
    {
        return Err("링크를 따라 샌드박스가 쓰는 폴더 밖으로 나가는 경로입니다".to_owned());
    }
    let mut bytes = Vec::new();
    let start = file.by_ref().take(16).read_to_end(&mut bytes);
    start.map_err(unreadable)?;
    if let Some(inside) = inside
        && image_type(&bytes).is_none()
        && let Some(inside) = inside.to_str().and_then(FilePath::new)
    {
        return Ok(Picked::Mention(inside.mention()));
    }
    // One byte more than may go, to tell.
    let rest = file.take(MAX_ATTACHED_BYTES as u64 + 1 - bytes.len() as u64);
    read_in_pieces(rest, &mut bytes, stop).map_err(unreadable)?;
    if bytes.len() > MAX_ATTACHED_BYTES {
        return Err(too_large());
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut attachment = Attachment::new(name.into_owned(), bytes);
    attachment.secret |= secret_name(&real);
    Ok(Picked::File(attachment))
}

/// Ends with an error once `stop` is set.
fn read_in_pieces(mut from: impl Read, bytes: &mut Vec<u8>, stop: &AtomicBool) -> io::Result<()> {
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if from.by_ref().take(PIECE).read_to_end(bytes)? == 0 {
            return Ok(());
        }
    }
}

/// Follows no link at the end of the path and waits for nothing, so that a pipe that took the
/// place of a file is seen for what it is.
#[cfg(unix)]
fn open_named(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags};
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY;
    Ok(rustix::fs::open(path, flags | OFlags::CLOEXEC, Mode::empty())?.into())
}

#[cfg(not(unix))]
fn open_named(path: &Path) -> io::Result<File> {
    File::open(path)
}

/// Where an opened file really is.
#[cfg(target_vendor = "apple")]
fn place(file: &File, _named: &Path) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let place = rustix::fs::getpath(file)?.into_bytes();
    Ok(std::ffi::OsString::from_vec(place).into())
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn place(file: &File, _named: &Path) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

/// There is no sandbox here and so no session, hence no code that swaps a folder meanwhile.
#[cfg(not(unix))]
fn place(_file: &File, named: &Path) -> io::Result<PathBuf> {
    let parent = named.parent().map(fs::canonicalize).transpose()?;
    Ok(parent
        .unwrap_or_default()
        .join(named.file_name().unwrap_or_default()))
}

/// Where a folder really is, spelled as [`place`] spells it, or `None` if it cannot be opened: on
/// macOS resolving its name keeps the way through `/System/Volumes/Data`, and [`place`] does not.
#[cfg(unix)]
fn folder_place(folder: &Path) -> Option<PathBuf> {
    use rustix::fs::{Mode, OFlags};
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let opened = rustix::fs::open(folder, flags, Mode::empty()).ok()?;
    place(&opened.into(), folder).ok()
}

#[cfg(not(unix))]
fn folder_place(folder: &Path) -> Option<PathBuf> {
    fs::canonicalize(folder).ok()
}

/// Whether the way to a file ever stands in the workspace, told by which folder that is and not by
/// its spelling. Step by step, because a link of the user may point at one that code inside has
/// made, and then no folder of the path as written is in the workspace. A way that does not end
/// counts.
#[cfg(unix)]
fn through(path: &Path, workspace: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    use std::path::Component;
    // Needs the right to pass through, and none to list.
    let which = |folder: &Path| fs::metadata(folder).map(|it| (it.dev(), it.ino()));
    let Ok(workspace) = which(workspace) else {
        return true;
    };
    // `at` has no link in it, so its parent by name is its parent.
    let mut at = PathBuf::new();
    let mut ahead = path.parent().unwrap_or(path).to_path_buf();
    for _ in 0..4096 {
        let mut parts = ahead.components();
        let Some(part) = parts.next() else {
            return false;
        };
        let rest = parts.as_path();
        if part == Component::ParentDir {
            at.pop();
        } else {
            at.push(part);
        }
        // Below it macOS names everything on a disk by its number, and shows none of the folders and
        // links that it goes through.
        if cfg!(target_vendor = "apple") && at.as_os_str().eq_ignore_ascii_case("/.vol") {
            return true;
        }
        if let Ok(target) = fs::read_link(&at) {
            at.pop();
            ahead = target.join(rest);
            continue;
        }
        if which(&at).is_ok_and(|at| at == workspace) {
            return true;
        }
        ahead = rest.to_path_buf();
    }
    true
}

#[cfg(not(unix))]
fn through(path: &Path, workspace: &Path) -> bool {
    let mut folders = path.ancestors().skip(1).filter_map(folder_place);
    folders.any(|folder| folder.starts_with(workspace))
}

/// Whether the way to a file in this folder leads through where the sandbox of a session in
/// `workspace` can write: the workspace itself, what PieCrust keeps and runs with, and what the
/// policy lets it write. Told by which folders those are, as for an attached file.
pub fn reached_from_inside(folder: &Path, home: &Path, workspace: &Path) -> Result<bool, String> {
    let places = Places::new(home);
    let own = [workspace, places.kept(), places.running()].map(Path::to_path_buf);
    let file = folder.join("file");
    let listed = write_paths(&places, workspace)?;
    // What is not there is on no way, and `through` would take it for a yes.
    let mut roots = own.into_iter().chain(listed).filter(|root| root.exists());
    Ok(roots.any(|root| through(&file, &root)))
}

/// Whether this path, which may name what is not there yet, leads out of the folder through no
/// link.
pub fn stays_in(file: &Path, folder: &Path) -> bool {
    let there = file.ancestors().find(|at| fs::symlink_metadata(at).is_ok());
    let real = |path| fs::canonicalize(path).ok();
    let (Some(at), Some(folder)) = (there.and_then(real), real(folder)) else {
        return false;
    };
    at.starts_with(folder)
}

/// What the policy of this workspace lets the sandbox write, as listed.
fn write_paths(places: &Places, workspace: &Path) -> Result<Vec<PathBuf>, String> {
    let policy = policy(places, workspace)?;
    let listed = policy.write_paths().iter();
    Ok(listed.map(|path| path.to_string().into()).collect())
}

/// The first of these files whose content stays outside: it looks like a secret by its name, or the
/// policy of the session denies its path. For content that another program hands over, so
/// nothing is read here. A link counts for what it leads to as well. `unclear` is the answer for a
/// path that the policy cannot judge.
pub fn closed_of<'a>(
    files: &'a [PathBuf],
    home: &Path,
    folders: &Folders,
    unclear: bool,
) -> Result<Option<&'a PathBuf>, String> {
    let policy = policy_of(&Places::new(home), folders)?;
    let mut files = files.iter();
    Ok(files.find(|file| is_closed_by(&policy, file, unclear)))
}

fn is_closed_by(policy: &Policy, file: &Path, unclear: bool) -> bool {
    // One that is not there yet belongs to the folder that is.
    let through = |place: fn(&Path) -> Option<PathBuf>, file: &Path| {
        let mut above = file.ancestors();
        above.find_map(|above| Some(place(above)?.join(file.strip_prefix(above).ok()?)))
    };
    let real = through(|path| fs::canonicalize(path).ok(), file);
    let real = real.and_then(|real| through(folder_place, &real));
    let real = real.as_deref();
    let judged = real.and_then(Path::to_str);
    let denied = match judged.map(|real| policy.check_path(real, Access::Read)) {
        Some(Err(PathDenial::Denied)) => true,
        None | Some(Err(PathDenial::Unreadable(_))) => unclear,
        Some(_) => false,
    };
    denied || secret_name(file) || real.is_some_and(secret_name)
}

/// The policy that the sandbox of the session keeps. It is that of the folder that the user chose,
/// and what it denies there is denied at the same place of a folder that was made for the session.
fn policy_of(places: &Places, folders: &Folders) -> Result<Policy, String> {
    let mut policy = policy(places, &folders.chosen)?;
    if folders.workspace != folders.chosen {
        let real = |folder: &Path| {
            let real = folder_place(folder).unwrap_or_else(|| folder.to_owned());
            let text = real.to_str().map(str::to_owned);
            text.ok_or_else(|| format!("{}: 이름이 UTF-8이 아닙니다", folder.display()))
        };
        let moved = policy.moved(&real(&folders.chosen)?, &real(&folders.workspace)?);
        moved.map_err(|error| format!("{}: {error:?}", folders.workspace.display()))?;
    }
    Ok(policy)
}

fn policy(places: &Places, workspace: &Path) -> Result<Policy, String> {
    let file = places.policy(workspace).join(POLICY_FILE);
    let said = |error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
    let text = match fs::read_to_string(&file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        read => read.map_err(|error| said(&error))?,
    };
    let flavor = if cfg!(target_os = "macos") {
        PathFlavor::MacOs
    } else {
        PathFlavor::Linux
    };
    // The names as listed do: a folder is told by which one it is, links followed.
    Policy::parse(&text, flavor, |listed| Some(listed.to_owned())).map_err(|error| said(&error))
}

/// Whether two names are of the same folder, links followed.
pub fn same_folder(one: &Path, other: &Path) -> bool {
    folder_place(one).is_some_and(|one| folder_place(other) == Some(one))
}

/// By the names on the way: what the sandbox keeps closed, and where keys are kept.
fn secret_name(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = name.to_lowercase();
    let folder = path.components().any(|part| {
        let part = part.as_os_str().to_string_lossy().to_lowercase();
        matches!(part.as_str(), ".ssh" | ".aws" | ".gnupg")
    });
    // The three that the sandbox leaves open.
    let example = matches!(
        name.as_str(),
        ".env.example" | ".env.sample" | ".env.template"
    );
    let env = name
        .strip_prefix(".env")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
    let key = [".pem", ".key", ".p12", ".pfx"]
        .iter()
        .any(|end| name.ends_with(end));
    let private = name.starts_with("id_") && !name.ends_with(".pub");
    let kept = matches!(
        name.as_str(),
        ".netrc" | ".npmrc" | ".pypirc" | ".git-credentials" | "credentials"
    );
    folder || (env && !example) || key || private || kept
}

/// A private key under any name.
fn holds_key(bytes: &[u8]) -> bool {
    bytes.windows(16).any(|part| part == b"PRIVATE KEY-----")
}

fn too_large() -> String {
    format!("첨부는 모두 합해 {}MiB까지입니다", MAX_ATTACHED_BYTES >> 20)
}

/// What waits in the composer.
#[derive(Debug, Clone, Default)]
pub struct Tray {
    files: Vec<Attachment>,
    /// Beside each file, since when it is there to be seen.
    seen: Vec<Standing>,
    /// Since when all of them stand where they stand now. A button is meant only for what has not
    /// moved under the pointer.
    still: Standing,
    /// With the prompt that is on its way, so that it can come back with it.
    sent: Vec<Attachment>,
}

impl Tray {
    pub fn files(&self) -> &[Attachment] {
        &self.files
    }

    /// A file that nobody named now, so it is never a yes.
    pub fn add(&mut self, attachment: Attachment) -> Result<(), String> {
        self.add_named(attachment, Duration::ZERO)
    }

    /// Naming a secret a second time is the yes to it, if it was in sight for [`SEEN`] when the
    /// user named it at `named`. That is the time of the press, not of the end of the read.
    pub fn add_named(&mut self, attachment: Attachment, named: Duration) -> Result<(), String> {
        if let Some(at) = self.find(&attachment) {
            let meant = |seen: &Standing| seen.is_meant(named, SEEN);
            let meant = self.seen.get(at).is_some_and(meant);
            if meant
                && let Some(file) = self.files.get_mut(at)
                && file.secret
            {
                file.secret = false;
                self.moved();
            }
            return Ok(());
        }
        if self.files.len() >= MAX_ATTACHED {
            return Err(format!("첨부는 {MAX_ATTACHED}개까지입니다"));
        }
        let held: usize = self.files.iter().map(|file| file.bytes.len()).sum();
        if held + attachment.bytes.len() > MAX_ATTACHED_BYTES {
            return Err(too_large());
        }
        self.files.push(attachment);
        self.seen.push(Standing::default());
        self.moved();
        Ok(())
    }

    fn find(&self, like: &Attachment) -> Option<usize> {
        let same = |file: &Attachment| file.name == like.name && file.bytes == like.bytes;
        self.files.iter().position(same)
    }

    /// The user's yes, by a press at `pressed`, to one that looks like a secret.
    pub fn allow(&mut self, at: usize, pressed: Duration) {
        let meant = |seen: &Standing| seen.is_meant(pressed, SEEN);
        if self.seen.get(at).is_some_and(meant)
            && meant(&self.still)
            && let Some(file) = self.files.get_mut(at)
        {
            file.secret = false;
            self.moved();
        }
    }

    pub fn remove(&mut self, at: usize) {
        if at < self.files.len() {
            self.files.remove(at);
            self.seen.remove(at);
            self.moved();
        }
    }

    pub fn clear(&mut self) {
        self.files.clear();
        self.seen.clear();
        self.moved();
    }

    /// A frame with these files has reached the screen.
    pub fn on_screen(&mut self, now: Duration, shows: impl Fn(&Attachment) -> bool) {
        for (file, seen) in self.files.iter().zip(&mut self.seen) {
            if shows(file) {
                seen.on_screen(now);
            }
        }
        self.still.on_screen(now);
    }

    /// Something is over them, or another page.
    pub fn unseen(&mut self) {
        self.seen.iter_mut().for_each(Standing::gone);
        self.moved();
    }

    /// They may stand at other places than they did.
    pub fn moved(&mut self) {
        self.still.gone();
    }

    /// Call it with every turn of the UI, before what was pressed. Returns whether the UI stood
    /// still over the time at which a yes begins to count, which then begins anew.
    pub fn turn(&mut self, now: Duration) -> bool {
        let mut stood = self.still.stood_still(now, SEEN);
        for seen in &mut self.seen {
            stood |= seen.stood_still(now, SEEN);
        }
        stood
    }

    /// The next time after `now` at which a yes begins to count. The UI sees to a turn then.
    pub fn opens_at(&self, now: Duration) -> Option<Duration> {
        let secrets = self
            .files
            .iter()
            .zip(&self.seen)
            .filter(|(file, _)| file.secret);
        let all = secrets.flat_map(|(_, seen)| [seen, &self.still]);
        all.filter_map(|seen| seen.opens_at(SEEN))
            .filter(|at| *at > now)
            .min()
    }

    /// Takes all out: they were picked, and judged, for another workspace than the one that is
    /// shown now. `read` are the names of those that were still being read. Says what to tell the
    /// user.
    pub fn leave(&mut self, read: Vec<String>) -> Option<String> {
        let files = std::mem::take(self).files.into_iter();
        let names: Vec<String> = files.map(|file| file.name).chain(read).collect();
        let told = || {
            let names = names.join(", ");
            format!("워크스페이스가 바뀌어 첨부를 뺐습니다: {names}")
        };
        (!names.is_empty()).then(told)
    }

    /// Why the prompt cannot go yet.
    pub fn held(&self) -> Option<String> {
        let secret = self.files.iter().find(|file| file.secret)?;
        Some(format!(
            "{}: 비밀이 든 파일로 보입니다. 보내도 되는지 먼저 확인하세요",
            secret.name
        ))
    }

    /// What goes with the prompt that is sent now. A secret without a yes does not: ask
    /// [`held`](Self::held) first.
    pub fn uploads(&self) -> Vec<Upload> {
        let upload = |file: &Attachment| Upload::new(file.name.clone(), &file.bytes);
        let may_go = self.files.iter().filter(|file| !file.secret);
        may_go.map(upload).collect()
    }

    /// That is on its way.
    pub fn sent(&mut self) {
        let all = std::mem::take(&mut self.files);
        let seen = std::mem::take(&mut self.seen);
        self.sent.clear();
        for (file, seen) in all.into_iter().zip(seen) {
            if file.secret {
                self.files.push(file);
                self.seen.push(seen);
            } else {
                self.sent.push(file);
            }
        }
        self.moved();
    }

    /// The prompt came back, and the files with it. They went with a yes.
    pub fn returned(&mut self) {
        let sent = std::mem::take(&mut self.sent);
        for file in sent {
            match self.find(&file).and_then(|at| self.files.get_mut(at)) {
                Some(there) => there.secret = false,
                // What was added meanwhile may have filled it. Then it has to be named again.
                None => drop(self.add(file)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(path: &Path, workspace: &Path) -> Result<Picked, String> {
        super::pick(path, &workspace.into())
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let at =
            std::env::temp_dir().join(format!("piecrust-attach-{}-{name}", std::process::id()));
        drop(fs::remove_dir_all(&at));
        fs::create_dir_all(at.join("work")).unwrap();
        fs::create_dir_all(at.join("out")).unwrap();
        fs::canonicalize(at).unwrap()
    }

    /// The model names it, and an editor may open what it is told.
    #[cfg(unix)]
    #[test]
    fn cp28_link_of_the_workspace_leads_the_editor_out() {
        let at = folder("stays");
        let work = at.join("work");
        fs::write(at.join("out/a"), "").unwrap();
        fs::create_dir(work.join("src")).unwrap();
        for (link, to) in [
            ("way", at.join("out")),
            ("file", at.join("out/a")),
            ("gone", at.join("out/gone")),
            ("inside", work.join("src")),
        ] {
            std::os::unix::fs::symlink(to, work.join(link)).unwrap();
        }
        for path in ["src/a.rs", "new/a.rs", "inside/a.rs", ""] {
            assert!(stays_in(&work.join(path), &work), "{path:?}");
        }
        for path in ["way", "way/a", "way/new", "file", "gone", "../out/a"] {
            assert!(!stays_in(&work.join(path), &work), "{path:?}");
        }
        assert!(!stays_in(&work.join("a"), &at.join("none")));
        fs::remove_dir_all(at).unwrap();
    }

    /// The bytes come from another program, so only the name can tell.
    #[cfg(unix)]
    #[test]
    fn cp28_file_that_the_sandbox_may_not_read_comes_in_through_its_name() {
        let at = folder("closed");
        let work = at.join("work");
        let denied = at.join("out/denied");
        fs::create_dir(&denied).unwrap();
        fs::write(work.join(".env"), "KEY=1").unwrap();
        let places = Places::new(&at).policy(&work);
        fs::create_dir_all(&places).unwrap();
        let listed = format!("denied_paths = ['{}']", denied.display());
        fs::write(places.join(POLICY_FILE), listed).unwrap();
        let judged = |file: &Path, unclear| {
            let files = [at.join("out/a"), file.into()];
            let closed = closed_of(&files, &at, &work.clone().into(), unclear).unwrap();
            assert!(closed.is_none_or(|closed| closed == file), "{closed:?}");
            closed.is_some()
        };
        let closed = |file: &Path| judged(file, true) && judged(file, false);
        std::os::unix::fs::symlink(work.join(".env"), work.join("plain")).unwrap();
        std::os::unix::fs::symlink(&denied, work.join("way")).unwrap();
        fs::write(denied.join("a"), "").unwrap();
        for file in ["plain", "way/a", "way/new"] {
            assert!(closed(&work.join(file)), "{file}");
        }
        for file in [
            work.join(".env"),
            work.join("not/there/.ENV.local"),
            work.join(".ssh/config"),
            denied.join("new"),
        ] {
            assert!(closed(&file), "{file:?}");
        }
        // Nobody can tell where that is, so it is what the caller says.
        let unclear = work.join("../out/denied/new/../a");
        assert!(judged(&unclear, true) && !judged(&unclear, false));
        for file in [
            work.join(".env.example"),
            work.join("a.rs"),
            at.join("out/a"),
        ] {
            assert!(!judged(&file, true) && !judged(&file, false), "{file:?}");
        }
        // The name by number that macOS has for everything on a disk.
        #[cfg(target_os = "macos")]
        for file in [denied.join("a"), work.join(".env")] {
            use std::os::unix::fs::MetadataExt;
            let it = fs::metadata(&file).unwrap();
            for disk in [".vol", ".VOL"] {
                let named = format!("/{disk}/{}/{}", it.dev(), it.ino());
                assert!(judged(Path::new(&named), true), "{file:?}");
            }
        }
        fs::write(places.join(POLICY_FILE), "broken").unwrap();
        assert!(closed_of(&[work.join("a.rs")], &at, &work.into(), false).is_err());
    }

    /// The policy lies with the folder that the user chose, and closes the same places in the one
    /// that was made for the session.
    #[cfg(unix)]
    #[test]
    fn cp28_denied_file_comes_in_from_a_folder_of_its_own() {
        let at = folder("closed-apart");
        let (chosen, work) = (at.join("work"), at.join("apart"));
        let outside = at.join("out/denied");
        for made in [&outside, &chosen.join("closed"), &work.join("closed")] {
            fs::create_dir_all(made).unwrap();
        }
        let policy = Places::new(&at).policy(&chosen);
        fs::create_dir_all(&policy).unwrap();
        let inside = chosen.join("closed");
        let listed = format!(
            "denied_paths = ['{}', '{}']",
            outside.display(),
            inside.display()
        );
        fs::write(policy.join(POLICY_FILE), listed).unwrap();
        let branch = Text::new("piecrust/1");
        let folders = Folders::new(&at, work.clone(), Some((chosen.clone(), branch)));
        let closed = |file: PathBuf| {
            let files = [file];
            closed_of(&files, &at, &folders, false).unwrap().is_some()
        };
        for folder in [&outside, &inside, &work.join("closed")] {
            assert!(closed(folder.join("a")), "{folder:?}");
        }
        for file in [work.join("a.rs"), chosen.join("a.rs"), at.join("out/a")] {
            assert!(!closed(file.clone()), "{file:?}");
        }
        fs::write(policy.join(POLICY_FILE), "broken").unwrap();
        assert!(closed_of(&[work.join("a.rs")], &at, &folders, false).is_err());
        fs::remove_dir_all(at).unwrap();
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR";

    #[test]
    #[cfg(unix)]
    fn cp07_attached_link_is_followed_out() {
        let at = folder("link");
        let (work, out) = (at.join("work"), at.join("out"));
        fs::write(out.join("kept.txt"), "outside").unwrap();
        std::os::unix::fs::symlink(out.join("kept.txt"), work.join("file")).unwrap();
        std::os::unix::fs::symlink(&out, work.join("folder")).unwrap();
        for path in ["file", "folder/kept.txt"] {
            let picked = pick(Path::new(path), &work);
            assert!(picked.is_err(), "{path}: {picked:?}");
        }
        // Named by its own place it goes, as a copy.
        let picked = pick(&out.join("kept.txt"), &work);
        assert!(matches!(picked, Ok(Picked::File(file)) if &*file.bytes == b"outside"));
        fs::remove_dir_all(at).unwrap();
    }

    #[cfg(unix)]
    fn refused(picked: Result<Picked, String>, saying: &str) {
        let as_said = matches!(&picked, Err(why) if why.contains(saying));
        assert!(as_said, "not refused with {saying}: {picked:?}");
    }

    #[test]
    #[cfg(unix)]
    fn cp07_attached_link_out_is_named_by_another_spelling() {
        use std::os::unix::fs::symlink;
        let at = folder("spelled");
        // A letter and a syllable in parts, as the Finder makes names.
        let (work, out) = (at.join("w\u{1112}\u{1161}\u{11ab}"), at.join("out"));
        fs::create_dir(&work).unwrap();
        fs::write(out.join("kept.png"), PNG).unwrap();
        fs::write(work.join("own.txt"), "inside").unwrap();
        symlink(&out, work.join("folder")).unwrap();
        symlink(&work, at.join("alias")).unwrap();
        let mut spellings = vec![work.clone(), at.join("alias")];
        // Where the disk takes other capitals, or the syllable written whole, for the same name.
        let others = ["W\u{1112}\u{1161}\u{11ab}", "w\u{d55c}"];
        spellings.extend(
            others
                .map(|name| at.join(name))
                .into_iter()
                .filter(|it| it.exists()),
        );
        #[cfg(target_os = "macos")]
        spellings.push(Path::new("/System/Volumes/Data").join(work.strip_prefix("/").unwrap()));
        for spelled in &spellings {
            refused(pick(&spelled.join("folder/kept.png"), &work), "밖으로");
            // The workspace itself under that name.
            refused(pick(Path::new("folder/kept.png"), spelled), "밖으로");
            refused(pick(&work.join("folder/kept.png"), spelled), "밖으로");
            for (path, workspace) in [
                (&spelled.join("own.txt"), &work),
                (&work.join("own.txt"), spelled),
            ] {
                let own = Ok(Picked::Mention("own.txt".to_owned()));
                assert_eq!(pick(path, workspace), own, "{path:?} in {workspace:?}");
            }
        }
        fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn cp07_attached_without_a_workspace_that_can_be_found() {
        let at = folder("lost");
        let kept = at.join("out/kept.txt");
        fs::write(&kept, "outside").unwrap();
        let picked = pick(&kept, &at.join("gone"));
        let why = "워크스페이스 폴더를 확인할 수 없어 첨부하지 않습니다".to_owned();
        assert_eq!(picked, Err(why));
        // Before a session is open there is none.
        assert!(matches!(pick(&kept, Path::new("")), Ok(Picked::File(_))));
        fs::remove_dir_all(at).unwrap();
    }

    /// Code inside may take away the right to list a folder of the workspace, its own root too.
    #[test]
    #[cfg(unix)]
    fn cp07_attached_link_out_of_a_workspace_that_cannot_be_listed() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let at = folder("unlisted");
        let (work, out) = (at.join("work"), at.join("out"));
        fs::create_dir(work.join("sub")).unwrap();
        fs::write(out.join("kept.png"), PNG).unwrap();
        fs::write(work.join("own.txt"), "inside").unwrap();
        symlink(&out, work.join("folder")).unwrap();
        symlink(&out, work.join("sub/folder")).unwrap();
        symlink(&work, at.join("alias")).unwrap();
        let mut spellings = vec![work.clone(), at.join("alias")];
        // macOS has a second way to every file.
        if cfg!(target_os = "macos") {
            for spelled in spellings.clone() {
                let data = Path::new("/System/Volumes/Data");
                spellings.push(data.join(spelled.strip_prefix("/").unwrap()));
            }
        }
        let mode = |folder: &Path, mode| {
            fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
        };
        let (root, sub) = (work.clone(), work.join("sub"));
        for closed in [&[&root][..], &[&sub], &[&sub, &root]] {
            closed.iter().for_each(|folder| mode(folder, 0o311));
            for workspace in &spellings {
                for named in &spellings {
                    let under = |file: &str| pick(&named.join(file), workspace);
                    for file in [
                        "folder/kept.png",
                        "sub/folder/kept.png",
                        "sub/../folder/kept.png",
                    ] {
                        let picked = under(file);
                        assert!(picked.is_err(), "{named:?} {file} in {workspace:?}");
                    }
                    // Nothing goes where the workspace itself cannot be opened.
                    if closed.contains(&&root) {
                        refused(under("own.txt"), "확인할 수 없어");
                    } else {
                        let own = Ok(Picked::Mention("own.txt".to_owned()));
                        assert_eq!(under("own.txt"), own, "{named:?} in {workspace:?}");
                    }
                }
            }
            closed.iter().rev().for_each(|folder| mode(folder, 0o755));
        }
        fs::remove_dir_all(at).unwrap();
    }

    /// A link of the user may point at one that code inside has made, past the workspace itself.
    #[test]
    #[cfg(unix)]
    fn cp07_attached_link_of_the_user_points_at_a_planted_one() {
        use std::os::unix::fs::symlink;
        let at = folder("pointed");
        let (work, out) = (at.join("work"), at.join("out"));
        fs::create_dir(work.join("sub")).unwrap();
        fs::write(out.join("kept.png"), PNG).unwrap();
        fs::write(work.join("sub/own.txt"), "inside").unwrap();
        symlink(&out, work.join("folder")).unwrap();
        symlink(&out, work.join("sub/folder")).unwrap();
        symlink(work.join("folder"), at.join("direct")).unwrap();
        symlink("direct", at.join("twice")).unwrap();
        symlink("out/../work/folder", at.join("around")).unwrap();
        symlink(work.join("sub"), at.join("near")).unwrap();
        symlink(&out, at.join("away")).unwrap();
        for link in ["direct", "twice", "around", "near/folder"] {
            refused(pick(&at.join(link).join("kept.png"), &work), "밖으로");
        }
        let own = Ok(Picked::Mention("sub/own.txt".to_owned()));
        assert_eq!(pick(&at.join("near/own.txt"), &work), own);
        // A way that never was in the workspace is the user's own.
        let away = pick(&at.join("away/kept.png"), &work);
        assert!(matches!(away, Ok(Picked::File(_))), "{away:?}");
        fs::remove_dir_all(at).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn cp07_attached_link_out_lies_in_a_folder_that_the_policy_opens() {
        use std::os::unix::fs::symlink;
        let at = folder("listed");
        let (work, out, cache) = (at.join("work"), at.join("out"), at.join("cache"));
        fs::create_dir(&cache).unwrap();
        fs::write(out.join("kept.png"), PNG).unwrap();
        fs::write(cache.join("own.png"), PNG).unwrap();
        fs::write(work.join("own.txt"), "inside").unwrap();
        symlink(&out, cache.join("folder")).unwrap();
        symlink(&work, cache.join("work")).unwrap();
        symlink(cache.join("folder"), at.join("twice")).unwrap();
        let policy = Places::new(&at).policy(&work);
        fs::create_dir_all(&policy).unwrap();
        let listed = |paths: &str| {
            fs::write(policy.join(POLICY_FILE), paths).unwrap();
            Folders::new(&at, work.clone(), None)
        };
        let is_file = |picked: &Result<Picked, String>| matches!(picked, Ok(Picked::File(_)));
        let linked = cache.join("folder/kept.png");
        // The user's own link, as long as nothing inside can make it.
        assert!(is_file(&super::pick(&linked, &listed(""))));

        let gone = at.join("gone");
        let folders = listed(&format!(
            "write_paths = ['{}', '{}']",
            gone.display(),
            cache.display()
        ));
        for out in [linked, at.join("twice/kept.png")] {
            refused(super::pick(&out, &folders), "밖으로");
        }
        for own in [cache.join("own.png"), out.join("kept.png")] {
            let picked = super::pick(&own, &folders);
            assert!(is_file(&picked), "{own:?}: {picked:?}");
        }
        let own = Ok(Picked::Mention("own.txt".to_owned()));
        assert_eq!(super::pick(&cache.join("work/own.txt"), &folders), own);
        // Nobody knows what the policy opens.
        let unread = super::pick(&out.join("kept.png"), &listed("write_paths = "));
        refused(unread, "policy.toml");
        fs::remove_dir_all(at).unwrap();
    }

    /// The system has a name by number for everything on a disk, and a link that code inside has
    /// made is followed under it too.
    #[test]
    #[cfg(target_os = "macos")]
    fn cp07_attached_link_out_is_named_by_its_number() {
        use std::os::unix::fs::{MetadataExt, symlink};
        let at = folder("number");
        let (work, out) = (at.join("work"), at.join("out"));
        fs::write(out.join("kept.png"), PNG).unwrap();
        symlink(&out, work.join("folder")).unwrap();
        let number = |path: &Path| {
            let it = fs::symlink_metadata(path).unwrap();
            format!(".vol/{}/{}", it.dev(), it.ino())
        };
        for folder in [work.join("folder"), out] {
            let named = format!("/{}/kept.png", number(&folder));
            refused(pick(Path::new(&named), &work), "밖으로");
        }
        fs::remove_dir_all(at).unwrap();
    }

    /// Code inside changes what a name stands for just before the open, and back just after.
    #[test]
    #[cfg(unix)]
    fn cp07_attached_file_is_swapped_for_a_link_while_it_is_opened() {
        use std::os::unix::fs::symlink;
        let at = folder("swapped");
        let (work, out) = (at.join("work"), at.join("out"));
        fs::create_dir(work.join("sub")).unwrap();
        fs::write(work.join("sub/shot.png"), PNG).unwrap();
        fs::write(out.join("shot.png"), PNG).unwrap();
        for (swapped, to, saying) in [
            // A folder on the way, which the open follows.
            ("sub", out.clone(), "밖으로"),
            // The name itself, which it does not.
            ("sub/shot.png", out.join("shot.png"), "링크는"),
        ] {
            let (name, held) = (work.join(swapped), work.join("held"));
            let meanwhile = |path: &Path| {
                fs::rename(&name, &held).unwrap();
                symlink(&to, &name).unwrap();
                let opened = open_named(path);
                // The last one stays, so that the refusal can name it.
                if saying == "밖으로" {
                    fs::remove_file(&name).unwrap();
                    fs::rename(&held, &name).unwrap();
                }
                opened
            };
            refused(
                pick_with(Path::new("sub/shot.png"), &(&work).into(), meanwhile),
                saying,
            );
        }
        fs::remove_dir_all(at).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn cp08_attached_file_is_swapped_for_a_pipe_before_it_is_opened() {
        let at = folder("pipe");
        let work = at.join("work");
        let path = work.join("shot.png");
        fs::write(&path, PNG).unwrap();
        let (done, waits) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let meanwhile = |path: &Path| {
                fs::remove_file(path).unwrap();
                #[expect(
                    clippy::disallowed_methods,
                    reason = "std cannot make a pipe, mkfifo can"
                )]
                let made = std::process::Command::new("/usr/bin/mkfifo")
                    .arg(path)
                    .status();
                assert!(made.unwrap().success());
                open_named(path)
            };
            drop(done.send(pick_with(&path, &(&work).into(), meanwhile)));
        });
        let picked = waits.recv_timeout(std::time::Duration::from_secs(30));
        refused(picked.expect("pick() waits for a writer"), "일반 파일만");
        fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn cp12_attached_file_is_not_what_was_named() {
        let at = folder("kind");
        let work = at.join("work");
        fs::write(work.join("a b.txt"), "text").unwrap();
        fs::write(work.join("shot.dat"), PNG).unwrap();
        fs::write(at.join("out/big"), vec![0; MAX_ATTACHED_BYTES + 1]).unwrap();
        // Text of the workspace is named, an image goes as a file whatever its name says.
        let named = pick(Path::new("a b.txt"), &work).unwrap();
        assert_eq!(named, Picked::Mention("\"a b.txt\"".to_owned()));
        assert!(matches!(pick(Path::new("shot.dat"), &work), Ok(Picked::File(f)) if f.is_image()));
        assert!(pick(&at.join("out/big"), &work).is_err());
        let most = vec![0; MAX_ATTACHED_BYTES];
        fs::write(at.join("out/most"), &most).unwrap();
        let picked = pick(&at.join("out/most"), &work);
        assert!(matches!(picked, Ok(Picked::File(f)) if f.bytes.len() == most.len()));
        // Where it lies says as much as its name.
        fs::create_dir(at.join("out/.ssh")).unwrap();
        fs::write(at.join("out/.ssh/config"), "Host x").unwrap();
        let picked = pick(&at.join("out/.ssh/config"), &work);
        assert!(matches!(picked, Ok(Picked::File(f)) if f.secret));
        for (length, label) in [
            (1023, "a · 1,023바이트"),
            (2048, "a · 2 KiB"),
            (3 << 20, "a · 3.0 MiB"),
        ] {
            let file = Attachment::new("a".to_owned(), vec![0; length]);
            assert_eq!(file.label(), label);
            assert!(!file.is_image());
            assert!(format!("{file:?}").starts_with("Attachment(\"a\""));
        }
        assert!(pick(&at.join("out"), &work).is_err());
        assert!(pick(Path::new("missing"), &work).is_err());
        fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn cp06_secret_is_attached_without_a_second_yes() {
        for name in [
            ".env",
            ".env.local",
            "server.pem",
            "id_ed25519",
            ".ssh/config",
            ".netrc",
        ] {
            assert!(secret_name(Path::new(name)), "{name}");
        }
        for name in [
            ".env.example",
            "id_ed25519.pub",
            "envelope",
            "key.txt",
            "photo.png",
        ] {
            assert!(!secret_name(Path::new(name)), "{name}");
        }
        let key = Attachment::new(
            "notes".to_owned(),
            b"-----BEGIN PRIVATE KEY-----\n".to_vec(),
        );
        let mut tray = Tray::default();
        tray.add(key.clone()).unwrap();
        assert!(tray.held().is_some());
        assert_eq!(tray.uploads(), []);
        tray.sent();
        assert_eq!(tray.files().len(), 1);
        tray.on_screen(Duration::ZERO, |_| true);
        tray.add_named(key, SEEN).unwrap();
        assert_eq!(tray.held(), None);
        assert_eq!(tray.uploads().len(), 1);
        tray.sent();
        assert_eq!(tray.files(), []);
        tray.returned();
        assert_eq!(tray.files().len(), 1);
    }

    /// A yes is meant only for what was there to be seen when the user pressed or named it.
    #[test]
    fn cp07_secret_goes_with_a_yes_that_came_before_it_could_be_seen() {
        let key = || Attachment::new("a.pem".to_owned(), vec![1]);
        let ms = Duration::from_millis;
        let mut tray = Tray::default();
        tray.add_named(key(), ms(0)).unwrap();
        // Not on the screen yet, however long ago it was named.
        tray.add_named(key(), ms(9_000)).unwrap();
        tray.allow(0, ms(9_000));
        assert!(tray.held().is_some());
        tray.on_screen(ms(1_000), |_| false);
        tray.allow(0, ms(9_000));
        assert!(tray.held().is_some(), "not drawn");
        tray.on_screen(ms(10_000), |_| true);
        for early in [ms(0), ms(9_999), ms(10_499)] {
            tray.add_named(key(), early).unwrap();
            tray.allow(0, early);
            assert!(tray.held().is_some(), "{early:?}");
        }
        // Another file came: the button has not stood there, but the name is no place.
        tray.add_named(Attachment::new("b".to_owned(), vec![2]), ms(11_000))
            .unwrap();
        tray.allow(0, ms(11_000));
        assert!(tray.held().is_some(), "moved");
        tray.add_named(key(), ms(11_000)).unwrap();
        assert!(tray.held().is_none());

        let mut tray = Tray::default();
        tray.add(key()).unwrap();
        tray.on_screen(ms(0), |_| true);
        tray.unseen();
        tray.add_named(key(), ms(9_000)).unwrap();
        assert!(tray.held().is_some(), "covered");
        // The UI stood still over the time, and what was pressed meanwhile comes only now.
        tray.on_screen(ms(9_000), |_| true);
        assert_eq!(tray.opens_at(ms(9_000)), Some(ms(9_500)));
        assert!(!tray.turn(ms(9_400)));
        assert!(tray.turn(ms(20_000)));
        tray.allow(0, ms(20_000));
        tray.add_named(key(), ms(20_000)).unwrap();
        assert!(tray.held().is_some(), "stood still");
    }

    #[test]
    fn cp12_attachments_grow_past_the_limits() {
        let mut tray = Tray::default();
        for n in 0..MAX_ATTACHED {
            tray.add(Attachment::new(n.to_string(), vec![1])).unwrap();
        }
        assert!(
            tray.add(Attachment::new("one more".to_owned(), vec![1]))
                .is_err()
        );
        tray.clear();
        tray.add(Attachment::new("a".to_owned(), vec![0; MAX_ATTACHED_BYTES]))
            .unwrap();
        let more = tray.add(Attachment::new("b".to_owned(), vec![0]));
        assert!(more.unwrap_err().contains("10MiB"));
        tray.clear();
        for name in ["one.pem", "two.pem", "three.txt"] {
            tray.add(Attachment::new(
                name.to_owned(),
                b"a line that is no key".to_vec(),
            ))
            .unwrap();
        }
        let secrets =
            |tray: &Tray| -> Vec<bool> { tray.files().iter().map(|f| f.secret).collect() };
        tray.on_screen(Duration::ZERO, |_| true);
        tray.allow(1, SEEN);
        assert_eq!(secrets(&tray), [true, false, false]);
        tray.remove(3);
        tray.remove(0);
        let names: Vec<&str> = tray.files().iter().map(|file| file.name.as_str()).collect();
        assert_eq!(names, ["two.pem", "three.txt"]);
    }
}
