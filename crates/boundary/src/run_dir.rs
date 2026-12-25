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
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::macos::{O_DIRECTORY, O_NOFOLLOW, private_file, small_text};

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
    /// The one way in which the directory of a session goes once its pi has run, at the end of the
    /// session or at a later start.
    ///
    /// **What has to outlive the directory is brought out here, before the removal**, and if that
    /// fails the directory stays. Nothing runs inside any more, or it is a survivor. All of it was
    /// written by code inside, except what lies in `ro`: there is the place for what this step has
    /// to know about the session, since nobody else is left who knows it.
    pub(crate) fn take_away(self, patience: Duration) -> Result<(), NotRemoved> {
        piecrust_sandbox::remove(&self.path, patience).map_err(|error| NotRemoved {
            directory: self.path.clone(),
            problem: error.to_string(),
        })
    }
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
    let (now, new) = (run_dir.join(PORTS), run_dir.join("ports.new"));
    remove_file(&new)?;
    if text.is_empty() {
        return remove_file(&now);
    }
    private_file(&new, &text)?;
    fs::rename(new, now)
}

/// Removes a file that need not be there.
fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
