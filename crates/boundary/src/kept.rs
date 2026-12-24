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

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use piecrust_core::find::{Words, excerpt};
use piecrust_core::{Session, Text, markdown};
use piecrust_protocol::{Hit, KeptAnswer, MAX_NAME, Places, SessionId};

use crate::bring_out;
use crate::index::{self, ABOUT, MAX_VIEW, NAME, VIEW};
use crate::run_dir::{Directory, is_directory, is_session, left_by, locked};
use crate::start::{O_NOFOLLOW, SWEEP_PATIENCE, replace, small_text};
use crate::{Commits, Left, Programs};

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
    let one_line = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name: String = one_line.chars().take(MAX_NAME).collect();
    let file = directory.join(NAME);
    if name.is_empty() {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(problem(error)),
            _ => Ok(()),
        };
    }
    let name = Text::new(&name);
    replace(&file, &mut name.as_str().as_bytes()).map_err(problem)
}

/// Counts what [`KeptAnswer::Weighed`] tells of. Nothing changes.
pub fn weigh(
    places: &Places,
    id: &SessionId,
    programs: impl FnOnce() -> Result<Programs, String>,
) -> Result<Option<u32>, String> {
    if !places.sessions().join(id.as_str()).join(ABOUT).exists() {
        return Err(UNKNOWN.to_owned());
    }
    if index::is_running(places, id) {
        return Err(RUNS.to_owned());
    }
    // A session that starts now takes them away under this. Then they cannot be counted, and it
    // cannot be deleted either.
    let left = left_by(places.running(), &record_of(places, id)?).map_err(|_| BUSY)?;
    Ok(count(&left, programs))
}

/// Deletes the session if no more would be lost than the user was `told`.
pub fn delete(
    places: &Places,
    id: &SessionId,
    told: Option<u32>,
    programs: impl FnOnce() -> Result<Programs, String>,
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
    let now = count(&paths, programs);
    // Who was told that nobody knows has agreed to any number.
    if told.is_some_and(|told| now.is_none_or(|now| now > told)) {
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
    let mut file = picked(places, &about.workspace, file)?;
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
    let mut new = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .map_err(problem)?;
    if let Err(error) = new.write_all(text.as_bytes()) {
        drop(fs::remove_file(&file));
        return Err(problem(error));
    }
    Ok(file)
}

/// The text of a file of another tool that the user picked for a session of this workspace. It is
/// only read.
pub fn read_picked(places: &Places, workspace: &Path, file: &str) -> Result<String, String> {
    let file = picked(places, workspace, file)?;
    small_text(&file, MAX_PICKED).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "그런 파일이 없습니다".to_owned(),
        io::ErrorKind::InvalidData => "글이 아닌 파일입니다".to_owned(),
        _ => format!(
            "파일을 읽지 못했습니다. 일반 파일이고 {}MiB를 넘지 않아야 합니다: {error}",
            MAX_PICKED >> 20
        ),
    })
}

/// The path that the user named, with the links of its folders resolved. A path that goes through
/// the workspace must end in it, because code in the sandbox puts links there. Nothing of
/// PieCrust's own is named.
fn picked(places: &Places, workspace: &Path, file: &str) -> Result<PathBuf, String> {
    let file = Path::new(file);
    let (true, Some(folder), Some(name)) = (file.is_absolute(), file.parent(), file.file_name())
    else {
        return Err("파일은 /나 ~/로 시작하는 경로로 적으세요".to_owned());
    };
    let folder = fs::canonicalize(folder).map_err(|_| "그런 폴더가 없습니다".to_owned())?;
    let resolved = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let own = [places.kept(), places.running()];
    if own.iter().any(|own| folder.starts_with(resolved(own))) {
        return Err("PieCrust가 쓰는 폴더는 고를 수 없습니다".to_owned());
    }
    let workspace = resolved(workspace);
    let through = file
        .ancestors()
        .skip(1)
        .any(|above| fs::canonicalize(above).is_ok_and(|above| above.starts_with(&workspace)));
    if through && !folder.starts_with(&workspace) {
        return Err("작업 폴더 밖으로 나가는 링크가 있는 경로입니다".to_owned());
    }
    Ok(folder.join(name))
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
