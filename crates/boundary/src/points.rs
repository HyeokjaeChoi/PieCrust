//! The files of a workspace as they were before and after each run of the agent, and the way back
//! to them.
//!
//! They lie in `points/` beside the policy file, where no sandbox of a session reaches: a git
//! repository of `PieCrust`'s own, which shares nothing with the user's, and a list of the runs.
//! Every git that opens this repository runs in a sandbox: it reads files that the agent made, in
//! a repository that such a git has written.
//!
//! git takes the files and says what differs. It never writes into the workspace: it writes over
//! files that it does not know of, stops half way where something is missing, and loses what
//! somebody saves meanwhile. The confined writer of [`review`](crate::Files::review) changes them,
//! each from exactly the content that was taken to the one of the point.
//!
//! # How files are put back
//!
//! By the session process that is to work with them, before the agent starts ([`Points::restore`]).
//! What is to be done lies in `restore.json` of that session. The files are taken once more first,
//! and if they are not what the user was shown, nothing is done. Then the run is noted, with what
//! was there before: from here on there is a way back. Then the files change, one by one, and what
//! became of each goes into `restored.json`, which the session tells the user from. Whoever is
//! stopped in between leaves `restore.json` and the noted run, and the next start looks at the
//! files and says how far it came. It does not go on by itself: the user may have worked with the
//! files since.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom, Write as _};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};
use std::{ffi::OsStr, thread};

use piecrust_core::{FilePath, ItemId, Text};
use piecrust_policy::path::commit_touches_closed;
use piecrust_policy::points::{self, Changed, Known, May, Stays, Unsure};
use piecrust_protocol::points::{
    At, Effect, Listed, Look, Lost, Mark, Restore, WAY_BACK, WayBack, WaysBack,
};
use piecrust_protocol::{Places, SessionEntry, SessionId};
use piecrust_sandbox::{
    MAX_CHANGED, Reading, State, TEMPORARY, encode_change, free_space, read_repository,
    record_repository, write_files,
};
use serde::{Deserialize, Serialize};

use crate::Programs;
use crate::bring_out::{closed, collect};
use crate::files::Files;
use crate::index::{self, Held};
use crate::repository::{make, small, write};
use crate::run_dir::lock_until;
use crate::start::{O_NOFOLLOW, replace, small_text};
use crate::steps::step;

pub(crate) const FOLDER: &str = "points";
const RUNS: &str = "points.json";
const LOCK: &str = "points.lock";
const GIT: &str = "git";
/// In the kept directory of a session: what its next start has to do with the files, and then what
/// came of it.
pub(crate) const RESTORE: &str = "restore.json";
pub(crate) const RESTORED: &str = "restored.json";

/// What one step may take of a workspace. A larger one is not taken at all.
const MOST_FILES: usize = 50_000;
const MOST_BYTES: u64 = 2 << 30;
/// What the repository may take, beside the files as they are and the ways back.
const MOST_KEPT: u64 = 2 << 30;
const MOST_RUNS: usize = 4096;
const MOST_AGE: Duration = Duration::from_hours(30 * 24);
/// Files that one undo changes.
const MOST_CHANGES: usize = 10_000;
/// Files that could not be taken.
const MOST_LEFT: usize = 1000;
/// Stays free on a disk that is written.
const SPARE: u64 = 64 << 20;
/// Contents that are in memory at one time. One change has two.
const BATCH: u64 = 64 << 20;
/// Names and differences.
const LISTING: u64 = 64 << 20;
/// A run is some hundred bytes, and one with a way back names its files.
const MAX_RUNS_FILE: u64 = 256 << 20;
const MAX_RESTORE: u64 = 16 << 20;
/// For a user who waits before a dialog.
const WEIGHING: Duration = Duration::from_secs(10);
/// How long an earlier session of the workspace may take to end.
const ENDING: Duration = Duration::from_secs(20);
const WRITER_ENDS: Duration = Duration::from_secs(1);
const TRY_AGAIN: Duration = Duration::from_millis(20);

const TOO_LARGE: &str = "이 폴더는 커서 파일을 담지 않습니다. 파일 5만 개나 2GB까지 담습니다";
/// Neither what it was before nor what it was to be.
const SINCE: &str = "그 뒤에 바뀌었습니다";
const NO_ROOM: &str = "디스크에 남은 공간이 모자랍니다";
const CHANGED: &str = "그 사이 파일이 바뀌어 되돌리지 않았습니다. 목록을 다시 보고 고르세요";

/// The files at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Point {
    tree: String,
    /// What was too large, unreadable or on the move. The tree may hold older contents of these.
    not_taken: Vec<String>,
    /// What the policy closed then, for the same reason. By rule and not by name, or a large closed
    /// folder would be too much that is not taken.
    #[serde(default)]
    closed: Vec<String>,
}

/// One run of an agent, or one time that files were put back.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Run {
    id: u64,
    session: SessionId,
    /// The first message of the user with this id or a later one began it. A message that was sent
    /// into a run has none of its own. `None` if the session has lost its conversation since.
    message: Option<ItemId>,
    /// It went on for that message after another run, so the files before it are not those before
    /// the message.
    #[serde(default)]
    goes_on: bool,
    from: Option<Point>,
    to: Option<Point>,
    /// Milliseconds since 1970.
    began: u64,
    ended: Option<u64>,
    /// Why there is no `from`.
    why: Option<String>,
    back: Option<Back>,
}

/// What a run that put files back is about. `from` is the way back.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Back {
    /// Of the [`Order`].
    order: u64,
    /// The session that the user came from. Undoing this goes back to it.
    earlier: SessionId,
    then: String,
    /// Those that were chosen. It stays so: a start that is stopped while it tells of them tells
    /// again.
    files: Vec<String>,
    /// Those of them that somebody else has written since, so undoing this does not choose them.
    #[serde(default)]
    since: BTreeSet<String>,
}

impl Back {
    fn undone(&self) -> impl Iterator<Item = &String> {
        self.files.iter().filter(|path| !self.since.contains(*path))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Runs {
    runs: Vec<Run>,
    /// The files as they were taken last.
    last: Option<Point>,
    /// The [`sum`] of the index that has the tree of `last`. Whoever was stopped before the tree
    /// was written has left another index.
    #[serde(default)]
    last_index: Option<Vec<u8>>,
    /// Whether the repository holds something that no run needs.
    spent: bool,
}

/// What `restore.json` says.
#[derive(Debug, Serialize, Deserialize)]
struct Order {
    order: u64,
    earlier: SessionId,
    restore: Restore,
}

/// What came of an [`Order`], as `restored.json` keeps it until the user has read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Restored {
    order: u64,
    /// Sentences for the user.
    pub(crate) lines: Vec<String>,
}

/// Takes the files of one workspace, for one of its sessions. Every call blocks, for about as long
/// as it is given. `Err` is a sentence for the user.
#[derive(Debug, Clone)]
pub struct Points {
    pub(crate) files: Files,
    pub(crate) places: Places,
    pub(crate) session: SessionId,
    /// `points/` of the workspace.
    pub(crate) folder: PathBuf,
    /// What the user keeps out of git: the files that hold it, the weakest first.
    pub(crate) excludes: Vec<PathBuf>,
}

/// The repository while this process has it to itself.
struct Taking<'a> {
    points: &'a Points,
    git_dir: PathBuf,
    until: Instant,
    runs: Runs,
    _lock: File,
}

/// A run that goes on, for [`Points::end`].
#[derive(Debug)]
pub struct Begun {
    message: ItemId,
    goes_on: bool,
    began: u64,
    /// The id of the run, or why it is not noted yet.
    noted: Result<u64, String>,
}

/// What was found while files were taken.
struct Taken {
    point: Point,
    /// Files that a writer has left which was stopped.
    left: Vec<String>,
}

fn now() -> u64 {
    millis(SystemTime::now())
}

fn millis(time: SystemTime) -> u64 {
    let since = time.duration_since(SystemTime::UNIX_EPOCH);
    since.map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

fn failed(problem: impl std::fmt::Display) -> String {
    format!("파일을 담는 저장소를 쓰지 못했습니다: {problem}")
}

/// Takes the lock of the points, or says that somebody else has it.
fn lock(folder: &Path, until: Instant) -> Result<File, String> {
    make(folder).map_err(failed)?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(O_NOFOLLOW)
        .open(folder.join(LOCK))
        .map_err(failed)?;
    match lock_until(&lock, until).map_err(failed)? {
        true => Ok(lock),
        false => Err("그때는 앞의 저장이 끝나지 않았습니다".to_owned()),
    }
}

fn wait(time: Duration) {
    let (_nobody, waits) = mpsc::sync_channel::<()>(0);
    let _over = waits.recv_timeout(time);
}

fn read_runs(folder: &Path) -> Result<Runs, String> {
    match small_text(&folder.join(RUNS), MAX_RUNS_FILE) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Runs::default()),
        // Another build may have written it. Nothing of it is thrown away.
        text => serde_json::from_str(&text.map_err(failed)?).map_err(failed),
    }
}

fn write_runs(folder: &Path, runs: &Runs) -> Result<(), String> {
    let json = serde_json::to_vec(runs).map_err(failed)?;
    write_down(&folder.join(RUNS), &json).map_err(failed)
}

/// What git writes at the end of an index: a hash of all before it. `None` if there is no index, or
/// one without a hash.
fn sum(index: &Path) -> Option<Vec<u8>> {
    let mut index = File::open(index).ok()?;
    index.seek(SeekFrom::End(-20)).ok()?;
    let mut sum = Vec::new();
    index.read_to_end(&mut sum).ok()?;
    sum_of(&sum)
}

/// The [`sum`] of this index, if it names this tree as its own: git notes there which tree it has
/// written. The git of a session that was killed can put another index in its place.
fn sum_with(index: &Path, tree: &str) -> Option<Vec<u8>> {
    let index = fs::read(index).ok()?;
    let digits = tree.as_bytes().chunks(2);
    let id = digits.map(|two| u8::from_str_radix(str::from_utf8(two).ok()?, 16).ok());
    let id = id.collect::<Option<Vec<u8>>>()?;
    let (entries, end) = index.split_at_checked(index.len().checked_sub(20)?)?;
    let names_it = entries.windows(id.len().max(1)).any(|there| there == id);
    sum_of(end).filter(|_| names_it)
}

fn sum_of(end: &[u8]) -> Option<Vec<u8>> {
    end.iter().any(|byte| *byte != 0).then(|| end.to_vec())
}

/// Like [`replace`], and it is on the disk when this returns.
fn write_down(file: &Path, content: &[u8]) -> io::Result<()> {
    replace(file, &mut &*content)?;
    File::open(file)?.sync_all()?;
    File::open(file.parent().unwrap_or(file))?.sync_all()
}

/// Whether anything is kept of this session.
fn is_kept(places: &Places, id: &SessionId) -> bool {
    index::about(places, id).is_some()
}

impl Runs {
    /// Forgets what is too old, and the runs of sessions that are gone. A way back stays as long
    /// as one of its two sessions.
    fn forget(&mut self, is_kept: impl Fn(&SessionId) -> bool) {
        let count = self.runs.len();
        let oldest = now().saturating_sub(u64::try_from(MOST_AGE.as_millis()).unwrap_or(u64::MAX));
        self.runs.retain(|run| {
            let earlier = run.back.as_ref().map(|back| &back.earlier);
            run.began >= oldest && (is_kept(&run.session) || earlier.is_some_and(&is_kept))
        });
        self.spent |= self.runs.len() != count;
    }

    /// Ends what this session was at when its last process died, and others whose process is gone.
    fn settle(
        &mut self,
        session: &SessionId,
        lost: bool,
        opened: u64,
        is_running: impl Fn(&SessionId) -> bool,
    ) {
        let ended = now();
        for run in &mut self.runs {
            let is_own = run.session == *session;
            if is_own && run.began >= opened {
                continue;
            }
            if is_own && lost {
                run.message = None;
            }
            if run.ended.is_none() && (is_own || !is_running(&run.session)) {
                run.ended = Some(ended);
            }
        }
    }

    /// Forgets the older half of the runs that are no way back. `false` if there are none.
    fn forget_half(&mut self) -> bool {
        let plain = self.runs.iter().filter(|run| run.back.is_none()).count();
        let mut left = plain.div_ceil(2);
        self.runs.retain(|run| {
            let goes = run.back.is_none() && left > 0;
            left -= usize::from(goes);
            !goes
        });
        self.spent |= plain > 0;
        plain > 0
    }

    fn new_id(&self) -> u64 {
        let last = self.runs.iter().map(|run| run.id).max();
        last.map_or(1, |last| last.saturating_add(1))
    }
}

impl Points {
    /// Has the repository ready before the first prompt, and forgets what is too old. Returns what
    /// there is to tell the user. The first time takes long where there are many files. A session
    /// that has `lost` its conversation counts its messages from the beginning again. The first
    /// prompt may have been faster than this, so only what is older than `opened` is an earlier
    /// process's.
    pub fn prepare(
        &self,
        lost: bool,
        opened: SystemTime,
        patience: Duration,
    ) -> Result<Vec<String>, String> {
        let mut taking = self.taking(Instant::now() + patience)?;
        taking
            .runs
            .forget(|id| *id == self.session || is_kept(&self.places, id));
        let is_running = |id: &SessionId| index::is_running(&self.places, id);
        taking
            .runs
            .settle(&self.session, lost, millis(opened), is_running);
        let taken = taking.take();
        let tidied = taking.tidy();
        write_runs(&self.folder, &taking.runs)?;
        tidied?;
        // A file of another session's that throws a change away right now is gone by now.
        let mut left = taken?.left;
        left.retain(|name| self.at(name.as_bytes()).symlink_metadata().is_ok());
        Ok(tell_left(&left).into_iter().collect())
    }

    /// Notes that the agent begins with the next message of the user, which has this id or a later
    /// one, and the files as they are. It takes no longer than this: the prompt waits for it. What
    /// went wrong is told when somebody asks for the point.
    pub fn begin(&self, message: ItemId, goes_on: bool, patience: Duration) -> Begun {
        let began = now();
        let noted = self
            .taking(Instant::now() + patience)
            .and_then(|mut taking| {
                let from = taking.take().map(|taken| taken.point);
                taking.begin((message, goes_on), began, from)
            });
        Begun {
            message,
            goes_on,
            began,
            noted,
        }
    }

    /// Notes that the run is over, and the files as they are.
    pub fn end(&self, begun: Begun, patience: Duration) -> Result<(), String> {
        // The time first: taking them may fail.
        let ended = now();
        let mut taking = self.taking(Instant::now() + patience)?;
        let taken = taking.take();
        let id = match begun.noted {
            Ok(id) => id,
            // Somebody else had the lock then.
            Err(why) => taking.begin((begun.message, begun.goes_on), begun.began, Err(why))?,
        };
        let mut runs = taking.runs.runs.iter_mut();
        if let Some(run) = runs.find(|run| run.id == id && run.session == self.session) {
            run.ended = Some(ended);
            run.to = taken.as_ref().ok().map(|taken| taken.point.clone());
        }
        write_runs(&self.folder, &taking.runs)?;
        taken.map(drop)
    }

    /// What would change if the files were as they were then. `messages` are those of the user in
    /// the conversation, the oldest first, and `by_tools` the files that the agent's editing tools
    /// have changed since the point, as the agent says.
    pub fn look(
        &self,
        at: &At,
        messages: &[ItemId],
        by_tools: &BTreeSet<FilePath>,
        patience: Duration,
    ) -> Result<Look, String> {
        if let Some(title) = self.beside() {
            return Err(is_beside(&title));
        }
        let mut taking = self.taking(Instant::now() + patience)?;
        let line = self.line(messages);
        let (from, run) = taking.runs.find(at, messages, &line)?;
        let now_taken = taking.take()?.point;
        // The index has changed.
        write_runs(&self.folder, &taking.runs)?;

        let first = taking.runs.runs.iter().position(|found| found.id == run.id);
        let since = taking
            .runs
            .runs
            .get(first.unwrap_or_default()..)
            .unwrap_or_default();
        let earlier = taking
            .runs
            .runs
            .get(..first.unwrap_or_default())
            .unwrap_or_default();
        let time = now();
        let beside = earlier
            .iter()
            .filter(|other| other.ended.unwrap_or(time) >= run.began);
        let runs: Vec<points::Run<'_>> = beside
            .map(|run| (false, run))
            .chain(since.iter().map(|other| {
                // One that put files back is a part of what the user undoes only if they undo it.
                let ours = match &other.back {
                    Some(_) => other.id == run.id,
                    None => is_ours(&line, other),
                };
                (ours, other)
            }))
            .map(|(ours, run)| points::Run {
                ours,
                began: run.began,
                ended: run.ended.unwrap_or(time),
                trees: run
                    .from
                    .as_ref()
                    .zip(run.to.as_ref())
                    .map(|(from, to)| (&*from.tree, &*to.tree)),
            })
            .collect();
        let mut pairs = vec![(&*from.tree, &*now_taken.tree)];
        pairs.extend(points::gaps(&runs, &from.tree, &now_taken.tree));
        let said = taking.diffs(&pairs)?;
        let mut diffs = points::read_diffs(&said)
            .ok_or_else(|| failed("diff"))?
            .into_iter();
        let changes = diffs.next().unwrap_or_default();
        let others: BTreeSet<&[u8]> = diffs.flatten().map(|change| change.path).collect();
        let restored: BTreeSet<&str> = run
            .back
            .iter()
            .flat_map(|back| back.undone().map(String::as_str))
            .collect();
        let by_tools = |path: &str| {
            restored.contains(path)
                || FilePath::new(path).is_some_and(|path| by_tools.contains(&path))
        };
        let names = taking.names(&from.tree)?;
        let plan = plan(
            &changes,
            (&from, &now_taken),
            &names,
            Known {
                others: &others,
                by_tools: &by_tools,
                not_taken: &BTreeSet::new(),
                names_then: &[],
                denied: &[],
            },
        );
        let mut nameless = 0;
        let mut files = Vec::new();
        for (change, may) in changes.iter().zip(plan) {
            let path = std::str::from_utf8(change.path)
                .ok()
                .and_then(FilePath::new);
            let Some(path) = path else {
                nameless += 1;
                continue;
            };
            files.push(Listed {
                path,
                effect: match (change.then, change.now) {
                    (None, _) => Effect::Goes,
                    (_, None) => Effect::Returns,
                    _ => Effect::Changes,
                },
                mark: mark(may),
            });
        }
        if files.len() > MOST_CHANGES {
            return Err("바뀐 파일이 1만 개를 넘어 되돌리지 않습니다".to_owned());
        }
        files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(Look {
            then: from.tree,
            now: now_taken.tree,
            files,
            nameless,
        })
    }

    /// Writes down what the next start of the session `held` has to do.
    pub fn order(&self, held: &Held, restore: Restore) -> Result<(), String> {
        self.write_order(held.directory(), restore)
    }

    fn write_order(&self, directory: &Path, restore: Restore) -> Result<(), String> {
        let order = Order {
            order: now(),
            earlier: self.session.clone(),
            restore,
        };
        let json = serde_json::to_vec(&order).map_err(failed)?;
        write_down(&directory.join(RESTORE), &json).map_err(failed)
    }

    /// Orders that this restore is undone, and returns the session whose next start does it: the
    /// one that the user came from, if it is still there. It is this one if they did not go
    /// elsewhere, and then this process holds its lock.
    pub fn take_back(&self, run: u64, restore: Restore) -> Result<SessionId, String> {
        let runs = read_runs(&self.folder)?;
        let back = runs.runs.into_iter().find(|found| found.id == run);
        let back = back.and_then(|run| run.back).ok_or_else(gone)?;
        if back.earlier == self.session || !is_kept(&self.places, &back.earlier) {
            let own = self.places.sessions().join(self.session.as_str());
            self.write_order(&own, restore)?;
            return Ok(self.session.clone());
        }
        let held = index::hold(&self.places, &back.earlier).map_err(|error| error.to_string())?;
        let held =
            held.ok_or("앞 세션이 다른 창에서 실행 중입니다. 그 세션을 끝내고 다시 하세요")?;
        self.order(&held, restore)?;
        Ok(back.earlier)
    }

    /// The file of the workspace that the agent means with this path.
    pub fn path(&self, named: &str) -> Option<FilePath> {
        let path = Path::new(named);
        let path = path.strip_prefix(&self.files.workspace).unwrap_or(path);
        let parts = path.components();
        let parts = parts.filter(|part| *part != Component::CurDir);
        FilePath::new(parts.collect::<PathBuf>().to_str()?)
    }

    /// Which times that files were put back can be undone from this session, the newest first, and
    /// what they take.
    pub fn ways_back(&self, patience: Duration) -> Result<WaysBack, String> {
        let taking = self.taking(Instant::now() + patience)?;
        let oldest = now().saturating_sub(u64::try_from(MOST_AGE.as_millis()).unwrap_or(u64::MAX));
        let mut ways: Vec<WayBack> = Vec::new();
        for run in taking.runs.runs.iter().rev() {
            let Some(back) = run.back.as_ref().filter(|_| run.began >= oldest) else {
                continue;
            };
            if run.session == self.session || back.earlier == self.session {
                ways.push(WayBack {
                    run: run.id,
                    files: u32::try_from(back.undone().count()).unwrap_or(u32::MAX),
                    at: run.began / 1000,
                    until: run.began / 1000 + MOST_AGE.as_secs(),
                });
            }
        }
        let bytes = if ways.is_empty() {
            0
        } else {
            taking.weight(|_| true)?
        };
        Ok(WaysBack { ways, bytes })
    }

    /// Does what [`order`](Self::order) has written down for this session, once, and says in
    /// `restored.json` what came of it. The agent must not run yet.
    pub(crate) fn restore(&self, directory: &Path) -> Result<(), String> {
        let file = directory.join(RESTORE);
        let text = match small_text(&file, MAX_RESTORE) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            text => text.map_err(failed)?,
        };
        let order = serde_json::from_str::<Order>(&text);
        let of = order.as_ref().map_or(0, |order| order.order);
        // Otherwise only this file was left to be removed.
        if restored(directory).is_none_or(|restored| restored.order != of) {
            let lines = match &order {
                Ok(order) => self.carry_out(order),
                Err(error) => vec![failed(error)],
            };
            let restored = Restored { order: of, lines };
            let restored = serde_json::to_vec(&restored).map_err(failed)?;
            write_down(&directory.join(RESTORED), &restored).map_err(failed)?;
        }
        fs::remove_file(file).map_err(failed)
    }

    fn carry_out(&self, order: &Order) -> Vec<String> {
        let not_done = |why: String| vec![format!("파일을 되돌리지 않았습니다. {why}")];
        let until = Instant::now() + ENDING;
        while order.earlier != self.session
            && index::is_running(&self.places, &order.earlier)
            && Instant::now() < until
        {
            wait(TRY_AGAIN);
        }
        // Somebody may be taking the files of a large folder for the first time.
        let taking = self.taking(Instant::now() + Duration::from_mins(5));
        let mut taking = match taking {
            Ok(taking) => taking,
            Err(why) => return not_done(why),
        };
        let done = |run: &Run| {
            run.back
                .as_ref()
                .is_some_and(|back| back.order == order.order)
        };
        if let Some(run) = taking
            .runs
            .runs
            .iter()
            .find(|run| done(run))
            .map(|run| run.id)
        {
            // The writer of the stopped process ends with the file that it was at.
            wait(WRITER_ENDS);
            return taking.tell(run, None);
        }
        match taking.put_back(order) {
            Ok((run, answers)) => taking.tell(run, Some(answers)),
            Err(why) => not_done(why),
        }
    }

    fn taking(&self, until: Instant) -> Result<Taking<'_>, String> {
        let lock = lock(&self.folder, until)?;
        let taking = Taking {
            points: self,
            git_dir: self.folder.join(GIT),
            until,
            runs: read_runs(&self.folder)?,
            _lock: lock,
        };
        taking.lay_out()?;
        Ok(taking)
    }

    /// This session, and those that it was branched from, each with the last message that the
    /// conversation has from it.
    fn line(&self, messages: &[ItemId]) -> Line {
        let mut line = vec![(self.session.clone(), messages.last().copied())];
        while let Some((id, last)) = line.last()
            && let Some(about) = index::about(&self.places, id)
            && let Some((earlier, cut)) = about.from
            && line.iter().all(|(id, _)| *id != earlier)
        {
            let before = |message: &&ItemId| **message < cut && Some(**message) <= *last;
            line.push((earlier, messages.iter().rfind(before).copied()));
        }
        line
    }

    fn at(&self, name: &[u8]) -> PathBuf {
        self.files.workspace.join(OsStr::from_bytes(name))
    }

    /// The title of another session that runs in this workspace.
    fn beside(&self) -> Option<String> {
        let entries = index::list(&self.places).unwrap_or_default();
        let here = |entry: &SessionEntry| {
            entry.running
                && entry.id != self.session
                && index::about(&self.places, &entry.id)
                    .is_some_and(|about| about.workspace == self.files.workspace)
        };
        let entry = entries.into_iter().find(here)?;
        Some(entry.title().into_owned())
    }
}

/// The ways back that go with this session, which nothing runs: those of files that were put back
/// between it and one that is gone.
pub(crate) fn lost(
    places: &Places,
    id: &SessionId,
    programs: impl FnOnce() -> Result<Programs, String>,
) -> Result<Lost, String> {
    let Some(about) = index::about(places, id) else {
        return Ok(Lost::default());
    };
    let folder = places.policy(&about.workspace).join(FOLDER);
    let runs = read_runs(&folder)?;
    let is_lost = |run: &Run| goes_with(places, id, run);
    let lost: Vec<&Run> = runs.runs.iter().filter(|run| is_lost(run)).collect();
    let Some(last) = lost.last() else {
        return Ok(Lost::default());
    };
    let mut answer = Lost {
        ways: u32::try_from(lost.len()).unwrap_or(u32::MAX),
        bytes: None,
        until: last.began / 1000 + MOST_AGE.as_secs(),
    };
    let weigh = || -> Result<u64, String> {
        let programs = programs()?;
        let points = Points {
            files: Files {
                commits: None,
                workspace: about.workspace,
                session_dir: PathBuf::new(),
                denied: Vec::new(),
                developer_dir: fs::canonicalize(programs.developer_dir).map_err(failed)?,
                helper: programs.helper,
                copies: None,
                confirmed: PathBuf::new(),
            },
            places: places.clone(),
            session: id.clone(),
            folder,
            excludes: Vec::new(),
        };
        let taking = points.taking(Instant::now() + WEIGHING)?;
        taking.weight(is_lost)
    };
    answer.bytes = weigh().ok();
    Ok(answer)
}

/// Whether nobody could undo this any more without that session.
fn goes_with(places: &Places, id: &SessionId, run: &Run) -> bool {
    let goes = |of: &SessionId| of == id || !is_kept(places, of);
    run.back.as_ref().is_some_and(|back| {
        (run.session == *id || back.earlier == *id) && goes(&run.session) && goes(&back.earlier)
    })
}

/// Forgets what only sessions needed that are deleted by now. If somebody else is at it, the next
/// start of a session in the workspace does it.
pub(crate) fn forget(places: &Places, workspace: &Path) {
    let folder = places.policy(workspace).join(FOLDER);
    if !folder.exists() {
        return;
    }
    let forget = || -> Result<(), String> {
        let _lock = lock(&folder, Instant::now() + WEIGHING)?;
        let mut runs = read_runs(&folder)?;
        runs.forget(|id| is_kept(places, id));
        if runs.runs.is_empty() {
            write_runs(
                &folder,
                &Runs {
                    spent: true,
                    ..Runs::default()
                },
            )?;
            // These first: then what a stopped deletion leaves is laid out as new.
            let git = folder.join(GIT);
            for file in ["HEAD", "index"] {
                fs::remove_file(git.join(file)).map_err(failed)?;
            }
            return fs::remove_dir_all(git).map_err(failed);
        }
        write_runs(&folder, &runs)
    };
    drop(forget());
}

fn is_beside(title: &str) -> String {
    format!(
        "이 폴더에서 다른 세션이 돌고 있어 파일은 되돌리지 않습니다: {title}. 그 세션을 끝내고 다시 \
         하세요"
    )
}

/// What the user has not been told yet. Remove [`RESTORED`] when they have.
pub(crate) fn restored(directory: &Path) -> Option<Restored> {
    let text = small_text(&directory.join(RESTORED), MAX_RESTORE).ok()?;
    serde_json::from_str(&text).ok()
}

fn gone() -> String {
    "그때의 파일을 담은 것이 없습니다. 작업 중에 보낸 메시지이거나, 앞의 저장이 끝나기 전에 \
     보냈거나, 30일이 지났습니다"
        .to_owned()
}

type Line = Vec<(SessionId, Option<ItemId>)>;

/// Whether a message that is still in the conversation began it.
fn is_ours(line: &Line, run: &Run) -> bool {
    let of = |(id, last): &(SessionId, Option<ItemId>)| {
        *id == run.session && run.message.is_some() && run.message <= *last
    };
    line.iter().any(of)
}

impl Runs {
    /// The point that is asked for, and the run that began there.
    fn find(&self, at: &At, messages: &[ItemId], line: &Line) -> Result<(Point, Run), String> {
        let run = match at {
            At::Message(message) => {
                let earlier = messages.iter().rfind(|earlier| *earlier < message);
                self.runs.iter().rev().find(|run| {
                    run.message
                        .is_some_and(|first| first <= *message && Some(&first) > earlier)
                        && !run.goes_on
                        && is_ours(line, run)
                })
            }
            At::Restore(id) => self
                .runs
                .iter()
                .find(|run| run.id == *id && run.back.is_some()),
        };
        let run = run.ok_or_else(gone)?;
        match &run.from {
            Some(from) => Ok((from.clone(), run.clone())),
            None => Err(run.why.clone().unwrap_or_else(gone)),
        }
    }
}

/// [`points::plan`] with what the two points say of themselves.
fn plan(
    changes: &[Changed<'_>],
    (then, now): (&Point, &Point),
    names_then: &[u8],
    known: Known<'_>,
) -> Vec<May> {
    let not_taken = then.not_taken.iter().chain(&now.not_taken);
    let not_taken = not_taken.map(String::as_bytes).collect();
    let names_then: Vec<&[u8]> = words(names_then).collect();
    let denied = [then.closed.as_slice(), &now.closed].concat();
    points::plan(
        changes,
        Known {
            not_taken: &not_taken,
            names_then: &names_then,
            denied: &denied,
            ..known
        },
    )
}

fn mark(may: May) -> Mark {
    let why = match may {
        Ok(None) => return Mark::Chosen,
        Ok(Some(unsure)) => {
            return Mark::Offered(Text::new(match unsure {
                Unsure::Others => "에이전트가 쉴 때나 다른 세션이 돌 때도 바뀌었습니다",
                Unsure::NotByTools => "편집 도구가 아니라 명령이나 다른 프로그램이 바꿨습니다",
                Unsure::MaybeIgnored => "전부터 있던, git이 무시하던 파일일 수 있습니다",
            }));
        }
        Err(why) => why,
    };
    Mark::Stays(Text::new(stays(why)))
}

fn stays(why: Stays) -> &'static str {
    match why {
        Stays::Name => "이름을 읽을 수 없습니다",
        Stays::Closed => "정책이나 샌드박스가 막은 파일입니다",
        Stays::Link => "링크는 되돌리지 않습니다",
        Stays::NotTaken => "너무 크거나 담는 동안 바뀌어 담지 못했습니다",
        Stays::Spelling => "그때 있던 파일과 대소문자나 철자만 다릅니다",
    }
}

fn words(listed: &[u8]) -> impl Iterator<Item = &[u8]> {
    let whole = listed.split_inclusive(|byte| *byte == 0);
    whole.filter_map(|word| word.strip_suffix(b"\0"))
}

fn tell_left(left: &[String]) -> Option<String> {
    let (first, more) = left.split_first()?;
    let first = Text::new(first);
    let more = match more.len() {
        0 => String::new(),
        more => format!(" 말고도 {more}개"),
    };
    Some(format!(
        "PieCrust가 파일을 바꾸다 멈춰 남긴 {}{more}가 작업 폴더에 있습니다. 바꾸기 전이나 뒤의 \
         내용이 들어 있으니, 보고 지우세요",
        first.as_str()
    ))
}

impl Taking<'_> {
    /// Notes a run that has just begun, with the point there or why there is none.
    fn begin(
        &mut self,
        (message, goes_on): (ItemId, bool),
        began: u64,
        from: Result<Point, String>,
    ) -> Result<u64, String> {
        let session = &self.points.session;
        let runs = &mut self.runs;
        // The end of the last one was not noted.
        for run in &mut runs.runs {
            if run.session == *session && run.ended.is_none() {
                run.ended = Some(began);
            }
        }
        if runs.runs.len() >= MOST_RUNS {
            runs.forget_half();
        }
        let id = runs.new_id();
        let (from, why) = match from {
            Ok(from) => (Some(from), None),
            Err(why) => (None, Some(why)),
        };
        runs.runs.push(Run {
            id,
            session: session.clone(),
            message: Some(message),
            goes_on,
            from,
            to: None,
            began,
            ended: None,
            why,
            back: None,
        });
        write_runs(&self.points.folder, runs)?;
        Ok(id)
    }

    /// Makes the repository if it is not there. What it is told of the workspace is as of now.
    fn lay_out(&self) -> Result<(), String> {
        let git = &self.git_dir;
        for part in ["objects", "refs", "info"] {
            make(&git.join(part))?;
        }
        // A git that was stopped has left it, and only the holder of the lock runs one.
        match fs::remove_file(git.join("index.lock")) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(failed(error)),
            _ => {}
        }
        let mut excludes = Vec::new();
        for file in &self.points.excludes {
            // One that cannot be read hides nothing.
            let content = small(file).ok().flatten().unwrap_or_default();
            excludes.extend(content);
            excludes.push(b'\n');
        }
        write(&git.join("info/exclude"), &excludes)?;
        if git.join("HEAD").exists() {
            return Ok(());
        }
        write(
            &git.join("info/attributes"),
            b"* -text -ident -filter -working-tree-encoding -eol -export-subst\n",
        )?;
        let config = format!(
            "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tfilemode = true\n\
             \tsymlinks = true\n\tignorecase = {}\n\tprecomposeunicode = false\n\
             \tautocrlf = false\n\thooksPath = /dev/null\n\tfsmonitor = false\n\
             \tfsync = loose-object\n\tfsyncMethod = batch\n[gc]\n\tauto = 0\n",
            ignores_case(&self.points.files.workspace)
        );
        write(&git.join("config"), config.as_bytes())?;
        // Last: without it git takes this for no repository.
        write(&git.join("HEAD"), b"ref: refs/heads/none\n")
    }

    /// Runs git on the repository in a sandbox, with the workspace if it is to see that.
    fn git(
        &self,
        input: Vec<u8>,
        with_files: bool,
        records: bool,
        arguments: &[&str],
        limit: u64,
    ) -> Result<(i32, Vec<u8>), String> {
        let _step = step("a git in a sandbox");
        let files = &self.points.files;
        let reading = Reading {
            git_dir: &self.git_dir,
            // Without the repositories in it. So none of their settings is ever read, and what is
            // in them is a file like any other.
            work: with_files.then(|| files.work()),
            stores: &[],
            developer_dir: &files.developer_dir,
            helper: &files.helper,
        };
        let running = if records {
            record_repository(&reading, arguments)
        } else {
            read_repository(&reading, arguments)
        };
        let mut running = running.map_err(failed)?;
        if let Some(mut stdin) = running.stdin.take() {
            // This ends when git does.
            let write = move || drop(stdin.write_all(&input));
            thread::Builder::new().spawn(write).map_err(failed)?;
        }
        collect(running, Vec::new(), limit, self.until).map_err(|error| match error.kind() {
            io::ErrorKind::TimedOut => "그때는 파일이 많아 제때 담지 못했습니다".to_owned(),
            _ => failed(error),
        })
    }

    /// The same for a git that has to succeed.
    fn told(
        &self,
        input: Vec<u8>,
        with_files: bool,
        records: bool,
        arguments: &[&str],
    ) -> Result<Vec<u8>, String> {
        match self.git(input, with_files, records, arguments, LISTING)? {
            (0, told) => Ok(told),
            // What it says of it may hold words from inside.
            (code, _) => Err(failed(format!(
                "git {}: {code}",
                arguments.first().unwrap_or(&"")
            ))),
        }
    }

    /// What is not as the index has it.
    fn changed(&self) -> Result<BTreeSet<Vec<u8>>, String> {
        let mut ask = [
            "ls-files",
            "-z",
            "-o",
            "-m",
            "-d",
            "--exclude-standard",
            "--",
        ]
        .to_vec();
        let closed = closed(&self.points.files.denied);
        ask.extend(closed.iter().map(String::as_str));
        let told = self.told(Vec::new(), true, false, &ask)?;
        Ok(words(&told).map(<[u8]>::to_vec).collect())
    }

    /// Takes the files as they are now.
    fn take(&mut self) -> Result<Taken, String> {
        let _step = step("the files before or after a run");
        // A file that goes between the look and the step makes git give up.
        let mut tries = 3;
        loop {
            tries -= 1;
            match self.take_once() {
                Err(_) if tries > 0 && Instant::now() < self.until => {}
                taken => {
                    if let Ok(taken) = &taken {
                        self.runs.last = Some(taken.point.clone());
                        self.runs.last_index =
                            sum_with(&self.git_dir.join("index"), &taken.point.tree);
                    }
                    return taken;
                }
            }
        }
    }

    fn take_once(&self) -> Result<Taken, String> {
        let index = self.git_dir.join("index");
        // git believes what the index says of a tree, and does not look whether it is there. Without
        // an index it takes every file anew.
        if let Some(last) = &self.runs.last
            && index.exists()
            && !self.holds(&last.tree)
        {
            fs::remove_file(&index).map_err(failed)?;
        }
        let is_first = !index.exists();
        let sorted = self.sort(self.changed()?);
        let Sorted {
            gone,
            new,
            bytes,
            mut not_taken,
            left,
        } = sorted;
        if new.len() > MOST_FILES || bytes > MOST_BYTES {
            return Err(TOO_LARGE.to_owned());
        }
        if free_space(&self.git_dir).map_err(failed)? < bytes.saturating_add(SPARE) {
            return Err(NO_ROOM.to_owned());
        }
        let differ = !gone.is_empty() || !new.is_empty();
        if !gone.is_empty() {
            let ask = ["update-index", "--force-remove", "-z", "--stdin"];
            self.told(gone, true, true, &ask)?;
        }
        if !new.is_empty() {
            // ponytail: the first time git does not wait until all of it is on the disk, which
            // would take twice as long. The system sees to that within a minute.
            let fast: &[&str] = if is_first {
                &["-c", "core.fsync=none"]
            } else {
                &[]
            };
            let add = [
                "--literal-pathspecs",
                "add",
                "-A",
                "--ignore-errors",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ];
            let mut names = new.join(&0);
            names.push(0);
            let ask = [fast, &add].concat();
            match self.git(names, true, true, &ask, LISTING)?.0 {
                // 1: some could not be read. They are found below.
                0 | 1 => {}
                code => return Err(failed(format!("git add: {code}"))),
            }
        }
        let before = self.runs.last_index.as_ref();
        let is_last = before.is_some() && before == sum(&index).as_ref();
        let tree = match &self.runs.last {
            Some(last) if is_last => last.tree.clone(),
            _ => {
                let tree = self.told(Vec::new(), false, true, &["write-tree"])?;
                String::from_utf8_lossy(&tree).trim().to_owned()
            }
        };
        if differ {
            let again = self.sort(self.changed()?);
            not_taken = again.not_taken;
            not_taken.extend(again.new);
            not_taken.extend(words(&again.gone).map(<[u8]>::to_vec));
        }
        if not_taken.len() > MOST_LEFT {
            return Err("담지 못하는 파일이 너무 많습니다".to_owned());
        }
        let text = |name: &Vec<u8>| String::from_utf8_lossy(name).into_owned();
        Ok(Taken {
            point: Point {
                tree,
                not_taken: not_taken.iter().map(text).collect(),
                closed: self.points.files.denied.clone(),
            },
            left,
        })
    }

    /// Whether this tree is there. After a power failure it may not be. git packs nothing here, so
    /// each object is a file.
    fn holds(&self, tree: &str) -> bool {
        let file = tree.split_at_checked(2).map(|(folder, rest)| {
            let objects = self.git_dir.join("objects");
            objects.join(folder).join(rest)
        });
        file.and_then(|file| fs::metadata(file).ok())
            .is_some_and(|file| file.is_file() && file.len() > 0)
    }

    /// Looks at each of these names outside, without opening anything.
    fn sort(&self, names: BTreeSet<Vec<u8>>) -> Sorted {
        let mut sorted = Sorted::default();
        let mut folders = HashMap::new();
        for name in names {
            let text = String::from_utf8_lossy(&name);
            let last = text.rsplit('/').next().unwrap_or_default();
            if last.starts_with(TEMPORARY) {
                sorted.left.push(text.into_owned());
                continue;
            }
            if commit_touches_closed(&text, &self.points.files.denied) {
                continue;
            }
            let there = match self.is_reached(&name, &mut folders) {
                true => self.points.at(&name).symlink_metadata().ok(),
                false => None,
            };
            match there {
                // Where a file was there is a folder now, or the way to it is a link.
                None => sorted.goes(&name),
                Some(there) if there.is_dir() => sorted.goes(&name),
                Some(there) if there.is_symlink() => sorted.new.push(name),
                Some(there) if there.is_file() && there.len() <= MAX_CHANGED as u64 => {
                    sorted.bytes = sorted.bytes.saturating_add(there.len());
                    sorted.new.push(name);
                }
                Some(_) => sorted.not_taken.push(name),
            }
        }
        sorted
    }

    /// Whether every folder on the way to it is a folder.
    fn is_reached(&self, name: &[u8], folders: &mut HashMap<PathBuf, bool>) -> bool {
        let path = Path::new(OsStr::from_bytes(name));
        let mut above: Vec<&Path> = path.ancestors().skip(1).collect();
        above.pop();
        above.into_iter().rev().all(|folder| {
            if let Some(known) = folders.get(folder) {
                return *known;
            }
            let there = self.points.files.workspace.join(folder).symlink_metadata();
            let is_folder = there.is_ok_and(|there| there.is_dir());
            folders.insert(folder.to_owned(), is_folder);
            is_folder
        })
    }

    fn diffs(&self, pairs: &[(&str, &str)]) -> Result<Vec<u8>, String> {
        let input: String = pairs
            .iter()
            .map(|(from, to)| format!("{from} {to}\n"))
            .collect();
        let ask = [
            "diff-tree",
            "--stdin",
            "-r",
            "-z",
            "--raw",
            "--no-renames",
            "--no-abbrev",
        ];
        self.told(input.into_bytes(), false, false, &ask)
    }

    /// Every file of a tree, each with a NUL.
    fn names(&self, tree: &str) -> Result<Vec<u8>, String> {
        self.told(
            Vec::new(),
            false,
            false,
            &["ls-tree", "-r", "-z", "--name-only", tree],
        )
    }

    /// What the ways back take that nothing else needs, in bytes on the disk.
    fn weight(&self, counts: impl Fn(&Run) -> bool) -> Result<u64, String> {
        let ways = self
            .runs
            .runs
            .iter()
            .filter(|run| run.back.is_some() && counts(run));
        let trees: BTreeSet<&str> = ways
            .filter_map(|run| Some(&*run.from.as_ref()?.tree))
            .collect();
        if trees.is_empty() {
            return Ok(0);
        }
        let mut ask = vec!["rev-list", "--objects", "--disk-usage"];
        ask.extend(trees);
        if let Some(last) = &self.runs.last {
            ask.extend(["--not", &*last.tree]);
        }
        // Otherwise git looks for files of these names, which the sandbox refuses.
        ask.push("--");
        let told = self.told(Vec::new(), false, false, &ask)?;
        String::from_utf8_lossy(&told)
            .trim()
            .parse()
            .map_err(failed)
    }

    /// Keeps the repository small enough: the oldest runs go first, the ways back never.
    fn tidy(&mut self) -> Result<(), String> {
        loop {
            if self.runs.spent {
                self.prune()?;
                self.runs.spent = false;
            }
            if size(&self.git_dir.join("objects")) <= MOST_KEPT || !self.runs.forget_half() {
                return Ok(());
            }
        }
    }

    fn prune(&self) -> Result<(), String> {
        let points = self.runs.runs.iter().flat_map(|run| [&run.from, &run.to]);
        let points = points.chain([&self.runs.last]).flatten();
        let mut trees: BTreeSet<&str> = points.map(|point| &*point.tree).collect();
        let backs = self.runs.runs.iter().filter_map(|run| run.back.as_ref());
        trees.extend(backs.map(|back| &*back.then));
        let mut ask = vec!["prune", "--expire=now", "--"];
        ask.extend(trees);
        self.told(Vec::new(), false, true, &ask).map(drop)
    }

    /// Changes the files, if they are still what the user was shown. Returns the run that notes it
    /// and why files are not as they were to be.
    fn put_back(&mut self, order: &Order) -> Result<(u64, BTreeMap<String, String>), String> {
        let Restore {
            then,
            now: shown,
            files,
        } = &order.restore;
        let is_tree = |tree: &str| tree.len() == 40 && tree.bytes().all(|b| b.is_ascii_hexdigit());
        if !is_tree(then) || !is_tree(shown) || files.is_empty() {
            return Err(failed(RESTORE));
        }
        if let Some(title) = self.points.beside() {
            return Err(is_beside(&title));
        }
        let from = self.take()?.point;
        write_runs(&self.points.folder, &self.runs)?;
        let said = self.diffs(&[(then, &from.tree), (shown, &from.tree)])?;
        let mut diffs = points::read_diffs(&said)
            .ok_or_else(|| failed("diff"))?
            .into_iter();
        let mut changes = diffs.next().unwrap_or_default();
        let chosen: BTreeSet<&FilePath> = files.iter().collect();
        let is_chosen = |change: &Changed<'_>| {
            let path = std::str::from_utf8(change.path)
                .ok()
                .and_then(FilePath::new);
            path.is_some_and(|path| chosen.contains(&path))
        };
        // The jobs of the earlier session may have written others until it ended.
        if diffs.flatten().any(|change| is_chosen(&change)) {
            return Err(CHANGED.to_owned());
        }
        // Not believed: the list may be from another build, and a file may have become one that
        // could not be taken.
        let names = self.names(then)?;
        let nobody = Known {
            others: &BTreeSet::new(),
            by_tools: &|_| false,
            not_taken: &BTreeSet::new(),
            names_then: &[],
            denied: &[],
        };
        let of_then = Point {
            tree: then.clone(),
            not_taken: Vec::new(),
            closed: Vec::new(),
        };
        let mut may = plan(&changes, (&of_then, &from), &names, nobody).into_iter();
        changes.retain(|change| may.next().is_some_and(|may| may.is_ok()) && is_chosen(change));
        // One less than the user has agreed to is another result than they have seen.
        if changes.len() != chosen.len() {
            return Err(CHANGED.to_owned());
        }
        points::in_order(&mut changes);
        let sizes = self.sizes(&changes)?;
        let size_of = |blob: Option<points::Blob<'_>>| {
            blob.and_then(|(_, id)| sizes.get(id).copied())
                .unwrap_or_default()
        };
        let new: u64 = changes.iter().map(|change| size_of(change.then)).sum();
        let workspace = &self.points.files.workspace;
        if free_space(workspace).map_err(failed)? < new.saturating_add(SPARE) {
            return Err(NO_ROOM.to_owned());
        }
        let path = |change: &Changed<'_>| String::from_utf8_lossy(change.path).into_owned();

        let id = self.runs.new_id();
        self.runs.runs.push(Run {
            id,
            session: self.points.session.clone(),
            message: None,
            goes_on: false,
            from: Some(from),
            to: None,
            began: now(),
            ended: None,
            why: None,
            back: Some(Back {
                order: order.order,
                earlier: order.earlier.clone(),
                then: then.clone(),
                files: changes.iter().map(path).collect(),
                since: BTreeSet::new(),
            }),
        });
        // From here on there is a way back.
        write_runs(&self.points.folder, &self.runs)?;

        let mut refused = BTreeMap::new();
        let mut rest = changes.as_slice();
        while !rest.is_empty() {
            let mut bytes = 0;
            let fits = rest.iter().take_while(|change| {
                bytes += size_of(change.then) + size_of(change.now);
                bytes <= BATCH
            });
            let (batch, others) = rest.split_at(fits.count().clamp(1, 1000));
            let answers = self.change(batch);
            for (at, change) in batch.iter().enumerate() {
                let answer = match &answers {
                    Ok(answers) => answers.get(at).cloned().unwrap_or(Some(String::new())),
                    // What is there now is looked at afterwards.
                    Err(_) => Some(String::new()),
                };
                refused.extend(answer.map(|why| (path(change), why)));
            }
            rest = others;
        }
        Ok((id, refused))
    }

    /// The size of each content of these changes.
    fn sizes(&self, changes: &[Changed<'_>]) -> Result<HashMap<String, u64>, String> {
        let input = ids(changes);
        let said = self.told(input, false, false, &["cat-file", "--batch-check"])?;
        let said = String::from_utf8_lossy(&said);
        let size = |line: &str| {
            let mut words = line.split(' ');
            let id = words.next()?.to_owned();
            words.next().filter(|kind| *kind == "blob")?;
            Some((id, words.next()?.parse().ok()?))
        };
        let sizes: Option<_> = said.lines().map(size).collect();
        sizes.ok_or_else(|| "담아 둔 파일 하나를 찾지 못했습니다".to_owned())
    }

    /// Changes some files, all of whose contents are in memory. Returns for each why it is not
    /// changed.
    fn change(&self, changes: &[Changed<'_>]) -> Result<Vec<Option<String>>, String> {
        // Each has its line and its end.
        let limit = 4 * BATCH + LISTING;
        let (code, said) = self.git(ids(changes), false, false, &["cat-file", "--batch"], limit)?;
        let mut contents: HashMap<String, Vec<u8>> = HashMap::new();
        let mut rest = &*said;
        while !rest.is_empty() {
            let (id, content, after) = content(rest)
                .filter(|_| code == 0)
                .ok_or_else(|| failed("cat-file"))?;
            contents.insert(id.to_owned(), content.to_vec());
            rest = after;
        }
        let content = |id: &str| contents.get(id).cloned().ok_or_else(|| failed("cat-file"));

        let mut answers: Vec<Option<String>> = Vec::new();
        let mut input = Vec::new();
        for change in changes {
            let there = self.points.at(change.path).symlink_metadata().ok();
            let mode = there.map(|there| there.mode() & 0o777);
            let runs = |mode: &str| mode == "100755";
            let expected: Option<State> = match (change.now, mode) {
                (None, _) => Some(None),
                (Some((bits, id)), Some(mode)) if runs(bits) == (mode & 0o100 != 0) => {
                    Some(Some((mode, content(id)?)))
                }
                _ => None,
            };
            let Some(expected) = expected else {
                answers.push(Some("changed".to_owned()));
                continue;
            };
            let new: State = match change.then {
                None => None,
                Some((bits, id)) => {
                    let mode = expected.as_ref().map_or(0o644, |(mode, _)| *mode);
                    let mode = match runs(bits) {
                        true => mode | ((mode & 0o444) >> 2),
                        false => mode & !0o111,
                    };
                    Some((mode, content(id)?))
                }
            };
            let path = std::str::from_utf8(change.path).map_err(failed)?;
            input.extend(encode_change(path, &expected, &new));
            answers.push(None);
        }
        let files = &self.points.files;
        let running = write_files(&files.work(), &files.developer_dir, &files.helper);
        let mut running = running.map_err(failed)?;
        // A program that ends early says so by the answers that are missing.
        if let Some(mut stdin) = running.stdin.take() {
            drop(stdin.write_all(&input));
        }
        let until = self.until.max(Instant::now() + Duration::from_mins(2));
        let (_, said) = collect(running, Vec::new(), LISTING, until).map_err(failed)?;
        let mut said = words(&said);
        for answer in answers.iter_mut().filter(|answer| answer.is_none()) {
            *answer = match said.next() {
                Some(b"+") => None,
                Some([b'!', why @ ..]) => Some(String::from_utf8_lossy(why).into_owned()),
                _ => Some(String::new()),
            };
        }
        Ok(answers)
    }

    /// Looks at what the files are now, notes it as the end of this run, and says what there is to
    /// tell the user. Without `answers` the process was stopped that changed them.
    fn tell(&mut self, run: u64, answers: Option<BTreeMap<String, String>>) -> Vec<String> {
        self.until = Instant::now() + Duration::from_mins(5);
        let taken = self.take();
        let mut lines = Vec::new();
        let states = taken.as_ref().map_err(Clone::clone);
        let states = states.and_then(|taken| self.states(run, &taken.point));
        let of = self.runs.runs.iter_mut().find(|found| found.id == run);
        let Some(of) = of else {
            return lines;
        };
        of.ended = Some(now());
        of.to = taken.as_ref().ok().map(|taken| taken.point.clone());
        let count = of.back.as_ref().map_or(0, |back| back.files.len());
        if let (Some(back), Ok(states)) = (&mut of.back, &states) {
            let since = states.iter().filter(|(_, state)| **state == SINCE);
            back.since = since.map(|(path, _)| path.clone()).collect();
        }
        let stopped = answers.is_none();
        let answers = answers.unwrap_or_default();
        let not: Vec<(String, String)> = match &states {
            Ok(states) => states
                .iter()
                .map(|(path, state)| {
                    let why = answers.get(path).map(|why| said(why));
                    (path.clone(), why.unwrap_or_else(|| (*state).to_owned()))
                })
                .collect(),
            Err(_) => answers
                .iter()
                .map(|(path, why)| (path.clone(), said(why)))
                .collect(),
        };
        let done = match (&states, stopped) {
            (Err(why), true) => {
                format!("파일을 되돌리다 멈췄고, 어디까지 되돌렸는지 확인하지 못했습니다: {why}")
            }
            (_, true) => format!(
                "파일을 되돌리다 멈췄습니다. {count}개 가운데 {}개를 되돌렸습니다",
                count - not.len()
            ),
            (_, false) => {
                let some = if not.is_empty() {
                    String::new()
                } else {
                    format!("{count}개 가운데 ")
                };
                format!("{some}파일 {}개를 되돌렸습니다", count - not.len())
            }
        };
        lines.push(format!("{done}\n{WAY_BACK}"));
        if !not.is_empty() {
            let mut line = format!("되돌리지 못한 파일 {}개:", not.len());
            for (path, why) in not.iter().take(20) {
                line.push_str(&format!("\n{} · {why}", Text::new(path).as_str()));
            }
            if not.len() > 20 {
                line.push_str(&format!("\n그 밖에 {}개", not.len() - 20));
            }
            lines.push(line);
        }
        let left = match stopped {
            // Also where git does not look.
            true => self.all_left(),
            false => taken.map(|taken| taken.left).unwrap_or_default(),
        };
        lines.extend(tell_left(&left));
        if let Err(why) = write_runs(&self.points.folder, &self.runs) {
            lines.push(why);
        }
        lines
    }

    /// The files of this run that are not as they were to be, and what they are.
    fn states(&self, run: u64, now: &Point) -> Result<BTreeMap<String, &'static str>, String> {
        let run = self
            .runs
            .runs
            .iter()
            .find(|found| found.id == run)
            .ok_or_else(gone)?;
        let (from, back) = run.from.as_ref().zip(run.back.as_ref()).ok_or_else(gone)?;
        let said = self.diffs(&[(&back.then, &now.tree), (&from.tree, &now.tree)])?;
        let diffs = points::read_diffs(&said).ok_or_else(|| failed("diff"))?;
        let mut diffs = diffs.into_iter().map(|changes| {
            let paths = changes.into_iter().map(|change| change.path);
            paths.collect::<BTreeSet<&[u8]>>()
        });
        let (from_then, from_before) = (
            diffs.next().unwrap_or_default(),
            diffs.next().unwrap_or_default(),
        );
        let state = |path: &String| {
            let name = path.as_bytes();
            let unknown = now.not_taken.contains(path);
            if !unknown && !from_then.contains(name) {
                return None;
            }
            Some((
                path.clone(),
                match (unknown, from_before.contains(name)) {
                    (true, _) => "어떤 상태인지 확인하지 못했습니다",
                    (_, false) => "되돌리기 전 그대로입니다",
                    (_, true) => SINCE,
                },
            ))
        };
        Ok(back.files.iter().filter_map(state).collect())
    }

    /// What a writer that was stopped has left, also among the files that git ignores.
    fn all_left(&self) -> Vec<String> {
        let pattern = format!(":(top,glob)**/{TEMPORARY}*");
        let told = self.told(
            Vec::new(),
            true,
            false,
            &["ls-files", "-z", "-o", "--", &pattern],
        );
        let told = told.unwrap_or_default();
        words(&told)
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect()
    }
}

/// What the names that git gave come to.
#[derive(Default)]
struct Sorted {
    /// Each with a NUL.
    gone: Vec<u8>,
    new: Vec<Vec<u8>>,
    /// Of the new ones.
    bytes: u64,
    not_taken: Vec<Vec<u8>>,
    left: Vec<String>,
}

impl Sorted {
    fn goes(&mut self, name: &[u8]) {
        self.gone.extend_from_slice(name);
        self.gone.push(0);
    }
}

/// The names of all contents in these changes, one a line.
fn ids(changes: &[Changed<'_>]) -> Vec<u8> {
    let blobs = changes.iter().flat_map(|change| [change.then, change.now]);
    let ids: BTreeSet<&str> = blobs.flatten().map(|(_, id)| id).collect();
    ids.iter()
        .flat_map(|id| [id.as_bytes(), b"\n"].concat())
        .collect()
}

/// One content as `git cat-file --batch` writes it, with its name, and what follows it.
fn content(said: &[u8]) -> Option<(&str, &[u8], &[u8])> {
    let end = said.iter().position(|byte| *byte == b'\n')?;
    let (line, rest) = said.split_at_checked(end)?;
    let [id, "blob", size] = std::str::from_utf8(line)
        .ok()?
        .split(' ')
        .collect::<Vec<_>>()[..]
    else {
        return None;
    };
    let (content, rest) = rest.get(1..)?.split_at_checked(size.parse().ok()?)?;
    Some((id, content, rest.strip_prefix(b"\n")?))
}

/// The words for what the writer said of one file.
fn said(why: &str) -> String {
    match why {
        "" => "결과를 확인하지 못했습니다".to_owned(),
        "changed" => "그 사이 바뀌어 그대로 두었습니다".to_owned(),
        "links" => "이름이 둘 이상인 파일(hard link)이라 건드리지 않았습니다".to_owned(),
        "big" => "너무 커서 건드리지 않았습니다".to_owned(),
        "kind" => "보통 파일이 아니라 건드리지 않았습니다".to_owned(),
        why => match (why.strip_prefix("left "), why.parse::<i32>()) {
            (Some(name), _) => format!(
                "그 사이 여러 번 바뀌었습니다. 빠진 내용은 같은 폴더의 {}에 있습니다",
                Text::new(name).as_str()
            ),
            (None, Ok(number)) => {
                format!(
                    "바꾸지 못했습니다: {}",
                    io::Error::from_raw_os_error(number)
                )
            }
            (None, Err(_)) => "바꾸지 못했습니다".to_owned(),
        },
    }
}

/// Whether the disk takes `A` for `a` in the name of the workspace or of a folder above it. If no
/// name tells, what is usual on this system.
fn ignores_case(workspace: &Path) -> bool {
    for path in workspace.ancestors() {
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            break;
        };
        let swapped: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        if swapped == name {
            continue;
        }
        let same = |path: &Path| path.symlink_metadata().ok().map(|it| (it.dev(), it.ino()));
        return same(&path.with_file_name(swapped)).is_some_and(|twin| Some(twin) == same(path));
    }
    cfg!(target_os = "macos")
}

/// What the files below take on the disk.
fn size(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let there = entry.metadata().ok()?;
            Some(if there.is_dir() {
                size(&entry.path())
            } else {
                there.blocks() * 512
            })
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(number: u64) -> ItemId {
        serde_json::from_value(number.into()).unwrap()
    }

    fn run(number: u64, session: &SessionId, message: u64) -> Run {
        Run {
            id: number,
            session: session.clone(),
            message: Some(id(message)),
            goes_on: false,
            from: Some(Point {
                tree: number.to_string(),
                not_taken: Vec::new(),
                closed: Vec::new(),
            }),
            to: None,
            began: number,
            ended: Some(number),
            why: None,
            back: None,
        }
    }

    #[test]
    fn cp21_tree_is_kept_with_an_index_that_has_another() {
        let file = std::env::temp_dir().join(format!("piecrust-index-{}", std::process::id()));
        let index = [&b"DIRC TREE 1 0\n"[..], &[0xab; 20], &[7; 20]].concat();
        fs::write(&file, index).unwrap();
        let of = |digits: &str| sum_with(&file, &digits.repeat(20));
        assert_eq!(of("ab"), Some(vec![7; 20]));
        // The end is no tree that the index names.
        assert_eq!([of("cd"), of("07"), of("zz")], [None, None, None]);
        fs::remove_file(file).unwrap();
    }

    /// It leads from one session to the other, so either of them needs it.
    #[test]
    fn cp21_way_back_goes_with_one_of_its_sessions() {
        let [here, gone, other] = [1, 2, 3].map(SessionId::new);
        let back = |number, session, earlier: &SessionId| Run {
            back: Some(Back {
                order: 0,
                earlier: earlier.clone(),
                then: String::new(),
                files: Vec::new(),
                since: BTreeSet::new(),
            }),
            ..run(number, session, 1)
        };
        let mut runs = Runs {
            runs: vec![
                run(1, &here, 1),
                run(2, &gone, 1),
                back(3, &here, &gone),
                back(4, &gone, &here),
                back(5, &gone, &other),
                back(6, &here, &gone),
            ],
            ..Runs::default()
        };
        let time = now();
        for run in &mut runs.runs {
            run.began = time;
        }
        runs.runs.last_mut().unwrap().began = time - 31 * 24 * 60 * 60 * 1000;
        runs.forget(|id| *id == here);
        let left = |runs: &Runs| runs.runs.iter().map(|run| run.id).collect::<Vec<_>>();
        assert_eq!((left(&runs), runs.spent), (vec![1, 3, 4], true));
        // For want of room only what is no way back goes.
        assert!(runs.forget_half() && !runs.forget_half());
        assert_eq!(left(&runs), [3, 4]);
    }

    /// Whoever gets the repository ready may come after the first prompt.
    #[test]
    fn cp21_first_prompt_is_taken_for_one_of_an_earlier_process() {
        let [own, running, dead] = [1, 2, 3].map(SessionId::new);
        let open = |number, session| Run {
            ended: None,
            ..run(number, session, 1)
        };
        let mut runs = Runs {
            runs: vec![
                open(1, &own),
                open(2, &running),
                open(3, &dead),
                open(10, &own),
            ],
            ..Runs::default()
        };
        runs.settle(&own, true, 10, |id| *id == running);
        let left = runs.runs.iter();
        let left: Vec<_> = left
            .map(|run| (run.id, run.message.is_some(), run.ended.is_none()))
            .collect();
        let expected = [
            (1, false, false),
            (2, true, true),
            (3, true, false),
            (10, true, true),
        ];
        assert_eq!(left, expected);
    }

    /// A message gets its id when the agent repeats it, so a run is noted with that id or an
    /// earlier one.
    #[test]
    fn cp21_message_shows_the_files_of_another_run() {
        let (own, earlier) = (SessionId::new(1), SessionId::new(2));
        let runs = Runs {
            // The session was branched before message 12 of the earlier one.
            runs: vec![
                run(1, &earlier, 1),
                run(2, &earlier, 6),
                run(3, &earlier, 12),
                run(5, &own, 20),
                // Another session in the same workspace.
                run(6, &SessionId::new(3), 13),
            ],
            ..Runs::default()
        };
        // 8 was sent into the run that 7 began, and the run of 14 was not noted.
        let messages = [2, 7, 8, 14, 20].map(id);
        let line = vec![(own, Some(id(20))), (earlier, Some(id(8)))];
        let found = |message| {
            let found = runs.find(&At::Message(id(message)), &messages, &line);
            found.ok().map(|(_, run)| run.id)
        };
        let cases = [
            (2, Some(1)),
            (7, Some(2)),
            (8, None),
            (14, None),
            (20, Some(5)),
        ];
        for (message, run) in cases {
            assert_eq!(found(message), run, "{message}");
        }
    }
}
