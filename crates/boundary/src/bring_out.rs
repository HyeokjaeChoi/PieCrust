//! Brings the commits of a session from its own git directory into the user's repository.
//!
//! Everything in the session's git directory was written by the program inside, its settings
//! too. So the git that reads it runs in a sandbox of its own, and only a bundle leaves that.
//! The host's git takes the bundle apart in an empty repository, with none of its settings from
//! anywhere that a sandbox writes, and looks at every object. What passes goes into the
//! user's repository as one pack. Then the user's branch moves, if that takes nothing away and
//! if no commit names a file that the sandbox closes. The files of the workspace are never
//! written: the session worked in them already, and what the user has there stays.
//!
//! Every step can be cut short. Before the branch moves, only the user's index leads to the new
//! objects, as staged changes. Until everything is out the session directory stays: what is needed
//! to go on lies in it, in `ro/`, which nothing inside can write. See [`Commits::left_in`].
//!
//! Both systems use this. They differ only in the sandbox around
//! `piecrust_sandbox::read_repository`.

mod changes;
mod git;
mod review;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, BufRead as _, BufReader, Seek as _, SeekFrom};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

pub(crate) use changes::{Names, Part, closed, closed_one, collect, partly};
use piecrust_policy::Policy;
use piecrust_policy::display::quoted;
use piecrust_policy::path::commit_touches_closed;
use piecrust_sandbox::{Reading, Work, read_repository};

use crate::commits::{Brought, Kept, Landed, NotBrought};
use crate::repository::{Answer, Host, beside, make, problem, write_whole};
use crate::steps::step;

/// The largest bundle that is taken, in bytes.
const BUNDLE_LIMIT: u64 = 2 << 30;
/// The whole step may take this long. A gigabyte takes 17 seconds on an M2 Pro. The user waits
/// for it when the session ends, and code inside can hold up a git that reads what it has
/// written.
const STEP_TIME: Duration = Duration::from_mins(2);
/// Entries of the session's git directory. git packs them before there are ten thousand.
const ENTRIES: usize = 1 << 20;
const LISTING_LIMIT: u64 = 1 << 20;
/// Branches that one session may bring, and entries of its stash.
const BRANCHES: usize = 64;
/// Where `git stash` puts things. Its entries get names of their own below it.
const STASH: &str = "refs/stash";

/// The session's git directory, in the session directory.
pub const PRIVATE: &str = "git";
/// What [`Commits::left_in`] reads: the repository, and what is out already. Then the empty
/// repository. Nothing inside can write in `ro`.
pub(crate) const RECORD: &str = "ro/commits";
const DONE: &str = "ro/brought";
const STAGING: &str = "ro/out";
/// The name of [`Session::last`] in [`DONE`]. No ref of a session is called so.
const LAST: &str = "last";
/// The name of [`Session::workspace`] in [`RECORD`].
const WORKSPACE: &str = "workspace";
/// The name of an entry of [`Session::denied`] in [`RECORD`].
const DENIED: &str = "denied";

/// The commits that one session makes. Every clone stands for the same ones.
#[derive(Debug, Clone)]
pub struct Commits(Arc<Mutex<Session>>);

#[derive(Debug)]
struct Session {
    host: Host,
    workspace: PathBuf,
    session_dir: PathBuf,
    /// The object stores of the host that the session's git directory borrows from.
    stores: Vec<PathBuf>,
    developer_dir: PathBuf,
    helper: PathBuf,
    /// What the policy denies in the workspace, relative to it.
    denied: Vec<String>,
    /// Every branch of the session with its commit, as the last look found them.
    seen: Vec<(String, String)>,
    /// Those that passed the checks and are not where they belong yet. Their objects are in
    /// the user's repository.
    waiting: Vec<(String, String)>,
    /// Those of them, by their commit, that add or change a file that the sandbox closes or that
    /// is a folder in the workspace.
    closed: BTreeMap<String, String>,
    /// The last commit of the session, or the one that it started from, that the user's branch
    /// has had. If the branch is behind it, the user took it off.
    last: Option<String>,
    told: BTreeMap<String, Brought>,
    /// The last commit of every branch each time that this process has brought it out, the
    /// newest last, but none that the user's repository had before.
    ///
    /// ponytail: grows by a line for each, some thousands in a long session.
    out: Vec<String>,
    /// Why the last call brought nothing out.
    stuck: Option<String>,
}

/// The empty repository, removed when it is no longer needed.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        // What stays behind goes with the session directory.
        drop(fs::remove_dir_all(&self.0));
    }
}

/// The names and commits in what `git show-ref` writes.
fn refs(listed: &str) -> Vec<(String, String)> {
    listed
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(commit, name)| (name.to_owned(), commit.to_owned()))
        .collect()
}

/// Opens a bundle at its pack. An empty line ends what comes before it.
fn pack_in(bundle: &Path) -> io::Result<File> {
    let mut bundle = BufReader::new(File::open(bundle)?);
    while bundle.skip_until(b'\n')? > 1 {}
    let pack = bundle.stream_position()?;
    let mut bundle = bundle.into_inner();
    bundle.seek(SeekFrom::Start(pack))?;
    Ok(bundle)
}

/// Refuses a git directory that holds anything but files and folders. git would open a named pipe
/// like a file and wait for somebody to write, and a link leads out of the directory, to a file
/// without an end for one. It makes neither itself. What a running session makes after this look
/// ends with the step, or with the memory that git may take.
fn only_files_in(git_dir: &Path) -> Result<(), String> {
    if !fs::symlink_metadata(git_dir).is_ok_and(|found| found.is_dir()) {
        return Err("세션의 git 디렉터리가 없습니다".to_owned());
    }
    let mut to_read = vec![git_dir.to_owned()];
    let mut entries = 0;
    while let Some(directory) = to_read.pop() {
        // Only names are read, and no link is followed. What cannot be read is git's matter.
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            entries += 1;
            if entries > ENTRIES {
                return Err("세션의 git 디렉터리에 파일이 너무 많습니다".to_owned());
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => to_read.push(entry.path()),
                Ok(kind) if !kind.is_file() => {
                    let name = quoted(&entry.file_name().to_string_lossy());
                    return Err(format!(
                        "세션의 git 디렉터리에 있는 {name}은 파일도 폴더도 아닙니다"
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The answer of a git command that has to succeed.
fn succeeded(answer: Result<Answer, String>) -> Result<String, NotBrought> {
    Ok(answer?.line().map_err(problem)?)
}

/// What the commits of one branch change that keeps them from the user's branch.
#[derive(Debug, Default, PartialEq, Eq)]
struct Found {
    /// The first commit with a new or changed link to another repository.
    link: Option<String>,
    /// The first file that the sandbox closes.
    closed: Option<String>,
}

impl Found {
    /// Reads what `git log --raw -c -z --format=%H` writes: the commit, and then of every change a
    /// colon for each parent, the mode in each parent and the new mode, and after that the path.
    /// `git diff-tree --raw -z` writes the changes alone, and those are `commit`'s.
    fn read<'a>(&mut self, raw: &'a [u8], mut commit: &'a str, closes: impl Fn(&Path) -> bool) {
        let mut fields = raw.split(|byte| *byte == 0);
        while let Some(field) = fields.next() {
            // Only a path may have any bytes.
            let field = str::from_utf8(field).unwrap_or_default();
            let field = field.trim_start_matches('\n');
            let modes = field.trim_start_matches(':');
            let parents = field.len() - modes.len();
            if parents == 0 {
                if !field.is_empty() {
                    commit = field;
                }
                continue;
            }
            let path = fields.next().unwrap_or_default();
            match modes.split(' ').nth(parents) {
                // It is not in the commit any more.
                Some("000000") => continue,
                Some("160000") => {
                    self.link.get_or_insert_with(|| commit.to_owned());
                }
                _ => {}
            }
            let path = Path::new(OsStr::from_bytes(path));
            if self.closed.is_none() && closes(path) {
                self.closed = Some(path.display().to_string());
            }
        }
    }
}

/// What the policy denies in the workspace, relative to it.
pub(crate) fn denied_in(workspace: &Path, policy: &Policy) -> Vec<String> {
    let paths = policy.denied_paths().iter().map(ToString::to_string);
    let below = |path: String| {
        let below = Path::new(&path).strip_prefix(workspace).ok()?;
        Some(below.to_str()?.to_owned())
    };
    paths.filter_map(below).collect()
}

impl Commits {
    /// For a session that is about to start. `session_dir` is resolved and holds the git
    /// directory [`PRIVATE`] that `host` made, and `ro`. The record that a later start needs if
    /// this process dies is written now. `workspace` is resolved, and `policy` is the one that its
    /// sandbox gets.
    pub fn new(
        host: Host,
        workspace: &Path,
        policy: &Policy,
        session_dir: &Path,
        stores: Vec<PathBuf>,
        developer_dir: &Path,
        helper: &Path,
    ) -> Result<Self, String> {
        let mut record = Vec::new();
        let mut add = |name: &str, value: &[u8]| {
            record.extend([name.as_bytes(), b"=", value, b"\0"].concat());
        };
        for (name, value) in host.fields() {
            add(name, &value);
        }
        add(WORKSPACE, workspace.as_os_str().as_bytes());
        for store in &stores {
            add("store", store.as_os_str().as_bytes());
        }
        let denied = denied_in(workspace, policy);
        for path in &denied {
            add(DENIED, path.as_bytes());
        }
        write_whole(&session_dir.join(RECORD), &record)?;
        Ok(Self::with(
            host,
            workspace,
            session_dir,
            stores,
            denied,
            developer_dir,
            helper,
        ))
    }

    fn with(
        host: Host,
        workspace: &Path,
        session_dir: &Path,
        stores: Vec<PathBuf>,
        denied: Vec<String>,
        developer_dir: &Path,
        helper: &Path,
    ) -> Self {
        // The session starts with these, so they are nothing new.
        let names = [Some("HEAD".to_owned()), host.branch.clone()];
        let seen = names
            .into_iter()
            .flatten()
            .filter_map(|name| Some((name, host.start.clone()?)))
            .collect();
        Self(Arc::new(Mutex::new(Session {
            last: host.start.clone(),
            host,
            workspace: workspace.to_owned(),
            session_dir: session_dir.to_owned(),
            stores,
            developer_dir: developer_dir.to_owned(),
            helper: helper.to_owned(),
            denied,
            seen,
            waiting: Vec::new(),
            closed: BTreeMap::new(),
            told: BTreeMap::new(),
            out: Vec::new(),
            stuck: None,
        })))
    }

    /// The commits of a session whose process is gone, from the directory that it left. `None`
    /// if it had no git. Remove the directory only after [`bring_all_out`](Self::bring_all_out)
    /// has succeeded, and never while the process still runs.
    pub fn left_in(
        session_dir: &Path,
        developer_dir: &Path,
        helper: &Path,
    ) -> Result<Option<Self>, NotBrought> {
        let record = match fs::read(session_dir.join(RECORD)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            read => read.map_err(|error| error.to_string())?,
        };
        let fields: Vec<(&[u8], &[u8])> = record
            .split(|byte| *byte == 0)
            .filter_map(|field| {
                let end = field.iter().position(|byte| *byte == b'=')?;
                Some((field.get(..end)?, field.get(end + 1..)?))
            })
            .collect();
        let all = |name: &str| {
            let named = fields.iter().filter(|(key, _)| *key == name.as_bytes());
            named.map(|(_, value)| value.to_vec()).collect::<Vec<_>>()
        };
        let not_understood = || "세션의 기록을 읽을 수 없습니다".to_owned();
        let host =
            Host::from_fields(developer_dir, |name| all(name).pop()).ok_or_else(not_understood)?;
        let workspace = all(WORKSPACE).pop().ok_or_else(not_understood)?;
        let workspace = Path::new(OsStr::from_bytes(&workspace));
        let stores = all("store")
            .into_iter()
            .map(|store| PathBuf::from(std::ffi::OsString::from_vec(store)))
            .collect();
        let session_dir = fs::canonicalize(session_dir).map_err(|error| error.to_string())?;
        let denied = all(DENIED).into_iter().map(String::from_utf8);
        let denied = denied
            .collect::<Result<_, _>>()
            .map_err(|_| not_understood())?;
        let left = Self::with(
            host,
            workspace,
            &session_dir,
            stores,
            denied,
            developer_dir,
            helper,
        );
        // Without it everything counts as new, also what the user has thrown away since.
        if let Ok(done) = fs::read_to_string(session_dir.join(DONE))
            && let Ok(mut session) = left.0.lock()
        {
            let (mut last, seen): (Vec<_>, Vec<_>) =
                refs(&done).into_iter().partition(|(name, _)| name == LAST);
            session.seen = seen;
            session.last = last.pop().map(|(_, commit)| commit);
        }
        Ok(Some(left))
    }

    /// Brings every new commit into the user's repository and says where each branch went, if
    /// that is not what the last call said. Call it as often as you like, also while the
    /// session runs: at the end of a turn, before a push is shown to the user, and after
    /// everything inside is dead. It blocks, for some 50 ms if nothing is new.
    ///
    /// Tags and the commits inside a submodule stay behind, and so does the stash: see
    /// [`bring_all_out`](Self::bring_all_out).
    pub fn bring_out(&self) -> Result<Vec<Brought>, NotBrought> {
        self.bring(false, STEP_TIME)
    }

    /// The same, for the last time: after everything inside is dead, and for a session whose
    /// process is gone. It also brings what the session has put aside with `git stash`. Both
    /// work on the same files, so that may be the only copy of changes that the user made.
    pub fn bring_all_out(&self) -> Result<Vec<Brought>, NotBrought> {
        self.bring(true, STEP_TIME)
    }

    /// The same, for a start that finds what a dead session has left and that the user waits for.
    pub fn bring_all_out_within(&self, patience: Duration) -> Result<Vec<Brought>, NotBrought> {
        self.bring(true, patience)
    }

    /// How many commits, and entries of the stash, [`bring_all_out`](Self::bring_all_out) has not
    /// brought out yet, for a session whose process is gone. What the user has thrown away since
    /// is not among them. The count comes from files that code inside has written.
    pub(crate) fn nowhere_else(&self, until: Instant) -> Result<u32, NotBrought> {
        let broken = |_| NotBrought::Failed("앞선 시도가 도중에 끊겼습니다".to_owned());
        let mut session = self.0.lock().map_err(broken)?;
        session.host.until = until;
        session.nowhere_else()
    }

    /// Whether the user's repository has this commit, so that `git show` finds it there. It blocks
    /// for as long as git takes.
    pub fn has(&self, commit: &str) -> bool {
        self.0.lock().is_ok_and(|mut session| {
            session.host.until = Instant::now() + STEP_TIME;
            session
                .host
                .commit(commit)
                .is_ok_and(|found| found.is_some())
        })
    }

    /// The file with what the user keeps out of this repository alone.
    pub(crate) fn excludes(&self) -> PathBuf {
        let session = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        session.host.excludes()
    }

    /// The commit at which the session was opened. None in a repository without one.
    pub fn began(&self) -> Option<String> {
        let session = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        session.host.start.clone()
    }

    /// Of the git that reads the session's repository.
    pub fn git_version(&self) -> String {
        let session = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        session.host.version.clone()
    }

    /// The git directory of the user that the commits belong to.
    pub fn repository(&self) -> PathBuf {
        let session = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        session.host.git_dir.clone()
    }

    fn bring(&self, all: bool, patience: Duration) -> Result<Vec<Brought>, NotBrought> {
        let _step = step("commits out");
        let broken = |_| NotBrought::Failed("앞선 시도가 도중에 끊겼습니다".to_owned());
        let mut session = self.0.lock().map_err(broken)?;
        session.host.until = Instant::now() + patience;
        let brought = session.bring_out(all);
        session.stuck = brought.as_ref().err().map(ToString::to_string);
        if brought.is_err() {
            // The next look takes these again: what came in may be gone from the user's
            // repository by then. What is out stays out, also if the user did not want it.
            let Session { seen, waiting, .. } = &mut *session;
            seen.retain(|pair| !waiting.contains(pair));
        } else if all {
            // Nothing is nowhere else now. The removal of the directory may be cut short, and
            // what is left of it then is no session with commits.
            match fs::remove_file(session.session_dir.join(RECORD)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(error.to_string().into());
                }
                _ => {}
            }
        }
        brought
    }
}

impl Session {
    fn bring_out(&mut self, all: bool) -> Result<Vec<Brought>, NotBrought> {
        let stash = || if all { self.stash() } else { Ok(Vec::new()) };
        let (stash, listed) = beside(stash, || self.list());
        let (mut listed, stash) = (listed?, stash?);
        listed.extend(stash.iter().cloned());
        if listed != self.seen {
            // ponytail: takes all commits of the session again each time, not only the new
            // ones. Name what the host has as well if sessions grow to hundreds of megabytes.
            let mut checked = self.import(&stash)?;
            // What was brought before may be gone since because the user did not want it.
            checked.retain(|new| !self.seen.contains(new) || self.waiting.contains(new));
            self.waiting = checked;
            self.seen = listed;
        }
        let mut news = Vec::new();
        for (branch, commit) in self.waiting.clone() {
            let Some(landed) = self.land(&branch, &commit)? else {
                self.waiting.retain(|(waiting, _)| *waiting != branch);
                continue;
            };
            // The user's own is tried again: everything may change on their side.
            if landed == Landed::Moved || self.host.branch.as_ref() != Some(&branch) {
                self.waiting.retain(|(waiting, _)| *waiting != branch);
            }
            let brought = Brought {
                branch: branch.clone(),
                commit,
                landed,
            };
            if self.told.get(&branch) != Some(&brought) {
                news.push(brought.clone());
                self.told.insert(branch, brought);
            }
        }
        // For a start after a crash.
        let done = self.seen.iter().filter(|pair| !self.waiting.contains(pair));
        let done: String = done
            .map(|(name, commit)| (&**name, commit))
            .chain(self.last.iter().map(|commit| (LAST, commit)))
            .map(|(name, commit)| format!("{commit} {name}\n"))
            .collect();
        write_whole(&self.session_dir.join(DONE), done.as_bytes())?;
        Ok(news)
    }

    fn nowhere_else(&self) -> Result<u32, NotBrought> {
        let listed = self.list()?;
        let stash = self.stash()?;
        let mut out: Vec<String> = self.seen.iter().map(|(_, seen)| seen.clone()).collect();
        out.extend(self.host.start.clone());
        for (name, _) in listed.iter().chain(&stash) {
            // What stays below a name of its own is tried again, and not among those above.
            out.extend(self.host.commit(&self.reference(name))?);
        }
        let aside = stash.iter().filter(|(_, commit)| !out.contains(commit));
        let known: Vec<String> = out.iter().map(|commit| format!("^{commit}")).collect();
        // The session may have rewritten a commit that is out, and removed the old one.
        let mut asked = vec!["rev-list", "--count", "--ignore-missing"];
        asked.extend(["--exclude=refs/[!h]*", "--all"]);
        asked.extend(known.iter().map(String::as_str));
        asked.push("--");
        let git_dir = self.session_dir.join(PRIVATE);
        let (code, counted) = self.confined(&git_dir, None, &asked, Vec::new(), LISTING_LIMIT)?;
        let counted = String::from_utf8_lossy(&counted).trim().parse::<u32>();
        match (code, counted, u32::try_from(aside.count())) {
            (0, Ok(commits), Ok(aside)) => Ok(commits.saturating_add(aside)),
            _ => Err(problem("세션의 커밋을 셀 수 없습니다").into()),
        }
    }

    /// Every branch of the session's git directory and its HEAD.
    fn list(&self) -> Result<Vec<(String, String)>, NotBrought> {
        only_files_in(&self.session_dir.join(PRIVATE))?;
        // Since 2.46 it is also called `--branches`.
        let asked = ["show-ref", "--head", "--heads"];
        let git_dir = self.session_dir.join(PRIVATE);
        let (code, listed) = self.confined(&git_dir, None, &asked, Vec::new(), LISTING_LIMIT)?;
        // 1: there is no commit yet.
        if code > 1 {
            return Err(problem("세션의 ref를 읽을 수 없습니다").into());
        }
        Ok(refs(&String::from_utf8_lossy(&listed)))
    }

    /// Every entry of the session's stash, the newest first.
    fn stash(&self) -> Result<Vec<(String, String)>, NotBrought> {
        only_files_in(&self.session_dir.join(PRIVATE))?;
        let there = ["for-each-ref", "--format=%(objectname)", STASH];
        let entries = ["rev-list", "--walk-reflogs", STASH, "--"];
        let (found, newest) = self.confined(
            &self.session_dir.join(PRIVATE),
            None,
            &there,
            Vec::new(),
            LISTING_LIMIT,
        )?;
        if found == 0 && newest.is_empty() {
            return Ok(Vec::new());
        }
        let (read, listed) = self.confined(
            &self.session_dir.join(PRIVATE),
            None,
            &entries,
            Vec::new(),
            LISTING_LIMIT,
        )?;
        let listed = String::from_utf8_lossy(&listed);
        let is_id = |line: &str| line.bytes().all(|byte| byte.is_ascii_hexdigit());
        // The directory is removed after this, so what cannot be read may not count as nothing.
        if (found, read) != (0, 0) || listed.is_empty() || !listed.lines().all(is_id) {
            return Err(problem("세션의 stash를 읽을 수 없습니다").into());
        }
        let entries = listed.lines().enumerate();
        Ok(entries
            .map(|(index, commit)| (format!("{STASH}/{index}"), commit.to_owned()))
            .collect())
    }

    /// Brings the objects of all new commits into the user's repository, where nothing leads to
    /// them yet. Returns each branch with its last commit, and these entries of the stash.
    fn import(&mut self, stash: &[(String, String)]) -> Result<Vec<(String, String)>, NotBrought> {
        let staging = Staging(self.session_dir.join(STAGING));
        // Left by a call that was cut short.
        match fs::remove_dir_all(&staging.0) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(error.to_string().into());
            }
            _ => {}
        }
        make(&staging.0)?;
        if !self.bundle(&staging.0.join("in.bundle"), stash)? {
            return Ok(Vec::new());
        }
        let (checked, closed) = self.check(&staging.0, stash)?;
        self.closed = closed;
        for (_, commit) in &checked {
            // The session can give a name to any commit that is in the user's objects.
            if !self.out.contains(commit) && self.host.commit(commit)?.is_none() {
                self.out.push(commit.clone());
            }
        }
        let packs = staging.0.join("repo/objects/pack");
        for entry in fs::read_dir(packs).map_err(|error| error.to_string())? {
            let pack = entry.map_err(|error| error.to_string())?.path();
            if pack.extension().is_some_and(|kind| kind == "pack") {
                let pack = File::open(pack).map_err(|error| error.to_string())?;
                succeeded(self.host.run_with(&["index-pack", "--stdin"], pack.into()))?;
            }
        }
        for (branch, commit) in &checked {
            if self.host.commit(commit)?.as_ref() != Some(commit) {
                return Err(format!("{}의 마지막 커밋이 오지 않았습니다", quoted(branch)).into());
            }
        }
        Ok(checked)
    }

    /// Where the commits of this branch are kept in the user's repository.
    fn reference(&self, branch: &str) -> String {
        let name = branch.strip_prefix("refs/").unwrap_or(branch);
        let session = self.session_dir.file_name().unwrap_or_default();
        format!("refs/piecrust/{}/{name}", session.display())
    }

    /// Writes the new commits of all branches and of the stash into a file. `false` if there
    /// are none.
    fn bundle(&self, file: &Path, stash: &[(String, String)]) -> Result<bool, NotBrought> {
        // Branches and HEAD, whether or not HEAD is on one.
        let mut which = vec!["--exclude=refs/[!h]*", "--all"];
        // A bundle has to name a ref, and only the newest entry has one.
        which.extend(stash.first().map(|_| STASH));
        which.extend(stash.iter().map(|(_, commit)| commit.as_str()));
        let known = self.host.start.as_ref().map(|start| format!("^{start}"));
        which.extend(known.as_deref());
        // Without it git asks whether the commit is the name of a file, and it may not ask that.
        which.push("--");

        // This git reads every commit and folder that the bundle is to hold, and may not take more
        // than some memory for it. The one that packs them is started by a git, so no limit is on
        // it: it gets nothing that this one could not read, and settings for the files.
        let mut count = vec!["rev-list", "--count", "--objects"];
        count.extend(&which);
        let (code, count) = self.confined(
            &self.session_dir.join(PRIVATE),
            None,
            &count,
            Vec::new(),
            LISTING_LIMIT,
        )?;
        if code != 0 {
            return Err(problem("세션의 커밋을 읽을 수 없습니다").into());
        }
        if count == b"0\n" {
            return Ok(false);
        }
        let mut all = vec!["-c", "core.bigFileThreshold=16m"];
        all.extend(["-c", "pack.windowMemory=64m", "-c", "pack.threads=4"]);
        all.extend(["bundle", "create", "--quiet", "-"]);
        all.extend(&which);
        let sink = File::create_new(file).map_err(|error| error.to_string())?;
        match self.confined(
            &self.session_dir.join(PRIVATE),
            None,
            &all,
            sink,
            BUNDLE_LIMIT,
        )? {
            (0, _) => Ok(true),
            _ => Err(problem("세션의 커밋을 묶을 수 없습니다").into()),
        }
    }

    /// Runs git on a git directory, in a sandbox that holds nothing else but the workspace if it
    /// is to see that, and collects its exit code and its answer. What it says about a problem is
    /// not repeated: the program inside can choose the words.
    fn confined<S: io::Write + Send + 'static>(
        &self,
        git_dir: &Path,
        work: Option<Work<'_>>,
        arguments: &[&str],
        sink: S,
        limit: u64,
    ) -> Result<(i32, S), String> {
        self.confined_with(Vec::new(), git_dir, work, arguments, sink, limit)
    }

    /// The same for a git that reads its stdin.
    fn confined_with<S: io::Write + Send + 'static>(
        &self,
        input: Vec<u8>,
        git_dir: &Path,
        work: Option<Work<'_>>,
        arguments: &[&str],
        sink: S,
        limit: u64,
    ) -> Result<(i32, S), String> {
        let reading = Reading {
            git_dir,
            work,
            stores: &self.stores,
            developer_dir: &self.developer_dir,
            helper: &self.helper,
        };
        let _step = step("a git in a sandbox");
        let mut running = read_repository(&reading, arguments).map_err(problem)?;
        if let Some(mut stdin) = running.stdin.take().filter(|_| !input.is_empty()) {
            // git answers before it has read everything. This ends when git does.
            let write = move || drop(io::Write::write_all(&mut stdin, &input));
            thread::Builder::new().spawn(write).map_err(problem)?;
        }
        collect(running, sink, limit, self.host.until).map_err(problem)
    }

    /// Unpacks the bundle in an empty repository and judges what is in it. Returns each branch
    /// with its last commit, and the entries of the stash, and then [`closed`](Session::closed).
    #[expect(clippy::type_complexity, reason = "one caller takes it apart at once")]
    fn check(
        &self,
        staging: &Path,
        stash: &[(String, String)],
    ) -> Result<(Vec<(String, String)>, BTreeMap<String, String>), NotBrought> {
        let repo = staging.join("repo");
        self.host.empty(&repo)?;
        // What git says here may hold words that the program inside has chosen.
        let run = |arguments: &[&str], input: Stdio| -> Result<String, NotBrought> {
            let answer = self.host.run_elsewhere(staging, &repo, arguments, input)?;
            let refused = "커밋이 검사를 통과하지 못했습니다. 안에서 `git fsck`를 돌리면 까닭을 알 수 있습니다";
            Ok(answer.line().map_err(|_| problem(refused))?)
        };

        let listed = run(&["bundle", "list-heads", "in.bundle"], Stdio::null())?;
        let mut checked: Vec<(String, String)> = Vec::new();
        let mut detached = None;
        for line in listed.lines() {
            match line.split_once(' ') {
                Some((commit, "HEAD")) => detached = Some(commit),
                Some((commit, name)) if name.starts_with("refs/heads/") => {
                    checked.push((name.to_owned(), commit.to_owned()));
                }
                // The other names that the filter lets through are of no use to the user.
                _ => {}
            }
        }
        // The user's own first, so that no other can hold it up.
        checked.sort_by_key(|(name, _)| self.host.branch.as_ref() != Some(name));
        if let Some(commit) = detached
            && !checked.iter().any(|(_, of_branch)| of_branch == commit)
        {
            checked.push(("HEAD".to_owned(), commit.to_owned()));
        }
        checked.extend_from_slice(stash);
        if checked.len() > BRANCHES {
            let problem = format!("세션이 만든 브랜치와 stash가 {BRANCHES}개를 넘었습니다");
            return Err(problem.into());
        }
        if checked.is_empty() {
            return Ok((Vec::new(), BTreeMap::new()));
        }
        // What `git fetch` does with a bundle. But before 2.46 that forgets to look at every
        // object, also if `fetch.fsckObjects` tells it to.
        let pack = pack_in(&staging.join("in.bundle")).map_err(|error| error.to_string())?;
        let unpack = ["index-pack", "--stdin", "--fix-thin", "--strict"];
        run(&unpack, pack.into())?;
        for (name, commit) in &checked {
            let is_name = ["check-ref-format", "--allow-onelevel", name];
            run(&is_name, Stdio::null())?;
            if run(&["cat-file", "-t", commit], Stdio::null())? != "commit" {
                return Err(format!("{}은 커밋이 아닙니다", quoted(name)).into());
            }
        }
        let known = self.host.start.as_ref().map(|start| format!("^{start}"));
        // Nothing that they lead to may be missing.
        let mut whole = vec!["rev-list", "--objects", "--quiet"];
        whole.extend(checked.iter().map(|(_, commit)| &**commit));
        whole.extend(known.as_deref());
        whole.push("--");
        run(&whole, Stdio::null())?;
        // What the user's branch has had is the user's, also if a closed file is in it.
        let base = match &self.last {
            Some(last) if self.host.commit(last)?.is_some() => Some(last),
            _ => self.host.start.as_ref(),
        };
        let base_known = base.map(|base| format!("^{base}"));
        let empty = ["hash-object", "-t", "tree", "--stdin"];
        let base = base.map_or_else(|| run(&empty, Stdio::null()), |base| Ok(base.clone()))?;
        let closes = |path: &Path| commit_touches_closed(&path.to_string_lossy(), &self.denied);
        // git would put the file there, and take away what the folder has now.
        let is_folder = |path: &Path| {
            let there = self.workspace.join(path).symlink_metadata();
            there.is_ok_and(|there| there.is_dir())
        };
        let read = |arguments: &[&str]| -> Result<Vec<u8>, NotBrought> {
            let input = Stdio::null();
            let answer = self.host.run_elsewhere(staging, &repo, arguments, input)?;
            match answer.code {
                Some(0) => Ok(answer.stdout),
                _ => Err(problem("커밋의 변경을 읽을 수 없습니다").into()),
            }
        };
        let mut closed = BTreeMap::new();
        for (_, commit) in &checked {
            let mut found = Found::default();
            let raw = ["--raw", "-z", "--no-renames", "--no-abbrev"];
            let mut log = vec!["log", "-c", "--format=%H", commit];
            log.extend(raw);
            log.extend(
                [&known, &base_known]
                    .into_iter()
                    .flatten()
                    .map(|not| &**not),
            );
            log.push("--");
            found.read(&read(&log)?, commit, closes);
            // Of a merge the log lists only what differs from every parent, so a merge can bring
            // an old state back without a word there.
            let mut whole = vec!["diff-tree", "-r"];
            whole.extend(raw);
            whole.extend([&*base, commit, "--"]);
            let whole = read(&whole)?;
            found.read(&whole, commit, |path| closes(path) || is_folder(path));
            if let Some(link) = found.link {
                return Err(NotBrought::SubmoduleLink(link));
            }
            closed.extend(found.closed.map(|path| (commit.clone(), path)));
        }
        Ok((checked, closed))
    }

    /// Moves the user's branch, or keeps the commit under a name of its own. `None` if the
    /// user's branch has it.
    fn land(&mut self, branch: &str, commit: &str) -> Result<Option<Landed>, NotBrought> {
        let reference = self.reference(branch);
        let own = self.host.branch.as_deref() == Some(branch);
        let now = if own { self.host.commit(branch)? } else { None };
        let has_it = match &now {
            Some(now) => self.is_ancestor(commit, now)?,
            None => false,
        };
        let closed = self.closed.get(commit);
        let because = match own {
            _ if has_it => None,
            _ if let Some(path) = closed => Some(Kept::ClosedFile(path.clone())),
            true => self.advance(branch, now.as_deref(), commit)?,
            false if branch.starts_with(STASH) => Some(Kept::Stash),
            false => Some(Kept::AnotherBranch),
        };
        let kept = self.host.commit(&reference)?;
        if let Some(because) = because {
            if kept.as_deref() != Some(commit) {
                succeeded(self.host.run(&["update-ref", &reference, commit]))?;
            }
            return Ok(Some(Landed::Kept { reference, because }));
        }
        // The branch leads to them now.
        if let Some(kept) = kept {
            succeeded(self.host.run(&["update-ref", "-d", &reference, &kept]))?;
        }
        // The session may have gone back to a commit before the last one that the branch has had.
        let behind = match &self.last {
            Some(last) if has_it => self.is_ancestor(commit, last)?,
            _ => false,
        };
        if !behind {
            self.last = Some(commit.to_owned());
        }
        Ok((!has_it).then_some(Landed::Moved))
    }

    fn is_ancestor(&self, older: &str, newer: &str) -> Result<bool, NotBrought> {
        let answer = self
            .host
            .run(&["merge-base", "--is-ancestor", older, newer])?;
        match answer.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(problem(answer.said).into()),
        }
    }

    /// Moves the user's branch forward from `now`, or says why it stays. The commit is in the
    /// repository.
    fn advance(
        &self,
        branch: &str,
        now: Option<&str>,
        commit: &str,
    ) -> Result<Option<Kept>, NotBrought> {
        let run = |arguments: &[&str]| self.host.run(arguments);
        let checked_out = || -> Result<bool, String> {
            let head = run(&["symbolic-ref", "--quiet", "HEAD"])?;
            Ok(head.line().ok().as_deref() == Some(branch))
        };
        if !checked_out()? {
            return Ok(Some(Kept::CheckedOutAnother));
        }
        let worktrees = succeeded(run(&["worktree", "list", "--porcelain"]))?;
        let holds = format!("branch {branch}");
        if worktrees.lines().filter(|line| *line == holds).count() > 1 {
            return Ok(Some(Kept::OtherWorktree));
        }

        // Forward from there would bring back what the user took off.
        let moved_back = match (now, self.last.as_deref()) {
            (Some(now), Some(last)) => now != last && self.is_ancestor(now, last)?,
            (None, last) => last.is_some(),
            (Some(_), None) => false,
        };
        if moved_back {
            return Ok(Some(Kept::MovedBack));
        }

        match now {
            Some(now) if self.is_ancestor(now, commit)? => {}
            Some(now) if self.last.as_deref() == Some(now) => return Ok(Some(Kept::NotAhead)),
            Some(_) => return Ok(Some(Kept::MovedMeanwhile)),
            // The first commits of a new repository.
            None if succeeded(run(&["ls-files"]))?.is_empty() => {}
            None => return Ok(Some(Kept::Staged)),
        }
        // From here on no other git can move the branch or go to another one, so the index fits
        // it when it moves.
        let none = "0".repeat(commit.len());
        let Some(held) = (self.host).hold(branch, commit, now.unwrap_or(&none))? else {
            return Ok(Some(match self.host.commit(branch)?.as_deref() == now {
                true => Kept::Locked,
                false => Kept::MovedMeanwhile,
            }));
        };
        if !checked_out()? {
            return Ok(Some(Kept::CheckedOutAnother));
        }
        // The index goes first. If this is cut short in between, `git status` shows the new
        // commits as staged changes, and not as staged removals of them.
        let read = match now {
            // Keeps what is staged and fails if the commits touch it. `-i` leaves the files of
            // the workspace out of it.
            Some(now) => run(&["read-tree", "-i", "-m", now, commit])?,
            None => run(&["read-tree", commit])?,
        };
        if let Err(said) = read.line() {
            // The whole path: a file in a commit may be called so too.
            let lock = self.host.git_dir.join("index.lock");
            let lock = quoted(&lock.to_string_lossy());
            return Ok(Some(match said.contains(lock.trim_matches('"')) {
                true => Kept::Locked,
                false => Kept::Staged,
            }));
        }
        held.moves()?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::{Found, commit_touches_closed};

    fn found(raw: &str) -> Found {
        let mut found = Found::default();
        let denied = ["keys".to_owned()];
        found.read(raw.as_bytes(), "tip", |path| {
            commit_touches_closed(&path.to_string_lossy(), &denied)
        });
        found
    }

    #[test]
    fn cp04_submodule_link_in_a_merge_is_overlooked() {
        let log = "aaaa\0\n:000000 100644 0000 1111 A\0file\0bbbb\0\0\
                   ::100644 100644 160000 1111 2222 3333 MM\0evil\0cccc\0";
        assert_eq!(found(log).link.as_deref(), Some("bbbb"));
        let alone = ":000000 160000 0000 1111 A\0evil\0";
        assert_eq!(found(alone).link.as_deref(), Some("tip"));
        // The twins: a link that is removed, and files whose names look like a change.
        let twins = "aaaa\0\n:160000 000000 1111 0000 D\0gone\0\
                     :100644 100644 1 2 M\0:000000 160000 1 2 A\0:100644 100644 1 2 M\0\n\0";
        assert_eq!(found(twins), Found::default());
    }

    #[test]
    fn cp04_closed_file_in_a_merge_is_overlooked() {
        let log = "aaaa\0\n:000000 100644 0000 1111 A\0file\0bbbb\0\0\
                   ::100644 000000 100644 1111 0000 3333 MA\0a/.env\0";
        assert_eq!(found(log).closed.as_deref(), Some("a/.env"));
        let odd = ":100644 100644 1 2 M\0:000000\0:000000 120000 0 1 A\0keys\0";
        assert_eq!(found(odd).closed.as_deref(), Some("keys"));
        // The twin: the session may take one out of the repository. That leaves the file alone.
        let twin = "aaaa\0\n:100644 000000 1111 0000 D\0.env\0:000000 100644 0 1 A\0\n.env\n\0";
        assert_eq!(found(twin), Found::default());
    }
}
