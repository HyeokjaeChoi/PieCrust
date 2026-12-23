//! What lies in the run directory: one directory for each session, and the ports that no session
//! may get again.
//!
//! A session process holds a lock on the directory of its session for as long as it lives, and the
//! system lets go of it however that process dies. So a directory whose lock is free was left
//! behind, and the next start takes it away. The run directory itself is locked while directories
//! are looked for and made, and while the list of ports changes.
//!
//! Code inside can read its session directory, and so take that lock once its session process is
//! dead. What does so has killed its watcher before, and keeps its directory for as long as it
//! lives.

use std::collections::BTreeSet;
use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::macos::{
    O_DIRECTORY, O_NOFOLLOW, O_NOFOLLOW_ANY, O_NONBLOCK, private_file, replace, small_text,
};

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
const LOCK_PATIENCE: Duration = Duration::from_secs(10);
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

/// A session directory that could not be removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotRemoved {
    pub directory: PathBuf,
    pub problem: String,
}

impl fmt::Display for NotRemoved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The files of a session that is over could not be removed from {}: {}. PieCrust tries \
             again when the next session starts.",
            self.directory.display(),
            self.problem
        )
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        if !self.used {
            // Only this process has written in it.
            drop(fs::remove_dir_all(&self.path));
        }
    }
}

impl Directory {
    /// The one that a killed process of a session left. The caller holds the lock of that session.
    ///
    /// Another start may be at it and bring out the record, so this waits. It does not wait for
    /// ever: something inside that has outlived its session can take the lock as well.
    pub(crate) fn left(path: PathBuf) -> io::Result<Self> {
        let lock = open_directory(&path)?;
        let same_lock = lock.try_clone()?;
        let (locked, waiting) = mpsc::sync_channel(1);
        thread::spawn(move || drop(locked.send(same_lock.lock())));
        drop(waiting.recv_timeout(LOCK_PATIENCE));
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
    pub(crate) fn take_away(self, patience: Duration) -> Result<(), NotRemoved> {
        let note = self.path.join(RECORD_GOES_TO);
        if let Ok(file) = small_text(&note, MAX_PATH) {
            // The record from before stays if there is no new one, or none that can be kept.
            drop(keep_record(&self.path.join(RECORD), Path::new(&file)));
            // Never twice: if the directory stays, the session may go on and make a newer record.
            drop(fs::remove_file(note));
        }
        piecrust_sandbox::remove(&self.path, patience).map_err(|error| NotRemoved {
            directory: self.path.clone(),
            problem: error.to_string(),
        })
    }
}

/// Copies pi's record out of a session directory, where hostile code may have put anything in its
/// place: a link to a file of the user, a pipe, a file without end.
fn keep_record(from: &Path, to: &Path) -> io::Result<()> {
    let record = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOFOLLOW_ANY)
        .open(from)?;
    let found = record.metadata()?;
    // A second name would be the name of a file that is not pi's.
    if !found.is_file() || found.nlink() != 1 || found.len() > MAX_RECORD {
        return Err(io::Error::other("not a record that can be kept"));
    }
    replace(to, &mut record.take(MAX_RECORD))
}

/// Makes the directory of a new session, and finds those that dead sessions have left. Its name is
/// new, so nothing that an earlier session left can be waiting in it.
pub(crate) fn make(run_dir: &Path) -> io::Result<(Directory, Vec<Directory>)> {
    // A new directory is locked before anybody else can look for the ones that are not.
    let _alone = locked(run_dir)?;
    let mut left = Vec::new();
    for entry in fs::read_dir(run_dir)? {
        let path = entry?.path();
        if left.len() < MOST_LEFT
            && is_session(&path)
            && let Ok(lock) = open_directory(&path)
            // Its session process lives if this fails.
            && lock.try_lock().is_ok()
        {
            left.push(Directory {
                path,
                used: true,
                _lock: lock,
            });
        }
    }
    let path = run_dir.join(format!("{:016x}", RandomState::new().hash_one(0_u8)));
    DirBuilder::new().mode(0o700).create(&path)?;
    let lock = open_directory(&path)?;
    lock.try_lock()?;
    let new = Directory {
        path,
        used: false,
        _lock: lock,
    };
    Ok((new, left))
}

/// Whether PieCrust gives such names to the directories of sessions. Nothing else is removed.
fn is_session(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().as_encoded_bytes();
    let digit = |byte: &u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    name.len() == 16 && name.iter().all(digit)
}

fn open_directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .open(path)
}

/// Waits until nobody else works on the run directory. That takes some milliseconds.
fn locked(run_dir: &Path) -> io::Result<File> {
    let lock = open_directory(run_dir)?;
    lock.lock()?;
    Ok(lock)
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
