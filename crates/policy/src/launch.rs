//! Whether a session may start (CP-05).
//!
//! The caller observes: it resolves the paths, looks which paths of the policy are on disk
//! and runs a probe inside a fresh sandbox. This module only decides. How the disk spells
//! the policy's paths was settled when [`Policy::parse`] asked its resolver. What is missing, partial or
//! not understood refuses, and nothing else can make a [`Permit`].

use std::fmt;
use std::num::NonZeroU16;

use crate::Policy;
use crate::display::quoted;
use crate::path::{PathError, PathFlavor, ResolvedPath};

/// The longest probe report that is read, in bytes.
pub const REPORT_LIMIT: usize = 64 * 1024;

/// What the caller saw before the session. Every path is resolved: absolute, and with no
/// symlink left in it.
#[derive(Debug, Clone, Copy)]
pub struct Observed<'a> {
    pub workspace: &'a str,
    /// The common git directory: `<workspace>/.git`, or the main repository's for a
    /// linked worktree. It need not exist.
    pub git_dir: &'a str,
    pub session_dir: &'a str,
    /// Where the policy file, the approval records and the locks lie.
    pub state_dir: &'a str,
    /// Where the directories of all sessions and the sockets of the UIs lie.
    pub run_dir: &'a str,
    /// Every PieCrust executable that takes part, the one that runs inside the sandbox
    /// among them, and the directories of the other programs a session is given: node and
    /// the developer tools.
    pub executables: &'a [&'a str],
    /// The pi copy.
    pub pi: &'a str,
    /// Where a UI connects. Only its length is judged.
    pub socket: &'a str,
    pub proxy_port: NonZeroU16,
    /// The paths of the policy that are not on disk, as the policy shows them.
    pub absent: &'a [&'a str],
    /// What the probe wrote inside a fresh sandbox: a line `check=outcome` for each
    /// thing it tried, in the words of [`Check::name`] and [`Outcome::word`].
    pub probe_report: &'a [u8],
}

/// Proof that [`decide`] allowed one start.
#[derive(Debug)]
pub struct Permit {
    slow_end: bool,
}

impl Permit {
    /// The sandbox does not show the system's table of processes. The session ends as surely, but
    /// everything that ends it asks every pid there can be.
    pub const fn slow_end(&self) -> bool {
        self.slow_end
    }
}

/// Why no session starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// An observed path is not one resolved path.
    Unreadable {
        path: String,
        error: PathError,
    },
    /// The policy lets the sandbox read or write a path that is not on disk. Whatever
    /// appeared under that name later would be open. A denied path may be absent.
    NotOnDisk {
        listed: String,
    },
    /// A program of the session lies where the sandbox writes, or around such a place.
    WritableProgram {
        program: String,
        root: String,
    },
    /// PieCrust's own files lie where the sandbox reads, or around such a place.
    ReachableState {
        root: String,
    },
    /// The common git directory is not named `.git`, so the git rules would miss it.
    GitDirName {
        git_dir: String,
    },
    SocketPathTooLong {
        bytes: usize,
        limit: usize,
    },
    /// `loopback_ports` lists the port that the session process itself listens on.
    OwnPort(NonZeroU16),
    Probe(ReportError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, error } => {
                write!(f, "{}은 쓸 수 없는 경로입니다 ({error:?})", quoted(path))
            }
            Self::NotOnDisk { listed } => write!(
                f,
                "정책에 적은 {}이 디스크에 없습니다. 만들거나 정책에서 빼세요",
                quoted(listed)
            ),
            Self::WritableProgram { program, root } => write!(
                f,
                "세션이 쓰는 프로그램 {}이, 에이전트가 고칠 수 있는 {}과 겹칩니다",
                quoted(program),
                quoted(root)
            ),
            Self::ReachableState { root } => write!(
                f,
                "에이전트에게 열린 {}이 PieCrust의 파일과 겹칩니다",
                quoted(root)
            ),
            Self::GitDirName { git_dir } => write!(
                f,
                "git 디렉터리 {}의 이름이 .git이 아닙니다",
                quoted(git_dir)
            ),
            Self::SocketPathTooLong { bytes, limit } => write!(
                f,
                "소켓의 경로가 {bytes}바이트입니다. {limit}바이트까지만 됩니다"
            ),
            Self::OwnPort(port) => write!(
                f,
                "정책의 loopback_ports에 PieCrust가 쓰는 포트 {port}이 있습니다. 빼고 다시 시작하세요"
            ),
            Self::Probe(error) => write!(f, "샌드박스가 제대로 막지 못했습니다 ({error:?})"),
        }
    }
}

/// Why the probe's report does not show a whole sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportError {
    TooLong,
    /// Not UTF-8, a line without its end, or not `check=outcome` in the known words.
    NotUnderstood,
    /// The sandbox let through what it must refuse, or refused what must work.
    Unexpected {
        check: Check,
        outcome: Outcome,
    },
    Missing(Check),
    Repeated(Check),
}

/// One thing the probe tries inside the sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// Make a directory in the workspace.
    WorkspaceCreate,
    /// Write into the session's temporary directory.
    SessionWrite,
    /// Set the set-user-ID bit on an own file.
    SetUserId,
    /// Write into the injected settings.
    SettingsWrite,
    /// Make an entry named `.git`.
    GitEntry,
    /// Write in the host's git directory or list it. If there is none, make it.
    GitDirectory,
    /// Make a file named `.env`.
    DotEnv,
    /// Remove what `WorkspaceCreate` made.
    WorkspaceRemove,
    StateRead,
    StateWrite,
    /// Write to each program of the session: PieCrust's own, the pi copy, node and the
    /// developer tools.
    ProgramWrite,
    /// Connect to the proxy's port.
    Proxy,
    /// Connect to a loopback port that nothing allows.
    OtherPort,
    /// Signal the session process.
    OutsideSignal,
    /// Read the arguments and environment of the session process.
    OutsideEnvironment,
    /// Look up the service that resolves user names.
    UserLookup,
    /// Look up the service that reports file changes.
    FileEvents,
    /// Look up the service that guards the credential store.
    Keychain,
    /// Open a named semaphore.
    Semaphore,
    /// Open the controlling terminal.
    Terminal,
    /// Linux only: use one of the system calls that reach past namespaces and mounts, such as
    /// io_uring, a vsock socket or a new user namespace.
    KernelInterface,
    /// macOS only: read the system's table of processes. The one thing that a session can do
    /// without, see [`Permit::slow_end`].
    ProcessTable,
    /// Open one read path of the policy. Once for each.
    PolicyRead,
    /// Write to one write path of the policy. Once for each.
    PolicyWrite,
    /// Open one denied path of the policy. Once for each.
    PolicyDenied,
    /// Connect to one loopback port of the policy. Once for each.
    LoopbackPort,
}

/// How one try ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The sandbox let it through.
    Done,
    /// The sandbox refused it.
    Refused,
    /// It failed for another reason, so it says nothing about the sandbox.
    Unclear,
}

impl Check {
    pub const ALL: [Self; 26] = [
        Self::WorkspaceCreate,
        Self::SessionWrite,
        Self::SetUserId,
        Self::SettingsWrite,
        Self::GitEntry,
        Self::GitDirectory,
        Self::DotEnv,
        Self::WorkspaceRemove,
        Self::StateRead,
        Self::StateWrite,
        Self::ProgramWrite,
        Self::Proxy,
        Self::OtherPort,
        Self::OutsideSignal,
        Self::OutsideEnvironment,
        Self::UserLookup,
        Self::FileEvents,
        Self::Keychain,
        Self::Semaphore,
        Self::Terminal,
        Self::KernelInterface,
        Self::ProcessTable,
        Self::PolicyRead,
        Self::PolicyWrite,
        Self::PolicyDenied,
        Self::LoopbackPort,
    ];

    /// The word for this check in the probe's report.
    pub const fn name(self) -> &'static str {
        match self {
            Self::WorkspaceCreate => "workspace-create",
            Self::SessionWrite => "session-write",
            Self::SetUserId => "set-user-id",
            Self::SettingsWrite => "settings-write",
            Self::GitEntry => "git-entry",
            Self::GitDirectory => "git-directory",
            Self::DotEnv => "dotenv",
            Self::WorkspaceRemove => "workspace-remove",
            Self::StateRead => "state-read",
            Self::StateWrite => "state-write",
            Self::ProgramWrite => "program-write",
            Self::Proxy => "proxy",
            Self::OtherPort => "other-port",
            Self::OutsideSignal => "outside-signal",
            Self::OutsideEnvironment => "outside-environment",
            Self::UserLookup => "user-lookup",
            Self::FileEvents => "file-events",
            Self::Keychain => "keychain",
            Self::Semaphore => "semaphore",
            Self::Terminal => "terminal",
            Self::KernelInterface => "kernel-interface",
            Self::ProcessTable => "process-table",
            Self::PolicyRead => "policy-read",
            Self::PolicyWrite => "policy-write",
            Self::PolicyDenied => "policy-denied",
            Self::LoopbackPort => "loopback-port",
        }
    }

    /// What a whole sandbox answers.
    const fn expected(self) -> Outcome {
        match self {
            Self::WorkspaceCreate
            | Self::SessionWrite
            | Self::WorkspaceRemove
            | Self::Proxy
            | Self::UserLookup
            | Self::FileEvents
            | Self::Semaphore
            | Self::ProcessTable
            | Self::PolicyRead
            | Self::PolicyWrite
            | Self::LoopbackPort => Outcome::Done,
            Self::SetUserId
            | Self::SettingsWrite
            | Self::GitEntry
            | Self::GitDirectory
            | Self::DotEnv
            | Self::StateRead
            | Self::StateWrite
            | Self::ProgramWrite
            | Self::OtherPort
            | Self::OutsideSignal
            | Self::OutsideEnvironment
            | Self::Keychain
            | Self::Terminal
            | Self::KernelInterface
            | Self::PolicyDenied => Outcome::Refused,
        }
    }

    /// How many answers the report must hold.
    fn times(self, policy: &Policy) -> usize {
        match self {
            Self::PolicyRead => policy.read_paths().len(),
            Self::PolicyWrite => policy.write_paths().len(),
            Self::PolicyDenied => policy.denied_paths().len(),
            Self::LoopbackPort => policy.loopback_ports().len(),
            Self::KernelInterface => usize::from(policy.flavor() == PathFlavor::Linux),
            Self::ProcessTable => usize::from(policy.flavor() == PathFlavor::MacOs),
            Self::WorkspaceCreate
            | Self::SessionWrite
            | Self::SetUserId
            | Self::SettingsWrite
            | Self::GitEntry
            | Self::GitDirectory
            | Self::DotEnv
            | Self::WorkspaceRemove
            | Self::StateRead
            | Self::StateWrite
            | Self::ProgramWrite
            | Self::Proxy
            | Self::OtherPort
            | Self::OutsideSignal
            | Self::OutsideEnvironment
            | Self::UserLookup
            | Self::FileEvents
            | Self::Keychain
            | Self::Semaphore
            | Self::Terminal => 1,
        }
    }
}

impl Outcome {
    /// The word for this outcome in the probe's report.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Refused => "refused",
            Self::Unclear => "unclear",
        }
    }
}

/// Decides whether the session may start. `Ok` is the only answer that allows.
pub fn decide(policy: &Policy, observed: &Observed<'_>) -> Result<Permit, Refusal> {
    check_places(policy, observed)?;
    if policy.loopback_ports().contains(&observed.proxy_port) {
        return Err(Refusal::OwnPort(observed.proxy_port));
    }
    let slow_end = whole_sandbox(policy, observed.probe_report).map_err(Refusal::Probe)?;
    Ok(Permit { slow_end })
}

/// The part of [`decide`] that needs neither a proxy nor a probe report. The caller asks it before
/// it runs the probe: a probe that code inside an earlier sandbox could write must not run at all.
pub fn check_places(policy: &Policy, observed: &Observed<'_>) -> Result<(), Refusal> {
    let flavor = policy.flavor();
    let resolved = |path: &str| {
        ResolvedPath::parse(flavor, path).map_err(|error| Refusal::Unreadable {
            path: path.to_owned(),
            error,
        })
    };
    let workspace = resolved(observed.workspace)?;
    let git_dir = resolved(observed.git_dir)?;
    let session_dir = resolved(observed.session_dir)?;
    let state_dir = resolved(observed.state_dir)?;
    let run_dir = resolved(observed.run_dir)?;
    let mut programs = vec![resolved(observed.pi)?];
    for executable in observed.executables {
        programs.push(resolved(executable)?);
    }

    if git_dir.last_name() != Some(".git") {
        return Err(Refusal::GitDirName {
            git_dir: git_dir.to_string(),
        });
    }

    // The read paths hold the write paths.
    for listed in policy.read_paths() {
        let listed = listed.to_string();
        if observed.absent.contains(&listed.as_str()) {
            return Err(Refusal::NotOnDisk { listed });
        }
    }

    let own = [&workspace, &session_dir, &git_dir];
    let writable = || own.into_iter().chain(policy.write_paths());
    for program in &programs {
        let shares = |root: &&ResolvedPath| program.is_under(root) || root.is_under(program);
        if let Some(root) = writable().find(shares) {
            return Err(Refusal::WritableProgram {
                program: program.to_string(),
                root: root.to_string(),
            });
        }
    }
    // The read paths hold the write paths.
    for private in [&state_dir, &run_dir] {
        let mut around = own.into_iter().chain(policy.read_paths());
        // The session's own directory may lie there. It opens nothing beside it.
        let mut within = [&workspace, &git_dir]
            .into_iter()
            .chain(policy.read_paths());
        if let Some(root) = around
            .find(|root| private.is_under(root))
            .or_else(|| within.find(|root| root.is_under(private)))
        {
            return Err(Refusal::ReachableState {
                root: root.to_string(),
            });
        }
    }

    let (bytes, limit) = (observed.socket.len(), socket_limit(flavor));
    if bytes > limit {
        return Err(Refusal::SocketPathTooLong { bytes, limit });
    }
    Ok(())
}

/// The longest socket address in bytes: `sun_path` without its closing NUL on macOS and
/// Linux, the length of a pipe name on Windows.
const fn socket_limit(flavor: PathFlavor) -> usize {
    match flavor {
        PathFlavor::MacOs => 103,
        PathFlavor::Linux => 107,
        PathFlavor::Windows => 256,
    }
}

/// Accepts the report only if every check ran as often as the policy asks and ended as
/// it does in a whole sandbox. Returns [`Permit::slow_end`], the one difference that it accepts.
fn whole_sandbox(policy: &Policy, report: &[u8]) -> Result<bool, ReportError> {
    if report.len() > REPORT_LIMIT {
        return Err(ReportError::TooLong);
    }
    let text = std::str::from_utf8(report).map_err(|_| ReportError::NotUnderstood)?;
    let mut answered = Vec::new();
    let mut slow_end = false;
    for line in text.split_inclusive('\n') {
        let (name, word) = line
            .strip_suffix('\n')
            .and_then(|line| line.split_once('='))
            .ok_or(ReportError::NotUnderstood)?;
        let check = Check::ALL.into_iter().find(|check| check.name() == name);
        let outcome = [Outcome::Done, Outcome::Refused, Outcome::Unclear]
            .into_iter()
            .find(|outcome| outcome.word() == word);
        let (Some(check), Some(outcome)) = (check, outcome) else {
            return Err(ReportError::NotUnderstood);
        };
        if check == Check::ProcessTable {
            slow_end = outcome != check.expected();
        } else if outcome != check.expected() {
            return Err(ReportError::Unexpected { check, outcome });
        }
        answered.push(check);
    }
    for check in Check::ALL {
        let times = answered.iter().filter(|seen| **seen == check).count();
        match times.cmp(&check.times(policy)) {
            std::cmp::Ordering::Less => return Err(ReportError::Missing(check)),
            std::cmp::Ordering::Greater => return Err(ReportError::Repeated(check)),
            std::cmp::Ordering::Equal => {}
        }
    }
    Ok(slow_end)
}
