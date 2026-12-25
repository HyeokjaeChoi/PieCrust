//! Takes the settings away from repositories that a session leaves in the workspace.
//!
//! git on the host obeys every repository that it comes upon: `git add .` makes a link of one in
//! a folder, and the `git status` after that runs the program that its `config` names. Inside a
//! folder that is laid out like a bare repository any git command does, also that of a shell
//! prompt. The macOS sandbox lets no `.git` be made, so there only the second kind is left. Linux
//! cannot forbid either. So this compares the workspace after the session, or at the next start
//! if the session crashed, with what was there before it.
//!
//! What came new loses the one name without which git sees no repository: `HEAD` of a git
//! directory, or `.git` if that is a file or a link. Nothing is deleted, and who wants the
//! repository gives the name back.
//!
//! What this does not see: places outside the workspace, what a commit holds and a `git checkout`
//! puts back, and repositories that were there before and in which only something other than
//! `HEAD`, `config`, `commondir` and the hooks has changed. The sandbox has to keep those of the
//! kind `.git` closed.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, Metadata, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io;
#[cfg(not(target_os = "macos"))]
use std::os::fd::AsRawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
#[cfg(target_os = "macos")]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::commits::{Disarmed, Renamed};
use crate::repository::{small, write_whole};

/// In the session directory, where nothing inside can write.
const RECORD: &str = "ro/repositories";
/// How long a start looks. The user waits for it. 50,000 files take less than half a second.
const LOOK_TIME: Duration = Duration::from_secs(20);
/// Folders that wait to be read. A session can make more than fit into the memory.
const WAITING: usize = 1 << 18;
/// Hooks of one repository that are looked at one by one.
const HOOKS: usize = 64;

/// Whether the sandbox lets a `.git` be made, or one that is there be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotGit {
    /// It does not. So each one is the user's, also one that is new, and nobody touches it.
    Closed,
    Open,
}

/// The repositories that were in a workspace when a session started.
struct Known {
    workspace: PathBuf,
    /// The common git directory of the workspace's own repository. Only the user writes there.
    common: Option<PathBuf>,
    dot_git: DotGit,
    /// One key for each: its path and what tells it from another one there.
    keys: BTreeSet<Vec<u8>>,
    /// Where the look did not get to. What lies there may be the user's.
    skipped: BTreeSet<PathBuf>,
}

/// What the walk comes upon: the entry that makes it a repository, and its key.
struct Repository {
    entry: PathBuf,
    key: Vec<u8>,
}

/// The places that a walk has not dealt with.
#[derive(Default)]
struct Missed {
    failed: Vec<PathBuf>,
    /// It did not get there: there was too much, or no time.
    skipped: Vec<PathBuf>,
}

/// Looks through the workspace of a session that is about to start, before anything of it runs,
/// and writes what is there into the session directory. Both are resolved. `common` is the common
/// git directory of the workspace's repository, if it has one.
pub fn remember(
    workspace: &Path,
    common: Option<&Path>,
    dot_git: DotGit,
    session_dir: &Path,
) -> Result<(), String> {
    let known = Known {
        workspace: workspace.to_owned(),
        common: common.map(Path::to_owned),
        dot_git,
        keys: BTreeSet::new(),
        skipped: BTreeSet::new(),
    };
    let mut record = Vec::new();
    let mut add = |kind: &[u8], field: &[u8]| record.extend([kind, field, b"\0"].concat());
    add(b"W", workspace.as_os_str().as_bytes());
    if let Some(common) = common {
        add(b"C", common.as_os_str().as_bytes());
    }
    if dot_git == DotGit::Closed {
        add(b"D", b"");
    }
    if let Some(itself) = common.and_then(identity) {
        add(b"I", itself.as_bytes());
    }
    // What cannot be read now is new if it can be read later: code inside can open a folder.
    let missed = known.walk(Instant::now() + LOOK_TIME, |repository| {
        add(b"K", &repository.key);
        Ok(())
    });
    for folder in missed.skipped {
        add(b"S", folder.as_os_str().as_bytes());
    }
    write_whole(&session_dir.join(RECORD), &record)
}

/// Takes the name away from every repository in the workspace that was not there when the session
/// of this directory started. Call it when nothing of the session runs any more, at its end or at
/// a later start. It works once: whoever gives a name back keeps it.
pub fn disarm(session_dir: &Path, until: Instant) -> Result<Disarmed, String> {
    let file = session_dir.join(RECORD);
    let problem = |error: io::Error| format!("{}: {error}", file.display());
    let record = match fs::read(&file) {
        // It had not got that far, or this has been done.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Disarmed::default()),
        record => record.map_err(problem)?,
    };
    let known = Known::from_record(&record).ok_or("세션의 기록을 읽을 수 없습니다")?;
    let disarmed = known.disarm(until);
    fs::remove_file(&file).map_err(problem)?;
    Ok(disarmed)
}

impl Known {
    fn from_record(record: &[u8]) -> Option<Self> {
        let fields: Vec<(&u8, &[u8])> = (record.split(|byte| *byte == 0))
            .filter_map(<[u8]>::split_first)
            .collect();
        let all = |wanted: u8| {
            let of_kind = fields.iter().filter(move |(kind, _)| **kind == wanted);
            of_kind.map(|(_, field)| field.to_vec())
        };
        let path = |field| PathBuf::from(OsString::from_vec(field));
        let dot_git = match all(b'D').next() {
            Some(_) => DotGit::Closed,
            None => DotGit::Open,
        };
        let itself = all(b'I').next();
        // The sandbox has covered the one that was there. If the user has removed it since, the
        // cover went with it, and the session may have made or changed what is there now.
        let covered = |common: &PathBuf| {
            dot_git == DotGit::Closed || identity(common).map(String::into_bytes) == itself
        };
        Some(Self {
            workspace: all(b'W').next().map(path)?,
            common: all(b'C').next().map(path).filter(covered),
            dot_git,
            keys: all(b'K').collect(),
            skipped: all(b'S').map(path).collect(),
        })
    }

    fn disarm(&self, until: Instant) -> Disarmed {
        let mut renamed = Vec::new();
        let missed = self.walk(until, |repository| {
            if self.keys.contains(&repository.key) {
                return Ok(());
            }
            let from = repository.entry;
            let folder = from.parent().unwrap_or(&self.workspace);
            let tag = RandomState::new().hash_one(0_u8) >> 16;
            let old = from.file_name().unwrap_or_default();
            let mut new = old.to_owned();
            new.push(format!(".piecrust-{tag:012x}"));
            rename_in(folder, old, &new)?;
            let to = folder.join(new);
            renamed.push(Renamed { from, to });
            Ok(())
        });
        let mut unchecked = missed.failed;
        unchecked.extend(missed.skipped);
        Disarmed { renamed, unchecked }
    }

    /// Calls `each` for every repository in the workspace but the workspace's own. Links are not
    /// followed.
    fn walk(&self, until: Instant, mut each: impl FnMut(Repository) -> io::Result<()>) -> Missed {
        let mut missed = Missed::default();
        let mut to_read = vec![self.workspace.clone()];
        while let Some(folder) = to_read.pop() {
            if self.skipped.contains(&folder) {
                missed.skipped.push(folder);
                continue;
            }
            let found = match self.look(&folder, until, &mut to_read) {
                Ok(Some(found)) => found,
                Ok(None) => {
                    missed.skipped.push(folder);
                    break;
                }
                Err(_) => {
                    missed.failed.push(folder);
                    continue;
                }
            };
            for repository in found {
                let entry = repository.entry.clone();
                if each(repository).is_err() {
                    missed.failed.push(entry);
                }
            }
        }
        missed.skipped.append(&mut to_read);
        missed
    }

    /// Reads one folder: whether it is a git directory, whether it holds a `.git` that is no
    /// folder, and which folders are below it. `None` if there is too much, or no time.
    fn look(
        &self,
        folder: &Path,
        until: Instant,
        to_read: &mut Vec<PathBuf>,
    ) -> io::Result<Option<Vec<Repository>>> {
        let mut found = Vec::new();
        let mut below = Vec::new();
        let mut head = None;
        let (mut objects, mut refs, mut elsewhere) = (false, false, false);
        for entry in fs::read_dir(folder)? {
            if Instant::now() >= until || to_read.len() + below.len() > WAITING {
                return Ok(None);
            }
            let entry = entry?;
            let (name, path, kind) = (entry.file_name(), entry.path(), entry.file_type()?);
            // Some disks do not tell cases apart.
            let is = |other: &str| name.eq_ignore_ascii_case(other);
            let closed = self.dot_git == DotGit::Closed && is(".git");
            if kind.is_dir() {
                if self.common.as_ref() != Some(&path) && !closed {
                    below.push(path);
                }
            } else if is("HEAD") {
                head = Some(path);
            } else if is(".git") && !closed && !self.of_the_user(&path) {
                let key = key(&path, &[&path], true);
                found.push(Repository { entry: path, key });
            }
            objects |= is("objects");
            refs |= is("refs");
            elsewhere |= is("commondir");
        }
        // git looks at the others only where it finds this one.
        if let Some(head) = head.filter(|_| elsewhere || (objects && refs)) {
            // The sandbox keeps a `.git` closed that was there before: what changes in it is the
            // user's work.
            let usual = folder
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case(".git"));
            let key = if usual {
                key(&head, &[folder], false)
            } else {
                let parts = ["HEAD", "config", "commondir", "hooks"].map(|name| folder.join(name));
                let hooks = fs::read_dir(folder.join("hooks")).into_iter().flatten();
                let mut hooks: Vec<_> = hooks.flatten().take(HOOKS).map(|one| one.path()).collect();
                hooks.sort();
                let parts: Vec<&Path> = parts.iter().chain(&hooks).map(PathBuf::as_path).collect();
                key(&head, &parts, true)
            };
            if usual && self.keys.contains(&key) {
                // Neither does anybody look below it: its submodules change with it.
                return Ok(Some(found));
            }
            found.push(Repository { entry: head, key });
        }
        to_read.append(&mut below);
        Ok(Some(found))
    }

    /// Whether this `.git` file leads to a git directory that lies in the workspace's own: that
    /// of a submodule or of a linked worktree.
    fn of_the_user(&self, file: &Path) -> bool {
        let leads = || {
            let common = self.common.as_ref()?;
            let text = small(file).ok()??;
            let named = text.strip_prefix(b"gitdir: ")?;
            let named = named.strip_suffix(b"\n").unwrap_or(named);
            let git_dir = fs::canonicalize(file.parent()?.join(OsStr::from_bytes(named))).ok()?;
            let ours = ["modules", "worktrees"].map(|part| common.join(part));
            Some(ours.iter().any(|part| git_dir.starts_with(part)))
        };
        // Anything else could hold up who opens it.
        fs::symlink_metadata(file).is_ok_and(|found| found.is_file()) && leads() == Some(true)
    }
}

/// Renames an entry of the very folder that has this path. Something of the session may have
/// outlived it, or another session is at work here, and either can put a link to any place of the
/// user where the folder was.
fn rename_in(folder: &Path, old: &OsStr, new: &OsStr) -> io::Result<()> {
    let (_open, itself) = itself(folder)?;
    fs::rename(itself.join(old), itself.join(new))
}

/// Opens the folder that has this path, which leads through no link, and gives another name of it.
/// Nobody can give that one to something else as long as the file is open.
pub(crate) fn itself(folder: &Path) -> io::Result<(fs::File, PathBuf)> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_os = "macos")]
    options.custom_flags(crate::start::O_NOFOLLOW_ANY);
    // With the dot only a folder can be opened, and nothing holds this up.
    let opened = options.open(folder.join("."))?;
    #[cfg(target_os = "macos")]
    let itself = {
        let found = opened.metadata()?;
        PathBuf::from(format!("/.vol/{}/{}", found.dev(), found.ino()))
    };
    #[cfg(not(target_os = "macos"))]
    let itself = {
        let itself = PathBuf::from(format!("/proc/self/fd/{}", opened.as_raw_fd()));
        if fs::read_link(&itself)? != folder {
            return Err(io::Error::other("폴더가 도중에 바뀌었습니다"));
        }
        itself
    };
    Ok((opened, itself))
}

/// Tells a folder from one that takes its place, also where the disk gives the number of the first
/// to the second.
fn identity(folder: &Path) -> Option<String> {
    let found = fs::metadata(folder).ok()?;
    let made = found.created().ok();
    Some(format!("{}:{}:{made:?}", found.dev(), found.ino()))
}

/// Tells a repository from every other one at this place: by which files these are and, if
/// asked, by when something about them has changed last. Nobody can set that time.
fn key(entry: &Path, files: &[&Path], with_time: bool) -> Vec<u8> {
    let mut key = entry.as_os_str().as_bytes().to_vec();
    for file in files {
        let state = |found: Metadata| {
            let time = (with_time).then(|| (found.ctime(), found.ctime_nsec()));
            format!(" {}:{}:{time:?}", found.dev(), found.ino())
        };
        let found = fs::symlink_metadata(file).ok();
        key.extend(found.map_or(" -".to_owned(), state).into_bytes());
    }
    key
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::hash::{BuildHasher, RandomState};
    use std::os::unix::fs::symlink;

    use super::rename_in;

    #[test]
    fn cp04_link_in_the_place_of_a_folder_leads_to_a_name_elsewhere() -> std::io::Result<()> {
        let name = format!("pc-{:016x}", RandomState::new().hash_one(0_u8));
        let root = fs::canonicalize(std::env::temp_dir())?.join(name);
        fs::create_dir_all(root.join("user/deep"))?;
        fs::create_dir(root.join("ws"))?;
        fs::write(root.join("user/deep/HEAD"), "")?;
        let head = |folder: &str| {
            let renamed = rename_in(&root.join(folder), "HEAD".as_ref(), "away".as_ref());
            (renamed.is_ok(), root.join("user/deep/HEAD").exists())
        };
        // The folder itself, and one above it.
        symlink("../user/deep", root.join("ws/deep"))?;
        symlink("../user", root.join("ws/user"))?;
        let seen = [head("ws/deep"), head("ws/user/deep"), head("user/deep")];
        fs::remove_dir_all(&root)?;
        // The last one is the twin.
        assert_eq!(seen, [(false, true), (false, true), (true, false)]);
        Ok(())
    }
}
