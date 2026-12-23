//! The start and the end of a session on macOS.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::num::NonZeroU16;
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

use crate::run_dir::{Directory, NotRemoved, RECORD, change_ports, make, ports};
use crate::{KEY_ACCOUNT, KEY_SERVICE, POLICY_FILE, Programs, Refusal, Start};

/// A policy file is a few lines. This is far beyond any, and keeps a wrong file out of memory.
const MAX_POLICY_FILE: u64 = 1 << 20;
/// The files that tie a worktree to its repository hold one path each.
const MAX_GIT_LINK: u64 = 4096;
/// How long each part of a start may take. All of it takes some 200 ms. Longer than the probe gets,
/// which says better what is wrong.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long the removal of a session directory may take at its end. The next start goes on with it.
pub(crate) const REMOVAL_PATIENCE: Duration = Duration::from_secs(30);
/// How long a start removes what earlier sessions left. The user waits for it.
const SWEEP_PATIENCE: Duration = Duration::from_secs(5);
/// What pi asks the LLM API for until the user can choose.
const MODEL: &str = "claude-sonnet-4-6";

/// A running session. Dropping it ends the session like [`end`](Self::end), without waiting. If the
/// process exits meanwhile, the session directory is left for the next start.
#[derive(Debug)]
pub struct Started {
    /// pi's three pipes. Read `stdout` and `stderr` all the time, or pi stops.
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    /// What sessions of killed processes left, as far as this start could not remove it.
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
}

/// Ends what is inside when it is dropped, on a thread of its own.
#[derive(Debug)]
struct Ending(Option<Inside>);

impl Inside {
    /// The one order in which a session goes, once its proxy is closed.
    fn end(self) -> (Ended, Option<NotRemoved>) {
        let ended = self.running.end().unwrap_or(Ended::SurvivorsPossible);
        let run_dir = self.directory.path.parent().map(Path::to_owned);
        let not_removed = self.directory.take_away(REMOVAL_PATIENCE).err();
        if let (Some(run_dir), true) = (run_dir, ended != Ended::SurvivorsPossible) {
            // If this fails, the port is not given again. There are others.
            drop(change_ports(&run_dir, |ports| {
                ports.remove(&self.port.get());
            }));
        }
        (ended, not_removed)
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
        private,
        record,
        programs,
        llm_key,
        outside,
    } = start;

    let pi_cli = programs.pi_cli.clone();
    let node = programs.node.join("bin/node");
    let kept = record.clone();
    let (policy, mut inputs, mut directory, not_removed) = part(move || {
        let private = &private;
        prepare(workspace, &state_dir, &run_dir, private, kept, programs)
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
    let settings_file = |name: &str, content: &str| {
        let mut file = private_file(&session_dir.join(name))?;
        file.write_all(content.as_bytes())
    };
    settings_file("agent/models.json", &models).map_err(settings)?;
    settings_file("agent/settings.json", "{}").map_err(settings)?;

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
        // Continues what the file holds, and makes the file if it is not there.
        "--session".to_owned(),
        text(session_dir.join(RECORD))?,
    ];
    let record = record.map(text).transpose()?;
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
        // Only now: a start that was refused must not replace what was kept.
        if let Some(record) = record {
            let noted = directory.bring_record_to(&record);
            noted.map_err(|error| directory_problem(&directory.path, error))?;
        }
        let running = cleared
            .spawn(&node, &arguments, &environment)
            .map_err(|error| Refusal::Harness(error.to_string()))?;
        directory.used = true;
        Ok(Ending(Some(Inside {
            running,
            directory,
            port,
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
        not_removed,
    })
}

/// Everything that a start needs before it takes the key, and what earlier sessions left for good.
fn prepare(
    workspace: PathBuf,
    state_dir: &Path,
    run_dir: &Path,
    private: &[PathBuf],
    record: Option<PathBuf>,
    programs: Programs,
) -> Result<(Policy, Inputs, Directory, Vec<NotRemoved>), Refusal> {
    let state_dir = own_directory(state_dir)?;
    let policy = read_policy(&state_dir)?;
    let git_dir = git_dir(&workspace)?;
    let run_dir = own_directory(run_dir)?;
    let reached = [&workspace, &git_dir, &programs.pi, &programs.node];
    keep_apart(private, &reached, &policy)?;
    let made = make(&run_dir).map_err(|error| directory_problem(&run_dir, error))?;
    let (directory, left) = made;
    fill(&directory.path, &run_dir, &state_dir)?;
    let inputs = Inputs {
        workspace,
        git_dir,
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

    let deadline = Instant::now() + SWEEP_PATIENCE;
    let mut not_removed = Vec::new();
    for old in left {
        let patience = deadline.saturating_duration_since(Instant::now());
        not_removed.extend(old.take_away(patience).err());
    }
    // After that, because one of them may have held the record that goes in here.
    if let Some(record) = &record {
        match fs::File::open(record) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            opened => {
                let kept = opened.and_then(|mut kept| {
                    io::copy(&mut kept, &mut private_file(&directory.path.join(RECORD))?)
                });
                kept.map_err(|error| directory_problem(record, error))?;
            }
        }
    }
    Ok((policy, inputs, directory, not_removed))
}

impl Started {
    /// The session directory, for [`index::Held::recover`](crate::index::Held::recover) should
    /// this process be killed.
    pub fn directory(&self) -> Option<&Path> {
        let inside = self.inside.0.as_ref()?;
        Some(&inside.directory.path)
    }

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

    /// Ends the session and returns when nothing of it is left: the proxy is closed, every
    /// process inside is killed, and the session directory is removed. If that does not work,
    /// the second value says so, and the next start tries again. It blocks for as long as all
    /// this takes, so call it off the runtime.
    ///
    /// After [`Ended::SurvivorsPossible`] something may live on inside the sandbox. It has no
    /// proxy: no other session gets that port or that token.
    pub fn end(self) -> (Ended, Option<NotRemoved>) {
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
        inside.map_or((Ended::SurvivorsPossible, None), Inside::end)
    }
}

pub(crate) fn directory_problem(path: &Path, problem: impl ToString) -> Refusal {
    Refusal::Directory {
        path: path.to_owned(),
        problem: problem.to_string(),
    }
}

/// Makes the directory if it is not there, and returns it as the disk spells it. Refuses one
/// that another user may enter.
pub(crate) fn own_directory(path: &Path) -> Result<PathBuf, Refusal> {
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

/// Refuses when code inside could reach one of these directories: one of the roots that the
/// sandbox opens holds it, or lies in it. `piecrust_sandbox::check` does the same for the
/// directories that it knows.
fn keep_apart(own: &[PathBuf], reached: &[&PathBuf], policy: &Policy) -> Result<(), Refusal> {
    let listed = policy.read_paths().iter().chain(policy.write_paths());
    let listed: Vec<PathBuf> = listed.map(|path| path.to_string().into()).collect();
    let roots: Vec<&PathBuf> = reached.iter().copied().chain(&listed).collect();
    for own in own {
        for root in &roots {
            // A repository that is not made yet. Its parent is judged too.
            if !root.exists() {
                continue;
            }
            let apart = holds(own, root).and_then(|holds_root| Ok(holds_root || holds(root, own)?));
            if apart.map_err(|error| directory_problem(root, error))? {
                return Err(Refusal::Private {
                    own: own.clone(),
                    reached: root.to_path_buf(),
                });
            }
        }
    }
    Ok(())
}

/// Whether `below` is `above` or lies under it. The files are compared and not the names, which
/// a disk can spell in several ways.
fn holds(above: &Path, below: &Path) -> io::Result<bool> {
    let identity = |path: &Path| fs::metadata(path).map(|found| (found.dev(), found.ino()));
    let above = identity(above)?;
    for ancestor in fs::canonicalize(below)?.ancestors() {
        if identity(ancestor)? == above {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Puts a file of PieCrust's own in place at once: whoever reads it finds the old content or the
/// new. Only one may do so at a time: the holder of the lock that guards the file.
pub(crate) fn replace(path: &Path, content: &mut impl Read) -> io::Result<()> {
    let new = path.with_extension("new");
    match fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    io::copy(content, &mut private_file(&new)?)?;
    fs::rename(new, path)
}

/// Fills the directory of a new session with what the sandbox expects in it.
fn fill(directory: &Path, run_dir: &Path, state_dir: &Path) -> Result<(), Refusal> {
    let problem = |error: io::Error| directory_problem(directory, error);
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

/// Makes a file that only this user can read. Fails if the name is taken.
pub(crate) fn private_file(path: &Path) -> io::Result<fs::File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// From `<sys/fcntl.h>`. std has no names for them, and only the sandbox crate has `libc`.
pub(crate) const O_NONBLOCK: i32 = 0x4;
pub(crate) const O_NOFOLLOW: i32 = 0x100;
/// Fails on a link anywhere in the path, not only at its end.
pub(crate) const O_NOFOLLOW_ANY: i32 = 0x2000_0000;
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

/// The common git directory of the workspace. `clear` resolves it and judges its name.
///
/// `.git` is part of the workspace, so a link is not followed: it could name any repository of
/// the user, and the sandbox may read and write in the one that is returned here.
fn git_dir(workspace: &Path) -> Result<PathBuf, Refusal> {
    let dot_git = workspace.join(".git");
    let common = match fs::symlink_metadata(&dot_git) {
        // A repository that is not made yet.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(dot_git.clone()),
        Ok(found) if found.is_dir() => Some(dot_git.clone()),
        Ok(found) if found.is_file() => linked_worktree(&dot_git),
        _ => None,
    };
    common.ok_or(Refusal::Git(dot_git))
}

/// The repository of a linked worktree, from the worktree's `.git` file.
///
/// The file is part of the workspace, so it may say anything. It is believed only if the
/// directory it names lies in a repository's `worktrees` and names this file in turn: only
/// who can write that repository can have made that note. The common directory is then the
/// one that holds `worktrees`, and `commondir` must say so too.
fn linked_worktree(dot_git: &Path) -> Option<PathBuf> {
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
    let common = worktrees.parent()?;
    let said = fs::canonicalize(private.join(line(&private.join("commondir"))?)).ok()?;
    (worktrees.file_name()? == "worktrees" && said == common).then(|| common.to_owned())
}
