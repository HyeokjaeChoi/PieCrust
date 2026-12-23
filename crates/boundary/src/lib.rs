//! Starts and ends one session: everything between "the user picked a workspace" and "pi runs
//! inside the sandbox with its three pipes", and back to nothing.
//!
//! macOS only so far. Linux and Windows compile and refuse, like `piecrust-sandbox`.
//!
//! ```no_run
//! # async fn example(start: piecrust_boundary::Start) -> Result<(), piecrust_boundary::Refusal> {
//! // In `main`, before the runtime and every other thread:
//! piecrust_boundary::harden()?;
//! // Inside the tokio runtime that the session lives on:
//! let mut started = piecrust_boundary::start(start).await?;
//! let (stdin, stdout, stderr) = (started.stdin.take(), started.stdout.take(), started.stderr.take());
//! // ... talk to pi over the three pipes ...
//! let ended = started.end(); // blocks until nothing is left: call it off the runtime
//! # Ok(()) }
//! ```
//!
//! # The order of a start
//!
//! 1. [`harden`], by the caller, first in `main`.
//! 2. The policy file `policy.toml` in [`Start::state_dir`] is read once and compared with the
//!    disk. No file is the empty policy of ADR 0006. A file that is not understood refuses.
//! 3. The common git directory of the workspace is found. A linked worktree counts only if the
//!    repository it names lists this very worktree.
//! 4. A new session directory is made in [`Start::run_dir`], for this user only.
//! 5. The journal of the approvals is opened, and whoever asks is heard from then on.
//! 6. The proxy listens, with a new port and a new token.
//! 7. `piecrust_sandbox::clear` probes a sandbox built from exactly these inputs.
//! 8. pi starts inside it. Its key is the session token; the user's key and git token stay in
//!    the proxy. git finds the way to the proxy in the `.gitconfig` of its home.
//!
//! A refusal at any step leaves no process, no listener and no session directory.
//!
//! # What still gets through
//!
//! - A session process that is killed leaves its session directory behind, readable by this
//!   user only. It holds pi's own record of the conversation and a token that died with the
//!   proxy. Nothing sweeps such directories yet.
//! - Everything `piecrust_sandbox` lists.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

pub mod approvals;
pub mod journal;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod unsupported;

use std::fmt;
use std::path::PathBuf;

use approvals::{RequestId, What};
use piecrust_policy::PolicyError;
pub use piecrust_proxy::Outside;
pub use piecrust_sandbox::Ended;
use secrecy::SecretString;

#[cfg(target_os = "macos")]
pub use macos::{Started, git_token, harden, llm_key, start};
#[cfg(not(target_os = "macos"))]
pub use unsupported::{Started, git_token, harden, llm_key, start};

/// The name of the policy file in [`Start::state_dir`].
pub const POLICY_FILE: &str = "policy.toml";

/// What one session starts from.
#[derive(Debug)]
pub struct Start {
    pub workspace: PathBuf,
    /// PieCrust's own files, where nothing inside a sandbox may reach: the policy file now,
    /// approvals and locks later. A push that waits lies here too, in a file without a name.
    /// Made if it is not there.
    pub state_dir: PathBuf,
    /// The [`journal`] of this session's approvals, one file for each session, in `state_dir`
    /// or elsewhere out of reach of the sandbox. Made if it is not there.
    pub journal: PathBuf,
    /// A short directory of this user alone. Session directories are made in it, and the
    /// sockets of the UI will lie beside them. Made if it is not there.
    pub run_dir: PathBuf,
    pub programs: Programs,
    /// The user's key for the LLM API, from [`llm_key`]. Only the proxy gets it.
    pub llm_key: SecretString,
    /// The user's token for GitHub, from [`git_token`]. Only the proxy gets it. Without one, only
    /// what everybody may read can be fetched.
    pub git_token: Option<SecretString>,
    /// `Outside::real()`, or the fake of a test.
    pub outside: Outside,
}

/// The programs that take part. None may lie where the sandbox writes.
#[derive(Debug, Clone)]
pub struct Programs {
    /// The pi copy: a directory that holds pi and everything pi loads.
    pub pi: PathBuf,
    /// pi's `cli.js` inside the copy, with no symlink on the way.
    pub pi_cli: PathBuf,
    /// The node installation, which has `bin/node`.
    pub node: PathBuf,
    /// Xcode's developer directory or the command line tools.
    pub developer_dir: PathBuf,
    /// The executable that is `piecrust-inside` when its first argument is `try` or `watch`.
    pub helper: PathBuf,
    /// Every other PieCrust executable that takes part.
    pub executables: Vec<PathBuf>,
}

/// Why no session starts. Each says what the user can do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The process could not protect itself, or this system has no sandbox yet.
    Process(String),
    /// The credential store gave no key.
    Key(String),
    /// The credential store has a git token and did not give it.
    GitToken(String),
    Policy {
        file: PathBuf,
        error: PolicyError,
    },
    /// The policy file is there and cannot be read as text of a sensible size.
    PolicyFile {
        file: PathBuf,
        problem: String,
    },
    /// A directory of PieCrust's own cannot be made or is open to other users.
    Directory {
        path: PathBuf,
        problem: String,
    },
    /// `.git` in the workspace is neither a git directory nor the file of a worktree that the
    /// repository it names knows about.
    Git(PathBuf),
    /// The journal of the approvals cannot be used, so nobody could say what already ran.
    Approvals {
        journal: PathBuf,
        problem: String,
        /// What ran or may have run and nobody knows how it went, if the journal says so. Show
        /// all of it.
        unknown: Vec<(RequestId, What)>,
    },
    Proxy(String),
    Sandbox(piecrust_sandbox::Refusal),
    /// The sandbox was whole and pi did not start in it.
    Harness(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Process(problem) => write!(f, "PieCrust cannot run here: {problem}"),
            Self::Key(problem) => write!(
                f,
                "no LLM key: {problem}. Store one with: security add-generic-password -U \
                 -s {KEY_SERVICE} -a {KEY_ACCOUNT} -w"
            ),
            Self::GitToken(problem) => write!(
                f,
                "the git token cannot be read: {problem}. Allow it, or remove the entry \
                 {GIT_ACCOUNT} of {KEY_SERVICE} to go on without one"
            ),
            Self::Policy { file, error } => write!(
                f,
                "the policy file {} is not accepted: {error:?}. Correct it, or move it away to \
                 start with the empty policy",
                file.display()
            ),
            Self::PolicyFile { file, problem } => {
                write!(
                    f,
                    "the policy file {} cannot be read: {problem}. It must be a text file itself, \
                     not a link to one",
                    file.display()
                )
            }
            Self::Directory { path, problem } => write!(f, "{}: {problem}", path.display()),
            Self::Git(link) => write!(
                f,
                "{} is a link, or the repository it names does not list this folder as its \
                 worktree. Start the session in the main checkout, or make the worktree with git",
                link.display()
            ),
            Self::Approvals {
                journal,
                problem,
                unknown,
            } => {
                write!(
                    f,
                    "{problem}. Move {} away to go on without it",
                    journal.display()
                )?;
                for (_, what) in unknown {
                    write!(f, "\nnobody knows how this went: {what}")?;
                }
                Ok(())
            }
            Self::Proxy(problem) => write!(f, "the proxy did not start: {problem}"),
            Self::Sandbox(refusal) => fmt::Display::fmt(refusal, f),
            Self::Harness(problem) => write!(f, "pi did not start: {problem}"),
        }
    }
}

/// Where the LLM key and the git token lie in the credential store.
const KEY_SERVICE: &str = "PieCrust";
const KEY_ACCOUNT: &str = "anthropic-api-key";
const GIT_ACCOUNT: &str = "github-token";
