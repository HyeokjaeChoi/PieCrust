//! What lies in the run directory: one directory for each session with a file to lock beside it,
//! and the ports that no session may get again.
//!
//! A session process holds the lock of its directory for as long as it lives, and the system lets
//! go of it however that process dies. So a directory whose lock is free was left behind, and the
//! next start takes it away. The run directory itself is locked while directories are looked for
//! and made, and while the list of ports changes.
//!
//! The directory itself is no good as a lock: code inside can open it, and what outlives its
//! session process could then keep it from every later start. The run directory is closed inside.

use std::collections::BTreeSet;
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::bring_out::{self, Commits};
use crate::browser;
use crate::commits::{Left, NotBrought, NotRemoved, Stays};
use crate::repositories;
use crate::start::{
    O_DIRECTORY, O_NOFOLLOW, O_NOFOLLOW_ANY, O_NONBLOCK, private_file, replace, small_text,
};
use crate::steps::step;

/// Where pi writes its record of the conversation, in the session directory.
pub(crate) const RECORD: &str = "sessions/record.jsonl";
/// Holds the path of the file that gets this record. In `ro`, where code inside cannot write.
const RECORD_GOES_TO: &str = "ro/record-goes-to";
/// The longest path the system takes has 1024 bytes.
const MAX_PATH: u64 = 1024;
/// A long conversation with large tool results takes some tens of MiB.
const MAX_RECORD: u64 = 256 << 20;
/// How long the next process of a session waits for another start that removes what the last one
/// left. Longer than a start does so.
const LOCK_PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
/// Directories that one start takes away at most. Each needs a descriptor meanwhile.
const MOST_LEFT: usize = 64;
/// The ports that may not be given again, one in each line. Written before pi starts, so that a
/// killed session process has written it as well.
const PORTS: &str = "ports";
/// Every port there is, with its line end.
const MAX_PORTS: u64 = 6 * 65_536;

/// The directory of a session. Its lock is held until this is dropped.
#[derive(Debug)]
pub(crate) struct Directory {
    pub(crate) path: PathBuf,
    /// Set once pi runs. Only [`Directory::take_away`] may remove it then.
    pub(crate) used: bool,
    _lock: File,
}

impl Drop for Directory {
    fn drop(&mut self) {
        if !self.used {
            // Only this process has written in it.
            drop(fs::remove_dir_all(&self.path));
            drop(fs::remove_file(lock_of(&self.path)));
        }
    }
}

impl Directory {
    /// The one that a killed process of a session left. The caller holds the lock of that session.
    /// Fails if it is not there.
    ///
    /// Another start may be at it and bring out the record, so this waits. It does not wait for
    /// ever: that process may have been stopped. Nobody goes on without the lock then. The other
    /// one may do so later, and would put the old record in the place of the one that has grown.
    pub(crate) fn left(path: PathBuf) -> io::Result<Self> {
        let lock = open_lock(&path)?;
        let is_ours = lock_until(&lock, Instant::now() + LOCK_PATIENCE)?;
        if !is_directory(&path) {
            drop(fs::remove_file(lock_of(&path)));
            return Err(io::ErrorKind::NotFound.into());
        }
        if !is_ours {
            return Err(io::Error::other("다른 세션이 붙잡고 있습니다"));
        }
        Ok(Self {
            path,
            used: true,
            _lock: lock,
        })
    }

    /// One that a killed process of a session left. Fails if a start is at it.
    pub(crate) fn unless_locked(path: PathBuf) -> io::Result<Self> {
        let lock = open_lock(&path)?;
        lock.try_lock()?;
        Ok(Self {
            path,
            used: true,
            _lock: lock,
        })
    }

    /// Notes that pi's record goes to this file when the directory goes, whoever removes it.
    pub(crate) fn bring_record_to(&self, file: &str) -> io::Result<()> {
        private_file(&self.path.join(RECORD_GOES_TO))?.write_all(file.as_bytes())
    }

    /// The one way in which the directory of a session goes once its pi has run, at the end of the
    /// session or at a later start.
    ///
    /// **What has to outlive the directory is brought out here, before the removal.** Nothing runs
    /// inside any more, or it is a survivor. All of it was written by code inside, except what lies
    /// in `ro`: there is the place for what this step has to know about the session, since nobody
    /// else may be left who knows it.
    ///
    /// `commits` are those of the session, or what [`Commits::left_in`] finds. No part keeps
    /// another one from being done, and the directory stays if any of them did not work.
    pub(crate) fn take_away(
        self,
        commits: Result<Option<Commits>, NotBrought>,
        until: Instant,
    ) -> Left {
        let patience = || until.saturating_duration_since(Instant::now());
        let recorded = keep_record(&self.path);
        // Both can take long, and the user waits.
        let (brought, disarmed) = thread::scope(|scope| {
            let disarming = scope.spawn(|| {
                let _step = step("end: repositories of the session");
                repositories::disarm(&self.path, until)
            });
            let brought = commits.and_then(|commits| match commits {
                Some(commits) => commits.bring_all_out_within(patience()),
                None => Ok(Vec::new()),
            });
            let disarmed = disarming.join();
            (
                brought,
                disarmed.unwrap_or_else(|_| Err("도중에 끊겼습니다".to_owned())),
            )
        });
        let mut left = Left::default();
        let mut stays = None;
        match disarmed {
            Ok(disarmed) => left.disarmed = disarmed,
            Err(why) => stays = Some(Stays::Files(why)),
        }
        match brought {
            // This goes when all commits are out. Whoever forgets them does not lose them.
            Ok(_) if self.path.join(bring_out::RECORD).exists() => {
                let why = NotBrought::Failed("아직 옮기지 않았습니다".to_owned());
                stays = Some(Stays::Commits(why));
            }
            Ok(brought) => left.brought = brought,
            Err(why) => stays = Some(Stays::Commits(why)),
        }
        // Last, because the session itself must not go on before this one is dealt with.
        if let Err(error) = recorded {
            stays = Some(Stays::Record(error.to_string()));
        }
        if stays.is_none() {
            let _step = step("end: removal");
            let removed = piecrust_sandbox::remove(&self.path, patience());
            stays = removed.err().map(|error| Stays::Files(error.to_string()));
        }
        if stays.is_none() {
            // If one of these fails, the next start does it.
            let browser = browser::beside(&self.path);
            if is_directory(&browser) {
                drop(piecrust_sandbox::remove(&browser, patience()));
            }
            drop(fs::remove_file(lock_of(&self.path)));
        }
        left.not_removed = stays.map(|because| NotRemoved {
            directory: self.path.clone(),
            because,
        });
        left
    }
}

/// Keeps pi's record where the note says. What was kept before stays if there is no new one, or
/// none that can be kept. An error means that this one is nowhere else yet.
fn keep_record(session_dir: &Path) -> io::Result<()> {
    let note = session_dir.join(RECORD_GOES_TO);
    let to = match small_text(&note, MAX_PATH) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        to => PathBuf::from(to?),
    };
    // The directory may have stayed after an earlier attempt, and the session has gone on since.
    // Nothing inside can change the time of either.
    let made = |path: &Path| fs::metadata(path)?.modified();
    let noted = made(&note)?;
    if made(&to).is_ok_and(|kept| kept > noted) || !to.parent().is_some_and(Path::is_dir) {
        return Ok(());
    }
    match open_record(&session_dir.join(RECORD))? {
        Some(record) => replace(&to, &mut record.take(MAX_RECORD)),
        None => Ok(()),
    }
}

/// pi's record in a session directory, where hostile code may have put anything in its place: a
/// link to a file of the user, a pipe, a file without end. `None` if it is not one to keep.
pub(crate) fn open_record(from: &Path) -> io::Result<Option<File>> {
    /// Too many files are open, or the disk is broken. No code inside can bring that about.
    const NOT_ITS_FAULT: [i32; 3] = [5, 23, 24];
    let mut options = OpenOptions::new();
    options.read(true).custom_flags(O_NONBLOCK | O_NOFOLLOW_ANY);
    let record = match options.open(from) {
        Err(error)
            if error
                .raw_os_error()
                .is_some_and(|code| NOT_ITS_FAULT.contains(&code)) =>
        {
            return Err(error);
        }
        Err(_) => return Ok(None),
        Ok(record) => record,
    };
    let found = record.metadata()?;
    // A second name would be the name of a file that is not pi's.
    let whole = found.is_file() && found.nlink() == 1 && found.len() <= MAX_RECORD;
    Ok(whole.then_some(record))
}

/// Makes the directory of a new session, and finds those that dead sessions have left. Its name is
/// new, so nothing that an earlier session left can be waiting in it.
pub(crate) fn make(run_dir: &Path) -> io::Result<(Directory, Vec<Directory>)> {
    // A new directory is locked before anybody else can look for the ones that are not.
    let _alone = locked(run_dir)?;
    let mut left = Vec::new();
    for entry in fs::read_dir(run_dir)? {
        let path = entry?.path();
        let of = path.with_extension("");
        if is_session(&of) && !is_directory(&of) {
            // Whoever took the directory away did not get to these.
            if path == lock_of(&of) {
                drop(fs::remove_file(&path));
            } else if path == browser::beside(&of) {
                drop(piecrust_sandbox::remove(&path, LOCK_PATIENCE));
            }
        }
        if left.len() < MOST_LEFT
            && is_session(&path)
            && is_directory(&path)
            && let Ok(lock) = open_lock(&path)
            // Its session process lives if this fails.
            && lock.try_lock().is_ok()
            // Gone by now, if somebody was at it.
            && is_directory(&path)
        {
            left.push(Directory {
                path,
                used: true,
                _lock: lock,
            });
        }
    }
    let path = run_dir.join(format!("{:016x}", RandomState::new().hash_one(0_u8)));
    let lock = open_lock(&path)?;
    lock.try_lock()?;
    DirBuilder::new().mode(0o700).create(&path)?;
    let new = Directory {
        path,
        used: false,
        _lock: lock,
    };
    Ok((new, left))
}

/// Every session directory whose record goes to this file: those that processes of one session
/// have left, or that the one that runs has. Code inside cannot change where the record goes.
pub(crate) fn left_by(run_dir: &Path, record: &Path) -> io::Result<Vec<PathBuf>> {
    let run_dir = match fs::canonicalize(run_dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        run_dir => run_dir?,
    };
    let mut left = Vec::new();
    for entry in fs::read_dir(run_dir)? {
        let path = entry?.path();
        let goes_to = |path: &Path| small_text(&path.join(RECORD_GOES_TO), MAX_PATH);
        if is_session(&path)
            && is_directory(&path)
            && goes_to(&path).is_ok_and(|file| Path::new(&file) == record)
        {
            left.push(path);
        }
    }
    Ok(left)
}

/// Whether PieCrust gives such names to the directories of sessions. Nothing else is removed.
pub(crate) fn is_session(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().as_encoded_bytes();
    let digit = |byte: &u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    name.len() == 16 && name.iter().all(digit)
}

pub(crate) fn is_directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|found| found.is_dir())
}

/// The file whose lock says that the session of this directory lives.
fn lock_of(directory: &Path) -> PathBuf {
    directory.with_extension("lock")
}

fn open_lock(directory: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(lock_of(directory))
}

pub(crate) fn open_directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .open(path)
}

/// Waits until nobody else works on this directory of PieCrust's. That takes some milliseconds.
pub(crate) fn locked(run_dir: &Path) -> io::Result<File> {
    let lock = open_directory(run_dir)?;
    lock.lock()?;
    Ok(lock)
}

/// Takes this lock, and waits for another process that has it, but not beyond `until`. `false` if
/// that one still has it.
///
/// It looks again and again. A thread that blocks in the system could not be called back: it would
/// take the lock after everybody has given up.
pub(crate) fn lock_until(lock: &File, until: Instant) -> io::Result<bool> {
    const LOOK: Duration = Duration::from_millis(20);
    loop {
        match lock.try_lock() {
            Err(TryLockError::WouldBlock) if Instant::now() < until => thread::park_timeout(LOOK),
            Err(TryLockError::WouldBlock) => return Ok(false),
            taken => return taken.map(|()| true).map_err(io::Error::from),
        }
    }
}

/// The ports of sessions that live, that were killed, or that ended with possible survivors. Code
/// that lives on inside may still connect to its old port, and must not find another session there.
///
/// ponytail: a port leaves the list only with a clean end, also after a restart of the machine that
/// no survivor outlives. There are 16384 to give, so forget them at a restart if anyone gets near.
pub(crate) fn ports(run_dir: &Path) -> io::Result<BTreeSet<u16>> {
    match small_text(&run_dir.join(PORTS), MAX_PORTS) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        text => Ok(text?.lines().filter_map(|line| line.parse().ok()).collect()),
    }
}

/// Changes the list of ports. Whoever reads it finds the old one or the new. An empty one is no
/// file.
pub(crate) fn change_ports(
    run_dir: &Path,
    change: impl FnOnce(&mut BTreeSet<u16>),
) -> io::Result<()> {
    let _alone = locked(run_dir)?;
    let mut listed = ports(run_dir)?;
    change(&mut listed);
    let text: String = listed.iter().map(|port| format!("{port}\n")).collect();
    let file = run_dir.join(PORTS);
    if text.is_empty() {
        return match fs::remove_file(&file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    replace(&file, &mut text.as_bytes())
}

#[cfg(test)]
mod tests {
    use std::fs::{self, DirBuilder};
    use std::hash::{BuildHasher, RandomState};
    use std::time::{Duration, Instant};

    use super::{browser, make};
    use crate::bring_out::RECORD;
    use crate::commits::Stays;

    #[test]
    fn cp04_directory_whose_commits_nobody_asked_for_is_removed() -> Result<(), String> {
        let name = format!("pc-{:016x}", RandomState::new().hash_one(0_u8));
        let run_dir = std::env::temp_dir().join(name);
        let run_dir = &run_dir;
        let tried = || -> std::io::Result<_> {
            DirBuilder::new().create(run_dir)?;
            let run_dir = fs::canonicalize(run_dir)?;
            let until = Instant::now() + Duration::from_mins(1);
            let mut left = Vec::new();
            // The twin has none.
            for record in [Some(RECORD), None] {
                let (mut directory, _) = make(&run_dir)?;
                directory.used = true;
                fs::create_dir(directory.path.join("ro"))?;
                if let Some(record) = record {
                    fs::write(directory.path.join(record), "")?;
                }
                let path = directory.path.clone();
                left.push((directory.take_away(Ok(None), until), path.exists()));
            }
            Ok(left)
        };
        let left = tried();
        drop(fs::remove_dir_all(run_dir));
        let left = left.map_err(|error| error.to_string())?;
        let [(with, true), (without, false)] = &*left else {
            return Err(format!("{left:?}"));
        };
        let because = with.not_removed.as_ref().map(|left| &left.because);
        assert!(matches!(because, Some(Stays::Commits(_))), "{with:?}");
        assert_eq!(without.not_removed, None);
        Ok(())
    }

    /// The end of a session takes its own directory first and may not get to this one.
    #[test]
    fn cp24_directory_of_a_browser_without_a_session_stays() -> std::io::Result<()> {
        let name = format!("pc-{:016x}", RandomState::new().hash_one(1_u8));
        let run_dir = std::env::temp_dir().join(name);
        let tried = || -> std::io::Result<_> {
            DirBuilder::new().create(&run_dir)?;
            let run_dir = fs::canonicalize(&run_dir)?;
            let (lives, _) = make(&run_dir)?;
            let (gone, _) = make(&run_dir)?;
            fs::remove_dir(&gone.path)?;
            let browsers = [&lives, &gone].map(|session| browser::beside(&session.path));
            for browser in &browsers {
                fs::create_dir_all(browser.join("data"))?;
            }
            let _next = make(&run_dir)?;
            Ok(browsers.map(|browser| browser.exists()))
        };
        let stays = tried();
        drop(fs::remove_dir_all(&run_dir));
        assert_eq!(stays?, [true, false]);
        Ok(())
    }
}
