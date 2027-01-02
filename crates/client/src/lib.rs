//! What a UI uses to find, start, attach to and leave a session process.
//!
//! ```no_run
//! use piecrust_client::{Command, Config, Link, Open, Update, connect};
//! use piecrust_client::approval::{Answer, Event};
//! use piecrust_core::{Session, step};
//!
//! let config = Config::beside_this_program()?;
//! let Link { updates, commands } = connect(config, Some(Open::New("/work/project".into())));
//! let mut session = Session::default();
//! // A thread of the UI. `commands` may be used from any other.
//! for update in updates {
//!     match update {
//!         // A question on the screen goes too. If it still waits, it comes again.
//!         Update::Attached { session: whole, .. } => session = *whole,
//!         Update::Event(event) => drop(step(&mut session, event)),
//!         Update::Approval(Event::Asked(question)) => {
//!             // Draw all of it, ask, then as follows. `Asking` knows when an answer counts.
//!             let (id, unknown, answer) = (question.id, question.unknown, Answer::Deny);
//!             commands.try_send(Command::Answer { id, unknown, answer }).ok();
//!         }
//!         Update::Approval(other) => { /* see `piecrust_client::approval` */ }
//!         Update::Returned(prompt) => { /* back into the input box */ }
//!         Update::Found(ask, found) => { /* draw the diff, or what else was asked for */ }
//!         Update::Servers(servers) => { /* `piecrust_client::Servers` keeps them */ }
//!         Update::Browser(browser) => { /* draw it, while its panel is open */ }
//!         Update::Picture(picture) => { /* draw it, then say `ToBrowser::Drawn` */ }
//!         Update::Copied(words) => { /* into the clipboard */ }
//!         Update::Taken(taken) => { /* `taken.quoted()` into the draft */ }
//!         Update::Sessions(entries) => { /* draw the list */ }
//!         Update::Kept(asked, answer) => { /* ask for the list again, or show the answer */ }
//!         Update::Diagnosis(checks) => { /* show them */ }
//!         Update::PartOpened(id, opened) => { /* show that it runs, or why not */ }
//!         Update::OtherBuild => { /* ask, then: */ commands.try_send(Command::Restart).ok(); }
//!         Update::Problem(sentence) => eprintln!("{}", sentence.as_str()),
//!     }
//! }
//! // `updates` has ended: the session process was lost, or there never was one.
//! # Ok::<(), String>(())
//! ```
//!
//! Dropping [`Link::commands`] and [`Link::updates`], or dying, leaves the session: its process
//! finishes what runs and ends by itself. [`Command::End`] ends it at once.
//!
//! A command takes a moment to reach the session process. A UI that wants to exit after one waits
//! until it comes back: as [`Update::Event`], or as `Turn::Ended`.
//!
//! The session process is a process of its own. It starts from the program `piecrust-session`
//! beside the UI, outlives the UI, and serves any number of UIs up to eight. Which one started
//! it makes no difference.
//!
//! On macOS and Linux, like the sandbox. Elsewhere every link says so and ends.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

mod asked;
mod asking;
pub mod attach;
pub mod beside;
pub mod branching;
mod desk;
mod installing;
mod kept;
mod key_store;
mod layout;
#[cfg(unix)]
mod link;
mod mcp;
pub mod memory;
mod naming;
mod notice;
pub mod parts;
mod pause;
pub mod provider;
pub mod pull;
#[cfg(unix)]
mod reach;
mod recall;
mod reviewing;
mod servers;
mod settings;
#[cfg(unix)]
mod shell;
mod shortcuts;
pub mod slash;
mod standing;
pub mod terminal;
mod tool_row;
mod tree;
mod vim;
pub mod voice;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, sync_channel};

pub use asked::{Asked, asked, doctor, here, project, usage, version};
pub use asking::{Asking, Card, Field, Line, Part, TYPED_ON, Yes, utc};
pub use desk::{Desk, Dial, State};
pub use installing::{Installing, Looks, Paragraph};
pub use kept::{days_until, export_name, last_in, size, what_goes};
pub use key_store::{KeyStore, system_keys};
pub use layout::LayoutFile;
#[cfg(unix)]
pub use link::diagnose;
pub use mcp::{
    COMMAND_NOTE, MISSING_TOOLS, McpServer, McpTool, NO_SERVERS, NOT_READ, SCHEMA_NOTE, SIGN_OUT,
    SignIn, SignInCard, Tone, mcp_follow, mcp_servers,
};
pub use naming::{Named, Naming};
pub use notice::{Before, Notice, Watch};
pub use pause::Pause;
use piecrust_core::makers::own;
use piecrust_core::status::Order;
use piecrust_core::{Event, Session, Text};
pub use piecrust_protocol::browser;
pub use piecrust_protocol::diff::{
    Changed, Kind as DiffKind, REST, Row as DiffRow, read as read_diff, rows as diff_rows,
};
pub use piecrust_protocol::doctor::{Check, Health};
pub use piecrust_protocol::servers::{MAX_SERVERS, OFFER_WARNING, Server, could_not_listen};
pub use piecrust_protocol::{
    Ask, Changes, Environment, Found, NewImage, Section, SessionEntry, WebSearch, approval, aside,
    branch::Branch, files, git, instructions, jobs, mcp::Mcp, plugins, points, review,
};
pub use piecrust_protocol::{
    Hit, Kept, KeptAnswer, MAX_NAME, MAX_PROMPT, SessionId, Weighed, heading,
};
use piecrust_protocol::{MAX_MODELS_FILE, MODELS_FILE, Places};
pub use recall::Recall;
pub use reviewing::{Comment, Comments, Seen};
pub use servers::{Servers, open_address};
pub use settings::{Settings, SettingsFile, StatusPart, Theme};
pub use shortcuts::{Action, bound, rebind};
pub use standing::Standing;
use tokio::sync::mpsc;
pub use tool_row::{ToolRow, one_line, tool_row};
pub use tree::{Opened, Row, RowEntry, Tree};
pub use vim::{Vim, VimKey, latin};

/// What a UI says while a session opens: why that can take as long as the user does.
pub const OPENING: &str = if cfg!(target_os = "macos") {
    "macOS가 키체인 접근을 물을 수 있습니다."
} else {
    "key 저장소가 잠겨 있으면 시스템이 암호를 물을 수 있습니다."
};

/// Updates and commands that wait for the other side. A UI that does not take its updates is cut
/// by the session process at some point, attaches again and gets the whole session.
const WAITING: usize = 256;

/// Which programs and which files.
#[derive(Debug, Clone)]
pub struct Config {
    /// `piecrust-session`.
    pub program: PathBuf,
    /// The user's home. PieCrust's files lie below it, for the session process too.
    pub home: PathBuf,
}

impl Config {
    /// The programs beside the running one, and the home of this user. The error says what to
    /// build if they are not there.
    pub fn beside_this_program() -> Result<Self, String> {
        let own = std::env::current_exe().and_then(std::fs::canonicalize);
        // A link to the UI, in ~/bin for example, has none of them beside it.
        let own = own.map_err(|error| error.to_string())?;
        let program = |name: &str| {
            let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
            let program = own.with_file_name(name);
            if program.is_file() {
                Ok(program)
            } else {
                Err(missing(&program))
            }
        };
        program("piecrust-inside")?;
        let program = program("piecrust-session")?;
        let home = std::env::home_dir().ok_or("이 사용자에게 홈 폴더가 없습니다")?;
        add_own_servers(&Places::new(&home));
        Ok(Self { program, home })
    }
}

/// So that a UI has names and prices for the models of the user's own servers. It says nothing about
/// a file that is wrong: the session process does, and does not start with it.
pub fn add_own_servers(places: &Places) {
    let file = places.kept().join(MODELS_FILE);
    let found = file.metadata();
    if found.is_ok_and(|found| found.is_file() && found.len() <= MAX_MODELS_FILE)
        && let Ok(text) = std::fs::read_to_string(file)
    {
        drop(own::add(&text));
    }
}

fn missing(program: &std::path::Path) -> String {
    let release = if cfg!(debug_assertions) {
        ""
    } else {
        " --release"
    };
    format!(
        "{}이(가) 없습니다. 저장소에서 이렇게 빌드하세요: cargo build --workspace{release}",
        program.display()
    )
}

/// Which session a link begins with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    /// A new one in this workspace.
    New(PathBuf),
    /// A new one with a folder of its own, on a branch of its own, made from the repository in this
    /// workspace.
    Apart(PathBuf),
    /// One of the list, by its id. If it runs, this attaches; otherwise it continues.
    Existing(String),
    /// The last used one of this workspace, or a new one there if it has none.
    Last(PathBuf),
}

/// From the session process, in this order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    /// The whole session. It comes first, after [`Command::Open`], and again whenever the
    /// connection had to be made anew. It replaces what the UI holds.
    Attached {
        id: String,
        workspace: Text,
        /// The same folder as it is named on the disk, and what else the sandbox writes, for
        /// [`attach::pick`]. The one above is made
        /// for the screen, and drops or changes characters that such a name may have.
        folder: attach::Folders,
        session: Box<Session>,
    },
    /// For `piecrust_core::step`, in the order in which the session process took them. The UI's
    /// own [`Command::Submit`] and [`Command::Abort`] come back this way too, so it changes
    /// nothing before.
    Event(Event),
    /// A prompt that the session did not take: it is stopping or over, does not keep up, or the
    /// prompt is too long.
    Returned(String),
    /// What waits for the user's approval and what became of it. [`approval`] says what to do with
    /// each event, and [`Asking`] does most of it. Forget all of it with every [`Attached`](Self::Attached): what still holds comes
    /// again.
    Approval(approval::Event),
    /// The answer to [`Command::Ask`]. Forget it with every [`Attached`](Self::Attached).
    Found(Ask, Found),
    /// All servers in the sandbox, whenever something about them has changed. After each
    /// [`Attached`](Self::Attached) there is none until this comes. [`Servers`] keeps them.
    Servers(Vec<Server>),
    /// The browser of the panel, whenever something about it has changed. Forget it with every
    /// [`Attached`](Self::Attached), and say again that you watch.
    Browser(Box<browser::Browser>),
    /// What the page looks like, while this UI watches. Say [`Drawn`](browser::ToBrowser::Drawn)
    /// to each, or no more come.
    Picture(browser::Picture),
    /// The answer to [`Copy`](browser::ToBrowser::Copy).
    Copied(browser::Copied),
    /// What [`Pick`](browser::ToBrowser::Pick) was for.
    Taken(browser::Taken),
    /// The answer to [`Command::ListSessions`], the last used first.
    Sessions(Vec<SessionEntry>),
    /// The answer to [`Command::Kept`]. Ask for the list again after a name or a deletion.
    Kept(Kept, KeptAnswer),
    /// The answer to [`Command::Diagnose`].
    Diagnosis(Vec<Check>),
    /// For each part of [`Command::OpenParts`], one after another: it runs now, or why not.
    PartOpened(SessionId, Result<(), Text>),
    /// The session runs in a process of another build and cannot be shown. [`Command::Restart`]
    /// ends that process with everything that runs in it, and continues in a new one.
    OtherBuild,
    /// A sentence for the user. If the link ends now, it says why.
    Problem(Text),
}

/// From the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Submit(String),
    /// Like [`Submit`](Self::Submit), but a run that goes on gets it before its next step.
    Steer(String),
    /// Takes back what waits in the queue. It does nothing while the link is down.
    Unqueue,
    /// The answer to the question of the model with this id, or `None` to pass it over.
    Reply {
        id: String,
        answer: Option<String>,
    },
    /// A command that the user runs inside the sandbox.
    Shell(String),
    /// A prompt with files. It comes back like [`Submit`](Self::Submit), and as
    /// [`Update::Returned`] with the text only: the UI still holds the files, see
    /// [`attach::Tray`].
    Attach {
        text: String,
        steers: bool,
        files: Vec<attach::Upload>,
    },
    /// To the browser of the panel. It does nothing while the link is down.
    Browser(browser::ToBrowser),
    /// Stops the run, everything queued and every request that waits for an approval. While the
    /// session is idle it stops what earlier runs left running, a server for example, so do not
    /// send it by accident then. It names the run that the UI shows, by [`Session::run`], and does
    /// nothing if that one is over and none goes on. [`Desk::stop`] sends it.
    Abort(u64),
    /// Answers the question on the screen, with the values that came with it. It is dropped if the
    /// link was lost since the question came, or this command was sent before a session was open:
    /// then the question comes again, if it still waits. So is an answer to the question of another
    /// session. Nothing tells whether the question was drawn, and for its `hold`: only the UI knows.
    Answer {
        id: approval::RequestId,
        unknown: usize,
        answer: approval::Answer,
    },
    /// To the harness: another model, another effort, a compaction. If [`Session::takes`] it, it
    /// comes back as an event. Otherwise nothing happens, so offer only what it takes.
    Order(Order),
    /// [`Update::Found`] answers, also after the session is lost. An answer may be older than what
    /// was asked last; the last one is not.
    Ask(Ask),
    /// Ends the session, whatever runs. `Turn::Ended` follows, and the link stays: another
    /// session can be opened.
    End,
    /// [`End`](Self::End), and then the same session in a new process. Also if it has ended before.
    Restart,
    ListSessions,
    /// Names, deletes or searches the sessions that are kept. [`Update::Kept`] answers when it is
    /// done, and the link goes on meanwhile. A deletion that has begun is not stopped by the end
    /// of the UI.
    Kept(Kept),
    /// Opens each of these sessions and leaves it at once, so that it goes on by itself: the parts of
    /// [`Made::Sessions`](parts::Made::Sessions), or those that did not start. The link and its
    /// session stay as they are. [`Update::PartOpened`] comes for each.
    OpenParts(Vec<SessionId>),
    /// Ends every running part of the session with this id, and no other session, as
    /// [`End`](Self::End) does. [`Update::Sessions`] says what runs afterwards.
    EndParts(String),
    /// Leaves this session and shows another one. If that fails, this one stays.
    Open(Open),
    /// Looks what would stop a session in this folder, without a key being read.
    /// [`Update::Diagnosis`] answers, and the link goes on meanwhile.
    Diagnose(String),
}

/// For any thread: `try_send` never waits. A command that does not fit, or comes after the link has
/// ended, is in the error.
pub type Commands = mpsc::Sender<Command>;

/// Both ends that a UI holds, for its own threads.
#[derive(Debug)]
pub struct Link {
    pub updates: Receiver<Update>,
    pub commands: Commands,
}

/// What goes back into the input of [`Session::untaken`](piecrust_core::Session::untaken), and what
/// to say about it.
pub fn taken_back(untaken: &[String]) -> (impl Iterator<Item = &str>, &'static str) {
    let files = untaken
        .iter()
        .any(|words| attach::listed(words).next().is_some());
    let hint = if files {
        "받았는지 알 수 없는 글을 입력란에 돌려놓았습니다. 파일은 다시 첨부하세요"
    } else {
        "받았는지 알 수 없는 글을 입력란에 돌려놓았습니다. 확인하고 다시 보내세요"
    };
    (untaken.iter().map(|words| attach::written(words)), hint)
}

/// How the [`Update::Problem`] begins that says that the list of the sessions was not read.
pub const NOT_LISTED: &str = "세션 목록을 읽지 못했습니다";

/// Opens a session on threads of its own. It returns at once; the first update says how it went,
/// and if it did not go well the link ends. Without a session to open, the link waits for the
/// first [`Command::ListSessions`] or [`Command::Open`].
pub fn connect(config: Config, open: Option<Open>) -> Link {
    let (updates_in, updates) = sync_channel(WAITING);
    let (commands, commands_out) = mpsc::channel(WAITING);
    start(config, open, commands_out, updates_in);
    Link { updates, commands }
}

/// [`connect`] with the programs beside the running one. If they are not there, the link says so and
/// ends.
pub fn connect_beside_this_program(open: Option<Open>) -> Link {
    match Config::beside_this_program() {
        Ok(config) => connect(config, open),
        Err(problem) => {
            let (updates_in, updates) = sync_channel(1);
            // There is room for one.
            drop(updates_in.try_send(Update::Problem(Text::new(&problem))));
            let (commands, _) = mpsc::channel(1);
            Link { updates, commands }
        }
    }
}

#[cfg(unix)]
use link::start;

/// Refuses: this system has no sandbox, and so nothing to look at.
#[cfg(not(unix))]
pub fn diagnose(_: &Config, _: &std::path::Path) -> Vec<Check> {
    Vec::new()
}

/// Refuses: this system has no sandbox, and so no session process.
#[cfg(not(unix))]
fn start(
    _: Config,
    _: Option<Open>,
    _: mpsc::Receiver<Command>,
    updates: std::sync::mpsc::SyncSender<Update>,
) {
    let sentence = "이 운영체제에서는 세션을 열 수 없습니다. Windows에서는 PieCrust 전체를 WSL2 안에서 \
        실행하세요. `wsl --install -d Ubuntu`로 설치하고, 그다음은 README의 Windows 절에 있습니다";
    // There is room for one, and nobody to tell if the UI has gone.
    drop(updates.try_send(Update::Problem(Text::new(sentence))));
}
