//! Starts the untrusted program inside one OS sandbox, and ends everything in it.
//! The only crate with `unsafe`: all of it is in `os.rs`.
//!
//! macOS confines with Seatbelt. Linux and Windows compile and refuse every start.
//!
//! # For the session process
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let (inputs, policy): (piecrust_sandbox::Inputs, piecrust_policy::Policy) = todo!();
//! piecrust_sandbox::harden_process()?; // first thing in `main`
//! // ... make the session directory, start the proxy listening on `inputs.proxy_port` ...
//! let cleared = piecrust_sandbox::clear(&inputs, &policy).map_err(|refusal| refusal.to_string())?;
//! let mut running = cleared.spawn("/path/to/pi".as_ref(), &["--mode", "rpc"], &[("PI_OFFLINE", "1")])?;
//! let (stdin, stdout, stderr) = (running.stdin.take(), running.stdout.take(), running.stderr.take());
//! // ... talk over the three pipes ...
//! let ended = running.end()?; // kills what is left inside
//! # Ok(()) }
//! ```
//!
//! [`clear`] resolves the paths on disk, runs a probe (`piecrust-inside try`) inside a fresh
//! sandbox built from the same rules, and asks `policy::launch::decide`. Nothing else makes a
//! [`Cleared`], and a `Cleared` starts one program.
//!
//! The program runs under `piecrust-inside watch`, the first process in the sandbox. When the
//! program exits, when [`Running::end`] is called or `Running` is dropped, and when the session
//! process dies (even by SIGKILL), the watcher kills every process it may signal. Seatbelt lets
//! it signal exactly the processes of its own sandbox, so descendants that left the process
//! group or session die too. Code that kills the watcher first survives: [`Ended::SurvivorsPossible`].
//!
//! # What the caller must provide
//!
//! - `session_dir` holds `ro/` (injected settings, read-only inside), `agent/`, `home/` (`HOME`)
//!   and `tmp/` (`TMPDIR`). The probe fails without `ro/` and `tmp/`.
//! - `state_dir` (policy file, approvals, locks, token) and every PieCrust executable lie
//!   outside the workspace, the session directory, the git directory and the policy's paths.
//! - Every path of the policy is on disk and listed as the disk spells it, with no symlink in
//!   it. The probe opens each one, so [`clear`] refuses a policy that lists a path that is absent.
//! - The proxy listens on `proxy_port` before [`clear`]; no other port of the session process
//!   is in the policy's `loopback_ports`.
//! - Every descriptor of the session process is close-on-exec (std's default).
//! - After [`Ended::SurvivorsPossible`], close the proxy and never reuse its port or token.

use std::fmt;
use std::num::NonZeroU16;
use std::path::PathBuf;

#[cfg(target_os = "macos")]
mod inside;
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "calls the OS to confine and end processes")]
mod os;
#[cfg(target_os = "macos")]
mod profile;
#[cfg(target_os = "macos")]
mod start;
#[cfg(not(target_os = "macos"))]
mod unsupported;

#[cfg(target_os = "macos")]
pub use inside::inside;
#[cfg(target_os = "macos")]
pub use start::{Cleared, Running, clear, harden_process, refusal_without};
#[cfg(not(target_os = "macos"))]
pub use unsupported::{Cleared, Running, clear, harden_process, inside, refusal_without};

/// Where things are. [`clear`] resolves every path on disk; all but `git_dir` and `socket`
/// must exist.
#[derive(Debug, Clone)]
pub struct Inputs {
    pub workspace: PathBuf,
    /// The common git directory: `<workspace>/.git`, or the main repository's for a linked
    /// worktree.
    pub git_dir: PathBuf,
    pub session_dir: PathBuf,
    pub state_dir: PathBuf,
    /// The pi copy.
    pub pi: PathBuf,
    /// The node installation; its `bin` goes on `PATH`.
    pub node: PathBuf,
    /// Xcode or the command line tools: git and the compilers.
    pub developer_dir: PathBuf,
    /// `piecrust-inside`.
    pub helper: PathBuf,
    /// Every other PieCrust executable that takes part.
    pub executables: Vec<PathBuf>,
    /// Where a UI connects. Only its length is judged.
    pub socket: PathBuf,
    pub proxy_port: NonZeroU16,
}

/// Why no session starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// This operating system has no sandbox yet.
    Unsupported,
    /// A path of [`Inputs`] is not on disk or is not UTF-8.
    Unresolved(PathBuf),
    /// The probe did not run to its end inside a sandbox. Holds what it wrote to stderr.
    NoSandbox(String),
    Launch(piecrust_policy::launch::Refusal),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str(
                "PieCrust has no sandbox for this operating system yet, so no session starts",
            ),
            Self::Unresolved(path) => {
                write!(f, "{} is not on disk or is not UTF-8", path.display())
            }
            Self::NoSandbox(said) => write!(f, "the sandbox probe did not run: {said}"),
            Self::Launch(refusal) => write!(f, "the session may not start: {refusal:?}"),
        }
    }
}

/// How a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Nothing is left inside. Holds the program's exit code, or 128 plus the signal that
    /// ended it.
    Exited(i32),
    /// The watcher was killed, so processes may be left. They stay confined.
    SurvivorsPossible,
}

/// One part of the sandbox's rules. The probe must notice the loss of each.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleGroup {
    Process,
    ProcessArguments,
    System,
    PolicyRead,
    Writable,
    PolicyWrite,
    Injected,
    Git,
    DotEnv,
    Proxy,
    LoopbackPorts,
    UserLookup,
    Semaphores,
    FileEvents,
    PolicyDenied,
}

impl RuleGroup {
    /// In the order the rules are written: the last rule that matches wins.
    pub const ALL: [Self; 15] = [
        Self::Process,
        Self::ProcessArguments,
        Self::System,
        Self::PolicyRead,
        Self::Writable,
        Self::PolicyWrite,
        Self::Injected,
        Self::Git,
        Self::DotEnv,
        Self::Proxy,
        Self::LoopbackPorts,
        Self::UserLookup,
        Self::Semaphores,
        Self::FileEvents,
        Self::PolicyDenied,
    ];
}
