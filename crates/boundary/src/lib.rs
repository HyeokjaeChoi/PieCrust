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
//!    disk. No file is the empty policy of ADR 0006. A file that is not understood refuses. So is
//!    `mcp.toml`, the servers of ADR 0011: no file is no server.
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
//! 7. The session gets a git directory of its own ([`repository`]) and a `git` that knows it. The
//!    user's git says who the user is.
//! 8. The journal of the approvals is opened, and whoever asks is heard from then on.
//! 9. [`Start::llm_key`] is asked. The system may put a question before the user for that, so
//!    nothing that is known to be refused gets here.
//! 10. The proxy listens, with a new port and a new token. The port is none that something inside
//!     an earlier sandbox may still know.
//! 11. `piecrust_sandbox::clear` probes a sandbox built from exactly these inputs. Meanwhile the
//!     workspace is searched for repositories, so that the end of the session can tell new ones.
//! 12. pi starts inside it. Its key is the session token; the user's key and git token stay in
//!     the proxy. git finds the way to the proxy, and who makes a commit, in the `.gitconfig` of
//!     its home.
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

#[cfg(unix)]
pub mod apart;
pub mod approvals;
#[cfg(unix)]
mod attach;
#[cfg(unix)]
mod author;
#[cfg(unix)]
pub mod bring_out;
mod commits;
mod costs;
#[cfg(unix)]
pub mod doctor;
mod environment;
#[cfg(unix)]
mod files;
pub mod host_command;
#[cfg(unix)]
pub mod index;
#[cfg(unix)]
mod instructions;
pub mod journal;
#[cfg(unix)]
pub mod kept;
mod mcp;
#[cfg(unix)]
mod memory;
#[cfg(unix)]
mod oauth;
#[cfg(unix)]
pub mod points;
#[cfg(unix)]
pub mod repositories;
#[cfg(unix)]
pub mod repository;
#[cfg(unix)]
mod run_dir;
#[cfg(unix)]
mod searches;
#[cfg(target_os = "linux")]
mod secret;
#[cfg(unix)]
mod servers;
#[cfg(unix)]
mod shim;
#[cfg(unix)]
mod skills;
#[cfg(unix)]
mod start;
#[cfg(unix)]
mod terminal;
#[cfg(not(unix))]
mod unsupported;
#[cfg(unix)]
mod versions;

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use approvals::{RequestId, What};
#[cfg(unix)]
pub use attach::Attachments;
#[cfg(unix)]
pub use bring_out::Commits;
pub use commits::{
    Brought, Disarmed, Kept, Landed, Left, NotBrought, NotRemoved, Renamed, Stays, WithoutGit,
};
pub use costs::{CostNews, Costs, not_chosen};
pub use environment::Surroundings;
#[cfg(unix)]
pub use files::Files;
pub use host_command::UserEnvironment;
pub use mcp::MCP_FILE;
#[cfg(unix)]
pub use memory::Notes;
#[cfg(unix)]
pub use oauth::sign_ins;
use piecrust_core::status::Effort;
use piecrust_policy::PolicyError;
use piecrust_policy::makers::Maker;
pub use piecrust_protocol::SessionId;
pub use piecrust_proxy::{GitToken, McpToken, Outside, SignIns};
pub use piecrust_sandbox::{Ended, Settle};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
#[cfg(unix)]
pub use servers::Servers;
#[cfg(unix)]
pub use versions::node_version;

#[cfg(unix)]
pub use start::{Started, git_token, harden, has_llm_key, llm_key, mcp_token, start};
#[cfg(unix)]
pub use terminal::Terminal;
#[cfg(not(unix))]
pub use unsupported::{
    Attachments, Commits, Files, Notes, Servers, Started, Terminal, git_token, harden, llm_key,
    mcp_token, start,
};

/// The name of the policy file in [`Start::state_dir`].
pub use piecrust_protocol::POLICY_FILE;

/// Gives the user's key for the API of a maker, on a thread of its own: the system may ask the
/// user. It is asked for the maker of the first model, and only when nothing else speaks against
/// the session, and then for each one that the user chooses a model of.
pub type LlmKey = Arc<dyn Fn(&'static Maker) -> Result<SecretString, Refusal> + Send + Sync>;

/// Whether the user has a key for the API of a maker, `None` if nobody can say. The key is not
/// read.
pub type HasLlmKey = Box<dyn Fn(&'static Maker) -> Option<bool> + Send>;

/// What one session starts from.
pub struct Start {
    /// The questions to the user name it, and an answer counts only if it does too.
    pub session: SessionId,
    pub workspace: PathBuf,
    /// If that folder was made for this session. Its files are put there if they are not yet.
    #[cfg(unix)]
    pub apart: Option<apart::Apart>,
    /// PieCrust's own files, where nothing inside a sandbox may reach: the policy file. A push that waits lies here too, in a file without a name.
    /// Made if it is not there. Of a folder that was made for a session, the one of the folder that
    /// the user chose.
    pub state_dir: PathBuf,
    /// The instructions of the user for every session, a file outside every workspace. No file is
    /// none.
    pub instructions: PathBuf,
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
    /// Where the session is kept, beside others, if it is. Only then its files are taken before and
    /// after each run ([`points`]), and only `record` lies there.
    #[cfg(unix)]
    pub places: Option<piecrust_protocol::Places>,
    /// What pi begins with if the record does not say it.
    pub choice: Choice,
    pub programs: Programs,
    /// What approved host commands get of the user's environment.
    pub environment: UserEnvironment,
    /// [`llm_key`]. Only the proxy gets what it gives. The directory that a file with a key lies in
    /// belongs in `private`.
    pub llm_key: LlmKey,
    /// [`has_llm_key`]. pi offers the models of these makers.
    pub has_llm_key: HasLlmKey,
    /// Reads the user's token for GitHub, like [`git_token`]. Only the proxy calls it, for the
    /// first fetch or push. If it gives none, git reaches no repository, and says why.
    pub git_token: GitToken,
    /// Reads the user's token for the MCP server at an address, like [`mcp_token`]. Only the proxy
    /// calls it, once for each server.
    pub mcp_token: McpToken,
    /// Where the user's sign-ins at MCP servers are kept: [`sign_ins`]. Only the proxy uses it.
    pub sign_ins: Arc<dyn SignIns>,
    /// `Outside::real()`, or the fake of a test.
    pub outside: Outside,
}

/// The model of a conversation and how much it thinks. Without them the one that `PieCrust` begins
/// with, and as much as pi thinks right for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub model: Option<String>,
    pub effort: Option<Effort>,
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
    /// The executable that is `piecrust-inside` when its first argument is `try`, `watch` or
    /// `read`.
    pub helper: PathBuf,
    /// Every other PieCrust executable that takes part.
    pub executables: Vec<PathBuf>,
}

/// Why no session starts. Each says what the user can do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The process could not protect itself, or this system has no sandbox yet.
    Process(String),
    /// The user has put no key of this maker anywhere.
    NoKey {
        maker: &'static Maker,
        problem: String,
    },
    /// It is there, or may be, and cannot be read. The reason holds nothing of the key.
    Key {
        maker: &'static Maker,
        problem: String,
    },
    Policy {
        file: PathBuf,
        error: PolicyError,
    },
    /// `mcp.toml` is there and was not accepted.
    Mcp {
        file: PathBuf,
        problem: String,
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
    /// What the session has searched the web for cannot be read, so the user could not see all of
    /// it.
    Searches,
    /// The repository of the workspace is there, and git cannot use it.
    Repository {
        git_dir: PathBuf,
        problem: String,
    },
    Proxy(String),
    Sandbox(piecrust_sandbox::Refusal),
    /// The session was to have a folder of its own, and has none. Holds why.
    Apart(String),
    /// The sandbox was whole and pi did not start in it.
    Harness(String),
    /// The disk or the system did not answer in time.
    TooSlow,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Process(problem) => {
                write!(f, "여기서는 PieCrust를 실행할 수 없습니다: {problem}")
            }
            Self::NoKey { maker, problem } => write!(
                f,
                "{}의 API key가 없습니다. 터미널에서 이 명령을 실행하세요.\n{}\n까닭: {problem}.\n{}",
                maker.name,
                put_key(maker),
                about_key(maker)
            ),
            Self::Key { maker, problem } => write!(
                f,
                "{}의 API key를 읽지 못했습니다: {problem}. 허용하지 않았다면 다시 시도할 때 \
                 허용하세요. 다시 넣으려면 터미널에서 이 명령을 실행하세요.\n{}\n{}",
                maker.name,
                put_key_again(maker),
                about_key(maker)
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
                    "정책 파일 {}을 읽을 수 없습니다: {problem}. link가 아닌 텍스트 파일이어야 합니다",
                    file.display()
                )
            }
            Self::Mcp { file, problem } => write!(
                f,
                "MCP 설정 {}에 고칠 곳이 있습니다. {problem}. 고치거나, 파일을 옮기면 MCP 서버 없이 \
                 시작합니다",
                file.display()
            ),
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
                "{}이 link이거나, 거기 적힌 저장소가 이 폴더를 worktree로 알지 못합니다. 원래 \
                 checkout에서 시작하거나 git으로 worktree를 만드세요",
                link.display()
            ),
            Self::Approvals {
                journal,
                problem,
                unknown,
            } => {
                write!(
                    f,
                    "{problem}. 기록 없이 이어 가려면 {}을 다른 곳으로 옮기세요",
                    journal.display()
                )?;
                for (_, what) in unknown {
                    write!(f, "\n결과를 모르는 일: {what}")?;
                }
                Ok(())
            }
            Self::Searches => f.write_str(
                "이 세션에서 검색한 목록을 읽을 수 없습니다. 새 세션에서는 켤 수 있습니다",
            ),
            Self::Repository { git_dir, problem } => write!(
                f,
                "저장소 {}을 쓸 수 없습니다: {problem}",
                git_dir.display()
            ),
            Self::Proxy(problem) => write!(f, "proxy가 시작되지 않았습니다: {problem}"),
            Self::Sandbox(refusal) => fmt::Display::fmt(refusal, f),
            Self::Apart(problem) => write!(f, "전용 폴더를 만들지 못했습니다: {problem}"),
            Self::Harness(problem) => write!(f, "pi가 시작되지 않았습니다: {problem}"),
            Self::TooSlow => write!(
                f,
                "세션이 제때 시작되지 않았습니다. 네트워크 볼륨처럼 응답하지 않는 디스크 때문일 수 \
                 있습니다"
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

/// Where the LLM keys and the git token lie in the credential store.
const KEY_SERVICE: &str = "PieCrust";

/// How the user puts the key of this maker there, in a line of its own.
#[cfg(not(target_os = "linux"))]
fn put_key(maker: &Maker) -> String {
    let account = maker.account();
    format!("security add-generic-password -s {KEY_SERVICE} -a {account} -T \"\" -w")
}

/// The same where one may be there already. `security` puts none beside an old one, and with `-U`
/// the old one would keep the list of who may read it.
#[cfg(not(target_os = "linux"))]
fn put_key_again(maker: &Maker) -> String {
    let (account, put) = (maker.account(), put_key(maker));
    format!("security delete-generic-password -s {KEY_SERVICE} -a {account} && {put}")
}

/// What to know about it.
#[cfg(not(target_os = "linux"))]
fn about_key(_maker: &Maker) -> String {
    "명령이 key를 물으면 붙여 넣고 Enter를 누르세요. 입력한 글자는 보이지 않습니다.\n-T를 비워 \
     두면 `security`까지 모든 프로그램이 key를 읽기 전에 사용자에게 묻습니다"
        .to_owned()
}

/// How the user puts the key of this maker there, in a line of its own.
#[cfg(target_os = "linux")]
fn put_key(maker: &Maker) -> String {
    let account = maker.account();
    format!("secret-tool store --label={KEY_SERVICE} service {KEY_SERVICE} account {account}")
}

/// The same where one may be there already, which this replaces.
#[cfg(target_os = "linux")]
fn put_key_again(maker: &Maker) -> String {
    put_key(maker)
}

/// What to know about it.
#[cfg(target_os = "linux")]
fn about_key(maker: &Maker) -> String {
    format!(
        "명령이 key를 물으면 붙여 넣으세요. 이 시스템의 Secret Service에 들어갑니다.\nsecret-tool이나 \
         Secret Service가 없으면 Ubuntu에서는: sudo apt install libsecret-tools gnome-keyring\nSecret \
         Service를 둘 수 없는 시스템이면 파일에 넣으세요. 이 명령은 입력을 기다리고, 입력한 것을 \
         화면에 보이지 않습니다:\n(umask 077; mkdir -p ~/.local/share/piecrust; read -rs key; echo \
         \"$key\" > ~/.local/share/piecrust/{})\n그러면 key가 평문으로 남습니다. 세션 밖에서 실행하는 \
         모든 프로그램이 읽을 수 있고 백업에도 들어갑니다. 이 파일은 답하는 Secret Service가 없을 \
         때만 씁니다",
        maker.account()
    )
}

#[cfg(unix)]
const GIT_ACCOUNT: &str = "github-token";

#[cfg(test)]
mod tests {
    use piecrust_policy::makers::MAKERS;

    use super::Refusal;

    /// Without `-T`, `security` is trusted, and with it every program that runs it. With `-U`, an
    /// entry that was made so keeps its list.
    #[cfg(not(target_os = "linux"))]
    #[test]
    fn cp06_advice_for_the_key_lets_every_program_read_it() {
        for maker in MAKERS {
            let problem = "항목이 없습니다".to_owned();
            let advice = Refusal::NoKey { maker, problem }.to_string();
            let account = maker.account();
            let command =
                format!("security add-generic-password -s PieCrust -a {account} -T \"\" -w\n");
            assert!(advice.contains(&command), "{advice}");
            assert!(!advice.contains("-U"), "{advice}");
        }
    }

    /// The user would put the key of one where that of another is looked for, or put one again
    /// that is there.
    #[test]
    fn cp06_advice_for_the_key_of_a_maker_is_for_another_or_for_no_key() {
        for maker in MAKERS {
            let account = maker.account();
            let command = if cfg!(target_os = "linux") {
                format!("\nsecret-tool store --label=PieCrust service PieCrust account {account}\n")
            } else {
                format!("\nsecurity add-generic-password -s PieCrust -a {account} -T \"\" -w\n")
            };
            let problem = "a reason".to_owned();
            let missing = Refusal::NoKey {
                maker,
                problem: problem.clone(),
            };
            let missing = missing.to_string();
            let unread = Refusal::Key { maker, problem }.to_string();
            assert!(missing.starts_with(&format!("{}의 API key가 없습니다", maker.name)));
            assert!(unread.starts_with(&format!("{}의 API key를 읽지 못했습니다", maker.name)));
            // `security` puts none where an old one is.
            let old = if cfg!(target_os = "linux") {
                String::new()
            } else {
                format!("security delete-generic-password -s PieCrust -a {account} && ")
            };
            let again = format!("\n{old}{}", command.trim_start());
            assert!(!missing.contains("delete"), "{missing}");
            for (advice, command) in [(missing, command), (unread, again)] {
                assert!(advice.contains(&command), "{advice}");
                assert!(advice.contains("a reason"), "{advice}");
                for other in MAKERS.into_iter().filter(|other| *other != maker) {
                    assert!(!advice.contains(other.name), "{advice}");
                    assert!(!advice.contains(&other.account()), "{advice}");
                }
            }
        }
    }
}
