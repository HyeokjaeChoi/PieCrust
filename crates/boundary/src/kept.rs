//! What the user does with a session that is kept: gives it a name, deletes it, looks for words
//! in all of them, writes its conversation into a file.
//!
//! # How a session is deleted
//!
//! Only while no process runs it, and under its lock. One rename decides: `sessions/<id>` becomes
//! `sessions/<id>.deleted`, which no list and no start takes for a session. Before it nothing has
//! changed. After it the rest goes, what a killed process has left in the run directory first, and
//! whoever is cut short there leaves it to [`finish_deletions`], which every start of a session
//! and every deletion begins with.
//!
//! Commits of the session that are already in the user's repository stay there, and so do their
//! refs below `refs/piecrust/`.

use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use piecrust_core::find::{Words, excerpt};
use piecrust_core::{Session, Text, markdown};
use piecrust_protocol::{Hit, KeptAnswer, MAX_NAME, Places, SessionId, Weighed};

use crate::bring_out;
use crate::index::{self, ABOUT, MAX_VIEW, NAME, VIEW};
use crate::run_dir::{Directory, is_directory, is_session, left_by, locked};
#[cfg(target_os = "macos")]
use crate::start::O_NOFOLLOW_ANY;
use crate::start::{O_NOFOLLOW, O_NONBLOCK, SWEEP_PATIENCE, replace, small_text, text_of};
use crate::{Commits, Left, Programs, points};

/// What a deleted session is called after its id until all of it is gone.
const DELETED: &str = "deleted";
/// Names the run directories of a session that is being deleted, one in each line.
const RUN: &str = "left";
/// Some bytes for each, and there are few.
const MAX_RUN: u64 = 4096;
/// Somebody who makes the list holds each lock for a moment.
const TRIES: u32 = 20;
const TRY_AGAIN: Duration = Duration::from_millis(20);
/// Sessions that one search shows.
const MOST_HITS: usize = 200;

const UNKNOWN: &str = "그런 세션이 없습니다. 다른 창에서 지웠을 수 있습니다";
const RUNS: &str = "도는 세션은 지울 수 없습니다. 먼저 세션을 끝내세요";
const BUSY: &str =
    "다른 세션이 시작하면서 이 세션이 남긴 파일을 정리하고 있습니다. 잠시 뒤에 다시 하세요";

/// Gives the session a name, also while it runs. An empty one is taken away.
pub fn rename(places: &Places, id: &SessionId, name: &str) -> Result<(), String> {
    let sessions = places.sessions();
    let directory = sessions.join(id.as_str());
    let problem = |error: io::Error| format!("이름을 저장하지 못했습니다: {error}");
    // Two UIs may do this at once, and a session process holds the lock of the session.
    let _alone = locked(&sessions).map_err(|_| UNKNOWN)?;
    if !directory.join(ABOUT).exists() {
        return Err(UNKNOWN.to_owned());
    }
    write_name(&directory, name).map_err(problem)
}

/// On one line and not too long. An empty one is taken away.
pub(crate) fn write_name(directory: &Path, name: &str) -> io::Result<()> {
    let one_line = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = one_line.chars().take(MAX_NAME).collect();
    let file = directory.join(NAME);
    if name.is_empty() {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let name = Text::new(&name);
    replace(&file, &mut name.as_str().as_bytes())
}

/// Counts what [`KeptAnswer::Weighed`] tells of. Nothing changes.
pub fn weigh(
    places: &Places,
    id: &SessionId,
    programs: impl Fn() -> Result<Programs, String>,
) -> Result<Weighed, String> {
    if !places.sessions().join(id.as_str()).join(ABOUT).exists() {
        return Err(UNKNOWN.to_owned());
    }
    if index::is_running(places, id) {
        return Err(RUNS.to_owned());
    }
    // A session that starts now takes them away under this. Then they cannot be counted, and it
    // cannot be deleted either.
    let left = left_by(places.running(), &record_of(places, id)?).map_err(|_| BUSY)?;
    Ok(Weighed {
        commits: count(&left, &programs),
        ways_back: points::lost(places, id, &programs)?,
    })
}

/// Deletes the session if no more would be lost than the user was `told`.
pub fn delete(
    places: &Places,
    id: &SessionId,
    told: Weighed,
    programs: impl Fn() -> Result<Programs, String>,
) -> Result<KeptAnswer, String> {
    let mut lines = finish_deletions(places);
    let directory = places.sessions().join(id.as_str());
    if !is_directory(&directory) {
        return Err(UNKNOWN.to_owned());
    }
    let _lock = take_lock(&directory)?;
    // Before the rename, because these paths have to be there to be resolved.
    let record = record_of(places, id)?;
    let left = left_by(places.running(), &record).map_err(|_| BUSY)?;
    let left = left.into_iter().map(Directory::unless_locked);
    let left: Vec<Directory> = left.collect::<io::Result<_>>().map_err(|_| BUSY)?;
    let paths: Vec<PathBuf> = left.iter().map(|left| left.path.clone()).collect();
    let now = Weighed {
        commits: count(&paths, &programs),
        ways_back: points::lost(places, id, &programs)?,
    };
    // Who was told that nobody knows has agreed to any number.
    let more = |told: u32| now.commits.is_none_or(|now| now > told);
    if told.commits.is_some_and(more) || now.ways_back.ways > told.ways_back.ways {
        return Ok(KeptAnswer::Weighed(now));
    }
    let deleted = directory.with_extension(DELETED);
    fs::rename(&directory, &deleted)
        .map_err(|error| format!("세션을 지우지 못했습니다: {error}"))?;
    lines.extend(remove(places, id, &deleted, left));
    Ok(KeptAnswer::Deleted(
        lines.iter().map(|line| Text::new(line)).collect(),
    ))
}

/// Goes on with every deletion that was cut short. Returns what there is to tell the user.
pub fn finish_deletions(places: &Places) -> Vec<String> {
    let Ok(sessions) = fs::read_dir(places.sessions()) else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    for deleted in sessions.filter_map(|found| Some(found.ok()?.path())) {
        let id = deleted
            .file_stem()
            .and_then(|stem| stem.to_str()?.parse().ok());
        let is_deleted = deleted.extension().is_some_and(|kind| kind == DELETED);
        let Some(id) = id.filter(|_| is_deleted && is_directory(&deleted)) else {
            continue;
        };
        // Otherwise somebody is at it.
        if let Ok(_lock) = take_lock(&deleted)
            && let Ok(record) = record_of(places, &id)
            && let Ok(left) = left_by(places.running(), &record)
            && let Ok(left) = with_named(left, places, &deleted)
                .into_iter()
                .map(Directory::unless_locked)
                .collect()
        {
            lines.extend(remove(places, &id, &deleted, left));
        }
    }
    lines
}

/// Those found by their notes, and those that the deletion has named: a note may be gone already.
fn with_named(mut left: Vec<PathBuf>, places: &Places, deleted: &Path) -> Vec<PathBuf> {
    let Ok(run_dir) = fs::canonicalize(places.running()) else {
        return left;
    };
    let names = small_text(&deleted.join(RUN), MAX_RUN).unwrap_or_default();
    for name in names.lines() {
        let path = run_dir.join(name);
        let one = !name.contains('/') && is_session(&path) && is_directory(&path);
        if one && !left.contains(&path) {
            left.push(path);
        }
    }
    left
}

/// Removes all that is left of a deleted session. The caller holds its lock.
fn remove(places: &Places, id: &SessionId, deleted: &Path, left: Vec<Directory>) -> Vec<String> {
    let mut all_gone = true;
    let mut lines = Vec::new();
    let until = Instant::now() + SWEEP_PATIENCE;
    // A directory's own note goes with the rest of it, so they are named first. A failure does no
    // harm here: nothing of them is gone yet, and what has found them still does.
    let names: String = left
        .iter()
        .filter_map(|left| Some(format!("{}\n", left.path.file_name()?.to_str()?)))
        .collect();
    drop(replace(&deleted.join(RUN), &mut names.as_bytes()));
    for directory in left {
        // First, so that no later start brings into the user's repository what the user has
        // deleted.
        let forgotten = fs::remove_file(directory.path.join(bring_out::RECORD));
        if forgotten.is_err_and(|error| error.kind() != io::ErrorKind::NotFound) {
            all_gone = false;
            continue;
        }
        // Nobody keeps pi's record any more: the directory that it goes to is not there.
        let left = directory.take_away(Ok(None), until);
        all_gone &= left.not_removed.is_none();
        lines.extend(
            Left {
                not_removed: None,
                ..left
            }
            .lines(),
        );
    }
    for file in [places.socket(id), places.token(id)] {
        drop(fs::remove_file(file));
    }
    if let Some(about) = index::about_in(deleted) {
        points::forget(places, &about.workspace);
    }
    // Without it nobody would know whose the rest is.
    if !all_gone || fs::remove_dir_all(deleted).is_err() {
        lines.push(
            "세션을 지웠지만 남은 파일이 있습니다. 다음 세션을 시작할 때 마저 지웁니다.".to_owned(),
        );
    }
    lines
}

/// Where the record of the session goes, as its session directories have noted it.
fn record_of(places: &Places, id: &SessionId) -> Result<PathBuf, String> {
    let sessions = fs::canonicalize(places.sessions()).map_err(|_| UNKNOWN)?;
    Ok(sessions.join(id.as_str()).join(index::RECORD))
}

fn count(left: &[PathBuf], programs: impl FnOnce() -> Result<Programs, String>) -> Option<u32> {
    // Looking for the programs takes a while.
    if !left
        .iter()
        .any(|left| left.join(bring_out::RECORD).exists())
    {
        return Some(0);
    }
    let Programs {
        developer_dir,
        helper,
        ..
    } = programs().ok()?;
    let developer_dir = fs::canonicalize(developer_dir).ok()?;
    let until = Instant::now() + SWEEP_PATIENCE;
    left.iter().try_fold(0_u32, |all, left| {
        let of_one = match Commits::left_in(left, &developer_dir, &helper).ok()? {
            Some(commits) => commits.nowhere_else(until).ok()?,
            None => 0,
        };
        all.checked_add(of_one)
    })
}

/// The lock of the session in this directory. A session process that runs has it.
fn take_lock(directory: &Path) -> Result<File, String> {
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(directory.join(index::LOCK));
    let lock = lock.map_err(|_| UNKNOWN)?;
    let (_nobody, waits) = mpsc::sync_channel::<()>(0);
    for _ in 0..TRIES {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) => drop(waits.recv_timeout(TRY_AGAIN)),
            Err(TryLockError::Error(error)) => return Err(error.to_string()),
        }
    }
    Err(RUNS.to_owned())
}

/// Bytes of a file of another tool that is read.
const MAX_PICKED: u64 = 64 << 20;

/// Writes the conversation of the session as Markdown into a new file at the absolute path that
/// the user chose, and returns where it lies. It writes over nothing.
pub fn export(places: &Places, id: &SessionId, file: &str) -> Result<PathBuf, String> {
    let directory = places.sessions().join(id.as_str());
    let about: index::About = small_text(&directory.join(ABOUT), MAX_VIEW)
        .ok()
        .and_then(|about| serde_json::from_str(&about).ok())
        .ok_or(UNKNOWN)?;
    let view = small_text(&directory.join(VIEW), MAX_VIEW).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            "아직 저장된 대화가 없습니다. 첫 답이 끝난 뒤에 내보낼 수 있습니다".to_owned()
        } else {
            format!("대화를 읽지 못했습니다: {error}")
        }
    })?;
    let view: Session =
        serde_json::from_str(&view).map_err(|_| "지난 대화를 읽지 못했습니다".to_owned())?;
    let entries = index::list(places).map_err(|refusal| refusal.to_string())?;
    let entry = entries.iter().find(|entry| entry.id == *id);
    let title = entry.map_or("", |entry| entry.title());
    let (folder, name) = picked(places, &about.workspace, file)?;
    let mut file = folder.join(name);
    // So that it is never a file that some program runs or reads as its settings.
    if file
        .extension()
        .is_none_or(|kind| !kind.eq_ignore_ascii_case("md"))
    {
        file.as_mut_os_string().push(".md");
    }
    let text = markdown(&view, title);
    let problem = |error: io::Error| match error.kind() {
        io::ErrorKind::AlreadyExists => {
            "같은 이름의 파일이 있습니다. 덮어쓰지 않으니 다른 이름을 고르세요".to_owned()
        }
        _ => format!("파일을 저장하지 못했습니다: {error}"),
    };
    let mut options = OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let mut new = open_linkless(&file, &mut options).map_err(problem)?;
    if let Err(error) = new.write_all(text.as_bytes()) {
        // Unless something else has this name by now.
        let made = new.metadata().map(|made| identity(&made)).ok();
        let there = fs::symlink_metadata(&file).map(|there| identity(&there));
        if there.is_ok_and(|there| made == Some(there)) {
            drop(fs::remove_file(&file));
        }
        return Err(problem(error));
    }
    Ok(file)
}

/// The text of a file of another tool that the user picked for a session of this workspace. It is
/// only read.
pub fn read_picked(places: &Places, workspace: &Path, file: &str) -> Result<String, String> {
    let (folder, name) = picked(places, workspace, file)?;
    let file = open_linkless(&folder.join(name), OpenOptions::new().read(true));
    let text = file.and_then(|file| text_of(file, MAX_PICKED));
    text.map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "그런 파일이 없습니다".to_owned(),
        io::ErrorKind::InvalidData => "글이 아닌 파일입니다".to_owned(),
        _ => format!(
            "파일을 읽지 못했습니다. 일반 파일이고 {}MiB를 넘지 않아야 합니다: {error}",
            MAX_PICKED >> 20
        ),
    })
}

/// The folder of the file that the user named, with its links resolved, and the name in it. A path
/// that goes through the workspace must end in it, because code in the sandbox puts links there.
/// Nothing of PieCrust's own is named. Folders are compared by what they are: one has several
/// paths, and code inside chooses what can be asked of the workspace.
fn picked<'a>(
    places: &Places,
    workspace: &Path,
    file: &'a str,
) -> Result<(PathBuf, &'a OsStr), String> {
    let file = Path::new(file);
    let (true, Some(folder), Some(name)) = (file.is_absolute(), file.parent(), file.file_name())
    else {
        return Err("파일은 /나 ~/로 시작하는 경로로 적으세요".to_owned());
    };
    let folder = fs::canonicalize(folder).map_err(|_| "그런 폴더가 없습니다".to_owned())?;
    let unknown = |error| format!("이 경로가 어디로 가는지 확인하지 못했습니다: {error}");
    for own in [places.kept(), places.running()] {
        match fs::metadata(own) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            own => {
                if is_in(&folder, identity(&own.map_err(unknown)?)).map_err(unknown)? {
                    return Err("PieCrust가 쓰는 폴더는 고를 수 없습니다".to_owned());
                }
            }
        }
    }
    let workspace = fs::metadata(workspace).map_err(|_| {
        "작업 폴더를 확인할 수 없어, 이 경로가 그 밖으로 나가는지 알 수 없습니다".to_owned()
    })?;
    let workspace = identity(&workspace);
    let named = file.parent().unwrap_or(file);
    if !is_in(&folder, workspace).map_err(unknown)? && passes(named, workspace).map_err(unknown)? {
        return Err("작업 폴더 밖으로 나가는 링크가 있는 경로입니다".to_owned());
    }
    Ok((folder, name))
}

/// Whether the way to this folder ever stands in the other one. Step by step: a link of the user
/// may point at one that code inside has made, and then no folder of the path as written is in the
/// workspace.
fn passes(folder: &Path, through: (u64, u64)) -> io::Result<bool> {
    // It has no link in it, so its parent by name is its parent.
    let mut at = PathBuf::new();
    let mut ahead = folder.to_path_buf();
    for _ in 0..4096 {
        let mut parts = ahead.components();
        let Some(part) = parts.next() else {
            return Ok(false);
        };
        let rest = parts.as_path().to_path_buf();
        if part == Component::ParentDir {
            at.pop();
        } else {
            at.push(part);
        }
        let there = fs::symlink_metadata(&at)?;
        if there.is_symlink() {
            let target = fs::read_link(&at)?;
            at.pop();
            ahead = target.join(rest);
        } else if identity(&there) == through {
            return Ok(true);
        } else {
            ahead = rest;
        }
    }
    Err(io::Error::other("링크가 끝나지 않습니다"))
}

fn identity(file: &Metadata) -> (u64, u64) {
    (file.dev(), file.ino())
}

/// Whether this is the folder, or below it.
fn is_in(path: &Path, folder: (u64, u64)) -> io::Result<bool> {
    for above in fs::canonicalize(path)?.ancestors() {
        if identity(&fs::metadata(above)?) == folder {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Opens a file by a path whose folders were resolved. If one of them is a link by now, this
/// fails.
fn open_linkless(file: &Path, options: &mut OpenOptions) -> io::Result<File> {
    #[cfg(target_os = "macos")]
    let (file, flags) = (file, O_NOFOLLOW_ANY);
    #[cfg(target_os = "linux")]
    let (folder, flags) = (
        File::open(file.parent().unwrap_or(file))?,
        crate::start::O_NOFOLLOW,
    );
    #[cfg(target_os = "linux")]
    let file = {
        let opened = PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()));
        if Some(&*fs::read_link(&opened)?) != file.parent() {
            return Err(io::Error::other("폴더가 그 사이에 바뀌었습니다"));
        }
        opened.join(file.file_name().unwrap_or_default())
    };
    options.custom_flags(flags | O_NONBLOCK).open(file)
}

/// The sessions with these words in their name or in what the UI last showed of them, and how
/// many were not read to the end, because they are too large or it is later than `until`.
///
/// ponytail: reads every file each time. A few hundred sessions take well under a second. Keep an
/// index if anybody has thousands.
pub fn search(places: &Places, typed: &str, until: Instant) -> Result<(Vec<Hit>, u32), String> {
    let Some(words) = Words::new(typed) else {
        return Ok((Vec::new(), 0));
    };
    let entries = index::list(places).map_err(|refusal| refusal.to_string())?;
    let (mut hits, mut unread) = (Vec::new(), 0);
    for entry in entries {
        if hits.len() == MOST_HITS || Instant::now() > until {
            unread += 1;
            continue;
        }
        let view = places.sessions().join(entry.id.as_str()).join(VIEW);
        let line = last_line(&view, &words).unwrap_or_else(|_| {
            unread += 1;
            None
        });
        if line.is_some() || words.are_in(entry.title()) {
            hits.push(Hit { id: entry.id, line });
        }
    }
    Ok((hits, unread))
}

/// The last line of the conversation in this file that has the words in it.
fn last_line(view: &Path, words: &Words) -> io::Result<Option<Text>> {
    let json = match File::open(view) {
        // It runs for the first time.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => {
            let mut json = String::new();
            file?.take(MAX_VIEW + 1).read_to_string(&mut json)?;
            json
        }
    };
    if json.len() as u64 > MAX_VIEW {
        return Err(io::Error::other("too large"));
    }
    // JSON writes a text as it is, apart from these. So most files need not be taken apart.
    if !words.has(|c| matches!(c, '"' | '\\') || c.is_control()) && !words.are_in(&json) {
        return Ok(None);
    }
    let session: Session = serde_json::from_str(&json)?;
    let mut items = session.transcript().iter().rev();
    Ok(items.find_map(|(_, item)| {
        let texts: Vec<&Text> = item.texts().collect();
        texts.into_iter().rev().find_map(|text| {
            let found = words.find(text.as_str()).last()?;
            Some(excerpt(text.as_str(), &found))
        })
    }))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    /// A workspace with a file, and `out`, a link to a folder outside that holds `text`.
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str) -> Self {
            let root = fs::canonicalize(std::env::temp_dir()).unwrap();
            let root = root.join(format!("pc-kept-{name}-{}", std::process::id()));
            for folder in ["ws/sub", "outside", "home"] {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            for file in ["ws/sub/text", "outside/text"] {
                fs::write(root.join(file), file).unwrap();
            }
            symlink(root.join("outside"), root.join("ws/out")).unwrap();
            // The user's own: into the workspace, and to the link in it.
            symlink(root.join("ws/sub"), root.join("own")).unwrap();
            symlink("ws/out", root.join("direct")).unwrap();
            Self(root)
        }

        fn read(&self, file: &Path) -> Result<String, String> {
            let places = Places::new(&self.0.join("home"));
            read_picked(&places, &self.0.join("ws"), file.to_str().unwrap())
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let open = fs::Permissions::from_mode(0o755);
            drop(fs::set_permissions(self.0.join("ws"), open));
            drop(fs::remove_dir_all(&self.0));
        }
    }

    #[test]
    fn cp07_picked_link_out_is_named_by_another_spelling() {
        let place = Place::new("spelling");
        let mut roots = vec![place.0.clone()];
        if cfg!(target_os = "macos") {
            let below = place.0.strip_prefix("/").unwrap();
            roots.push(Path::new("/System/Volumes/Data").join(below));
        }
        // Code inside can do that to its workspace: it is passed through, and not listed.
        for mode in [0o755, 0o311] {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(place.0.join("ws"), mode).unwrap();
            for root in &roots {
                for out in ["ws/out/text", "own/../out/text", "direct/text"] {
                    let read = place.read(&root.join(out));
                    assert!(read.is_err(), "{root:?} {out}: {read:?}");
                }
                for own in ["ws/sub/text", "own/text"] {
                    let read = place.read(&root.join(own));
                    assert_eq!(read.as_deref(), Ok("ws/sub/text"), "{root:?} {own}");
                }
                let other = place.read(&root.join("outside/text"));
                assert_eq!(other.as_deref(), Ok("outside/text"), "{root:?}");
            }
        }
        fs::rename(place.0.join("ws"), place.0.join("gone")).unwrap();
        let unknown = place.read(&place.0.join("outside/text"));
        assert!(unknown.is_err(), "no workspace to check: {unknown:?}");
    }

    #[test]
    fn cp07_picked_folder_is_swapped_for_a_link_before_the_file_is_opened() {
        let place = Place::new("swap");
        let ws = place.0.join("ws");
        let places = Places::new(&place.0.join("home"));
        let file = ws.join("sub/text");
        let (folder, name) = picked(&places, &ws, file.to_str().unwrap()).unwrap();
        let file = folder.join(name);
        fs::rename(ws.join("sub"), ws.join("aside")).unwrap();
        symlink(place.0.join("outside"), ws.join("sub")).unwrap();
        let read = open_linkless(&file, OpenOptions::new().read(true));
        assert!(read.is_err(), "{read:?}");
        let mut new = OpenOptions::new();
        new.write(true).create_new(true);
        let made = open_linkless(&file.with_file_name("new"), &mut new);
        assert!(made.is_err(), "{made:?}");
        assert!(!place.0.join("outside/new").exists());
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "makes a pipe")]
    fn cp08_picked_pipe_holds_up_the_import() {
        let place = Place::new("pipe");
        let pipe = place.0.join("ws/pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        assert!(place.read(&pipe).is_err());
    }
}
