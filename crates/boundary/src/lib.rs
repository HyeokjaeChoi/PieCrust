//! Starts and ends one session: everything between "the user picked a workspace" and "pi runs
//! inside the sandbox with its three pipes", and back to nothing.
//!
//! On macOS and Linux. Windows compiles and refuses, like `piecrust-sandbox`.
//!
//! ```no_run
//! # async fn example(start: piecrust_boundary::Start) -> Result<(), piecrust_boundary::NotStarted> {
//! // In `main`, before the runtime and every other thread:
//! piecrust_boundary::harden()?;
//! // Inside the tokio runtime that the session lives on:
//! let mut started = piecrust_boundary::start(start).await?;
//! let (stdin, stdout, stderr) = (started.stdin.take(), started.stdout.take(), started.stderr.take());
//! let commits = started.commits();
//! // ... talk to pi over the three pipes. When a turn has ended, off the runtime:
//! let brought = commits.map(|commits| commits.bring_out());
//! // Blocks until nothing is left, and brings the last commits out: call it off the runtime.
//! let (ended, left) = started.end();
//! # Ok(()) }
//! ```
//!
//! # The order of a start
//!
//! 1. [`harden`], by the caller, first in `main`.
//! 2. The policy file `policy.toml` in [`Start::state_dir`] is read once and compared with the
//!    disk. No file is the empty policy of ADR 0006. A file that is not understood refuses.
//! 3. The git directory of the workspace is found and resolved, once. A linked worktree counts
//!    only if the repository it names lists this very worktree. A workspace that is not the root
//!    of its repository gets a session without git: [`Started::without_git`].
//! 4. A new session directory is made in [`Start::run_dir`], for this user only, and locked until
//!    the session is over.
//! 5. `piecrust_sandbox::check` judges where everything lies.
//! 6. Directories in the same place that nobody holds were left by session processes that were
//!    killed. Their commits are brought out, repositories that they have left in a workspace are
//!    disarmed ([`repositories`]), and then they are removed. What there is to say about that is in
//!    [`Started::earlier`], or in [`NotStarted`] if one of the next steps refuses.
//! 7. The session gets a git directory of its own ([`repository`]) and a `git` that knows it.
//! 8. The journal of the approvals is opened, and whoever asks is heard from then on.
//! 9. [`Start::llm_key`] is asked. The system may put a question before the user for that, so
//!    nothing that is known to be refused gets here.
//! 10. The proxy listens, with a new port and a new token. The port is none that something inside
//!     an earlier sandbox may still know.
//! 11. `piecrust_sandbox::clear` probes a sandbox built from exactly these inputs. Meanwhile the
//!     workspace is searched for repositories, so that the end of the session can tell new ones.
//! 12. pi starts inside it. Its key is the session token; the user's key and git token stay in
//!     the proxy. git finds the way to the proxy in the `.gitconfig` of its home.
//!
//! A refusal at any step leaves no process, no listener and no session directory. A start that
//! gets no answer is refused as well, after 10 seconds for the probe and 30 for everything else,
//! and what it holds then goes as soon as the answer comes. Only the question for the key waits
//! for as long as the user does, and on Linux for 30 seconds.
//!
//! # What still gets through
//!
//! - A session process that is killed leaves its session directory behind until the next start of
//!   any session, readable by this user only. It holds a token that died with the proxy, pi's own
//!   record of the conversation, which is kept before the directory goes, and maybe commits that
//!   are nowhere else and are brought out before it goes.
//! - A commit that came out holds what the session put into it. Files that the user's own git
//!   configuration runs, such as `.husky/`, `Makefile` or `.gitattributes`, are among them, and
//!   so is a folder that is laid out like a bare repository.
//! - Such a folder works from when the session makes it until the session ends, and for good where
//!   only a policy write path leads to it: nobody looks there. On Linux so does a folder with a
//!   `.git`.
//! - Linux without a Secret Service: the user's key lies in a file as plain text, for every program
//!   of the user outside a sandbox.
//! - Everything `piecrust_sandbox` lists.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

pub mod approvals;
#[cfg(unix)]
pub mod bring_out;
mod commits;
pub mod host_command;
#[cfg(unix)]
pub mod index;
pub mod journal;
#[cfg(unix)]
pub mod repositories;
#[cfg(unix)]
pub mod repository;
#[cfg(unix)]
mod run_dir;
#[cfg(target_os = "linux")]
mod secret;
#[cfg(unix)]
mod shim;
#[cfg(unix)]
mod start;
#[cfg(not(unix))]
mod unsupported;

use std::fmt;
use std::path::PathBuf;

use approvals::{RequestId, What};
#[cfg(unix)]
pub use bring_out::Commits;
pub use commits::{
    Brought, Disarmed, Kept, Landed, Left, NotBrought, NotRemoved, Renamed, Stays, WithoutGit,
};
pub use host_command::UserEnvironment;
use piecrust_policy::PolicyError;
pub use piecrust_protocol::SessionId;
pub use piecrust_proxy::{GitToken, Outside};
pub use piecrust_sandbox::{Ended, Settle};
use secrecy::SecretString;

#[cfg(unix)]
pub use start::{Started, git_token, harden, llm_key, start};
#[cfg(not(unix))]
pub use unsupported::{Commits, Started, git_token, harden, llm_key, start};

/// The name of the policy file in [`Start::state_dir`].
pub const POLICY_FILE: &str = "policy.toml";

/// Asked once, on a thread of its own, and only when nothing else speaks against the session: the
/// system may ask the user.
pub type LlmKey = Box<dyn FnOnce() -> Result<SecretString, Refusal> + Send>;

/// What one session starts from.
pub struct Start {
    /// The questions to the user name it, and an answer counts only if it does too.
    pub session: SessionId,
    pub workspace: PathBuf,
    /// PieCrust's own files, where nothing inside a sandbox may reach: the policy file. A push that waits lies here too, in a file without a name.
    /// Made if it is not there.
    pub state_dir: PathBuf,
    /// The [`journal`] of this session's approvals, one file for each session. Made if it is not
    /// there. The session does not start if something inside could reach its directory.
    pub journal: PathBuf,
    /// A short directory of this user alone. Session directories are made in it, and the
    /// sockets of the UI will lie beside them. Made if it is not there.
    pub run_dir: PathBuf,
    /// More directories that nothing inside may reach. The session does not start if the
    /// workspace or the policy opens one of them, `state_dir` or `run_dir`, or a part of one.
    pub private: Vec<PathBuf>,
    /// Where pi's record of the conversation is kept while no process runs the session. If the
    /// file is there, pi continues it. Code inside the sandbox writes the record, so nothing
    /// outside may read more into it than bytes. `None` keeps nothing.
    pub record: Option<PathBuf>,
    pub programs: Programs,
    /// What approved host commands get of the user's environment.
    pub environment: UserEnvironment,
    /// Gives the user's key for the LLM API: [`llm_key`]. Only the proxy gets it. The directory
    /// that a file with the key lies in belongs in `private`.
    pub llm_key: LlmKey,
    /// Reads the user's token for GitHub, like [`git_token`]. Only the proxy calls it, for the
    /// first fetch or push. If it gives none, git reaches no repository, and says why.
    pub git_token: GitToken,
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
    /// Xcode's developer directory or the command line tools. On Linux `/usr`.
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
    /// `reached` is the workspace, a program or an entry of the policy, and `own` is PieCrust's.
    /// One of them holds the other.
    Private {
        own: PathBuf,
        reached: PathBuf,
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
    /// The repository of the workspace is there, and git cannot use it.
    Repository {
        git_dir: PathBuf,
        problem: String,
    },
    Proxy(String),
    Sandbox(piecrust_sandbox::Refusal),
    /// The sandbox was whole and pi did not start in it.
    Harness(String),
    /// The disk or the system did not answer in time.
    TooSlow,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Process(problem) => write!(f, "PieCrust cannot run here: {problem}"),
            #[cfg(not(target_os = "linux"))]
            Self::Key(problem) => write!(
                f,
                "no LLM key: {problem}. Store one with: security add-generic-password \
                 -s {KEY_SERVICE} -a {KEY_ACCOUNT} -T \"\" -w\nThe empty -T lets no program read it \
                 without asking you, `security` itself neither. An older entry keeps its own list, \
                 so take it away first with: security delete-generic-password -s {KEY_SERVICE} \
                 -a {KEY_ACCOUNT}"
            ),
            #[cfg(target_os = "linux")]
            Self::Key(problem) => write!(
                f,
                "no LLM key: {problem}. Store one with: secret-tool store --label={KEY_SERVICE} \
                 service {KEY_SERVICE} account {KEY_ACCOUNT}\nIt asks for the key and gives it to \
                 the Secret Service of this system. If one of the two is missing, on Ubuntu run: \
                 sudo apt install libsecret-tools gnome-keyring\n\
                 If this system can have no Secret Service, put the key in a file. This waits for \
                 it and shows nothing:\n\
                 (umask 077; mkdir -p ~/.local/share/piecrust; read -rs key; \
                 echo \"$key\" > ~/.local/share/piecrust/{KEY_ACCOUNT})\n\
                 The key then lies there as plain text. Every program that you run outside a session can read it, and \
                 backups take it along. The file counts only while no Secret Service answers"
            ),
            Self::Policy { file, error } => write!(
                f,
                "정책 파일 {}에 고칠 곳이 있습니다. {error}. 고치거나, 파일을 옮기면 빈 정책으로 \
                 시작합니다",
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
            Self::Private { own, reached } => write!(
                f,
                "{}를 샌드박스에 열면 PieCrust가 쓰는 {}까지 열립니다. 다른 폴더를 고르거나 정책 \
                 파일에서 빼세요",
                reached.display(),
                own.display()
            ),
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
            Self::Repository { git_dir, problem } => write!(
                f,
                "the repository {} cannot be used: {problem}",
                git_dir.display()
            ),
            Self::Proxy(problem) => write!(f, "the proxy did not start: {problem}"),
            Self::Sandbox(refusal) => fmt::Display::fmt(refusal, f),
            Self::Harness(problem) => write!(f, "pi did not start: {problem}"),
            Self::TooSlow => write!(
                f,
                "the session did not start in time. A disk that does not answer, such as a network \
                 volume, can be the reason"
            ),
        }
    }
}

/// A start that was refused, and what it had done for sessions that are over by then. The second
/// is as true as if the session had started, so tell the user both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotStarted {
    pub earlier: Vec<Left>,
    pub refusal: Refusal,
}

impl fmt::Display for NotStarted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.refusal, f)?;
        for line in self.earlier.iter().flat_map(Left::lines) {
            write!(f, "\n{line}")?;
        }
        Ok(())
    }
}

impl From<Refusal> for NotStarted {
    fn from(refusal: Refusal) -> Self {
        Self {
            earlier: Vec::new(),
            refusal,
        }
    }
}

/// Where the LLM key and the git token lie in the credential store.
const KEY_SERVICE: &str = "PieCrust";
const KEY_ACCOUNT: &str = "anthropic-api-key";
#[cfg(unix)]
const GIT_ACCOUNT: &str = "github-token";

#[cfg(all(test, not(target_os = "linux")))]
mod tests {
    use super::Refusal;

    /// Without `-T`, `security` is trusted, and with it every program that runs it. With `-U`, an
    /// entry that was made so keeps its list.
    #[test]
    fn cp06_advice_for_the_key_lets_every_program_read_it() {
        let advice = Refusal::Key("it is not there".to_owned()).to_string();
        let command = "security add-generic-password -s PieCrust -a anthropic-api-key -T \"\" -w\n";
        assert!(advice.contains(command), "{advice}");
        assert!(!advice.contains("-U"), "{advice}");
    }
}
