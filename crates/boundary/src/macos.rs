//! The start and the end of a session on macOS.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::num::NonZeroU16;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_proxy::{Config, Proxy};
use piecrust_sandbox::{Ended, Inputs, Running, Settle};
use secrecy::{ExposeSecret, SecretString};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use crate::bring_out::{Commits, PRIVATE};
use crate::commits::NotRemoved;
use crate::repository::{Host, Unusable};
use crate::run_dir::{Directory, change_ports, make, ports};
use crate::{
    Brought, KEY_ACCOUNT, KEY_SERVICE, POLICY_FILE, Programs, Refusal, Start, WithoutGit, shim,
};

/// A policy file is a few lines. This is far beyond any, and keeps a wrong file out of memory.
const MAX_POLICY_FILE: u64 = 1 << 20;
/// The files that tie a worktree to its repository hold one path each.
const MAX_GIT_LINK: u64 = 4096;
/// How long each part of a start may take. All of it takes some 200 ms. Longer than the probe gets,
/// which says better what is wrong.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long the removal of a session directory may take at its end. The next start goes on with it.
const REMOVAL_PATIENCE: Duration = Duration::from_secs(30);
/// How long a start brings out the commits that earlier sessions left. The user waits for it, and
/// what such a session holds may have been made to take long.
/// ponytail: about 1 GB at most, or else the directory stays and the user hears of it each time.
const RECOVERY_PATIENCE: Duration = Duration::from_secs(20);
/// How long a start removes what earlier sessions left. The user waits for it.
const SWEEP_PATIENCE: Duration = Duration::from_secs(5);
/// What pi asks the LLM API for until the user can choose.
const MODEL: &str = "claude-sonnet-4-6";

/// A running session. Dropping it ends the session like [`end`](Self::end), without waiting, and
/// nobody hears where the last commits are. If the process exits meanwhile, the session directory
/// is left for the next start.
#[derive(Debug)]
pub struct Started {
    /// pi's three pipes. Read `stdout` and `stderr` all the time, or pi stops.
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    /// What sessions of killed processes had committed or put aside, and the git directory of the
    /// user that it is in now. That may be the one of another workspace.
    pub recovered: Vec<(PathBuf, Brought)>,
    /// What those sessions left, as far as this start could not remove it.
    pub not_removed: Vec<NotRemoved>,
    // In the order in which a drop lets them go: the way out first, the files last.
    proxy: Proxy,
    inside: Ending,
}

/// pi, and what is left of it when it is gone.
#[derive(Debug)]
struct Inside {
    running: Running,
    directory: Directory,
    port: NonZeroU16,
    commits: Result<Commits, WithoutGit>,
}

/// Ends what is inside when it is dropped, on a thread of its own.
#[derive(Debug)]
struct Ending(Option<Inside>);

impl Inside {
    /// The one order in which a session goes, once its proxy is closed.
    fn end(self) -> (Ended, Vec<Brought>, Option<NotRemoved>) {
        let ended = self.running.end().unwrap_or(Ended::SurvivorsPossible);
        let run_dir = self.directory.path.parent().map(Path::to_owned);
        let commits = self.commits.ok();
        let (brought, problem) = match commits.map(|commits| commits.bring_all_out()) {
            Some(Ok(brought)) => (brought, None),
            Some(Err(why)) => (Vec::new(), Some(why)),
            None => (Vec::new(), None),
        };
        let not_removed = self.directory.take_away(problem, REMOVAL_PATIENCE);
        if let (Some(run_dir), true) = (run_dir, ended != Ended::SurvivorsPossible) {
            // If this fails, the port is not given again. There are others.
            drop(change_ports(&run_dir, |ports| {
                ports.remove(&self.port.get());
            }));
        }
        (ended, brought, not_removed)
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        if let Some(inside) = self.0.take() {
            // Without a thread, pi ends all the same, and the next start removes the directory.
            let end = std::thread::Builder::new().name("piecrust-end".to_owned());
            drop(end.spawn(move || inside.end()));
        }
    }
}

/// Protects this process and makes room for the proxy's connections. Call it first in `main`,
/// before the runtime and any other thread.
pub fn harden() -> Result<(), Refusal> {
    piecrust_sandbox::harden_process().map_err(|error| Refusal::Process(error.to_string()))
}

/// The user's key for the LLM API, from the Keychain (ADR 0007). The system may ask the user
/// to allow it. Only the session process calls this, once, when it starts.
pub fn llm_key() -> Result<SecretString, Refusal> {
    let key = security_framework::passwords::get_generic_password(KEY_SERVICE, KEY_ACCOUNT)
        .map_err(|error| Refusal::Key(error.to_string()))?;
    let key = String::from_utf8(key).map_err(|_| Refusal::Key("it is not text".to_owned()))?;
    Ok(key.into())
}

/// Runs a part of the start that waits for the disk or for a process, off the runtime and not for
/// ever. What a late part holds is let go when it is done.
async fn part<T: Send + 'static>(
    part: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
) -> Result<T, Refusal> {
    match timeout(PATIENCE, spawn_blocking(part)).await {
        Ok(done) => done.map_err(|error| Refusal::Harness(error.to_string()))?,
        Err(_) => Err(Refusal::TooSlow),
    }
}

/// Starts one session. Call it inside the tokio runtime that the session lives on, and shut that
/// runtime down in the background after [`Refusal::TooSlow`]: something may still hang.
pub async fn start(start: Start) -> Result<Started, Refusal> {
    let Start {
        workspace,
        state_dir,
        run_dir,
        programs,
        llm_key,
        outside,
    } = start;

    let pi_cli = programs.pi_cli.clone();
    let node = programs.node.join("bin/node");
    let (prepared, left) =
        part(move || prepare(&workspace, &state_dir, &run_dir, programs)).await?;
    let Prepared {
        policy,
        mut inputs,
        own,
        mut directory,
    } = prepared;
    // First, because the session's git directory begins where the user's branch is then.
    let (developer_dir, helper) = (inputs.developer_dir.clone(), inputs.helper.clone());
    let swept = part(move || sweep(left, &developer_dir, &helper)).await?;
    let (policy, mut inputs, commits) = part(move || {
        let commits = match own {
            None => Err(WithoutGit::NotTheRoot),
            Some(own) => own_git(&own, &mut inputs, &policy)?,
        };
        Ok((policy, inputs, commits))
    })
    .await?;

    // Without a limit: a person may have to answer.
    let llm_key = spawn_blocking(llm_key)
        .await
        .map_err(|error| Refusal::Key(error.to_string()))??;
    let policy = Arc::new(Mutex::new(policy));
    // They keep their ports until there is a better one, so that it is not one of theirs.
    let mut set_aside = Vec::new();
    let proxy = loop {
        let config = Config {
            llm_key: llm_key.clone(),
            policy: Arc::clone(&policy),
            outside: outside.clone(),
        };
        let proxy = Proxy::start(config)
            .await
            .map_err(|error| Refusal::Proxy(error.to_string()))?;
        // Read now: whoever had this port before has put it there before losing it.
        let taken = ports(&inputs.run_dir);
        let taken = taken.map_err(|error| directory_problem(&inputs.run_dir, error))?;
        if !taken.contains(&proxy.port()) {
            break proxy;
        }
        set_aside.push(proxy);
    };
    drop(set_aside);
    let port = NonZeroU16::new(proxy.port())
        .ok_or_else(|| Refusal::Proxy("it listens on no port".to_owned()))?;
    inputs.proxy_port = port;

    let session_dir = &inputs.session_dir;
    // pi's key is the session token, and it comes in a file, not in the arguments that every
    // process of this user can list.
    let settings = |problem: io::Error| directory_problem(session_dir, problem);
    let models = format!(
        r#"{{"providers":{{"anthropic":{{"baseUrl":"{}","apiKey":"{}"}}}}}}"#,
        proxy.llm_base_url(),
        proxy.token().expose_secret()
    );
    private_file(&session_dir.join("agent/models.json"), &models).map_err(settings)?;
    private_file(&session_dir.join("agent/settings.json"), "{}").map_err(settings)?;

    let text = |path: PathBuf| {
        let not_text = || Refusal::Harness(format!("{} is not UTF-8", path.display()));
        path.to_str().map(str::to_owned).ok_or_else(not_text)
    };
    let arguments = [
        text(pi_cli)?,
        "--mode".to_owned(),
        "rpc".to_owned(),
        "--offline".to_owned(),
        "--no-approve".to_owned(),
        "--no-extensions".to_owned(),
        "--provider".to_owned(),
        "anthropic".to_owned(),
        "--model".to_owned(),
        MODEL.to_owned(),
        "--agent-dir".to_owned(),
        text(session_dir.join("agent"))?,
        "--session-dir".to_owned(),
        text(session_dir.join("sessions"))?,
    ];
    let https_proxy = proxy.https_proxy();

    // The probe and the start of pi block for as long as a process takes.
    let mut inside = part(move || {
        let cleared = {
            let policy = policy
                .lock()
                .map_err(|_| Refusal::Proxy("its policy is lost".to_owned()))?;
            piecrust_sandbox::clear(&inputs, &policy).map_err(Refusal::Sandbox)?
        };
        let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
        let environment = [
            ("PI_OFFLINE", "1"),
            // Tools read one spelling or the other. Node reads neither without the third.
            ("HTTPS_PROXY", https_proxy.expose_secret()),
            ("https_proxy", https_proxy.expose_secret()),
            ("NODE_USE_ENV_PROXY", "1"),
            // The files of the whole machine are closed inside, and git gives up on "not
            // permitted" where it expects "not found".
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_ATTR_NOSYSTEM", "1"),
        ];
        // Before pi can do anything. A process that is killed later leaves it there.
        change_ports(&inputs.run_dir, |ports| {
            ports.insert(port.get());
        })
        .map_err(|error| directory_problem(&inputs.run_dir, error))?;
        let running = cleared
            .spawn(&node, &arguments, &environment)
            .map_err(|error| Refusal::Harness(error.to_string()))?;
        directory.used = true;
        Ok(Ending(Some(Inside {
            running,
            directory,
            port,
            commits,
        })))
    })
    .await?;
    let mut pipes = inside.0.as_mut().map(|inside| &mut inside.running);

    Ok(Started {
        stdin: pipes.as_mut().and_then(|pipes| pipes.stdin.take()),
        stdout: pipes.as_mut().and_then(|pipes| pipes.stdout.take()),
        stderr: pipes.as_mut().and_then(|pipes| pipes.stderr.take()),
        proxy,
        inside,
        recovered: swept.recovered,
        not_removed: swept.not_removed,
    })
}

/// What a start has judged before it touches anything but its own directories.
struct Prepared {
    policy: Policy,
    inputs: Inputs,
    /// The git directory of the workspace itself, if it has one.
    own: Option<PathBuf>,
    directory: Directory,
}

/// Finds and judges everything that the user's machine brings. The second value is what earlier
/// sessions have left.
fn prepare(
    workspace: &Path,
    state_dir: &Path,
    run_dir: &Path,
    programs: Programs,
) -> Result<(Prepared, Vec<Directory>), Refusal> {
    let state_dir = own_directory(state_dir)?;
    let policy = read_policy(&state_dir)?;
    // Resolved once: the rules, the objects that are read and the way out are all about the
    // repository that is judged here.
    let unresolved =
        |_| Refusal::Sandbox(piecrust_sandbox::Refusal::Unresolved(workspace.to_owned()));
    let workspace = fs::canonicalize(workspace).map_err(unresolved)?;
    let found = git_dir(&workspace)?;
    let run_dir = own_directory(run_dir)?;
    let made = make(&run_dir).map_err(|error| directory_problem(&run_dir, error))?;
    let (directory, left) = made;
    fill(&directory.path, &run_dir, &state_dir)?;
    let (own, git_dir) = match found {
        Some((own, common)) => (Some(own), common),
        None => (None, workspace.join(".git")),
    };
    let inputs = Inputs {
        git_dir,
        workspace,
        submodules: Vec::new(),
        session_dir: directory.path.clone(),
        state_dir,
        pi: programs.pi,
        node: programs.node,
        developer_dir: programs.developer_dir,
        helper: programs.helper,
        executables: programs.executables,
        socket: directory.path.with_extension("sock"),
        run_dir,
        // The proxy's, once it listens. `check` does not look at it.
        proxy_port: NonZeroU16::MIN,
    };
    piecrust_sandbox::check(&inputs, &policy).map_err(Refusal::Sandbox)?;
    let prepared = Prepared {
        policy,
        inputs,
        own,
        directory,
    };
    Ok((prepared, left))
}

/// What became of the directories that dead sessions have left.
#[derive(Default)]
struct Swept {
    recovered: Vec<(PathBuf, Brought)>,
    not_removed: Vec<NotRemoved>,
}

/// Brings the commits of dead sessions into the repositories that they belong to, and removes the
/// directories of those sessions.
fn sweep(left: Vec<Directory>, developer_dir: &Path, helper: &Path) -> Result<Swept, Refusal> {
    let mut swept = Swept::default();
    if left.is_empty() {
        return Ok(swept);
    }
    let developer_dir =
        fs::canonicalize(developer_dir).map_err(|error| directory_problem(developer_dir, error))?;
    let before = |deadline: Instant| deadline.saturating_duration_since(Instant::now());

    let deadline = Instant::now() + RECOVERY_PATIENCE;
    let mut tried = Vec::new();
    for old in left {
        let brought = match Commits::left_in(&old.path, &developer_dir, helper) {
            Ok(Some(commits)) => commits
                .bring_all_out_within(before(deadline))
                .map(|brought| {
                    let repository = commits.repository();
                    let owned = brought.iter().map(|one| (repository.clone(), one.clone()));
                    swept.recovered.extend(owned);
                }),
            Ok(None) => Ok(()),
            Err(why) => Err(why),
        };
        tried.push((old, brought));
    }
    let deadline = Instant::now() + SWEEP_PATIENCE;
    for (old, brought) in tried {
        let not_removed = old.take_away(brought.err(), before(deadline));
        swept.not_removed.extend(not_removed);
    }
    Ok(swept)
}

/// Gives the session a git directory of its own and a `git` that uses it. `own` is the
/// repository's directory, or that of a linked worktree.
fn own_git(
    own: &Path,
    inputs: &mut Inputs,
    policy: &Policy,
) -> Result<Result<Commits, WithoutGit>, Refusal> {
    let git_dir = inputs.git_dir.clone();
    let mut make = || {
        let developer_dir = fs::canonicalize(&inputs.developer_dir)
            .map_err(|error| format!("{}: {error}", inputs.developer_dir.display()))?;
        let host = Host::ask(&developer_dir, own, &git_dir)?;
        let stores = host.stores(policy)?;
        let session = inputs.session_dir.join(PRIVATE);
        let objects = [git_dir.join("objects").as_os_str().as_bytes(), b"\n"].concat();
        host.private(&session, &objects, policy)?;
        inputs.submodules = host.submodules(&inputs.workspace)?;

        let word = |path: &Path| {
            let not_text = || format!("{} is not UTF-8", path.display());
            path.to_str().map(str::to_owned).ok_or_else(not_text)
        };
        let shim = shim::text(
            &word(&developer_dir.join("usr/bin/git"))?,
            &word(&inputs.workspace)?,
            &word(&session)?,
            &inputs.submodules,
        );
        let programs = inputs.session_dir.join("ro/bin");
        let mut private = DirBuilder::new();
        private
            .mode(0o700)
            .create(&programs)
            .and_then(|()| {
                let mut options = OpenOptions::new();
                options.write(true).create_new(true).mode(0o700);
                options.open(programs.join("git"))
            })
            .and_then(|mut file| file.write_all(shim.as_bytes()))
            .map_err(|error| format!("{}: {error}", programs.display()))?;
        Ok(Commits::new(
            host,
            &inputs.session_dir,
            stores,
            &developer_dir,
            &inputs.helper,
        )?)
    };
    match make() {
        Ok(commits) => Ok(Ok(commits)),
        Err(Unusable::Without(why)) => Ok(Err(why)),
        Err(Unusable::Broken(problem)) => Err(Refusal::Repository { git_dir, problem }),
    }
}

impl Started {
    /// Returns when the proxy takes no more connections, so the sandbox has lost its way out.
    /// End the session then.
    pub async fn way_out_lost(&self) {
        self.proxy.stalled().await;
    }

    /// Call it whenever pi has come to rest, before pi gets anything new to do. `ends` says what
    /// must be gone then. pi alone does not see to that on macOS when the user stops it.
    ///
    /// Fails when what watches the sandbox does not answer in time. End the session then.
    pub async fn settle(&self, ends: Settle) -> io::Result<()> {
        let Some(inside) = &self.inside.0 else {
            return Err(io::Error::other("the session is over"));
        };
        spawn_blocking(inside.running.settle(ends)).await?
    }

    /// Why the session has no git, if it has none. Tell the user when it starts.
    pub fn without_git(&self) -> Option<&WithoutGit> {
        self.inside.0.as_ref()?.commits.as_ref().err()
    }

    /// The commits of the session, if it has git. They are in the user's repository only after
    /// [`Commits::bring_out`]: call it when a turn has ended, and before a push is shown.
    pub fn commits(&self) -> Option<Commits> {
        self.inside.0.as_ref()?.commits.as_ref().ok().cloned()
    }

    /// Ends the session and returns when nothing of it is left: the proxy is closed, every
    /// process inside is killed, the last commits are brought out, and the session directory is
    /// removed. If one of the last two does not work, the third value says so, and the next start
    /// tries again. It blocks for as long as all this takes, so call it off the runtime.
    ///
    /// After [`Ended::SurvivorsPossible`] something may live on inside the sandbox. It has no
    /// proxy: no other session gets that port or that token.
    pub fn end(self) -> (Ended, Vec<Brought>, Option<NotRemoved>) {
        let Self {
            stdin,
            proxy,
            mut inside,
            ..
        } = self;
        drop(stdin);
        // First, so that whatever holds the killing up has no way out meanwhile.
        drop(proxy);
        let inside = inside.0.take();
        inside.map_or((Ended::SurvivorsPossible, Vec::new(), None), Inside::end)
    }
}

fn directory_problem(path: &Path, problem: impl ToString) -> Refusal {
    Refusal::Directory {
        path: path.to_owned(),
        problem: problem.to_string(),
    }
}

/// Makes the directory if it is not there, and returns it as the disk spells it. Refuses one
/// that another user may enter.
fn own_directory(path: &Path) -> Result<PathBuf, Refusal> {
    let problem = |error: io::Error| directory_problem(path, error);
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(problem)?;
    let resolved = fs::canonicalize(path).map_err(problem)?;
    let found = fs::metadata(&resolved).map_err(problem)?;
    if found.mode() & 0o077 != 0 {
        return Err(directory_problem(
            path,
            "other users can enter this directory. Close it with: chmod 700",
        ));
    }
    Ok(resolved)
}

/// Fills the directory of a new session with what the sandbox expects in it.
fn fill(directory: &Path, run_dir: &Path, state_dir: &Path) -> Result<(), Refusal> {
    let problem = |error: io::Error| directory_problem(directory, error);
    // `git init` and `git clone` fail inside, because no `.git` can be made. This is where a
    // volume of its own for `tmp` would go, a disk image mounted here, with an exception for it
    // in the profile's rule about that name: what is made there cannot be renamed or linked into
    // the workspace (`EXDEV`), and the user's git never comes upon it.
    for part in ["ro", "agent", "home", "tmp", "sessions"] {
        DirBuilder::new()
            .mode(0o700)
            .create(directory.join(part))
            .map_err(problem)?;
    }
    // What this process makes is its user's. A directory of someone else's is not ours to use.
    let owner = fs::metadata(directory).map_err(problem)?.uid();
    for own in [run_dir, state_dir] {
        if fs::metadata(own).map_err(problem)?.uid() != owner {
            return Err(directory_problem(own, "it belongs to another user"));
        }
    }
    Ok(())
}

/// Writes a file that only this user can read. Fails if the name is taken.
pub(crate) fn private_file(path: &Path, content: &str) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(content.as_bytes())
}

/// From `<sys/fcntl.h>`. std has no names for them, and only the sandbox crate has `libc`.
const O_NONBLOCK: i32 = 0x4;
pub(crate) const O_NOFOLLOW: i32 = 0x100;
pub(crate) const O_DIRECTORY: i32 = 0x10_0000;

/// The text of a regular file of at most `limit` bytes. Some of these files lie where code in a
/// sandbox writes, so what is judged is the file that was opened: no link is followed, and a
/// named pipe does not hold up the start.
pub(crate) fn small_text(path: &Path, limit: u64) -> io::Result<String> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOFOLLOW)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let mut text = String::new();
    file.take(limit + 1).read_to_string(&mut text)?;
    if text.len() as u64 > limit {
        return Err(io::Error::other(format!("more than {limit} bytes")));
    }
    Ok(text)
}

/// The policy of this session: the file as it is now, compared with the disk as it is now.
/// No file is the empty policy.
fn read_policy(state_dir: &Path) -> Result<Policy, Refusal> {
    let file = state_dir.join(POLICY_FILE);
    let text = match small_text(&file, MAX_POLICY_FILE) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        read => read.map_err(|error| Refusal::PolicyFile {
            file: file.clone(),
            problem: error.to_string(),
        })?,
    };
    Policy::parse(&text, PathFlavor::MacOs, piecrust_sandbox::on_disk)
        .map_err(|error| Refusal::Policy { file, error })
}

/// The repository of the workspace: its own directory or that of the linked worktree, and the
/// common one, both resolved. `None` if the workspace has no `.git`.
///
/// `.git` is part of the workspace, so a link is not followed: it could name any repository of
/// the user, and the session's commits go into the one that is returned here.
fn git_dir(workspace: &Path) -> Result<Option<(PathBuf, PathBuf)>, Refusal> {
    let dot_git = workspace.join(".git");
    let found = match fs::symlink_metadata(&dot_git) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        // It may have become a link since.
        Ok(found) if found.is_dir() => fs::canonicalize(&dot_git)
            .ok()
            .filter(|resolved| *resolved == dot_git)
            .map(|resolved| (resolved.clone(), resolved)),
        Ok(found) if found.is_file() => linked_worktree(&dot_git),
        _ => None,
    };
    found.map(Some).ok_or(Refusal::Git(dot_git))
}

/// The repository of a linked worktree, from the worktree's `.git` file: the worktree's
/// directory in it and the common one.
///
/// The file is part of the workspace, so it may say anything. It is believed only if the
/// directory it names lies in a repository's `worktrees` and names this file in turn: only
/// who can write that repository can have made that note. The common directory is then the
/// one that holds `worktrees`, and `commondir` must say so too.
fn linked_worktree(dot_git: &Path) -> Option<(PathBuf, PathBuf)> {
    let line = |file: &Path| {
        let text = small_text(file, MAX_GIT_LINK).ok()?;
        let line = text.strip_suffix('\n').unwrap_or(&text);
        (!line.contains('\n')).then(|| line.to_owned())
    };
    let link = line(dot_git)?;
    let private = fs::canonicalize(dot_git.parent()?.join(link.strip_prefix("gitdir: ")?)).ok()?;
    let back = fs::canonicalize(private.join(line(&private.join("gitdir"))?)).ok()?;
    if back != fs::canonicalize(dot_git).ok()? {
        return None;
    }
    let worktrees = private.parent()?;
    let common = worktrees.parent()?.to_owned();
    let said = fs::canonicalize(private.join(line(&private.join("commondir"))?)).ok()?;
    (worktrees.file_name()? == "worktrees" && said == common).then_some((private, common))
}
