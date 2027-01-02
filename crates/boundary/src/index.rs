//! The list of sessions, and what is kept of each one between two processes that run it.
//!
//! All of it lies in `sessions/<id>/` below [`Places::kept`], where no sandbox reaches:
//!
//! - `lock`: held by the session process for as long as it lives. The system lets go of it when
//!   the process dies, however it dies. The file is never removed, so everyone who asks for the
//!   lock asks for the same one.
//! - `about.json`: what the list shows, and where the session directory is.
//! - `name`: what the user calls it. A file of its own, because the session process writes the
//!   one above while the user gives a name. See [`kept`](crate::kept).
//! - `view.json`: the session as the UI last showed it.
//! - `record.jsonl`: pi's own record, which code in the sandbox writes. Nothing here reads it.
//! - `costs.json`: what the session has cost and the limit that the user set, see
//!   [`Costs`](crate::Costs).
//! - `searches.json`: every web search of the session, written down before it leaves.
//! - `images.json`: every image that the session had made, in the same way.
//! - `approvals`: the [`journal`](crate::journal) of what the user was asked and what became of it.
//!
//! The list is made from `about.json` and `name` alone, never from what a sandbox wrote.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use piecrust_core::cost::Cost;
use piecrust_core::{ItemId, Text};
use piecrust_protocol::parts::PartOf;
use piecrust_protocol::{Places, SessionEntry, SessionId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::apart::Apart;
use crate::costs::hand_on;
use crate::kept::in_order;
use crate::points::{RESTORE, RESTORED, restored};
use crate::run_dir::Directory;
use crate::start::{directory_problem, own_directory, replace, replace_on_disk, small_text, sweep};
use crate::{Choice, Left, NotRemoved, Programs, Refusal, Stays};

/// A path and the beginning of a prompt.
const MAX_ABOUT: u64 = 64 << 10;
/// Some hundred bytes for each image.
const IMAGES: &str = "images";
const MAX_IMAGES: u64 = 1 << 20;
/// A transcript is 16 MiB at most, and JSON at most doubles that.
pub(crate) const MAX_VIEW: u64 = 64 << 20;
/// Four bytes for a character at most.
const MAX_NAME: u64 = 4 * piecrust_protocol::MAX_NAME as u64;

/// Askers let go after some microseconds. One that was stopped does not.
const ASKING: Duration = Duration::from_secs(1);

pub(crate) const LOCK: &str = "lock";
pub(crate) const ABOUT: &str = "about.json";
pub(crate) const NAME: &str = "name";
pub(crate) const VIEW: &str = "view.json";
pub(crate) const RECORD: &str = "record.jsonl";
pub(crate) const COSTS: &str = "costs.json";
pub(crate) const SEARCHES: &str = "searches.json";
pub(crate) const PICTURES: &str = "images.json";

/// What the list shows of a session, and where its files are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub workspace: PathBuf,
    /// The beginning of it. Empty before the first prompt.
    pub first_prompt: String,
    /// Seconds since 1970.
    pub last_used: u64,
    /// The name of the session directory while a process runs the session. It is still there after
    /// a process that was killed.
    pub directory: Option<SessionId>,
    /// The last one. pi keeps it too, but only from its first answer on.
    #[serde(default)]
    pub choice: Choice,
    /// How many requests wait for the user, as long as a process runs the session.
    #[serde(default)]
    pub approvals: u32,
    /// The session and the message of the user that this one was branched before.
    #[serde(default)]
    pub from: Option<(SessionId, ItemId)>,
    /// If `workspace` is a folder that was made for this session.
    #[serde(default)]
    pub apart: Option<Apart>,
    /// If another session has started it as a part of its work (ADR 0025).
    #[serde(default)]
    pub part: Option<Part>,
}

/// Which part of which proposal a session is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub lead: SessionId,
    /// See [`key`](piecrust_protocol::parts::key).
    pub proposal: String,
    /// In the proposal, from 0.
    pub place: u8,
    /// The first message, until its process sends it. It goes from here first, on the disk, so that
    /// it is sent at most once.
    pub task: Option<String>,
}

impl About {
    /// The folder that the user chose. Its policy file is the one that counts.
    pub fn chosen(&self) -> &Path {
        let apart = self.apart.as_ref();
        apart.map_or(&self.workspace, |apart| &apart.origin)
    }
}

/// A session that this process has to itself until it drops this.
#[derive(Debug)]
pub struct Held {
    directory: PathBuf,
    /// Closing it gives the lock back.
    lock: File,
}

/// Every session that was given a prompt or still runs, the last used first.
pub fn list(places: &Places) -> Result<Vec<SessionEntry>, Refusal> {
    let sessions = places.sessions();
    let found = match fs::read_dir(&sessions) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        found => found.map_err(|error| directory_problem(&sessions, error))?,
    };
    // A session that cannot be read is left out. It must not hide the others.
    let entry = |(): &mut (), id: &SessionId| {
        let about: About = read(&sessions.join(id.as_str()).join(ABOUT), MAX_ABOUT)?;
        let workspace = Text::new(&about.chosen().to_string_lossy());
        let About {
            first_prompt,
            last_used,
            approvals,
            apart,
            part,
            ..
        } = about;
        let name = small_text(&sessions.join(id.as_str()).join(NAME), MAX_NAME);
        let running = is_running(places, id);
        // ponytail: what a session without a prompt leaves is hidden and stays on the disk, some
        // hundred bytes each. Remove it here, under its lock, if that ever adds up.
        (running || !first_prompt.is_empty()).then(|| SessionEntry {
            id: id.clone(),
            workspace,
            branch: apart.map(|apart| Text::new(&apart.branch)),
            name: name.ok().map(|name| Text::new(&name)),
            first_prompt: Text::new(&first_prompt),
            last_used,
            running,
            // What a process that was killed has left there waits for nobody.
            approvals: if running { approvals } else { 0 },
            part: part.map(|part| PartOf {
                lead: part.lead,
                proposal: part.proposal,
                place: part.place,
                waits: part.task.is_some(),
            }),
        })
    };
    let ids: Vec<SessionId> = found
        .filter_map(|found| found.ok()?.file_name().to_str()?.parse().ok())
        .collect();
    let entries = in_order(&ids, entry).into_iter().flatten();
    let mut entries: Vec<SessionEntry> = entries.collect();
    entries.sort_by(|a, b| b.last_used.cmp(&a.last_used).then(a.id.cmp(&b.id)));
    Ok(entries)
}

/// What is kept of this session, whether or not a process has it.
pub fn about(places: &Places, id: &SessionId) -> Option<About> {
    about_in(&places.sessions().join(id.as_str()))
}

pub(crate) fn about_in(directory: &Path) -> Option<About> {
    read(&directory.join(ABOUT), MAX_ABOUT)
}

/// Whether a session process holds the lock right now. Asking shares the lock for a moment, and
/// [`take`] knows that from a process that has it.
pub(crate) fn is_running(places: &Places, id: &SessionId) -> bool {
    let lock = File::open(places.lock(id));
    lock.is_ok_and(|lock| matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

/// Takes this lock of a session for the process that has the file open. `false` if another one has
/// the session.
///
/// Whoever asks whether a session runs shares its lock for a moment, here and in every UI. Only an
/// owner has it alone, so this one goes on until the askers are gone. It never takes the session
/// without the lock: an asker that was stopped in that moment can keep it from being taken, and
/// nothing can give it two owners.
pub(crate) fn take(lock: &File) -> io::Result<bool> {
    let until = Instant::now() + ASKING;
    loop {
        match lock.try_lock() {
            Err(TryLockError::WouldBlock) if Instant::now() < until => {}
            Err(TryLockError::WouldBlock) => return Ok(false),
            taken => return taken.map(|()| true).map_err(io::Error::from),
        }
        match lock.try_lock_shared() {
            Err(TryLockError::WouldBlock) => return Ok(false),
            shared => shared?,
        }
        lock.unlock()?;
        thread::yield_now();
    }
}

/// Takes the session for this process, and makes the directories that are not there, with
/// [`Places::running`]. `None` if another process has the session.
pub fn hold(places: &Places, id: &SessionId) -> Result<Option<Held>, Refusal> {
    own_directory(places.running())?;
    // Checked first, because the directories below it are made with it.
    own_directory(places.kept())?;
    let lock = places.lock(id);
    let directory = own_directory(lock.parent().unwrap_or(places.kept()))?;
    let problem = |error: io::Error| directory_problem(&lock, error);
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&lock)
        .map_err(problem)?;
    let taken = take(&file).map_err(problem)?;
    Ok(taken.then_some(Held {
        directory,
        lock: file,
    }))
}

impl Held {
    /// Nothing if the session is new.
    pub fn about(&self) -> Option<About> {
        about_in(&self.directory)
    }

    /// Whoever has it open keeps the session from everybody else.
    pub fn lock(&self) -> &File {
        &self.lock
    }

    pub fn write_about(&self, about: &About) -> io::Result<()> {
        self.write(ABOUT, about)
    }

    /// As [`write_about`](Self::write_about), and a power failure does not bring the older one back.
    pub fn write_about_on_disk(&self, about: &About) -> io::Result<()> {
        let json = serde_json::to_vec(about)?;
        replace_on_disk(&self.directory.join(ABOUT), &mut &*json)
    }

    /// The images that the model of the session has: their copies and their bytes in base64.
    pub fn images(&self) -> Vec<(String, usize)> {
        read(&self.directory.join(IMAGES), MAX_IMAGES).unwrap_or_default()
    }

    pub fn write_images(&self, images: &[(String, usize)]) -> io::Result<()> {
        self.write(IMAGES, &images)
    }

    /// The session as it was last kept, if this build still understands it.
    pub fn view<T: DeserializeOwned>(&self) -> Option<T> {
        read(&self.directory.join(VIEW), MAX_VIEW)
    }

    pub fn write_view(&self, view: &impl Serialize) -> io::Result<()> {
        self.write(VIEW, view)
    }

    /// For [`Start::record`](crate::Start::record).
    pub fn record(&self) -> PathBuf {
        self.directory.join(RECORD)
    }

    /// For a session that begins with a conversation from elsewhere: what pi knows of it.
    pub fn write_record(&self, record: &mut impl Read) -> io::Result<()> {
        replace(&self.record(), record)
    }

    /// For a new session that is branched from this one: the same limit and choices, and nothing
    /// spent. Returns them. It fails if those of the other cannot be read.
    pub fn begin_costs(&self, places: &Places, from: &SessionId) -> io::Result<Cost> {
        let from = places.sessions().join(from.as_str()).join(COSTS);
        hand_on(&from, self.directory.join(COSTS), |limit| limit)
    }

    /// For a part that this session starts: the same choices, its share as the limit, and nothing
    /// spent.
    pub fn begin_share(
        &self,
        places: &Places,
        from: &SessionId,
        share: Option<u64>,
    ) -> io::Result<Cost> {
        let from = places.sessions().join(from.as_str()).join(COSTS);
        hand_on(&from, self.directory.join(COSTS), |_| share)
    }

    /// For a new session, before the list has it. See [`kept::rename`](crate::kept::rename).
    pub fn write_name(&self, name: &str) -> io::Result<()> {
        crate::kept::write_name(&self.directory, name)
    }

    /// Takes away what was written for a new session that could not be made. Nobody has opened it.
    /// Says whether it is certain that the list will not have it.
    pub fn unmake(&self) -> bool {
        // First, because it puts the session into the list, and on the disk too.
        let about = self.directory.join(ABOUT);
        let about = match fs::remove_file(&about) {
            Ok(()) => File::open(&self.directory).and_then(|directory| directory.sync_all()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            // What is no file was there before, and the list does not read it.
            Err(_) if fs::metadata(&about).is_ok_and(|there| !there.is_file()) => Ok(()),
            Err(error) => Err(error),
        };
        if about.is_err() {
            // Its limit stays with it.
            return false;
        }
        for name in [ABOUT, RECORD, VIEW, IMAGES, NAME, COSTS, RESTORE] {
            let file = self.directory.join(name);
            // With what `replace` had not renamed yet. Neither may be there.
            drop(fs::remove_file(file.with_extension("new")));
            drop(fs::remove_file(file));
        }
        true
    }

    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }

    /// What came of putting files back, for the user. [`forget_restored`](Self::forget_restored)
    /// when they have it.
    pub fn restored(&self) -> Vec<String> {
        restored(&self.directory).map_or_else(Vec::new, |restored| restored.lines)
    }

    pub fn forget_restored(&self) {
        // Otherwise it is said once more.
        drop(fs::remove_file(self.directory.join(RESTORED)));
    }

    /// For [`Start::journal`](crate::Start::journal).
    pub fn approvals(&self) -> PathBuf {
        self.directory.join("approvals")
    }

    /// Takes away the session directory that a killed process left in `run_dir`, and keeps pi's
    /// record and the commits from it. The watcher in the sandbox has ended what ran there. Tell
    /// the user what became of it. It can take a while.
    ///
    /// Any start does the same with what it finds. Here it is certain that it has been done before
    /// this session goes on. A directory that has to stay is told of by the start, except where
    /// [`Stays::Record`] is why: the session would go on without the end of its conversation, and
    /// then there would be two. Do not start it.
    pub fn recover(
        &self,
        run_dir: &Path,
        left: &SessionId,
        programs: &Programs,
    ) -> Result<Vec<Left>, Refusal> {
        let path = run_dir.join(left.as_str());
        match Directory::left(path.clone()) {
            Ok(directory) => {
                let directory = vec![directory];
                let mut swept = sweep(directory, &programs.developer_dir, &programs.helper)?;
                for left in &mut swept {
                    let removed = left.not_removed.take();
                    left.not_removed =
                        removed.filter(|why| matches!(why.because, Stays::Record(_)));
                }
                Ok(swept)
            }
            // Another start has done it.
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Ok(vec![Left {
                not_removed: Some(NotRemoved {
                    directory: path,
                    because: Stays::Record(error.to_string()),
                }),
                ..Left::default()
            }]),
        }
    }

    fn write(&self, name: &str, content: &impl Serialize) -> io::Result<()> {
        let json = serde_json::to_vec(content)?;
        replace(&self.directory.join(name), &mut &*json)
    }
}

fn read<T: DeserializeOwned>(file: &Path, limit: u64) -> Option<T> {
    serde_json::from_str(&small_text(file, limit).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    use super::*;

    /// Every list asks about every session, and a start, a fork, an import or a part that came in
    /// that moment said that somebody else had its session.
    #[test]
    fn cp11_question_whether_a_session_runs_keeps_its_process_out() {
        let home = std::env::temp_dir().join(format!("piecrust-asks-{}", std::process::id()));
        drop(fs::remove_dir_all(&home));
        fs::create_dir(&home).unwrap();
        let (places, id) = (Places::new(&home), SessionId::new(1));
        drop(hold(&places, &id).unwrap().unwrap());
        let over = AtomicBool::new(false);
        let refused = thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    while !over.load(Ordering::Relaxed) {
                        is_running(&places, &id);
                    }
                });
            }
            let refused = (0..2000).filter(|_| hold(&places, &id).unwrap().is_none());
            let refused = refused.count();
            over.store(true, Ordering::Relaxed);
            refused
        });
        assert_eq!(refused, 0);

        // Two that want it at once are never both given it, whoever asks meanwhile.
        let owners = AtomicU32::new(0);
        let both = AtomicBool::new(false);
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    for _ in 0..2000 {
                        is_running(&places, &id);
                        let Some(held) = hold(&places, &id).unwrap() else {
                            continue;
                        };
                        if owners.fetch_add(1, Ordering::SeqCst) > 0 {
                            both.store(true, Ordering::SeqCst);
                        }
                        thread::yield_now();
                        owners.fetch_sub(1, Ordering::SeqCst);
                        drop(held);
                    }
                });
            }
        });
        assert!(!both.into_inner());

        // An asker that was stopped while it asked: nobody gets the session beside it. One that
        // died has let go.
        let asker = File::open(places.lock(&id)).unwrap();
        asker.lock_shared().unwrap();
        assert!(hold(&places, &id).unwrap().is_none());
        drop(asker);
        let held = hold(&places, &id).unwrap().unwrap();
        assert!(hold(&places, &id).unwrap().is_none() && is_running(&places, &id));
        drop(held);
        fs::remove_dir_all(&home).unwrap();
    }

    /// Another start that was stopped while it brings out the conversation may go on later. It would
    /// put the old one in the place of what the session has added since.
    #[test]
    fn cp11_session_goes_on_while_another_start_has_its_conversation() {
        let home = std::env::temp_dir().join(format!("piecrust-stopped-{}", std::process::id()));
        drop(fs::remove_dir_all(&home));
        fs::create_dir(&home).unwrap();
        let (session, left) = (SessionId::new(1), SessionId::new(2));
        let held = hold(&Places::new(&home), &session).unwrap().unwrap();
        let directory = home.join(left.as_str());
        fs::create_dir(&directory).unwrap();
        let other = File::create(directory.with_extension("lock")).unwrap();
        other.lock().unwrap();
        let programs = Programs {
            pi: home.clone(),
            pi_cli: home.clone(),
            node: home.clone(),
            developer_dir: home.clone(),
            helper: home.clone(),
            executables: Vec::new(),
        };
        let recovered = held.recover(&home, &left, &programs).unwrap();
        let [
            Left {
                not_removed: Some(stays),
                ..
            },
        ] = &recovered[..]
        else {
            panic!("{recovered:?}");
        };
        assert!(matches!(&stays.because, Stays::Record(_)) && directory.exists());
        // It is done by now.
        fs::remove_dir(&directory).unwrap();
        drop(other);
        assert_eq!(held.recover(&home, &left, &programs).unwrap(), []);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn cp34_part_that_could_not_be_taken_away_counts_as_gone() {
        let home = std::env::temp_dir().join(format!("piecrust-unmake-{}", std::process::id()));
        drop(fs::remove_dir_all(&home));
        fs::create_dir(&home).unwrap();
        let held = hold(&Places::new(&home), &SessionId::new(1))
            .unwrap()
            .unwrap();
        let (about, costs) = (held.directory.join(ABOUT), held.directory.join(COSTS));
        // Nothing was written, or everything.
        assert!(held.unmake());
        fs::write(&about, "{}").unwrap();
        fs::write(&costs, "{}").unwrap();
        assert!(held.unmake() && !about.exists() && !costs.exists());
        // No session of the list.
        fs::create_dir(&about).unwrap();
        fs::write(&costs, "{}").unwrap();
        assert!(held.unmake() && !costs.exists());
        fs::remove_dir(&about).unwrap();
        // One that cannot be removed.
        fs::write(&about, "{}").unwrap();
        fs::write(&costs, "{}").unwrap();
        let mode = |mode| fs::set_permissions(&held.directory, Permissions::from_mode(mode));
        mode(0o500).unwrap();
        let gone = held.unmake();
        mode(0o700).unwrap();
        assert!(!gone && about.exists() && costs.exists());
        fs::remove_dir_all(&home).unwrap();
    }
}
