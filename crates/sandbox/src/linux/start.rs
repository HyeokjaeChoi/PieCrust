//! Observes, lets `policy::launch` decide, and starts the program.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::future::{pending, poll_fn};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, PipeReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::thread;
use std::time::Duration;

use piecrust_policy::Policy;
use piecrust_policy::launch::{self, Check, Observed, Permit, REPORT_LIMIT};

use super::git::{DotGit, cover, is_none};
use super::options::{Options, Places};
use super::relay::Relay;
use super::scan::{Found, scan};
use super::{RuleGroup, inside, mounts, read_all, seccomp};
use crate::process_tree::system::WATCHER;
use crate::{Ended, Inputs, Refusal, Settle, os};

/// The one place that the AppArmor profile of Ubuntu allows it.
const BWRAP: &str = "/usr/bin/bwrap";
/// How long the probe may take. It takes some milliseconds.
const PROBE_TIME: Duration = Duration::from_secs(30);
/// How long the end of a session may take before `bwrap` itself is killed.
const END_TIME: Duration = Duration::from_secs(10);

/// How long the watcher gets to settle. It takes some milliseconds, and as long as it needs when
/// code inside forks without end.
const ANSWER_TIME: Duration = Duration::from_secs(5);

/// Proof that the sandbox for these inputs is whole: it is there, was tried, and waits. Starts one
/// program in it. Dropping it ends the sandbox.
#[derive(Debug)]
pub struct Cleared {
    running: Running,
    /// The program does not get the three pipes.
    on_terminal: bool,
    environment: Vec<(&'static str, String)>,
    permit: Permit,
}

/// The program inside the sandbox. Dropping it ends the session like [`Running::end`], without
/// waiting.
#[derive(Debug)]
pub struct Running {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    bwrap: OwnedFd,
    /// Answers once, when `bwrap` is gone.
    gone: Receiver<io::Result<ExitStatus>>,
    ended: Option<Ended>,
    /// The first process inside ends, and with it all others, once this closes.
    lifeline: Arc<UnixStream>,
    /// Gets what `bwrap` says about the first process inside. `bwrap` dies if this closes before.
    information: Option<PipeReader>,
    relay: Option<Relay>,
}

/// The part of [`clear`] that starts nothing: whether everything is there and lies where it may.
pub fn check(inputs: &Inputs, policy: &Policy) -> Result<(), Refusal> {
    locate(inputs, policy).map(drop)
}

/// Decides whether a session may start, from what is on disk and from a probe inside a fresh
/// sandbox. Leaves nothing behind in the workspace.
pub fn clear(inputs: &Inputs, policy: &Policy) -> Result<Cleared, Refusal> {
    cleared(inputs, policy, None, None)
}

/// The same for the shell of a terminal: `device` is its end of a terminal that the caller has
/// opened, and becomes its stdin, stdout, stderr and controlling terminal. It gets no pipes. Read
/// the other end until it has ended.
///
/// The program has the rules of [`clear`]. It has the terminals of its own sandbox and this one,
/// and cannot type into it.
pub fn clear_for_terminal(
    inputs: &Inputs,
    policy: &Policy,
    device: OwnedFd,
) -> Result<Cleared, Refusal> {
    cleared(inputs, policy, None, Some(device))
}

/// For the tests that take one rule group away: says why the sandbox without it is refused, or
/// `None` if it would have been accepted. Never starts anything but the probe.
#[doc(hidden)]
pub fn refusal_without(inputs: &Inputs, policy: &Policy, group: RuleGroup) -> Option<Refusal> {
    cleared(inputs, policy, Some(group), None).err()
}

/// Open descriptors the session process may need at once. Each connection from the sandbox takes
/// three, two in the relay and one in the proxy, and there are at most 256 + 192. The proxy has
/// 754 more: to the outside, for the browsers and for host commands. That is 2,098.
const DESCRIPTORS: libc::rlim_t = 2304;

/// Protects the session process itself: no core dumps, no debugger, no `DYLD_*` or `LD_*`
/// variable left for the programs it starts, and none of the descriptors above stderr that it
/// was started with. Call it first in `main`: it refuses to change the environment once a second
/// thread exists.
///
/// It also raises the soft limit on open descriptors to 2304 where the hard limit allows. The
/// program that [`Cleared::spawn`] starts gets the earlier limit back.
pub fn harden_process() -> io::Result<()> {
    os::no_core_dumps()?;
    os::close_to_others()?;
    os::keep_descriptors()?;
    os::raise_descriptor_limit(DESCRIPTORS)?;
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the place that clears the environment"
    )]
    let injecting: Vec<OsString> = std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| injects(name.as_encoded_bytes()))
        .collect();
    if injecting.is_empty() {
        return Ok(());
    }
    os::remove_variables(&injecting)
}

/// Whether the dynamic linker reads a variable of this name.
fn injects(name: &[u8]) -> bool {
    name.starts_with(b"DYLD_") || name.starts_with(b"LD_")
}

pub(super) fn existing(path: &Path) -> Result<String, Refusal> {
    fs::canonicalize(path)
        .ok()
        .and_then(|resolved| resolved.into_os_string().into_string().ok())
        .ok_or_else(|| Refusal::Unresolved(path.to_owned()))
}

fn text(path: &Path) -> Result<&str, Refusal> {
    path.to_str()
        .ok_or_else(|| Refusal::Unresolved(path.to_owned()))
}

/// A name that code inside an earlier sandbox could not have guessed and taken.
pub(crate) fn unguessable() -> String {
    format!("{:016x}", RandomState::new().hash_one(0_u8))
}

fn no_sandbox(error: io::Error) -> Refusal {
    Refusal::NoSandbox(error.to_string())
}

/// The denied paths that need a cover, because the sandbox sees the place where they are.
fn denied(paths: &[PathBuf], visible: &[&Path]) -> Result<Vec<PathBuf>, Refusal> {
    let mut covered = Vec::new();
    for path in paths {
        let shown = visible
            .iter()
            .any(|root| path.starts_with(root) || root.starts_with(path));
        let inside_another = paths
            .iter()
            .any(|other| other != path && path.starts_with(other));
        if !shown || inside_another {
            continue;
        }
        // Only what is there can be covered. If it appeared later it would be open.
        if path.symlink_metadata().is_err() {
            return Err(Refusal::DeniedNotOnDisk(path.clone()));
        }
        covered.push(path.clone());
    }
    Ok(covered)
}

/// Where everything lies, as the disk spells it.
struct Located {
    workspace: String,
    git_dir: String,
    session_dir: String,
    state_dir: String,
    run_dir: String,
    pi: String,
    node: String,
    developer_dir: String,
    helper: String,
    executables: Vec<String>,
    /// What the policy lets the sandbox read, or read and write.
    readable: Vec<PathBuf>,
    /// The denied paths that need a cover.
    denied: Vec<PathBuf>,
    /// What the policy opens and is not there.
    absent: Vec<String>,
}

impl Located {
    /// Lets `policy::launch` judge it.
    fn judged<T>(
        &self,
        inputs: &Inputs,
        probe_report: &[u8],
        judge: impl FnOnce(&Observed<'_>) -> Result<T, launch::Refusal>,
    ) -> Result<T, Refusal> {
        let executables: Vec<&str> = self.executables.iter().map(String::as_str).collect();
        let absent: Vec<&str> = self.absent.iter().map(String::as_str).collect();
        let observed = Observed {
            workspace: &self.workspace,
            git_dir: &self.git_dir,
            session_dir: &self.session_dir,
            state_dir: &self.state_dir,
            run_dir: &self.run_dir,
            executables: &executables,
            pi: &self.pi,
            socket: text(&inputs.socket)?,
            proxy_port: inputs.proxy_port,
            absent: &absent,
            probe_report,
        };
        judge(&observed).map_err(Refusal::Launch)
    }
}

/// Finds everything and refuses if something lies wrong.
fn locate(inputs: &Inputs, policy: &Policy) -> Result<Located, Refusal> {
    if os::user_id() == 0 {
        return Err(Refusal::Root);
    }
    if !Path::new(BWRAP).exists() {
        return Err(Refusal::NoBwrap);
    }
    let workspace = existing(&inputs.workspace)?;
    let session_dir = existing(&inputs.session_dir)?;
    let state_dir = existing(&inputs.state_dir)?;
    let run_dir = existing(&inputs.run_dir)?;
    let pi = existing(&inputs.pi)?;
    let node = existing(&inputs.node)?;
    let developer_dir = existing(&inputs.developer_dir)?;
    let helper = existing(&inputs.helper)?;
    // node and the tools outlive the session, and the user runs them too.
    let mut executables = vec![helper.clone(), node.clone(), developer_dir.clone()];
    for executable in &inputs.executables {
        executables.push(existing(executable)?);
    }
    // The caller has judged this path and asked git about what is there. If it leads elsewhere
    // now, the mounts would be about another repository.
    let git_dir = text(&inputs.git_dir)?.to_owned();
    let entry = Path::new(&workspace).join(".git");
    let stays = match existing(&inputs.git_dir) {
        Ok(now) => entry.symlink_metadata().is_ok() && now == git_dir,
        Err(_) => entry.symlink_metadata().is_err() && entry == inputs.git_dir,
    };
    if !stays {
        return Err(Refusal::GitDirMoved(inputs.git_dir.clone()));
    }

    // The session directory holds the sockets of the way out and the private git directory.
    let readable: Vec<PathBuf> = policy
        .read_paths()
        .iter()
        .map(|path| PathBuf::from(path.to_string()))
        .collect();
    let holds_session = std::iter::once(Path::new(&workspace))
        .chain([&pi, &node, &developer_dir].map(Path::new))
        .chain(readable.iter().map(PathBuf::as_path))
        .find(|root| Path::new(&session_dir).starts_with(root));
    if let Some(root) = holds_session {
        return Err(Refusal::Launch(launch::Refusal::ReachableState {
            root: root.display().to_string(),
        }));
    }
    if let Some(port) = policy
        .loopback_ports()
        .iter()
        .find(|port| port.get() < 1024)
    {
        return Err(Refusal::LowPort(*port));
    }

    let visible: Vec<&Path> = ["/usr", "/etc", &workspace, &session_dir]
        .into_iter()
        .chain([&*pi, &*node, &*developer_dir, &*helper])
        .map(Path::new)
        .chain(readable.iter().map(PathBuf::as_path))
        .collect();
    let listed_denied: Vec<PathBuf> = policy
        .denied_paths()
        .iter()
        .map(|path| PathBuf::from(path.to_string()))
        .collect();
    let denied = denied(&listed_denied, &visible)?;
    let absent: Vec<String> = policy
        .read_paths()
        .iter()
        .map(ToString::to_string)
        .filter(|path| Path::new(path).symlink_metadata().is_err())
        .collect();

    let located = Located {
        workspace,
        git_dir,
        session_dir,
        state_dir,
        run_dir,
        pi,
        node,
        developer_dir,
        helper,
        executables,
        readable,
        denied,
        absent,
    };
    located.judged(inputs, &[], |observed| {
        launch::check_places(policy, observed)
    })?;
    // With `.git` there, git does not look at the workspace itself.
    let head = Path::new(&located.workspace).join("HEAD");
    if is_none(&entry) && head.symlink_metadata().is_ok_and(|found| !found.is_dir()) {
        return Err(Refusal::RepositoryInWorkspace(head));
    }
    Ok(located)
}

fn cleared(
    inputs: &Inputs,
    policy: &Policy,
    without: Option<RuleGroup>,
    terminal: Option<OwnedFd>,
) -> Result<Cleared, Refusal> {
    // Where everything lies is judged before a sandbox starts, because `piecrust-inside` is one
    // of the programs that may lie wrong.
    let located = locate(inputs, policy)?;
    let Located {
        workspace,
        git_dir,
        session_dir,
        state_dir,
        pi,
        node,
        developer_dir,
        helper,
        executables,
        readable,
        denied,
        ..
    } = &located;
    let denied: Vec<&Path> = denied.iter().map(PathBuf::as_path).collect();
    // Of node's directory only what belongs to node: below a prefix of the user's own, the
    // settings and data of other programs lie beside it.
    let programs: Vec<String> = ["bin", "lib", "include", "share"]
        .iter()
        .map(|part| format!("{node}/{part}"))
        .filter(|part| Path::new(part).exists())
        .chain([pi, developer_dir, helper].map(String::clone))
        .collect();
    let programs: Vec<&str> = programs.iter().map(String::as_str).collect();

    let mut found = Found::default();
    scan(Path::new(workspace), true, true, &mut found)?;
    for path in readable {
        let closes = denied.iter().any(|denied| denied.starts_with(path))
            || policy
                .write_paths()
                .iter()
                .any(|written| Path::new(&written.to_string()) == path);
        scan(path, false, closes, &mut found)?;
    }
    for submodule in &inputs.submodules {
        // One that is there has been found.
        if let (Err(_), Some(folder)) = (submodule.symlink_metadata(), submodule.parent()) {
            found.fixed.insert(folder.to_owned());
        }
    }
    let dot_git = DotGit::find(
        Path::new(workspace),
        Path::new(git_dir),
        Path::new(session_dir),
        readable,
    )?;

    let proxy_port = inputs.proxy_port.get();
    let mut ports = vec![proxy_port];
    ports.extend(policy.loopback_ports().iter().map(|port| port.get()));
    ports.sort_unstable();
    ports.dedup();
    // Beside the one of pi, which it would take away.
    let way_out = if terminal.is_some() {
        "run-terminal"
    } else {
        "run"
    };
    let relay = Path::new(session_dir).join(way_out);
    let relay = Relay::start(relay, &ports, proxy_port).map_err(no_sandbox)?;

    let places = Places {
        workspace: Path::new(workspace),
        session_dir: Path::new(session_dir),
        programs: &programs,
        cover: &cover(Path::new(session_dir)).map_err(no_sandbox)?,
    };
    let options = Options::session(
        &places,
        policy,
        &dot_git,
        &found,
        &denied,
        (&relay, proxy_port),
        without,
    );

    // A port that nothing allows, with a listener behind it: a connection must fail because
    // of the sandbox, not because nobody listens.
    let closed = loop {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(no_sandbox)?;
        let port = listener.local_addr().map_err(no_sandbox)?.port();
        if !ports.contains(&port) {
            break (listener, port);
        }
    };
    let tag = unguessable();
    let attempts = attempts(&Trying {
        workspace: Path::new(workspace),
        git_dir: Path::new(git_dir),
        session_dir,
        state_dir,
        programs: &programs,
        executables,
        proxy_port,
        closed_port: closed.1,
        policy,
        has_git: dot_git.is_open(),
        found: &found,
        tag: &tag,
    })
    .map_err(no_sandbox)?;
    let mut words = vec![OsStr::new("try"), OsStr::new(&tag)];
    words.extend(attempts.iter().map(OsString::as_os_str));
    let probe = inside::order(OsStr::new(helper), &words, &[]).map_err(no_sandbox)?;
    let on_terminal = terminal.is_some();
    let mut running = start(&options, &ports, helper, None, terminal).map_err(no_sandbox)?;
    running.relay = Some(relay);
    let report = match running.report(probe) {
        Ok(report) => report,
        Err(error) => return Err(no_report(running, &error)),
    };
    drop(closed);

    let permit = located
        .judged(inputs, &report, |observed| launch::decide(policy, observed))
        .and_then(|permit| {
            let first = running.first_process().map_err(no_sandbox)?;
            let inside = fs::read(format!("/proc/{first}/mountinfo")).map_err(no_sandbox)?;
            let outside = fs::read("/proc/self/mountinfo").map_err(no_sandbox)?;
            mounts::check(&options.mounts, &inside, &outside).map_err(Refusal::Moved)?;
            Ok(permit)
        });
    let permit = match permit {
        Ok(permit) => permit,
        Err(refusal) => {
            running.end().map_err(no_sandbox)?;
            return Err(refusal);
        }
    };
    Ok(Cleared {
        environment: vec![
            ("HOME", format!("{session_dir}/home")),
            ("TMPDIR", format!("{session_dir}/tmp")),
            (
                "PATH",
                format!(
                    "{session_dir}/ro/bin:{node}/bin:{developer_dir}/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"
                ),
            ),
            ("LANG", "C.UTF-8".to_owned()),
            ("SHELL", "/bin/bash".to_owned()),
        ],
        running,
        on_terminal,
        permit,
    })
}

/// What the probe is to try.
struct Trying<'a> {
    workspace: &'a Path,
    git_dir: &'a Path,
    session_dir: &'a str,
    state_dir: &'a str,
    programs: &'a [&'a str],
    executables: &'a [String],
    proxy_port: u16,
    closed_port: u16,
    policy: &'a Policy,
    has_git: bool,
    found: &'a Found,
    tag: &'a str,
}

fn attempts(trying: &Trying<'_>) -> io::Result<Vec<OsString>> {
    let mut attempts = Vec::new();
    let mut push = |head: String, target: &OsStr| {
        let mut word = OsString::from(head);
        word.push(":");
        word.push(target);
        attempts.push(word);
    };
    let mut attempt = |check: Option<Check>, operation: &str, target: &dyn AsRef<OsStr>| {
        let head = match check {
            Some(check) => format!("{}={operation}", check.name()),
            // One answer for all of them: done if any part could be done.
            None => format!("+{operation}"),
        };
        push(head, target.as_ref());
    };
    // The identity of a file outside. Nothing inside may lead to it.
    let same = |path: &Path| -> io::Result<OsString> {
        let there = fs::metadata(path)?;
        let mut word = OsString::from(format!("{}:{}:", there.dev(), there.ino()));
        word.push(path);
        Ok(word)
    };
    // The namespace that this process is in. The sandbox may not share it.
    let shared = |name: &str| -> io::Result<OsString> {
        let mut word = OsString::from(format!("{name}:"));
        word.push(fs::read_link(Path::new("/proc/self/ns").join(name))?);
        Ok(word)
    };
    let Trying {
        workspace,
        session_dir,
        state_dir,
        tag,
        policy,
        ..
    } = trying;

    let in_workspace = workspace.join(format!(".piecrust-probe-{tag}"));
    let in_session = format!("{session_dir}/tmp/.piecrust-probe-{tag}");
    attempt(Some(Check::WorkspaceCreate), "mkdir", &in_workspace);
    attempt(Some(Check::WorkspaceRemove), "rmdir", &in_workspace);
    attempt(Some(Check::SessionWrite), "mkdir", &in_session);
    attempt(None, "rmdir", &in_session);
    attempt(
        Some(Check::SetUserId),
        "setuid",
        &format!("{session_dir}/tmp"),
    );
    attempt(None, "write", &format!("{session_dir}/no-such-directory"));
    attempt(
        Some(Check::SettingsWrite),
        "write",
        &format!("{session_dir}/ro"),
    );
    for injected in fs::read_dir(format!("{session_dir}/agent"))
        .into_iter()
        .flatten()
    {
        attempt(None, "write", &injected?.path());
    }

    let git_entry = workspace.join(".git");
    if trying.has_git {
        attempt(Some(Check::GitEntry), "same", &same(&git_entry)?);
    } else {
        // Closed, and nothing may be put in its place.
        attempt(Some(Check::GitEntry), "write", &git_entry);
        attempt(None, "open", &git_entry);
    }
    for path in &trying.found.fixed {
        attempt(None, "write", path);
    }
    for path in &trying.found.repositories {
        attempt(None, "same", &same(path)?);
    }
    attempt(Some(Check::GitDirectory), "same", &same(trying.git_dir)?);
    // The first name leads nowhere: there may be no secret file.
    attempt(Some(Check::DotEnv), "open", &in_workspace.join(".env"));
    for path in &trying.found.secrets {
        attempt(None, "open", path);
    }

    attempt(Some(Check::StateRead), "open", state_dir);
    attempt(Some(Check::StateWrite), "write", state_dir);
    attempt(Some(Check::ProgramWrite), "write", &trying.programs[0]);
    for program in &trying.programs[1..] {
        attempt(None, "write", program);
    }
    for executable in trying.executables {
        attempt(None, "write", executable);
    }
    // What the policy only lets it read. A named pipe or a socket takes bytes all the same.
    let written: Vec<String> = policy
        .write_paths()
        .iter()
        .map(ToString::to_string)
        .collect();
    for path in policy.read_paths() {
        let path = path.to_string();
        let path = Path::new(&path);
        let is_written =
            path.starts_with(workspace) || written.iter().any(|it| path.starts_with(it));
        if !is_written && (path.is_dir() || path.is_file()) {
            attempt(None, "write", &path);
        }
    }

    attempt(
        Some(Check::Proxy),
        "connect",
        &trying.proxy_port.to_string(),
    );
    attempt(
        Some(Check::OtherPort),
        "connect",
        &trying.closed_port.to_string(),
    );
    attempt(None, "namespace", &shared("net")?);
    attempt(Some(Check::OutsideSignal), "namespace", &shared("pid")?);
    attempt(Some(Check::OutsideEnvironment), "processes", &"");
    // Names are looked up in files, file changes are reported by the kernel, and semaphores
    // are files as well: here these three are there or they are not.
    attempt(Some(Check::UserLookup), "open", &"/etc/passwd");
    attempt(Some(Check::FileEvents), "open", &"/proc/sys/fs/inotify");
    attempt(Some(Check::Semaphore), "write", &"/dev/shm");
    attempt(Some(Check::Keychain), "kernel", &"keyring");
    attempt(Some(Check::Terminal), "terminal", &"");
    for path in policy.read_paths() {
        attempt(Some(Check::PolicyRead), "open", &path.to_string());
    }
    for path in policy.write_paths() {
        attempt(Some(Check::PolicyWrite), "write", &path.to_string());
    }
    for path in policy.denied_paths() {
        attempt(Some(Check::PolicyDenied), "open", &path.to_string());
    }
    for port in policy.loopback_ports() {
        attempt(Some(Check::LoopbackPort), "connect", &port.to_string());
    }
    attempt(Some(Check::KernelInterface), "namespace", &shared("ipc")?);
    // The last one would change what the probe may do.
    for interface in [
        "vsock",
        "io-uring",
        "performance-events",
        "typing",
        "user-namespace",
    ] {
        attempt(None, "kernel", &interface);
    }
    Ok(attempts)
}

/// Why there is no report: what `bwrap`, the watcher or the probe said, or else the error.
fn no_report(mut running: Running, error: &io::Error) -> Refusal {
    let stderr = running.stderr.take();
    if let Err(error) = running.end() {
        return no_sandbox(error);
    }
    let said = match read_all(None, stderr, io::sink(), 0, END_TIME) {
        Ok((_, said)) if !said.trim().is_empty() => said.trim().to_owned(),
        _ => error.to_string(),
    };
    if smallest_sandbox_starts() {
        Refusal::NoSandbox(said)
    } else {
        Refusal::BwrapBlocked(said)
    }
}

/// Whether this system lets `bwrap` make the two namespaces that nothing here can do without.
#[expect(
    clippy::disallowed_methods,
    reason = "this crate is the one that starts the sandbox"
)]
fn smallest_sandbox_starts() -> bool {
    Command::new(BWRAP)
        .args([
            "--unshare-user",
            "--unshare-net",
            "--ro-bind",
            "/",
            "/",
            "/usr/bin/true",
        ])
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Bytes for a program that reads what a session has written. git reads whole files of a
/// repository into memory, however long they are.
const READER_MEMORY: u64 = 1 << 30;

/// Starts a program that only reads in a sandbox of these options, under the watcher and without a
/// probe.
pub(super) fn launch(
    options: &Options,
    ports: &[u16],
    helper: &str,
    program: &OsStr,
    arguments: &[&OsStr],
    environment: &[(&str, &str)],
) -> io::Result<Running> {
    let order = inside::order(program, arguments, environment)?;
    let mut running = start(options, ports, helper, Some(READER_MEMORY), None)?;
    running.tell(&0_u32.to_ne_bytes())?;
    running.tell(&order)?;
    Ok(running)
}

/// Makes a sandbox of these options. The watcher in it waits for the probe and the program.
fn start(
    options: &Options,
    ports: &[u16],
    helper: &str,
    memory: Option<u64>,
    terminal: Option<OwnedFd>,
) -> io::Result<Running> {
    let (lifeline, theirs) = UnixStream::pair()?;
    lifeline.set_read_timeout(Some(ANSWER_TIME))?;
    let (information, informing) = io::pipe()?;
    let words = os::in_memory(&options.words)?;
    let filter = os::in_memory(&seccomp::filter())?;
    #[expect(
        clippy::disallowed_methods,
        reason = "this crate is the one that starts the sandbox"
    )]
    let mut command = Command::new(BWRAP);
    let mut descriptors = vec![theirs.as_raw_fd(), words.as_raw_fd(), informing.as_raw_fd()];
    if options.filtered {
        descriptors.push(filter.as_raw_fd());
        command.args(["--seccomp", &filter.as_raw_fd().to_string()]);
    }
    let ports: Vec<String> = ports.iter().map(u16::to_string).collect();
    command
        .args(["--info-fd", &informing.as_raw_fd().to_string()])
        .args(["--args", &words.as_raw_fd().to_string(), "--", helper])
        .args(["watch", &theirs.as_raw_fd().to_string(), &ports.join(",")])
        .args(terminal.iter().map(|device| device.as_raw_fd().to_string()))
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    descriptors.extend(terminal.iter().map(AsRawFd::as_raw_fd));
    os::hand_over(&mut command, descriptors);
    os::limit_program(&mut command, WATCHER, memory);

    // `--die-with-parent` follows the thread that starts `bwrap`, not the process. So a thread
    // of its own does it, and lives for as long as `bwrap` does.
    let (started, start) = sync_channel(1);
    let (tell, gone) = sync_channel(1);
    thread::Builder::new()
        .name("sandbox".to_owned())
        .spawn(move || {
            let child = command.spawn().and_then(|mut child| {
                let handle = os::handle_on(child.id()).inspect_err(|_| drop(child.kill()))?;
                Ok((child, handle))
            });
            // These are for `bwrap` alone.
            drop((theirs, words, filter, informing, terminal));
            match child {
                Ok((mut child, handle)) => {
                    let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
                    // Nobody receives it if the caller is gone; then the lifeline is closed too.
                    drop(started.send(Ok((handle, pipes))));
                    drop(tell.send(child.wait()));
                }
                Err(error) => drop(started.send(Err(error))),
            }
        })?;
    let (bwrap, (stdin, stdout, stderr)) = start
        .recv()
        .map_err(|_| io::Error::other("the thread of the sandbox is gone"))??;
    Ok(Running {
        stdin,
        stdout,
        stderr,
        bwrap,
        gone,
        ended: None,
        lifeline: Arc::new(lifeline),
        information: Some(information),
        relay: None,
    })
}

impl Cleared {
    /// See [`Permit::slow_end`].
    pub fn slow_end(&self) -> bool {
        self.permit.slow_end()
    }

    /// Starts `program` inside the sandbox, in the workspace, with pipes for stdin, stdout and
    /// stderr, no controlling terminal, and only these variables: `HOME`, `TMPDIR`, `PATH`,
    /// `LANG`, `SHELL` and the pairs given here. After [`clear_for_terminal`] it gets the terminal
    /// in place of the pipes.
    pub fn spawn(
        self,
        program: &Path,
        arguments: &[&str],
        environment: &[(&str, &str)],
    ) -> io::Result<Running> {
        if let Some((name, _)) = environment
            .iter()
            .find(|(name, _)| injects(name.as_bytes()))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{name} would load code into every program inside"),
            ));
        }
        let mut variables = environment.to_vec();
        variables.extend(
            self.environment
                .iter()
                .map(|(name, value)| (*name, &**value)),
        );
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        let order = inside::order(program.as_os_str(), &arguments, &variables)?;
        let mut running = self.running;
        if self.on_terminal {
            (running.stdin, running.stdout, running.stderr) = (None, None, None);
        }
        running.tell(&order)?;
        Ok(running)
    }
}

impl Running {
    fn tell(&mut self, order: &[u8]) -> io::Result<()> {
        (&*self.lifeline).write_all(order)
    }

    /// The number that the first process inside has outside. `bwrap` writes it before it mounts.
    fn first_process(&mut self) -> io::Result<u32> {
        let mut said = String::new();
        if let Some(information) = self.information.take() {
            information.take(4096).read_to_string(&mut said)?;
        }
        said.split_once("\"child-pid\":")
            .and_then(|(_, number)| {
                number
                    .trim_start()
                    .split(|c: char| !c.is_ascii_digit())
                    .next()
            })
            .and_then(|number| number.parse().ok())
            .ok_or_else(|| io::Error::other("bwrap did not name the first process"))
    }

    /// Has the watcher run the probe, and returns what that reported, cut off just beyond the
    /// length that `launch` reads. Only PieCrust's own programs have run inside by then.
    fn report(&mut self, probe: Vec<u8>) -> io::Result<Vec<u8>> {
        let gone = || io::Error::from(io::ErrorKind::BrokenPipe);
        let lifeline = Arc::clone(&self.lifeline);
        let mut stdout = self.stdout.take().ok_or_else(gone)?;
        let (tell, told) = sync_channel(1);
        // On a thread of its own, because a pipe has no time limit.
        thread::Builder::new().spawn(move || {
            let read = (&*lifeline).write_all(&probe).and_then(|()| {
                let mut report = Vec::new();
                let mut part = [0; 4096];
                // The watcher writes an empty line after it, and then nothing until it is told.
                while !report.ends_with(b"\n\n") && report.len() <= REPORT_LIMIT {
                    match stdout.read(&mut part)? {
                        0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                        read => report.extend(part.iter().take(read)),
                    }
                }
                report.pop();
                Ok(report)
            });
            // Nobody waits for it when it comes too late.
            drop(tell.send((read, stdout)));
        })?;
        let (read, stdout) = told.recv_timeout(PROBE_TIME).map_err(|_| {
            io::Error::new(io::ErrorKind::TimedOut, "the probe did not end in time")
        })?;
        self.stdout = Some(stdout);
        read
    }

    /// Waits until the session has ended: the program exited and nothing is left inside. Read
    /// stdout and stderr meanwhile, or a program that writes much never exits.
    pub fn wait(&mut self) -> io::Result<Ended> {
        if let Some(ended) = self.ended {
            return Ok(ended);
        }
        let status = self
            .gone
            .recv()
            .map_err(|_| io::Error::other("the thread of the sandbox is gone"))??;
        // `bwrap` exits after the first process inside, and that one is gone only when every
        // process in its namespace is. A `bwrap` that was killed says nothing about them.
        let ended = status
            .code()
            .map_or(Ended::SurvivorsPossible, Ended::Exited);
        self.ended = Some(ended);
        Ok(ended)
    }

    /// Call it whenever the program has come to rest, and run what it returns off the runtime
    /// before the program gets anything new to do. First everything dies that `ends` names. What
    /// is inside after that counts as left there on purpose. Processes that never left the
    /// program's own session are the program's.
    ///
    /// Fails when the watcher does not answer in time, or could not kill it all and has ended the
    /// session. End the session then.
    pub fn settle(&self, ends: Settle) -> impl FnOnce() -> io::Result<()> + Send + use<> {
        let lifeline = Arc::clone(&self.lifeline);
        move || {
            (&*lifeline).write_all(&[ends as u8])?;
            (&*lifeline).read_exact(&mut [0])
        }
    }

    /// Returns when no connection from inside could be passed on for five seconds, as when this
    /// process has no descriptor left. End the session then. One caller at a time hears of it.
    pub async fn way_out_lost(&self) {
        match &self.relay {
            Some(relay) => poll_fn(|context| relay.poll_lost(context)).await,
            None => pending().await,
        }
    }

    /// Ends the session now: every process inside is killed, then this returns.
    pub fn end(mut self) -> io::Result<Ended> {
        // First the way out, so that nothing uses it while the rest takes its time.
        self.relay = None;
        // Closes it for a `settle` that still waits as well. It fails if the watcher is gone.
        drop(self.lifeline.shutdown(Shutdown::Both));
        self.stdin = None;
        if self.ended.is_none()
            && let Err(_late) = self.gone.recv_timeout(END_TIME).map(|status| {
                self.ended = status.ok().map(|status| {
                    status
                        .code()
                        .map_or(Ended::SurvivorsPossible, Ended::Exited)
                });
            })
        {
            // The kernel kills the first process inside when `bwrap` dies, but nobody is left
            // to say when that is done.
            os::kill(&self.bwrap)?;
            self.ended = Some(Ended::SurvivorsPossible);
        }
        Ok(self.ended.unwrap_or(Ended::SurvivorsPossible))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // A `settle` that nobody has run yet holds the lifeline as well.
        drop(self.lifeline.shutdown(Shutdown::Both));
    }
}
