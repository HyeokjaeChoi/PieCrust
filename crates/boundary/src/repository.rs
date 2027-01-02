//! The user's repository as the host's git describes it, and the git directory of a session
//! that starts where the user's is.
//!
//! The session's git directory borrows the host's objects and starts at the host's HEAD. It
//! holds none of the host's settings but how files lie on this disk, none of its hooks, staged
//! changes or other refs. That hides nothing: whatever is in the host's objects can be read
//! inside, so also what was staged or stashed, and other branches. The program inside may do with
//! the directory what it likes, so git runs on it outside a sandbox only here, before that program
//! starts.
//!
//! Both systems use this. What differs is the path under which the host's objects are seen
//! inside, which [`alternates`] knows.

use std::ffi::OsStr;
use std::fmt::Display;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use piecrust_policy::Policy;
use piecrust_policy::display::quoted;
use piecrust_policy::path::commit_touches_closed;

use crate::commits::WithoutGit;
use crate::start::alternates;
use crate::steps::step;

/// The longest file of a git directory that is read whole, in bytes: `shallow`, `alternates`.
pub(crate) const SMALL: u64 = 16 << 20;
/// How long asking about a repository and making the session's may take. Both take a second at
/// most, also for large ones. A start waits 30 seconds, and this says better what is wrong.
const START_TIME: Duration = Duration::from_secs(20);
/// The listing of an index with some millions of files.
const ANSWER_LIMIT: u64 = 512 << 20;
/// Object stores that borrow from one another. git follows five levels.
const STORES: usize = 64;
/// For every run. The command line wins over every file, so the repository's own settings, or
/// a file in the workspace that they include, cannot name a program for these.
const SETTINGS: [&str; 4] = [
    "core.hooksPath=/dev/null",
    // Older versions take every word for the name of a program.
    "core.fsmonitor=",
    "gc.auto=0",
    "maintenance.auto=false",
];

/// The repository of a workspace.
#[derive(Debug)]
pub struct Host {
    program: PathBuf,
    /// The repository's own directory, or a linked worktree's.
    pub(crate) git_dir: PathBuf,
    /// Where objects and refs are.
    common: PathBuf,
    /// Tells this directory from one that takes its place.
    inode: u64,
    /// Of git, without the words before it.
    pub(crate) version: String,
    /// `sha1` or `sha256`.
    pub(crate) format: String,
    /// The full name of the checked-out branch.
    pub(crate) branch: Option<String>,
    /// The commit at HEAD, if there is one yet.
    pub(crate) start: Option<String>,
    /// When the step that is going on has to be over. Every git that runs then ends.
    pub(crate) until: Instant,
}

/// Why a repository cannot be used as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unusable {
    /// The session starts without git, and the user is told why.
    Without(WithoutGit),
    /// No session starts. Holds what is wrong with the repository.
    Broken(String),
}

impl From<String> for Unusable {
    fn from(problem: String) -> Self {
        Self::Broken(problem)
    }
}

/// What git answered.
pub(crate) struct Answer {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    /// The beginning of what it wrote to stderr, [`quoted`]: it may hold a name from a commit.
    pub(crate) said: String,
}

impl Answer {
    /// The one line that a command which succeeded has written.
    pub(crate) fn line(self) -> Result<String, String> {
        if self.code != Some(0) {
            return Err(self.said);
        }
        let text = String::from_utf8(self.stdout).map_err(|error| error.to_string())?;
        Ok(text.trim_end_matches('\n').to_owned())
    }
}

/// For the sentence that tells the user what git said.
pub(crate) fn problem(error: impl Display) -> String {
    format!("git: {error}")
}

/// Does two things at once, or one after the other if the system gives no thread. A start asks git a
/// dozen things that only read, and each is a process.
pub(crate) fn beside<A: Send, B>(there: impl Fn() -> A + Sync, here: impl FnOnce() -> B) -> (A, B) {
    thread::scope(|scope| {
        let Ok(running) = thread::Builder::new().spawn_scoped(scope, &there) else {
            return (there(), here());
        };
        let here = here();
        let there = running.join();
        (there.unwrap_or_else(|panic| resume_unwind(panic)), here)
    })
}

/// git itself, and not the program that looks for it, which macOS has under this name in `/usr`.
pub(crate) fn git_of(developer_dir: &Path) -> PathBuf {
    developer_dir.join(if cfg!(target_os = "macos") {
        "usr/bin/git"
    } else {
        "bin/git"
    })
}

fn at(path: &Path) -> impl Fn(io::Error) -> String {
    move |error| format!("{}: {error}", path.display())
}

/// Runs the host's git on this repository, in `directory`, without a hook, without a setting of
/// the machine or the user, and without a way to reach a network or start a helper. The
/// repository is named, never looked for: looking for one would find what has been planted.
pub(crate) fn command(
    program: &Path,
    directory: &Path,
    git_dir: &Path,
    arguments: &[&str],
) -> Command {
    #[expect(
        clippy::disallowed_methods,
        reason = "git is the only program that reads a repository as the user's git does"
    )]
    let mut command = Command::new(program);
    command
        .arg("--git-dir")
        .arg(git_dir)
        .args(SETTINGS.iter().flat_map(|setting| ["-c", setting]))
        .args(arguments)
        .env_clear()
        .envs([
            ("PATH", "/usr/bin:/bin"),
            ("LC_ALL", "C"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_ATTR_NOSYSTEM", "1"),
            // For a `~` in the repository's settings, which git has to replace. Nothing is there.
            ("HOME", "/dev/null"),
            // None is allowed: a repository could fetch a missing object by itself.
            ("GIT_ALLOW_PROTOCOL", ""),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_NO_REPLACE_OBJECTS", "1"),
            ("GIT_OPTIONAL_LOCKS", "0"),
            ("GIT_TERMINAL_PROMPT", "0"),
            // For the reflog of a branch that is moved.
            ("GIT_COMMITTER_NAME", "PieCrust"),
            ("GIT_COMMITTER_EMAIL", "piecrust@localhost"),
        ])
        .current_dir(directory)
        // For [`kill`].
        .process_group(0)
        .stdout(Stdio::piped());
    command
}

/// Ends git and what it has started.
fn kill(git: &mut Child) -> io::Result<()> {
    // Nobody else gets the number of the group before git has been waited for.
    let group = format!("-{}", git.id());
    #[expect(
        clippy::disallowed_methods,
        reason = "std cannot signal a group, and this crate has no unsafe code"
    )]
    let mut kill = Command::new("/bin/kill");
    kill.args(["-KILL", "--", &group]);
    drop(kill.stdin(Stdio::null()).stderr(Stdio::null()).status());
    git.kill()
}

/// Runs a program to its end, which has a group of its own: the git of a [`command`].
pub(crate) fn answer(command: Command, input: Stdio, until: Instant) -> io::Result<Answer> {
    answer_of(command, input, ANSWER_LIMIT, until)
}

/// The same, if it says no more than this.
fn answer_of(mut command: Command, input: Stdio, limit: u64, until: Instant) -> io::Result<Answer> {
    let _step = step("a git outside");
    let mut child = command.stdin(input).stderr(Stdio::piped()).spawn()?;
    let read = read_all(
        child.stdout.take(),
        child.stderr.take(),
        Vec::new(),
        limit,
        until,
    );
    if read.is_err() {
        // It may still be running, and nobody reads what it writes.
        kill(&mut child)?;
    }
    let status = child.wait()?;
    let (stdout, said) = read?;
    Ok(Answer {
        code: status.code(),
        stdout,
        said: quoted(said.trim()),
    })
}

/// A branch that is locked and ready to move. Dropped, it stays where it is: git gives up what it
/// has not been told to finish, also if this process dies.
pub(crate) struct Held {
    git: Child,
    /// `None` once git may go.
    tell: Option<ChildStdin>,
    told: Receiver<String>,
    until: Instant,
}

impl Held {
    /// Whether git answers with this line.
    fn hears(&self, line: &str) -> Result<bool, String> {
        loop {
            let left = self.until.saturating_duration_since(Instant::now());
            match self.told.recv_timeout(left) {
                Ok(told) if told == line => return Ok(true),
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(false),
                Err(RecvTimeoutError::Timeout) => return Err(problem("제때 끝나지 않았습니다")),
            }
        }
    }

    pub(crate) fn moves(mut self) -> Result<(), String> {
        if let Some(tell) = &mut self.tell {
            tell.write_all(b"commit\n").map_err(problem)?;
        }
        match self.hears("commit: ok")? {
            true => Ok(()),
            false => Err(problem("브랜치가 옮겨지지 않았습니다")),
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        drop(self.tell.take());
        // Its stdout ends with it.
        if self.hears("").is_err() {
            drop(kill(&mut self.git));
        }
        drop(self.git.wait());
    }
}

/// Reads both pipes of a process to their ends: stdout into `sink`, of stderr the start. Fails
/// if stdout holds more than `limit` bytes or the ends do not come in time. The process may
/// then still run, and the caller ends it.
pub(crate) fn read_all<S: Write + Send + 'static>(
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    mut sink: S,
    limit: u64,
    until: Instant,
) -> io::Result<(S, String)> {
    let (tell, told) = sync_channel(1);
    let read = move || {
        thread::scope(|scope| {
            let listening = scope.spawn(move || {
                let mut said = Vec::new();
                if let Some(mut stderr) = stderr {
                    stderr.by_ref().take(4096).read_to_end(&mut said)?;
                    // The rest is thrown away, but a program that is not read would wait.
                    io::copy(&mut stderr, &mut io::sink())?;
                }
                io::Result::Ok(String::from_utf8_lossy(&said).into_owned())
            });
            if let Some(stdout) = stdout
                && io::copy(&mut stdout.take(limit + 1), &mut sink)? > limit
            {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    format!("출력이 {limit}바이트를 넘었습니다"),
                ));
            }
            let said = listening
                .join()
                .map_err(|_| io::Error::other("stderr를 읽지 못했습니다"))??;
            Ok((sink, said))
        })
    };
    // The receiver is gone if the time was up.
    thread::Builder::new().spawn(move || drop(tell.send(read())))?;
    told.recv_timeout(until.saturating_duration_since(Instant::now()))
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "제때 끝나지 않았습니다"))?
}

/// Reads a file that has to be small. `None` if it is not there.
pub(crate) fn small(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let file = match File::open(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        opened => opened.map_err(at(path))?,
    };
    let mut content = Vec::new();
    file.take(SMALL + 1)
        .read_to_end(&mut content)
        .map_err(at(path))?;
    if content.len() as u64 > SMALL {
        return Err(format!("{}이 너무 깁니다", path.display()));
    }
    Ok(Some(content))
}

pub(crate) fn make(directory: &Path) -> Result<(), String> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
        .map_err(at(directory))
}

pub(crate) fn write(file: &Path, content: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    options
        .open(file)
        .and_then(|mut opened| opened.write_all(content))
        .map_err(at(file))
}

/// Writes a file that is there whole or not at all: a later start believes what it says.
pub(crate) fn write_whole(file: &Path, content: &[u8]) -> Result<(), String> {
    let half = file.with_extension("new");
    write(&half, content)?;
    fs::rename(&half, file).map_err(at(file))
}

impl Host {
    /// Asks git about the repository of a workspace. Both directories are resolved, and the
    /// caller has made sure that they are the workspace's.
    ///
    /// The error says why the repository cannot be used.
    pub fn ask(developer_dir: &Path, git_dir: &Path, common: &Path) -> Result<Self, Unusable> {
        let mut host = Self {
            program: git_of(developer_dir),
            git_dir: git_dir.to_owned(),
            common: common.to_owned(),
            inode: fs::metadata(git_dir).map_err(at(git_dir))?.ino(),
            version: String::new(),
            format: String::new(),
            branch: None,
            start: None,
            until: Instant::now() + START_TIME,
        };
        let version = host.run(&["version"])?.line().map_err(problem)?;
        if !new_enough(&version) {
            return Err(Unusable::Without(WithoutGit::OldGit(version)));
        }
        host.version = version.trim_start_matches("git version ").to_owned();
        // Without a branch or a commit the last two answer nothing, with exit code 1.
        let (format, (branch, start)) = beside(
            || host.run(&["rev-parse", "--show-object-format"]),
            || {
                beside(
                    || host.run(&["symbolic-ref", "--quiet", "HEAD"]),
                    || host.commit("HEAD"),
                )
            },
        );
        host.format = format?.line().map_err(problem)?;
        host.branch = branch?.line().ok();
        host.start = start?;
        match &host.branch {
            Some(branch) if branch.starts_with("refs/heads/") => {}
            None if host.start.is_some() => {}
            _ => {
                let problem = "HEAD가 브랜치도 커밋도 가리키지 않습니다";
                return Err(problem.to_owned().into());
            }
        }
        Ok(host)
    }

    /// Runs git on this repository, in no folder of the user's.
    pub(crate) fn run(&self, arguments: &[&str]) -> Result<Answer, String> {
        self.run_with(arguments, Stdio::null())
    }

    pub(crate) fn run_with(&self, arguments: &[&str], input: Stdio) -> Result<Answer, String> {
        self.stays()?;
        let command = command(&self.program, Path::new("/"), &self.git_dir, arguments);
        answer(command, input, self.until).map_err(problem)
    }

    /// The same git without the programs that `other`, a worktree of this repository, names for the
    /// content of files: also a look for changes runs them.
    pub(crate) fn run_without_filters(
        &self,
        other: &Self,
        arguments: &[&str],
        input: Stdio,
    ) -> Result<Answer, String> {
        let filters = "^filter\\..*\\.(clean|smudge|process|required)$";
        let ask = ["config", "--null", "--name-only", "--get-regexp", filters];
        let named = other.run(&ask)?;
        // Without any it answers nothing, with exit code 1.
        if !matches!(named.code, Some(0 | 1)) {
            return Err(problem(named.said));
        }
        self.stays()?;
        let mut command = command(&self.program, Path::new("/"), &self.git_dir, arguments);
        let names = named.stdout.split(|byte| *byte == 0);
        let mut count = 0;
        for name in names.filter(|name| !name.is_empty()) {
            let value = if name.ends_with(b".required") {
                "false"
            } else {
                ""
            };
            command
                .env(format!("GIT_CONFIG_KEY_{count}"), OsStr::from_bytes(name))
                .env(format!("GIT_CONFIG_VALUE_{count}"), value);
            count += 1;
        }
        command.env("GIT_CONFIG_COUNT", count.to_string());
        answer(command, input, self.until).map_err(problem)
    }

    /// The same git, for an answer that may be long or come late and is not needed then.
    pub(crate) fn run_within(
        &self,
        arguments: &[&str],
        limit: u64,
        until: Instant,
    ) -> Result<Answer, String> {
        self.stays()?;
        let command = command(&self.program, Path::new("/"), &self.git_dir, arguments);
        answer_of(command, Stdio::null(), limit, until).map_err(problem)
    }

    /// Locks a branch that is to go from `old` to `new`. All zeros stand for no branch. `None` if
    /// it is elsewhere by now or if somebody else has it locked.
    pub(crate) fn hold(&self, branch: &str, new: &str, old: &str) -> Result<Option<Held>, String> {
        self.stays()?;
        let arguments = [
            "update-ref",
            "-m",
            "piecrust: commits of a session",
            "--stdin",
        ];
        let mut command = command(&self.program, Path::new("/"), &self.git_dir, &arguments);
        command.stdin(Stdio::piped()).stderr(Stdio::null());
        let mut git = command.spawn().map_err(problem)?;
        let (say, told) = sync_channel(4);
        let (tell, stdout) = (git.stdin.take(), git.stdout.take());
        let mut held = Held {
            git,
            tell,
            told,
            until: self.until,
        };
        let listen = move || {
            let lines = stdout
                .into_iter()
                .flat_map(|stdout| BufReader::new(stdout).lines());
            lines
                .map_while(Result::ok)
                .try_for_each(|line| say.send(line))
        };
        let listening = thread::Builder::new().spawn(move || drop(listen()));
        listening.map_err(problem)?;
        if let Some(tell) = &mut held.tell {
            // No name of a branch has a space in it. If git is gone already, it says nothing.
            let wanted = format!("start\nupdate {branch} {new} {old}\nprepare\n");
            drop(tell.write_all(wanted.as_bytes()));
        }
        Ok(held.hears("prepare: ok")?.then_some(held))
    }

    /// The same git on another repository, in `directory`.
    pub(crate) fn run_elsewhere(
        &self,
        directory: &Path,
        git_dir: &Path,
        arguments: &[&str],
        input: Stdio,
    ) -> Result<Answer, String> {
        let command = command(&self.program, directory, git_dir, arguments);
        answer(command, input, self.until).map_err(problem)
    }

    /// The commit that a name leads to, if there is one.
    pub(crate) fn commit(&self, name: &str) -> Result<Option<String>, String> {
        let name = format!("{name}^{{commit}}");
        let answer = self.run(&[
            "rev-parse",
            "--quiet",
            "--verify",
            "--end-of-options",
            &name,
        ])?;
        Ok(answer.line().ok())
    }

    /// Fails if another repository has taken the place of this one since it was judged.
    fn stays(&self) -> Result<(), String> {
        let resolved = fs::canonicalize(&self.git_dir).map_err(at(&self.git_dir))?;
        let inode = fs::metadata(&self.git_dir)
            .map_err(at(&self.git_dir))?
            .ino();
        if resolved == self.git_dir && inode == self.inode {
            Ok(())
        } else {
            Err(format!("{}이 도중에 바뀌었습니다", self.git_dir.display()))
        }
    }

    /// The object stores that a session reads: the repository's own, and those it borrows from.
    /// The policy has to list the latter.
    pub fn stores(&self, policy: &Policy) -> Result<Vec<PathBuf>, Unusable> {
        let own = self.common.join("objects");
        let mut stores = vec![fs::canonicalize(&own).map_err(at(&own))?];
        let listed = |store: &Path| {
            let read = policy.read_paths().iter().map(ToString::to_string);
            store == own || { read }.any(|root| store.starts_with(root))
        };
        let mut read = 0;
        while let Some(store) = stores.get(read).cloned() {
            read += 1;
            if !listed(&store) {
                return Err(Unusable::Without(WithoutGit::Borrows(store)));
            }
            let lines = small(&store.join("info/alternates"))?.unwrap_or_default();
            for line in lines.split(|byte| *byte == b'\n') {
                if line.is_empty() || line.starts_with(b"#") {
                    continue;
                }
                let named = store.join(OsStr::from_bytes(line));
                // git leaves out a store that is not there.
                if let Ok(named) = fs::canonicalize(named)
                    && !stores.contains(&named)
                {
                    stores.push(named);
                }
            }
            if stores.len() > STORES {
                return Err("너무 많은 저장소에서 object를 빌립니다".to_owned().into());
            }
        }
        Ok(stores)
    }

    /// The `.git` of each submodule in this workspace: a file, or a folder where a repository was
    /// added as it was. One that is not checked out has none yet.
    pub fn submodules(&self, workspace: &Path) -> Result<Vec<PathBuf>, String> {
        let listed = self.run(&["ls-files", "--stage", "-z"])?;
        if listed.code != Some(0) {
            return Err(problem(listed.said));
        }
        Ok(listed
            .stdout
            .split(|byte| *byte == 0)
            .filter(|entry| entry.starts_with(b"160000 "))
            .filter_map(|entry| entry.splitn(2, |byte| *byte == b'\t').nth(1))
            .map(|path| workspace.join(OsStr::from_bytes(path)))
            // A link on the way would lead to another place than the rules are for.
            .filter(|path| fs::canonicalize(path).is_ok_and(|resolved| resolved == *path))
            .map(|path| path.join(".git"))
            .collect())
    }

    /// Whether a tracked `.gitattributes` gives files to git LFS. No if git does not say.
    pub fn uses_lfs(&self) -> bool {
        let line = "^[[:space:]]*[^#[:space:]].*[[:space:]]filter=lfs([[:space:]]|$)";
        let files = ":(glob)**/.gitattributes";
        let found = self.run(&["grep", "--cached", "-q", "-E", "-e", line, "--", files]);
        found.is_ok_and(|found| found.code == Some(0))
    }

    /// The file with what the user keeps out of this repository alone.
    pub(crate) fn excludes(&self) -> PathBuf {
        self.common.join("info/exclude")
    }

    /// Makes the git directory of a session, which starts where this one is. `alternates` are
    /// the object stores as the sandbox names them, one path a line.
    ///
    /// `origin` is the repository of the policy that the host's `origin` names, or the only
    /// one that the policy lists. The address is made from the policy's text: the host's own
    /// may hold a token.
    pub fn private(
        &self,
        directory: &Path,
        alternates: &[u8],
        policy: &Policy,
    ) -> Result<(), Unusable> {
        let settings = self.settings()?;
        whole(&settings)?;
        let told = |name: &str| last(&settings, name);
        let short = self
            .branch
            .as_ref()
            .and_then(|b| b.strip_prefix("refs/heads/"));
        let mut refs = String::new();
        let mut more = String::new();
        if let Some(origin) = origin(policy, told("remote.origin.url")) {
            more.push_str(&format!(
                "[remote \"origin\"]\n\turl = https://{origin}.git\n\
                 \tfetch = +refs/heads/*:refs/remotes/origin/*\n"
            ));
            if let Some(short) = short {
                let quoted = short.replace('\\', "\\\\").replace('"', "\\\"");
                let follows = told(&format!("branch.{short}.remote")) == Some("origin");
                let merge = told(&format!("branch.{short}.merge"))
                    .filter(|merge| follows && merge.starts_with("refs/heads/"))
                    .and_then(|merge| merge.strip_prefix("refs/heads/"))
                    .unwrap_or(short);
                let merge_quoted = merge.replace('\\', "\\\\").replace('"', "\\\"");
                more.push_str(&format!(
                    "[branch \"{quoted}\"]\n\tremote = origin\n\tmerge = \"refs/heads/{merge_quoted}\"\n"
                ));
                // Without it `git status` calls the upstream gone.
                let tracking = format!("refs/remotes/origin/{merge}");
                if let Some(commit) = self.commit(&tracking)? {
                    refs = format!("{commit} {tracking}\n");
                }
            }
        }
        self.layout(directory, &core(&settings), &more)?;
        // What the user keeps out of `git status`.
        self.hand(directory, "info/exclude")?;
        let head = match (&self.branch, &self.start) {
            (Some(branch), _) => format!("ref: {branch}\n"),
            (None, start) => format!("{}\n", start.as_deref().unwrap_or_default()),
        };
        write(&directory.join("HEAD"), head.as_bytes())?;
        if let Some(start) = &self.start {
            if let Some(branch) = &self.branch {
                refs = format!("{start} {branch}\n{refs}");
            }
            if !refs.is_empty() {
                write(&directory.join("packed-refs"), refs.as_bytes())?;
            }
            // For this one run the host's objects have the name that they have here.
            self.borrow_objects(directory)?;
            self.index(directory, start)?;
        }
        write(&directory.join("objects/info/alternates"), alternates)?;
        Ok(())
    }

    /// Makes a git directory of our own that compares the workspace with the commit at HEAD, in a
    /// sandbox. It borrows from `stores`.
    pub(crate) fn for_a_look(&self, directory: &Path, stores: &[PathBuf]) -> Result<(), String> {
        self.layout(directory, &core(&self.settings()?), "")?;
        self.hand(directory, "info/exclude")?;
        write(&directory.join("HEAD"), b"ref: refs/heads/none\n")?;
        self.borrow_objects(directory)?;
        if let Some(start) = &self.start {
            self.index(directory, start)?;
        }
        self.borrow_inside(directory, stores)
    }

    /// Writes the index of the commit at HEAD, without what the user has staged. It begins as a
    /// copy of the user's, so that git inside knows which files are unchanged and does not read
    /// all of them the first time.
    fn index(&self, directory: &Path, start: &str) -> Result<(), String> {
        let ours = directory.join("index");
        let read = |arguments: &[&str]| {
            self.run_elsewhere(Path::new("/"), directory, arguments, Stdio::null())?
                .line()
                .map(drop)
                .map_err(problem)
        };
        if copy_with_time(&self.git_dir.join("index"), &ours).is_ok()
            && keeping_time(&ours, || read(&["read-tree", "-i", "--reset", start])).is_ok()
        {
            return Ok(());
        }
        // There is none, or its other half is elsewhere.
        match fs::remove_file(&ours) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(at(&ours)(error)),
            _ => {}
        }
        read(&["read-tree", start])
    }

    /// Marks the files that the sandbox closes in the index of this git directory: they are not in
    /// the folder that was made for a session, and git is not to take that for a removal. `denied`
    /// is relative to the workspace. `list` is a file that nothing inside writes. Returns the names
    /// of the others and then theirs, as git takes them from stdin with `-z`.
    pub(crate) fn leave_closed(
        &self,
        directory: &Path,
        denied: &[String],
        list: &Path,
    ) -> Result<(Vec<u8>, Vec<u8>), String> {
        let run = |arguments: &[&str], input| {
            let answer = self.run_elsewhere(Path::new("/"), directory, arguments, input)?;
            match answer.code {
                Some(0) => Ok(answer.stdout),
                _ => Err(problem(answer.said)),
            }
        };
        let files = run(&["ls-files", "-z"], Stdio::null())?;
        let names = files.split_inclusive(|byte| *byte == 0);
        let (closed, open): (Vec<&[u8]>, Vec<&[u8]>) = names.partition(|name| {
            let name = name.strip_suffix(b"\0").unwrap_or(name);
            commit_touches_closed(&String::from_utf8_lossy(name), denied)
        });
        let (closed, open) = (closed.concat(), open.concat());
        if closed.is_empty() {
            return Ok((open, closed));
        }
        write(list, &closed)?;
        let input = File::open(list).map_err(at(list))?;
        let mark = ["update-index", "--skip-worktree", "-z", "--stdin"];
        keeping_time(&directory.join("index"), || run(&mark, input.into()))?;
        fs::remove_file(list).map_err(at(list))?;
        Ok((open, closed))
    }

    pub(crate) fn is_of_the_same(&self, other: &Self) -> bool {
        self.common == other.common
    }

    /// The settings that a session may know something of: names in lower case where git does
    /// not tell cases apart, and values as they are.
    fn settings(&self) -> Result<Vec<(String, String)>, String> {
        let ask = |kind, names| self.run(&["config", "--null", kind, "--get-regexp", names]);
        let on_disk = "^core\\.(filemode|symlinks|ignorecase|precomposeunicode|sparsecheckout)$";
        let others = "^(core\\.(autocrlf|eol)|remote\\.origin\\.url|branch\\..*\\.(remote|merge))$";
        let (on_disk, others) = beside(|| ask("--type=bool", on_disk), || ask("--no-type", others));
        let mut settings = Vec::new();
        for answer in [on_disk?, others?] {
            match answer.code {
                // 1: there is none.
                Some(0 | 1) => {}
                _ => return Err(problem(answer.said)),
            }
            let answer = String::from_utf8(answer.stdout).map_err(|error| error.to_string())?;
            for setting in answer.split_terminator('\0') {
                if let Some((name, value)) = setting.split_once('\n') {
                    settings.push((name.to_owned(), value.to_owned()));
                }
            }
        }
        Ok(settings)
    }

    /// Makes a git directory without a ref, an index or an object, with these settings.
    fn layout(&self, directory: &Path, core: &str, more: &str) -> Result<(), String> {
        for part in ["objects/info", "objects/pack", "refs/heads", "info"] {
            make(&directory.join(part))?;
        }
        let version = u8::from(self.format != "sha1");
        let mut settings = format!("[core]\n\trepositoryformatversion = {version}\n{core}{more}");
        if version == 1 {
            settings.push_str("[extensions]\n\tobjectformat = ");
            settings.push_str(&self.format);
            settings.push('\n');
        }
        write(&directory.join("config"), settings.as_bytes())?;
        self.hand(directory, "shallow")
    }

    /// Copies a small file of the repository, if it is there.
    fn hand(&self, directory: &Path, name: &str) -> Result<(), String> {
        match small(&self.common.join(name))? {
            Some(content) => write(&directory.join(name), &content),
            None => Ok(()),
        }
    }

    /// Names the host's objects by the path that they have outside.
    fn borrow_objects(&self, directory: &Path) -> Result<(), String> {
        let mut here = self.common.join("objects").into_os_string();
        here.push("\n");
        write(&directory.join("objects/info/alternates"), here.as_bytes())
    }

    /// Names them by the paths that they have in a sandbox.
    fn borrow_inside(&self, directory: &Path, stores: &[PathBuf]) -> Result<(), String> {
        let inside = alternates(&self.common, stores);
        write(&directory.join("objects/info/alternates"), &inside)
    }

    /// As [`Host::empty`], for a git in a sandbox.
    pub(crate) fn empty_inside(&self, directory: &Path, stores: &[PathBuf]) -> Result<(), String> {
        self.empty(directory)?;
        self.borrow_inside(directory, stores)
    }

    /// Makes an empty bare repository that knows this one's objects and the commit at HEAD.
    pub(crate) fn empty(&self, directory: &Path) -> Result<(), String> {
        self.layout(directory, "\tbare = true\n", "")?;
        write(&directory.join("HEAD"), b"ref: refs/heads/none\n")?;
        self.borrow_objects(directory)
    }

    /// For the record that outlives this process.
    pub(crate) fn fields(&self) -> Vec<(&'static str, Vec<u8>)> {
        let bytes = |path: &Path| path.as_os_str().as_bytes().to_vec();
        let mut fields = vec![
            ("git-dir", bytes(&self.git_dir)),
            ("common", bytes(&self.common)),
            ("inode", self.inode.to_string().into_bytes()),
            ("format", self.format.clone().into_bytes()),
        ];
        fields.extend(self.branch.clone().map(|branch| ("branch", branch.into())));
        fields.extend(self.start.clone().map(|start| ("start", start.into())));
        fields
    }

    /// The way back from [`fields`](Self::fields). `None` if one is missing.
    pub(crate) fn from_fields(
        developer_dir: &Path,
        field: impl Fn(&str) -> Option<Vec<u8>>,
    ) -> Option<Self> {
        let path = |name| Some(PathBuf::from(OsStr::from_bytes(&field(name)?)));
        let text = |name| String::from_utf8(field(name)?).ok();
        Some(Self {
            program: git_of(developer_dir),
            git_dir: path("git-dir")?,
            common: path("common")?,
            inode: text("inode")?.parse().ok()?,
            version: String::new(),
            // It goes into the settings of the empty repository.
            format: text("format").filter(|format| ["sha1", "sha256"].contains(&&**format))?,
            branch: text("branch"),
            start: text("start"),
            until: Instant::now(),
        })
    }
}

/// What git goes by if a setting is there twice.
fn last<'a>(settings: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let told = settings.iter().rfind(|(key, _)| key == name);
    told.map(|(_, value)| value.as_str())
}

fn whole(settings: &[(String, String)]) -> Result<(), Unusable> {
    match last(settings, "core.sparsecheckout") {
        Some("true") => Err(Unusable::Without(WithoutGit::Sparse)),
        _ => Ok(()),
    }
}

/// Whether this version of git does all that is asked of it here. `update-ref --stdin` answers at
/// once since 2.34, and [`Host::hold`] waits for the answer. `GIT_CONFIG_GLOBAL` is from 2.32.
pub(crate) fn new_enough(version: &str) -> bool {
    let number = |text: &str| text.parse::<u32>().ok();
    let mut numbers = version
        .strip_prefix("git version ")
        .into_iter()
        .flat_map(|version| version.split(|c: char| !c.is_ascii_digit()))
        .map(number);
    (numbers.next().flatten(), numbers.next().flatten()) >= (Some(2), Some(34))
}

/// What git found out about the disk when the repository was made, and how the user wants the
/// ends of lines: without them files look changed inside that are not. With what each may say.
const ON_DISK: [(&str, &[&str]); 6] = [
    ("filemode", &["true", "false"]),
    ("symlinks", &["true", "false"]),
    ("ignorecase", &["true", "false"]),
    ("precomposeunicode", &["true", "false"]),
    ("autocrlf", &["true", "false", "input"]),
    ("eol", &["lf", "crlf", "native"]),
];

/// The settings of a git directory that works in the workspace.
fn core(settings: &[(String, String)]) -> String {
    let mut core = "\tbare = false\n\tlogallrefupdates = true\n".to_owned();
    for (name, values) in ON_DISK {
        let key = format!("core.{name}");
        let told = settings.iter().rfind(|(told, _)| *told == key);
        if let Some((_, value)) = told.filter(|(_, value)| values.contains(&&**value)) {
            core.extend(["\t", name, " = ", value, "\n"]);
        }
    }
    core
}

/// git takes a file that looks as the index has it for unchanged, unless the file is not older
/// than the index. So a copy of an index has to be as old as the index.
fn copy_with_time(from: &Path, to: &Path) -> io::Result<()> {
    let time = fs::metadata(from)?.modified()?;
    fs::copy(from, to)?;
    set_time(to, time)
}

/// The same for a git that writes the index without seeing the files, if there is one already: it
/// cannot mark those that it can no longer tell from unchanged ones, as git otherwise does.
pub(crate) fn keeping_time<T>(
    index: &Path,
    write: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let time = fs::metadata(index).and_then(|found| found.modified()).ok();
    let written = write()?;
    if let Some(time) = time {
        set_time(index, time).map_err(at(index))?;
    }
    Ok(written)
}

fn set_time(file: &Path, time: SystemTime) -> io::Result<()> {
    File::options().write(true).open(file)?.set_modified(time)
}

/// The repository of the policy, as `github.com/owner/name`, that stands for `origin` inside.
fn origin(policy: &Policy, url: Option<&str>) -> Option<String> {
    let listed: Vec<String> = policy
        .repositories()
        .iter()
        .map(ToString::to_string)
        .collect();
    let named = url.and_then(place).and_then(|place| {
        listed
            .iter()
            .find(|listed| place.eq_ignore_ascii_case(listed))
    });
    match (named, listed.as_slice()) {
        (Some(named), _) => Some(named.clone()),
        (None, [only]) => Some(only.clone()),
        _ => None,
    }
}

/// `host/path` of a remote's address, in the forms that git takes: a URL, or `host:path`.
fn place(url: &str) -> Option<String> {
    let (host, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => url.split_once(':')?,
    };
    let host = host.rsplit('@').next()?;
    let host = host.split(':').next()?;
    let path = path.trim_matches('/');
    Some(format!(
        "{host}/{}",
        path.strip_suffix(".git").unwrap_or(path)
    ))
}

#[cfg(test)]
mod tests {
    use super::new_enough;

    #[test]
    fn cp04_old_git_is_trusted_with_the_commits_of_a_session() {
        for old in [
            "git version 2.24.3 (Apple Git-128)",
            "git version 2.33.8",
            "git version 1.99.0",
            "git version 2",
            "git version ",
            "2.54.0",
            "",
        ] {
            assert!(!new_enough(old), "{old:?}");
        }
        for new in [
            "git version 2.34.1",
            "git version 2.39.5 (Apple Git-154)",
            "git version 2.54.0 (Apple Git-157)",
            "git version 2.100.0.windows.1",
            "git version 3.0.0",
        ] {
            assert!(new_enough(new), "{new:?}");
        }
    }
}
