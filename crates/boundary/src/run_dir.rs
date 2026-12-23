//! What lies in the run directory: one directory for each session, and the ports that no session
//! may get again.
//!
//! A session process holds a lock on the directory of its session for as long as it lives, and the
//! system lets go of it however that process dies. So a directory whose lock is free was left
//! behind, and the next start takes it away. The run directory itself is locked while directories
//! are looked for and made, and while the list of ports changes.

use std::collections::BTreeSet;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Instant;

use crate::bring_out::{self, Commits};
use crate::commits::{Left, NotBrought, NotRemoved, Stays};
use crate::macos::{O_DIRECTORY, O_NOFOLLOW, private_file, small_text};
use crate::repositories;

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
        }
    }
}

impl Directory {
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
        // Both can take long, and the user waits.
        let (brought, disarmed) = thread::scope(|scope| {
            let disarming = scope.spawn(|| repositories::disarm(&self.path, until));
            let brought = commits.and_then(|commits| match commits {
                Some(commits) => commits.bring_all_out_within(patience()),
                None => Ok(Vec::new()),
            });
            let disarmed = disarming.join();
            (
                brought,
                disarmed.unwrap_or_else(|_| Err("it broke off".to_owned())),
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
                let why = NotBrought::Failed("nobody has asked for them".to_owned());
                stays = Some(Stays::Commits(why));
            }
            Ok(brought) => left.brought = brought,
            Err(why) => stays = Some(Stays::Commits(why)),
        }
        if stays.is_none() {
            let removed = piecrust_sandbox::remove(&self.path, patience());
            stays = removed.err().map(|error| Stays::Files(error.to_string()));
        }
        left.not_removed = stays.map(|because| NotRemoved {
            directory: self.path.clone(),
            because,
        });
        left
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

/// Changes the list of ports. Whoever reads it finds the old one or the new.
pub(crate) fn change_ports(
    run_dir: &Path,
    change: impl FnOnce(&mut BTreeSet<u16>),
) -> io::Result<()> {
    let _alone = locked(run_dir)?;
    let mut listed = ports(run_dir)?;
    change(&mut listed);
    let text: String = listed.iter().map(|port| format!("{port}\n")).collect();
    let new = run_dir.join("ports.new");
    match fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    private_file(&new, &text)?;
    fs::rename(new, run_dir.join(PORTS))
}

#[cfg(test)]
mod tests {
    use std::fs::{self, DirBuilder};
    use std::hash::{BuildHasher, RandomState};
    use std::time::{Duration, Instant};

    use super::make;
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
}
