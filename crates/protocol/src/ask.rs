//! What a UI asks the session process to find out or do outside the sandbox, beside the
//! conversation.
//!
//! One more question is one more variant in [`Ask`] and [`Found`] with a type in a module of its
//! own, one arm in [`Found::failed`], and one in `find` of the session process. The way there and
//! back needs nothing else.

use piecrust_core::{FilePath, Source, Sourced, Text};
use serde::{Deserialize, Serialize};

use crate::aside::{AsideAsk, Asides};
use crate::branch::Branch;
use crate::files::{File, Files, Folders};
use crate::git::Git;
use crate::instructions::Instructions;
use crate::jobs::Commands;
use crate::mcp::Mcp;
use crate::memory::{Memory, Remember};
use crate::parts::{Look as PartsLook, Made, Part, StartParts};
use crate::plugins::{Candidate, Manage, Plugins};
use crate::points::{At, Look, Restore, WaysBack};
use crate::pull::{PullAsk, PullFound};
use crate::review::{Discarded, Review};
use crate::terminal::{Screen, TerminalAsk};
use crate::{Environment, SessionId};

/// The same one asked again while its answer is made is answered once more, of what is there then.
/// So an answer never is older than the last time that it was asked for, and one that does
/// something must bear being asked twice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Ask {
    Changes,
    Environment,
    /// The names of all files, and which of them changed.
    Files,
    /// What is in these folders, at most [`MAX_FOLDERS`](crate::files::MAX_FOLDERS).
    Folders(Vec<FilePath>),
    /// The content of one file.
    File(FilePath),
    Git,
    /// What the model was told beside the conversation.
    Instructions,
    /// The host commands that the user approved.
    Commands,
    /// Throws away changes, or gets them back.
    Review(Review),
    /// Shows the notes that the user keeps, or changes them.
    Memory(Remember),
    Mcp,
    /// The same, once a sign-in at a server has gone on since the answer with this
    /// [`version`](Mcp::version), or at once if none is under way.
    McpFollow(u64),
    /// Begins to sign in at the server with this name. The answer comes at once. Before
    /// [`Ready::page`](crate::mcp::Ready::page) opens, the user has seen all of
    /// [`Ready`](crate::mcp::Ready).
    McpSignIn(Text),
    /// Forgets the sign-in at the server with this name.
    McpSignOut(Text),
    Terminal(TerminalAsk),
    /// Makes a new kept session, which opening continues.
    Branch(Branch),
    /// What would change if the files were as they were then.
    Points(At),
    /// Which times that files were put back can be undone.
    WaysBack,
    /// Undoes one of them, with these files. The next start of the session in the answer does it.
    TakeBack {
        run: u64,
        files: Restore,
    },
    /// Opens the server on this port of the sandbox to the user's own browser. The user has
    /// confirmed [`OFFER_WARNING`](crate::servers::OFFER_WARNING).
    Offer(u16),
    /// Ends that, and every connection that came of it.
    Withdraw(u16),
    /// Asks the model beside the conversation, or shows the answers.
    Aside(AsideAsk),
    /// The user's yes or no to a skill of the workspace, by its name, as
    /// [`Instructions`] shows it. Answered with [`Found::Instructions`].
    Skill(Text, bool),
    /// Shows the user's hooks and plugins, or changes something of them.
    Plugins(Manage),
    /// What it would mean now to start these parts as sessions of their own. It changes nothing.
    Parts(Vec<Part>),
    /// Makes those that are missing, which opening starts. Only the press of the user sends it.
    StartParts(Box<StartParts>),
    /// Opens a pull request, or reads its CI.
    Pull(PullAsk),
    /// What the folder at this path would bring as a plugin. It is read and kept until the next
    /// one, and nothing of it runs. The path is absolute or begins with `~/`.
    PluginFolder(String),
    /// All of a file of what was read last, if it still has this hash.
    PluginFile {
        hash: Text,
        path: Text,
    },
}

/// The answer to the [`Ask`] of the same name. `Err` is a sentence for the user.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Found {
    Changes(Result<Changes, Text>),
    Environment(Result<Box<Environment>, Text>),
    Files(Result<Files, Text>),
    Folders(Folders),
    File(FilePath, Result<File, Text>),
    Git(Result<Box<Git>, Text>),
    Instructions(Result<Box<Instructions>, Text>),
    Commands(Result<Commands, Text>),
    /// What can be got back now.
    Review(Result<Vec<Discarded>, Text>),
    /// All of them after what was asked, or why it did not happen.
    Memory(Result<Memory, Text>),
    /// The answer to every question about MCP servers.
    Mcp(Result<Box<Mcp>, Text>),
    Terminal(Result<Box<Screen>, Text>),
    /// The new session. End this one before you open it if it puts files back.
    Branch(Result<SessionId, Text>),
    Points(At, Result<Look, Text>),
    WaysBack(Result<WaysBack, Text>),
    /// The same. It can be the one that was asked.
    TakeBack(Result<SessionId, Text>),
    /// The address for the user's browser.
    Offered(u16, Result<String, Text>),
    Withdrawn(u16, Result<(), Text>),
    /// All of them after what was asked, or why it did not happen.
    Asides(Result<Asides, Text>),
    Plugins(Result<Box<Plugins>, Text>),
    Parts(Result<Box<PartsLook>, Text>),
    PartsStarted(Result<Box<Made>, Text>),
    Pull(PullFound),
    PluginFolder(Result<Box<Candidate>, Text>),
    /// With an escape for what would not show.
    PluginFile(Text, Result<Text, Text>),
}

impl Found {
    pub fn failed(ask: &Ask, why: Text) -> Self {
        match ask {
            Ask::Changes => Self::Changes(Err(why)),
            Ask::Environment => Self::Environment(Err(why)),
            Ask::Files => Self::Files(Err(why)),
            Ask::Folders(paths) => {
                let each = |path: &FilePath| (path.clone(), Err(why.clone()));
                Self::Folders(paths.iter().map(each).collect())
            }
            Ask::File(path) => Self::File(path.clone(), Err(why)),
            Ask::Git => Self::Git(Err(why)),
            Ask::Instructions | Ask::Skill(..) => Self::Instructions(Err(why)),
            Ask::Commands => Self::Commands(Err(why)),
            Ask::Review(_) => Self::Review(Err(why)),
            Ask::Memory(_) => Self::Memory(Err(why)),
            Ask::Mcp | Ask::McpFollow(_) | Ask::McpSignIn(_) | Ask::McpSignOut(_) => {
                Self::Mcp(Err(why))
            }
            Ask::Terminal(_) => Self::Terminal(Err(why)),
            Ask::Branch(_) => Self::Branch(Err(why)),
            Ask::Points(at) => Self::Points(*at, Err(why)),
            Ask::WaysBack => Self::WaysBack(Err(why)),
            Ask::TakeBack { .. } => Self::TakeBack(Err(why)),
            Ask::Offer(port) => Self::Offered(*port, Err(why)),
            Ask::Withdraw(port) => Self::Withdrawn(*port, Err(why)),
            Ask::Aside(_) => Self::Asides(Err(why)),
            Ask::Plugins(_) => Self::Plugins(Err(why)),
            Ask::Parts(_) => Self::Parts(Err(why)),
            Ask::StartParts(_) => Self::PartsStarted(Err(why)),
            Ask::Pull(ask) => Self::Pull(PullFound::failed(ask, why)),
            Ask::PluginFolder(_) => Self::PluginFolder(Err(why)),
            Ask::PluginFile { path, .. } => Self::PluginFile(path.clone(), Err(why)),
        }
    }
}

/// How the files of the workspace differ from the commit at which the session was opened, whether
/// they are committed or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Changes {
    /// A unified diff as git writes it, made safe to draw by [`diff::shown`](crate::diff::shown).
    /// Empty if nothing is different.
    pub diff: Text,
    /// What each file of the diff is really called, in the same order: the diff itself is only to
    /// be drawn. `None` for one that a UI cannot name.
    pub paths: Vec<Option<FilePath>>,
    /// Why the diff ends before its end, as a sentence for the user.
    pub cut: Option<Text>,
    /// How many new files are not in the diff because of what the session has written into a
    /// `.gitignore`. A whole folder that is ignored counts once. `None` if they could not all be
    /// counted.
    pub hidden: Option<u32>,
}

/// Read outside, but the files are what the agent made of them.
impl Sourced for Changes {
    const SOURCE: Source = Source::Inside;
}

impl Changes {
    /// What is never in a diff. Show it with every one: a file that is missing there may still be
    /// changed.
    pub const LEFT_OUT: &str =
        "보이지 않는 것: .env, 정책이 닫은 파일, git이 무시하는 파일, submodule 안";

    /// The line about [`hidden`](Self::hidden), if there is anything to say.
    pub fn hiding(&self) -> Option<String> {
        match self.hidden {
            Some(0) => None,
            Some(count) => Some(format!(
                "세션이 고친 .gitignore 때문에 보이지 않는 새 파일이나 폴더: {count}개. \
                 git status --ignored로 볼 수 있습니다"
            )),
            None => Some("새 파일이 .gitignore에 가려졌는지 다 확인하지 못했습니다".to_owned()),
        }
    }
}
