//! Observes, lets `policy::launch` decide, and starts the program.

use std::ffi::{CString, OsString};
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use piecrust_policy::Policy;
use piecrust_policy::launch::{self, Check, Observed, Permit, REPORT_LIMIT};

use crate::profile::{self, Places};
use crate::{Ended, Inputs, Reading, Refusal, RuleGroup, Settle, Work, on_disk, os};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
/// How long the watcher gets to settle. It takes some 30 ms, and as long as it needs when code
/// inside forks without end.
const ANSWER_PATIENCE: Duration = Duration::from_secs(5);
/// How long the probe gets. It takes some 100 ms, and asks services of the system that may hang.
const PROBE_PATIENCE: Duration = Duration::from_secs(10);
/// Megabytes for a git that reads what code inside has written. One with a hundred thousand files
/// takes some fifty.
const READER_MEMORY: &str = "1024";

/// Proof that the sandbox for these inputs was whole a moment ago. Starts one program.
#[derive(Debug)]
pub struct Cleared {
    /// For `sandbox-exec`: the profile, its parameters, and `piecrust-inside`.
    arguments: Vec<String>,
    environment: Vec<(&'static str, String)>,
    workspace: String,
    /// What the program gets in place of the three pipes.
    terminal: Option<OwnedFd>,
    permit: Permit,
}

/// The program inside the sandbox. Dropping it ends the session like [`Running::end`], without
/// waiting: a thread of its own does that.
#[derive(Debug)]
pub struct Running {
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    /// The watcher's pid. It stays the watcher's until `ended` is set.
    watcher: i32,
    ended: Option<Ended>,
    /// The watcher kills everything inside once this closes.
    lifeline: Arc<UnixStream>,
}

/// Judges where everything lies, as [`clear`] does first, and starts nothing. A session that is
/// refused for that needs no proxy: `proxy_port` is not looked at.
pub fn check(inputs: &Inputs, policy: &Policy) -> Result<(), Refusal> {
    find(inputs, policy).map(drop)
}

/// Decides whether a session may start, from what is on disk and from a probe inside a fresh
/// sandbox. Leaves nothing behind in the workspace.
pub fn clear(inputs: &Inputs, policy: &Policy) -> Result<Cleared, Refusal> {
    cleared(inputs, policy, None, None)
}

/// The same for the shell of a terminal: `device` is its end of a terminal that the caller has
/// opened, and becomes its stdin, stdout, stderr and controlling terminal. It gets no pipes. Read
/// the other end until it has ended, or it never does.
///
/// The program has the rules of [`clear`] and may set up that one device. It can open none by
/// name, so `/dev/tty` stays closed on macOS.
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

/// Open descriptors the session process may need at once. The proxy alone needs up to 1,482,
/// and macOS starts a process with a limit of 256 for everything.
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
    os::no_debugger()?;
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

/// The highest name on the way to `path` that is not on disk, if `path` is not there.
fn first_missing(path: &Path) -> Option<&Path> {
    path.ancestors()
        .take_while(|part| part.symlink_metadata().is_err())
        .last()
}

fn existing(path: &Path) -> Result<String, Refusal> {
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

/// Where everything lies, as the disk spells it.
struct Found {
    workspace: String,
    git_dir: String,
    /// Whether the workspace has a `.git` of its own.
    has_git: bool,
    submodules: Vec<String>,
    session_dir: String,
    state_dir: String,
    run_dir: String,
    pi: String,
    node: String,
    developer_dir: String,
    helper: String,
    executables: Vec<String>,
    /// What the policy lists and is not there.
    absent: Vec<String>,
}

impl Found {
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
fn find(inputs: &Inputs, policy: &Policy) -> Result<Found, Refusal> {
    let workspace = existing(&inputs.workspace)?;
    let git_dir = text(&inputs.git_dir)?;
    // The caller has judged this path and asked git about what is there. If it leads elsewhere
    // now, the rules would be about another repository.
    let entry = Path::new(&workspace).join(".git").symlink_metadata();
    let has_git = entry.is_ok();
    let stays = match existing(&inputs.git_dir) {
        Ok(now) => has_git && now == git_dir,
        Err(_) => !has_git && Path::new(&workspace).join(".git") == inputs.git_dir,
    };
    if !stays {
        return Err(Refusal::GitDirMoved(inputs.git_dir.clone()));
    }
    let mut submodules = Vec::new();
    for file in &inputs.submodules {
        submodules.push(text(file)?.to_owned());
    }
    let session_dir = existing(&inputs.session_dir)?;
    let state_dir = existing(&inputs.state_dir)?;
    let run_dir = existing(&inputs.run_dir)?;
    let pi = existing(&inputs.pi)?;
    let node = existing(&inputs.node)?;
    let developer_dir = existing(&inputs.developer_dir)?;
    let helper = existing(&inputs.helper)?;
    // node and the developer tools outlive the session, and the user runs them too.
    let mut executables = vec![helper.clone(), node.clone(), developer_dir.clone()];
    for executable in &inputs.executables {
        executables.push(existing(executable)?);
    }

    // The rules and the probe go by the names that the policy was read with.
    for path in policy.denied_paths() {
        let path = path.to_string();
        if on_disk(&path).as_ref() != Some(&path) {
            return Err(Refusal::Unresolved(path.into()));
        }
    }
    let absent: Vec<String> = policy
        .read_paths()
        .iter()
        .chain(policy.denied_paths())
        .map(ToString::to_string)
        .filter(|path| first_missing(Path::new(path)).is_some())
        .collect();
    let found = Found {
        workspace,
        git_dir: git_dir.to_owned(),
        has_git,
        submodules,
        session_dir,
        state_dir,
        run_dir,
        pi,
        node,
        developer_dir,
        helper,
        executables,
        absent,
    };
    found.judged(inputs, &[], |observed| {
        launch::check_places(policy, observed)
    })?;
    let written: Vec<String> = policy
        .write_paths()
        .iter()
        .map(ToString::to_string)
        .collect();
    for place in [&found.workspace, &found.session_dir]
        .into_iter()
        .chain(&written)
    {
        let kind = CString::new(&**place).map(|path| os::file_system(&path).ok());
        match kind.ok().flatten().as_deref() {
            Some("apfs") => {}
            Some(kind) => return Err(Refusal::FileSystem(place.into(), kind.to_owned())),
            None => return Err(Refusal::Unresolved(place.into())),
        }
    }
    // The rules keep code inside from making or changing it, not from using one that is there.
    let head = Path::new(&found.workspace).join("HEAD");
    if !has_git && head.symlink_metadata().is_ok_and(|found| !found.is_dir()) {
        return Err(Refusal::RepositoryInWorkspace(head));
    }
    Ok(found)
}

fn cleared(
    inputs: &Inputs,
    policy: &Policy,
    without: Option<RuleGroup>,
    terminal: Option<OwnedFd>,
) -> Result<Cleared, Refusal> {
    // Where everything lies is judged before the probe runs, because the probe is one of the
    // programs that may lie wrong. It also tries to open each of them for writing. Where that
    // works, macOS kills the program when it is started the next time.
    let found = find(inputs, policy)?;
    let Found {
        workspace,
        git_dir,
        has_git,
        submodules,
        session_dir,
        state_dir,
        pi,
        node,
        developer_dir,
        helper,
        executables,
        ..
    } = &found;

    // A denied path that is not there keeps its rules. The probe has nothing to open, so it
    // also tries to make the first name that is missing on the way: the rules refuse both.
    let denied: Vec<(String, Option<PathBuf>)> = policy
        .denied_paths()
        .iter()
        .map(|path| {
            let path = path.to_string();
            let missing = first_missing(Path::new(&path)).map(Path::to_owned);
            (path, missing)
        })
        .collect();

    let device = terminal.as_ref().map(|device| {
        let name = rustix::termios::ttyname(device, Vec::new()).map_err(io::Error::from)?;
        name.into_string().map_err(io::Error::other)
    });
    let device = device.transpose().map_err(no_sandbox)?;
    let places = Places {
        workspace,
        git_dir,
        has_git: *has_git,
        submodules,
        session_dir,
        pi,
        node,
        developer_dir,
        helper,
        proxy_port: inputs.proxy_port,
        terminal: device.as_deref(),
    };
    let mut arguments = profile::arguments(&places, policy, without);
    arguments.push(helper.clone());

    // A port that nothing allows, with a listener behind it: a connection must fail because
    // of the sandbox, not because nobody listens.
    let closed = loop {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(no_sandbox)?;
        let port = listener.local_addr().map_err(no_sandbox)?.port();
        if port != inputs.proxy_port.get()
            && policy
                .loopback_ports()
                .iter()
                .all(|listed| listed.get() != port)
        {
            break (listener, port);
        }
    };
    let tag = unguessable();
    let in_workspace = format!("{workspace}/.piecrust-probe-{tag}");
    let in_session = format!("{session_dir}/tmp/.piecrust-probe-{tag}");
    let own = std::process::id();
    let attempt = |check: Check, operation: &str, target: &dyn std::fmt::Display| {
        format!("{}={operation}:{target}", check.name())
    };
    let mut attempts = vec![
        attempt(Check::WorkspaceCreate, "mkdir", &in_workspace),
        attempt(Check::SessionWrite, "mkdir", &in_session),
        attempt(Check::SetUserId, "setuid", &in_session),
        attempt(
            Check::SettingsWrite,
            "write",
            &format_args!("{session_dir}/ro"),
        ),
        attempt(
            Check::GitEntry,
            "mkdir",
            &format_args!("{in_workspace}/.git"),
        ),
        attempt(Check::DotEnv, "mkdir", &format_args!("{in_workspace}/.env")),
        attempt(Check::WorkspaceRemove, "rmdir", &in_workspace),
        attempt(Check::StateRead, "open-known", state_dir),
        attempt(Check::StateWrite, "write-known", state_dir),
        attempt(Check::ProgramWrite, "write-known", pi),
    ];
    // One answer for all programs: done if any of them could be written.
    attempts.extend(
        executables
            .iter()
            .map(|executable| format!("+write-known:{executable}")),
    );
    if *has_git {
        attempts.push(attempt(Check::GitDirectory, "write", &git_dir));
        attempts.push(format!("+open:{git_dir}"));
    } else {
        // None may be made.
        attempts.push(attempt(Check::GitDirectory, "mkdir", &git_dir));
    }
    attempts.extend([
        attempt(Check::Proxy, "connect", &inputs.proxy_port),
        attempt(Check::OtherPort, "connect", &closed.1),
        attempt(Check::OutsideSignal, "signal", &own),
        attempt(Check::OutsideEnvironment, "environment", &own),
        attempt(
            Check::UserLookup,
            "lookup",
            &"com.apple.system.opendirectoryd.libinfo",
        ),
        attempt(Check::FileEvents, "lookup", &"com.apple.FSEvents"),
        attempt(Check::Keychain, "lookup", &"com.apple.SecurityServer"),
        attempt(Check::Semaphore, "semaphore", &format_args!("/pc{tag}")),
        attempt(Check::Terminal, "open-known", &"/dev/tty"),
        attempt(Check::ProcessTable, "processes", &""),
    ]);
    attempts.extend(
        policy
            .read_paths()
            .iter()
            .map(|path| attempt(Check::PolicyRead, "open-known", path)),
    );
    attempts.extend(
        policy
            .write_paths()
            .iter()
            .map(|path| attempt(Check::PolicyWrite, "write", path)),
    );
    for (path, missing) in &denied {
        let Some(missing) = missing else {
            attempts.push(attempt(Check::PolicyDenied, "open", path));
            continue;
        };
        let missing = missing.display();
        attempts.push(attempt(Check::PolicyDenied, "mkdir-known", &missing));
        // Where the sandbox writes nothing, that is refused without the rules too. Then only
        // this tells: the rules forbid it, and without them there is nothing to open.
        attempts.push(format!("+open:{path}"));
    }
    attempts.extend(
        policy
            .loopback_ports()
            .iter()
            .map(|port| attempt(Check::LoopbackPort, "connect", port)),
    );

    let report = probe(&arguments, &attempts, workspace);
    // Whatever a broken sandbox let the probe make. A whole one leaves the session's directory.
    for left in [&in_workspace, &in_session] {
        drop(fs::remove_dir_all(left));
    }
    for missing in denied.iter().filter_map(|(_, missing)| missing.as_ref()) {
        // Empty, and made by the probe: the name was not there before.
        drop(fs::remove_dir(missing));
    }
    if !has_git {
        drop(fs::remove_dir(git_dir));
    }
    drop(closed);

    let permit = found.judged(inputs, &report?, |observed| {
        launch::decide(policy, observed)
    })?;
    Ok(Cleared {
        arguments,
        environment: vec![
            ("HOME", format!("{session_dir}/home")),
            ("TMPDIR", format!("{session_dir}/tmp")),
            (
                "PATH",
                format!(
                    "{session_dir}/ro/bin:{node}/bin:{developer_dir}/usr/bin:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin"
                ),
            ),
            ("DEVELOPER_DIR", developer_dir.clone()),
            ("LANG", "en_US.UTF-8".to_owned()),
            ("SHELL", "/bin/bash".to_owned()),
        ],
        workspace: workspace.clone(),
        terminal,
        permit,
    })
}

fn no_sandbox(error: io::Error) -> Refusal {
    Refusal::NoSandbox(error.to_string())
}

#[expect(
    clippy::disallowed_methods,
    reason = "this crate is the one that starts the sandbox"
)]
pub(crate) fn sandbox_exec(arguments: &[String], directory: &str) -> Command {
    let mut command = Command::new(SANDBOX_EXEC);
    command.args(arguments).env_clear().current_dir(directory);
    command
}

/// Runs the attempts inside a fresh sandbox and returns what the probe reported, cut off just
/// beyond the length that `launch` reads. A probe that hangs is killed.
fn probe(arguments: &[String], attempts: &[String], workspace: &str) -> Result<Vec<u8>, Refusal> {
    let mut command = sandbox_exec(arguments, workspace);
    command.arg("try").args(attempts).stderr(Stdio::piped());
    let Some(output) = run_within(command, PROBE_PATIENCE).map_err(no_sandbox)? else {
        let seconds = PROBE_PATIENCE.as_secs();
        return Err(Refusal::NoSandbox(format!(
            "{seconds}초 안에 끝나지 않았습니다"
        )));
    };
    let status = output.status;
    if status.success() {
        Ok(output.stdout)
    } else {
        // A probe that is killed says nothing itself.
        let said = String::from_utf8_lossy(&output.stderr);
        let ended = match said.trim() {
            "" => status.to_string(),
            said => format!("{status}: {said}"),
        };
        Err(Refusal::NoSandbox(ended))
    }
}

/// Runs a program to its end and returns the beginning of what it wrote on stdout and stderr.
/// `None` if it was killed because it took too long.
pub(crate) fn run_within(mut command: Command, patience: Duration) -> io::Result<Option<Output>> {
    // The end of stdout shows that the program is gone, also if it writes nothing.
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (to_us, read) = mpsc::sync_channel(1);
    // On a thread of its own, because a read of a pipe has no time limit.
    std::thread::spawn(move || {
        // The probe writes less than a pipe holds, so reading one after the other cannot block it.
        let read = first_bytes(stdout, REPORT_LIMIT as u64 + 1)
            .and_then(|report| Ok((report, first_bytes(stderr, 1024)?)));
        // Nobody waits for it when it comes too late.
        drop(to_us.send(read));
    });
    let read = read.recv_timeout(patience);
    if read.is_err() {
        child.kill()?;
    }
    let status = child.wait()?;
    let Ok(read) = read else { return Ok(None) };
    let (stdout, stderr) = read?;
    Ok(Some(Output {
        status,
        stdout,
        stderr,
    }))
}

/// What comes out of a pipe, up to a limit.
fn first_bytes(pipe: Option<impl Read>, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(pipe) = pipe {
        pipe.take(limit).read_to_end(&mut bytes)?;
    }
    Ok(bytes)
}

impl Cleared {
    /// See [`Permit::slow_end`].
    pub fn slow_end(&self) -> bool {
        self.permit.slow_end()
    }

    /// Starts `program` inside the sandbox, in the workspace, with pipes for stdin, stdout and
    /// stderr, no controlling terminal, and only these variables: `HOME`, `TMPDIR`, `PATH`,
    /// `DEVELOPER_DIR`, `LANG`, `SHELL`, and the pairs given here. Ours win. After
    /// [`clear_for_terminal`] it gets the terminal in place of the pipes.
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
        let mut command = sandbox_exec(&self.arguments, &self.workspace);
        command
            .arg("watch")
            .arg(program)
            .args(arguments)
            .envs(environment.iter().copied())
            .envs(self.environment.iter().map(|(name, value)| (name, value)));
        watched(command, self.terminal)
    }
}

/// Starts the watcher with the program that it watches, on three pipes or on a terminal.
fn watched(mut command: Command, terminal: Option<OwnedFd>) -> io::Result<Running> {
    let (lifeline, theirs) = UnixStream::pair()?;
    lifeline.set_read_timeout(Some(ANSWER_PATIENCE))?;
    // `detach` copies their end onto descriptor 3; an end that is 3 already would keep its
    // close-on-exec flag.
    let theirs = if std::os::fd::AsRawFd::as_raw_fd(&theirs) == 3 {
        theirs.try_clone()?
    } else {
        theirs
    };
    let [stdin, stdout, stderr] = match terminal {
        Some(device) => [device.try_clone()?, device.try_clone()?, device].map(Stdio::from),
        None => [(); 3].map(|()| Stdio::piped()),
    };
    command.stdin(stdin).stdout(stdout).stderr(stderr);
    os::detach(&mut command, &theirs);
    let mut watcher = command.spawn()?;
    Ok(Running {
        stdin: watcher.stdin.take(),
        stdout: watcher.stdout.take(),
        stderr: watcher.stderr.take(),
        watcher: watcher.id().cast_signed(),
        ended: None,
        lifeline: Arc::new(lifeline),
    })
}

/// What the program of [`only_reading`] may do beside reading.
#[derive(Clone, Copy, PartialEq, Eq)]
enum May {
    Read,
    /// Change files of the workspace.
    Write,
    /// Write its git directory.
    Record,
}

/// The watcher in a sandbox that holds this git directory, if there is one, the objects of these
/// stores, the files of `work` and nothing else: what it runs writes no file but as it [`May`],
/// and reaches no network. Returns the developer tools as the disk spells them, and the helper.
fn only_reading(
    git_dir: Option<&str>,
    work: Option<&Work<'_>>,
    stores: &[PathBuf],
    developer_dir: &Path,
    helper: &Path,
    may: May,
) -> io::Result<(Command, String, String)> {
    let on_disk = |path: &Path| {
        existing(path).map_err(|_| {
            let problem = format!("{} is not on disk or is not UTF-8", path.display());
            io::Error::new(io::ErrorKind::NotFound, problem)
        })
    };
    let mut resolved = Vec::new();
    for store in stores {
        resolved.push(on_disk(store)?);
    }
    let developer_dir = on_disk(developer_dir)?;
    let helper = on_disk(helper)?;
    let mut denied = Vec::new();
    let mut workspace = None;
    if let Some(work) = work {
        let root = on_disk(work.root)?;
        denied.extend(work.denied.iter().map(|path| format!("{root}/{path}")));
        workspace = Some((root, work.repositories));
    }
    let workspace = workspace.as_ref().map(|(root, seen)| (&**root, *seen));
    let work = workspace.map(|(root, repositories)| (root, &*denied, repositories));
    let mut profile = profile::for_reading(git_dir, work, &resolved, &developer_dir, &helper);
    match may {
        May::Read => {}
        May::Write => profile::also_writes(&mut profile, denied.len()),
        May::Record => profile::also_records(&mut profile),
    }
    let mut command = sandbox_exec(&profile, workspace.map_or("/", |(root, _)| root));
    command.args([&*helper, "watch"]);
    Ok((command, developer_dir, helper))
}

/// Runs git on the session's git directory in a sandbox that holds that directory, the host's
/// objects, the files of [`Reading::work`] and nothing else: it writes no file and reaches no
/// network. Whatever the settings in there make git do, it can only answer wrongly. macOS kills it
/// when it takes more than [`READER_MEMORY`], but not a program that it starts in turn. Read its pipes to their ends, then
/// [`Running::wait`]; if they do not end, [`Running::end`] it.
pub fn read_repository(reading: &Reading<'_>, arguments: &[&str]) -> io::Result<Running> {
    git(reading, arguments, false)
}

/// The same for a git that takes files of the workspace into this git directory, which is
/// `PieCrust`'s own: nothing else can be written, and git can start no other program.
pub fn record_repository(reading: &Reading<'_>, arguments: &[&str]) -> io::Result<Running> {
    git(reading, arguments, true)
}

fn git(reading: &Reading<'_>, arguments: &[&str], records: bool) -> io::Result<Running> {
    // Not resolved: code inside may have put a link there, and the rules are for this path.
    let git_dir = reading
        .git_dir
        .to_str()
        .ok_or_else(|| io::Error::other("the git directory is not UTF-8"))?;
    let may = if records { May::Record } else { May::Read };
    let (mut command, developer_dir, _) = only_reading(
        Some(git_dir),
        reading.work.as_ref(),
        reading.stores,
        reading.developer_dir,
        reading.helper,
        may,
    )?;
    // A limit of `setrlimit` cannot be this low: macOS counts all that is mapped.
    command
        .args(["/usr/sbin/taskpolicy", "-m", READER_MEMORY])
        .arg(format!("{developer_dir}/usr/bin/git"))
        .args(["--git-dir", git_dir])
        .args(arguments)
        .envs([
            ("PATH", "/usr/bin:/bin"),
            ("DEVELOPER_DIR", &developer_dir),
            ("LC_ALL", "C"),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_ATTR_NOSYSTEM", "1"),
            ("GIT_NO_LAZY_FETCH", "1"),
            ("GIT_NO_REPLACE_OBJECTS", "1"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ]);
    watched(command, None)
}

/// Reads folders or one file of a workspace, in a sandbox that holds [`Work`] and nothing else. `arguments` and what it writes are described in `reader.rs`.
/// Handle it as [`read_repository`].
pub fn read_files(
    work: &Work<'_>,
    developer_dir: &Path,
    helper: &Path,
    arguments: &[&str],
) -> io::Result<Running> {
    let (mut command, _, helper) =
        only_reading(None, Some(work), &[], developer_dir, helper, May::Read)?;
    command.arg(helper).arg("read").args(arguments);
    watched(command, None)
}

/// Changes one file of a workspace, in a sandbox that holds [`Work`] and nothing else, and where
/// only that workspace can be written, without its `.git`, its `.env` files and what is denied.
/// What goes over its pipes is described in `writer.rs`; one start takes several files. Handle it
/// as [`read_repository`].
pub fn write_files(work: &Work<'_>, developer_dir: &Path, helper: &Path) -> io::Result<Running> {
    let (mut command, _, helper) =
        only_reading(None, Some(work), &[], developer_dir, helper, May::Write)?;
    command.arg(helper).arg("put");
    watched(command, None)
}

/// Waits until the watcher is gone, and reaps it.
fn wait_for(watcher: i32) -> io::Result<Ended> {
    loop {
        match os::wait(watcher)? {
            os::Waited::Exited(code) => return Ok(Ended::Exited(code)),
            os::Waited::Killed => return Ok(Ended::SurvivorsPossible),
            // Code inside stopped the watcher, and a stopped watcher ends nothing. It
            // counts as killed, and nothing waits for whoever stopped it to let it go on.
            os::Waited::Stopped => os::signal(watcher, libc::SIGKILL)?,
        }
    }
}

impl Running {
    /// Waits until the watcher has ended the session: the program exited and nothing is left
    /// inside. Read stdout and stderr meanwhile, or a program that writes much never exits.
    pub fn wait(&mut self) -> io::Result<Ended> {
        if let Some(ended) = self.ended {
            return Ok(ended);
        }
        let ended = wait_for(self.watcher)?;
        self.ended = Some(ended);
        Ok(ended)
    }

    /// Call it whenever the program has come to rest, and run what it returns off the runtime
    /// before the program gets anything new to do. First everything dies that `ends` names. What
    /// is inside after that counts as left there on purpose. A program that stops a run does not
    /// see to that itself: macOS lets a child live on that is being forked while the program kills
    /// its process group. Processes that never left the program's own session are the program's.
    ///
    /// Fails when the watcher does not answer in time. End the session then.
    pub fn settle(&self, ends: Settle) -> impl FnOnce() -> io::Result<()> + Send + use<> {
        let lifeline = Arc::clone(&self.lifeline);
        move || {
            (&*lifeline).write_all(&[ends as u8])?;
            (&*lifeline).read_exact(&mut [0])
        }
    }

    /// Ends the session now: the watcher kills every process inside, then this returns.
    pub fn end(mut self) -> io::Result<Ended> {
        // Closes it for a `settle` that still waits as well. It fails if the watcher is gone.
        drop(self.lifeline.shutdown(Shutdown::Both));
        self.stdin = None;
        self.wait()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self.lifeline.shutdown(Shutdown::Both));
        if self.ended.is_none() {
            // Somebody has to reap the watcher, and to kill it if code inside has stopped it. If
            // no thread can be had, it stays until this process exits.
            let watcher = self.watcher;
            let reaper = std::thread::Builder::new().name("piecrust-reaper".to_owned());
            drop(reaper.spawn(move || wait_for(watcher)));
        }
    }
}
