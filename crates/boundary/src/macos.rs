//! The start and the end of a session on macOS.

use std::fs::{self, DirBuilder, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::num::NonZeroU16;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_proxy::{Config, Proxy};
use piecrust_sandbox::{Ended, Inputs, Running, Settle};
use secrecy::{ExposeSecret, SecretString};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use crate::{KEY_ACCOUNT, KEY_SERVICE, POLICY_FILE, Programs, Refusal, Start};

/// A policy file is a few lines. This is far beyond any, and keeps a wrong file out of memory.
const MAX_POLICY_FILE: u64 = 1 << 20;
/// The files that tie a worktree to its repository hold one path each.
const MAX_GIT_LINK: u64 = 4096;
/// How long each part of a start may take. All of it takes some 200 ms. Longer than the probe gets,
/// which says better what is wrong.
const PATIENCE: Duration = Duration::from_secs(30);
/// What pi asks the LLM API for until the user can choose.
const MODEL: &str = "claude-sonnet-4-6";

/// A running session. Dropping it ends the session like [`end`](Self::end), without waiting.
#[derive(Debug)]
pub struct Started {
    /// pi's three pipes. Read `stdout` and `stderr` all the time, or pi stops.
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    // In the order in which a drop lets them go: the way out first, the files last.
    proxy: Proxy,
    running: Running,
    directory: Directory,
}

/// The session directory. Dropping it removes it with all that is in it.
#[derive(Debug)]
struct Directory(PathBuf);

impl Drop for Directory {
    fn drop(&mut self) {
        // What is left at worst holds a token whose proxy is gone, for this user only.
        drop(fs::remove_dir_all(&self.0));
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
    let (policy, mut inputs, directory) =
        part(move || prepare(workspace, &state_dir, &run_dir, programs)).await?;
    let session_dir = &inputs.session_dir;

    // Without a limit: a person may have to answer.
    let llm_key = spawn_blocking(llm_key)
        .await
        .map_err(|error| Refusal::Key(error.to_string()))??;
    let policy = Arc::new(Mutex::new(policy));
    let config = Config {
        llm_key,
        policy: Arc::clone(&policy),
        outside,
    };
    let proxy = Proxy::start(config)
        .await
        .map_err(|error| Refusal::Proxy(error.to_string()))?;
    inputs.proxy_port = NonZeroU16::new(proxy.port())
        .ok_or_else(|| Refusal::Proxy("it listens on no port".to_owned()))?;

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
    let (mut running, directory) = part(move || {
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
        let running = cleared
            .spawn(&node, &arguments, &environment)
            .map_err(|error| Refusal::Harness(error.to_string()))?;
        Ok((running, directory))
    })
    .await?;

    Ok(Started {
        stdin: running.stdin.take(),
        stdout: running.stdout.take(),
        stderr: running.stderr.take(),
        proxy,
        running,
        directory,
    })
}

/// Everything that a start needs before it takes the key.
fn prepare(
    workspace: PathBuf,
    state_dir: &Path,
    run_dir: &Path,
    programs: Programs,
) -> Result<(Policy, Inputs, Directory), Refusal> {
    let state_dir = own_directory(state_dir)?;
    let policy = read_policy(&state_dir)?;
    let git_dir = git_dir(&workspace)?;
    let run_dir = own_directory(run_dir)?;
    let (directory, name) = session_directory(&run_dir, &state_dir)?;
    let inputs = Inputs {
        workspace,
        git_dir,
        session_dir: directory.0.clone(),
        state_dir,
        pi: programs.pi,
        node: programs.node,
        developer_dir: programs.developer_dir,
        helper: programs.helper,
        executables: programs.executables,
        socket: run_dir.join(format!("{name}.sock")),
        run_dir,
        // The proxy's, once it listens. `check` does not look at it.
        proxy_port: NonZeroU16::MIN,
    };
    piecrust_sandbox::check(&inputs, &policy).map_err(Refusal::Sandbox)?;
    Ok((policy, inputs, directory))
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
        spawn_blocking(self.running.settle(ends)).await?
    }

    /// Ends the session and returns when nothing of it is left: the proxy is closed, every
    /// process inside is killed, and the session directory is removed. It blocks for as long
    /// as the killing takes, so call it off the runtime.
    ///
    /// After [`Ended::SurvivorsPossible`] something may live on inside the sandbox. It has no
    /// proxy: that port and that token are never used again.
    pub fn end(self) -> Ended {
        let Self {
            stdin,
            proxy,
            running,
            directory,
            ..
        } = self;
        drop(stdin);
        // First, so that whatever holds the killing up has no way out meanwhile.
        drop(proxy);
        let ended = running.end().unwrap_or(Ended::SurvivorsPossible);
        drop(directory);
        ended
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

/// A new directory for one session, with what the sandbox expects in it. Its name is new, so
/// nothing that an earlier session left can be waiting in it.
fn session_directory(run_dir: &Path, state_dir: &Path) -> Result<(Directory, String), Refusal> {
    let name = format!("{:016x}", RandomState::new().hash_one(0_u8));
    let path = run_dir.join(&name);
    let problem = |error: io::Error| directory_problem(&path, error);
    let mut private = DirBuilder::new();
    private.mode(0o700);
    private.create(&path).map_err(problem)?;
    let directory = Directory(path.clone());
    for part in ["ro", "agent", "home", "tmp", "sessions"] {
        private.create(path.join(part)).map_err(problem)?;
    }
    // What this process makes is its user's. A directory of someone else's is not ours to use.
    let owner = fs::metadata(&path).map_err(problem)?.uid();
    for own in [run_dir, state_dir] {
        if fs::metadata(own).map_err(problem)?.uid() != owner {
            return Err(directory_problem(own, "it belongs to another user"));
        }
    }
    Ok((directory, name))
}

/// Writes a file that only this user can read. Fails if the name is taken.
fn private_file(path: &Path, content: &str) -> io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(content.as_bytes())
}

/// From `<sys/fcntl.h>`. std has no names for them, and only the sandbox crate has `libc`.
const O_NONBLOCK: i32 = 0x4;
const O_NOFOLLOW: i32 = 0x100;

/// The text of a regular file of at most `limit` bytes. Some of these files lie where code in a
/// sandbox writes, so what is judged is the file that was opened: no link is followed, and a
/// named pipe does not hold up the start.
fn small_text(path: &Path, limit: u64) -> io::Result<String> {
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
