//! What a UI and a session process say to each other, and where they find each other. Pure: no
//! files, network, processes or clock.
//!
//! ```
//! use piecrust_core::Event;
//! use piecrust_protocol::{Incoming, MAX_TO_SESSION, ToSession, encode};
//!
//! let sent = encode(&ToSession::Submit("hi".to_owned()))?;
//! let mut incoming = Incoming::<ToSession>::new(MAX_TO_SESSION);
//! let mut read = &sent[..];
//! assert_eq!(incoming.next(&mut read)?, Some(ToSession::Submit("hi".to_owned())));
//! assert_eq!(incoming.next(&mut read)?, None);
//! # Ok::<(), piecrust_protocol::Broken>(())
//! ```
//!
//! # A connection
//!
//! 1. The UI sends [`ToSession::Hello`] with the token from the file beside the socket, and waits.
//!    A wrong token, or more than this one message, ends the connection without a word.
//! 2. The session process sends [`ToUi::Hello`]. If the two differ, only [`ToSession::End`] is
//!    understood from here on.
//! 3. [`ToUi::Attached`] brings the whole session and the number of the next event, or
//!    [`ToUi::Refused`] says why there is no session. Until then the session is starting.
//! 4. [`ToUi::Events`] brings every event after that. The UI changes its copy with
//!    `piecrust_core::step`, as the session process does. A UI that misses a number connects
//!    again. What it submits and aborts itself comes back this way too.
//! 5. [`ToUi::Ping`] comes now and then, and the UI answers [`ToSession::Pong`]. One that does not
//!    is stopped or hangs. It is cut, so that it does not count as somebody who watches.
//!
//! The connection ends when either side closes it. If [`Turn::Ended`](piecrust_core::Turn) had
//! not come, the session process was lost, or it has cut a UI that did not read or answer. A UI
//! that was cut connects again. If no process runs the session by then, it says so and starts none.
//! [`Places::token`] tells why: a process that ends in order takes its token away, and one that was
//! killed leaves it.
//!
//! # Versions
//!
//! Any change to a message needs a new [`PROTOCOL`] and a new file in `messages/`. A test compares
//! the messages with that file. The two `Hello` and `End` never change, whatever the number.
//!
//! # Approvals
//!
//! Some messages are for one UI and no part of the numbered events, like [`ToUi::Returned`]. The
//! questions of [`approval`] belong to them. Every connection is one UI to the session process, so
//! an answer needs no name for who sent it. A UI that attaches gets the question that waits right
//! after [`ToUi::Attached`]. An answer is good for the connection that brought the question: it is
//! never sent again on another one. The id of a question names its session, and a session process
//! drops an answer to a question of another one.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

pub mod approval;
pub mod aside;
mod ask;
pub mod attach;
pub mod branch;
pub mod browser;
pub mod diff;
pub mod doctor;
mod environment;
pub mod files;
mod frame;
pub mod git;
pub mod instructions;
pub mod jobs;
mod kept;
pub mod mcp;
pub mod memory;
pub mod parts;
mod places;
pub mod plugins;
pub mod points;
pub mod pull;
pub mod review;
pub mod servers;
pub mod terminal;

use std::borrow::Cow;
use std::fmt;
use std::hash::{DefaultHasher, Hasher};
use std::panic::resume_unwind;
use std::thread::{self, ScopedJoinHandle};

use piecrust_core::status::Order;
use piecrust_core::{Event, Session, Text};
use serde::{Deserialize, Serialize};

pub use ask::{Ask, Changes, Found};
pub use environment::{Environment, NewImage, Section, WebSearch};
pub use frame::{Broken, Incoming, MAX_FRAME, encode};
pub use kept::{Hit, Kept, KeptAnswer, LostFolder, MAX_KEPT, MAX_NAME, Weighed};
pub use places::{
    MAX_MODELS_FILE, MAX_SOCKET_PATH, MODELS_FILE, NotAnId, POLICY_FILE, Places, SessionId,
};

/// Raise it with every change to a message.
pub const PROTOCOL: u32 = 5;

/// Bytes of a message before the token was right.
pub const MAX_HELLO: usize = 4 << 10;
/// Bytes of a prompt.
pub const MAX_PROMPT: usize = 256 << 10;
/// Bytes of a message to the session process. JSON writes some characters as six bytes.
pub const MAX_TO_SESSION: usize =
    6 * MAX_PROMPT + attach::MAX_ATTACHED_BYTES.div_ceil(3) * 4 + (16 << 10);
/// Bytes of a message to a UI: a full transcript of 16 MiB, in which JSON doubles every quote, or
/// the events of the longest record that pi may write.
pub const MAX_TO_UI: usize = 64 << 20;

/// The exit code of a session process that found the session's lock taken. Another process runs
/// the session, or somebody asked at that moment whether one does.
pub const TAKEN: u8 = 75;

/// A number of bytes, for the user.
#[must_use]
pub fn size(bytes: u64) -> String {
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    match bytes {
        0..1000 => format!("{bytes}바이트"),
        1000..1024 => format!("1,{:03}바이트", bytes - 1000),
        1024..MIB => format!("{} KiB", bytes >> 10),
        MIB..GIB => format!("{:.1} MiB", bytes as f64 / MIB as f64),
        _ => format!("{:.1} GiB", bytes as f64 / GIB as f64),
    }
}

/// Who speaks. It never changes, so that two versions can still tell each other apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub protocol: u32,
    /// [`build`] of the `piecrust-session` that runs, or that the UI would start.
    pub build: String,
}

/// From a UI to the session process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ToSession {
    /// The first message, and only the first. Never changes.
    Hello { hello: Hello, token: Token },
    /// Ends the session at once, whatever runs. Never changes: a UI of any version can send it.
    End,
    /// A prompt of at most [`MAX_PROMPT`] bytes. It comes back as an event, or as
    /// [`ToUi::Returned`].
    Submit(String),
    /// Stops the run, everything queued and every request that waits for an approval. It names the
    /// run that the UI shows, by [`Session::run`]: one that comes after that run is over does not
    /// reach the idle session.
    Abort(u64),
    /// To the harness, if [`Session::takes`] it. Then it comes back as an event.
    Order(Order),
    /// Gets a [`ToUi::Found`].
    Ask(Ask),
    /// To [`approval::Event::Asked`], with the values of its question. If it counts, or something
    /// else came first, an event says so. An answer to a question that is gone changes nothing.
    Answer {
        id: approval::RequestId,
        unknown: usize,
        answer: approval::Answer,
    },
    /// The answer to [`ToUi::Ping`].
    Pong,
    /// Like [`Submit`](Self::Submit), but a run that goes on gets it before its next step.
    Steer(String),
    /// Takes back what waits in the queue. The event names none of it: [`Session::queue`] had it.
    Unqueue,
    /// A prompt with files, within the limits of [`attach`]. It comes back as the event of a
    /// prompt whose text also lists the files, or as [`ToUi::Returned`] with the text.
    Attach {
        text: String,
        steers: bool,
        files: Vec<attach::Upload>,
    },
    /// The answer to the question of the model with this id, or `None` to pass it over.
    Reply { id: String, answer: Option<String> },
    /// A command that the user runs inside the sandbox with `!`.
    Shell(String),
    /// To the browser of the panel. What comes of it is in the next [`ToUi::Browser`].
    Browser(browser::ToBrowser),
}

/// From the session process to a UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ToUi {
    /// The answer to a hello with the right token. Never changes.
    Hello(Hello),
    Attached(Box<Attached>),
    /// `first` is the number of the first one. The others follow it without a gap.
    Events {
        first: u64,
        events: Vec<Event>,
    },
    /// A prompt that the session did not take. Only the UI that sent it gets it back.
    Returned(String),
    Approval(approval::Event),
    /// The answer to [`ToSession::Ask`], for the UI that asked.
    Found {
        ask: Ask,
        found: Found,
    },
    /// All servers of the sandbox, whenever something about them has changed. There is none before
    /// the first of these.
    Servers(Vec<servers::Server>),
    /// The browser of the panel, whenever something about it has changed. Before the first of
    /// these there was none.
    Browser(Box<browser::Browser>),
    /// Only for the UI that watches.
    Picture(browser::Picture),
    /// What was selected in the page when the UI asked for it. Empty if nothing was.
    Copied(browser::Copied),
    /// The element that the user picked, for the UI in which they did.
    Taken(browser::Taken),
    /// Why there is no session. The connection ends with it.
    Refused(Text),
    /// To be answered with [`ToSession::Pong`], by the code that reads the connection and not by
    /// the user.
    Ping,
}

/// The whole session as it is when a UI attaches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attached {
    pub id: SessionId,
    pub workspace: Text,
    /// The number of the event that comes next.
    pub next: u64,
    pub session: Session,
}

/// One line in the list of sessions, as `piecrust-session --list` prints them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionEntry {
    pub id: SessionId,
    /// The folder that the user chose.
    pub workspace: Text,
    /// If the session has a folder of its own: the branch that this one is on.
    pub branch: Option<Text>,
    /// What the user calls it. See [`title`](Self::title).
    pub name: Option<Text>,
    /// The beginning of it. Empty before the first prompt.
    pub first_prompt: Text,
    /// Seconds since 1970.
    pub last_used: u64,
    /// Its process lives, so opening it attaches. Otherwise opening it continues the conversation.
    pub running: bool,
    /// Requests that wait for the user's approval.
    pub approvals: u32,
    /// If another session has started it as a part of its work.
    pub part: Option<parts::PartOf>,
}

impl SessionEntry {
    /// The name that the user gave, or a title taken from the first prompt without asking a
    /// model. Empty if there is neither.
    pub fn title(&self) -> Cow<'_, str> {
        match &self.name {
            Some(name) => Cow::Borrowed(name.as_str()),
            None => Cow::Owned(heading(self.first_prompt.as_str())),
        }
    }
}

/// Characters before the end of a sentence may end a title. Without it `1. ` of a list would.
const SHORTEST_SENTENCE: usize = 10;
/// Characters that a title has at most, before the mark of what was left out.
const LONGEST_TITLE: usize = 60;

/// A title for a prompt, without asking a model: the text comes from the user, and nothing more
/// is sent anywhere. It is the first line with words that is not in a pasted block, without the
/// marks of Markdown before it and the folders of a path, up to the end of its first sentence, and
/// cut at a word.
pub fn heading(prompt: &str) -> String {
    let mut fenced = false;
    let lines = prompt.lines().filter_map(|line| {
        let line = line.trim();
        // What opens and closes on one line is a line like any other.
        if line.starts_with("```") && line.matches("```").count() == 1 {
            fenced = !fenced;
            return None;
        }
        let words = line.trim_start_matches(['#', '>', '-', '*', ' ']);
        let has_words = words.chars().any(char::is_alphanumeric);
        has_words.then_some((fenced, words))
    });
    let mut lines = lines.peekable();
    let first = lines.peek().copied();
    // A block that was not closed, or a prompt that is only a block, still gets a title.
    let line = lines
        .find(|(fenced, _)| !fenced)
        .or(first)
        .map(|(_, line)| line);
    let words: Vec<&str> = line.unwrap_or("").split_whitespace().map(named).collect();
    let line = words.join(" ");
    let mut ends = line.char_indices().enumerate().filter(|(at, (byte, c))| {
        let next = line.get(byte + c.len_utf8()..);
        let ends =
            matches!(c, '.' | '?' | '!' | '。') && next.is_some_and(|it| it.starts_with(' '));
        ends && *at >= SHORTEST_SENTENCE
    });
    let end = ends.next().map(|(_, (byte, c))| {
        // A question stays one.
        byte + if matches!(c, '?' | '!') { 1 } else { 0 }
    });
    let title = line.get(..end.unwrap_or(line.len())).unwrap_or(&line);
    let title = title.strip_suffix(['.', '。']).unwrap_or(title);
    let Some((cut, _)) = title.char_indices().nth(LONGEST_TITLE) else {
        return title.to_owned();
    };
    let head = title.get(..cut).unwrap_or(title);
    // A blank right behind the head ends a word too.
    let whole = title.get(cut..).is_some_and(|rest| rest.starts_with(' '));
    let at_word = (!whole).then(|| head.rsplit_once(' ')).flatten();
    format!("{}…", at_word.map_or(head, |(words, _)| words).trim_end())
}

/// A word of a title: of a path or an address only its last name.
fn named(word: &str) -> &str {
    let path = word.strip_prefix('@').unwrap_or(word);
    let slashes = path.matches(['/', '\\']).count();
    let rooted = ["/", "~/", "./", "../"]
        .iter()
        .any(|start| path.starts_with(start));
    let last = path.trim_end_matches(['/', '\\']);
    let last = last.rsplit(['/', '\\']).next().unwrap_or(last);
    // `TUI/GUI` is no path. One slash makes one only before the name of a file.
    let is_path = slashes >= 2 || rooted && slashes >= 1 || slashes == 1 && last.contains('.');
    if is_path && !last.is_empty() {
        last
    } else {
        word
    }
}

/// The secret that a UI must show. It lies in a file that no sandbox can read.
#[derive(Clone, Serialize, Deserialize)]
pub struct Token(String);

impl Token {
    pub fn new(random: [u8; 32]) -> Self {
        Self(random.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// The token in the text of its file. The file is missing something if it is shorter.
    pub fn read(text: &str) -> Option<Self> {
        let whole = text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit());
        whole.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Takes as long for a nearly right token as for a wrong one.
impl PartialEq for Token {
    fn eq(&self, other: &Self) -> bool {
        let differ = self.0.bytes().zip(other.0.bytes());
        self.0.len() == other.0.len() && differ.fold(0, |all, (a, b)| all | (a ^ b)) == 0
    }
}

impl Eq for Token {}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token")
    }
}

/// Names a build by its `piecrust-session` program, so that a UI notices that the process it
/// found is not the one it would start.
///
/// It keeps honest builds apart and proves nothing: whoever can write the program or the socket
/// is this user, outside every sandbox.
pub fn build(program: &[u8]) -> String {
    // Both sides wait for this whenever a UI comes to a session, and a program has 15 MB.
    let piece = program.len().div_ceil(8).max(1);
    let hash = |piece: &[u8]| {
        let mut hasher = DefaultHasher::new();
        hasher.write(piece);
        hasher.finish()
    };
    let pieces: Vec<u8> = thread::scope(|scope| {
        let pieces = program.chunks(piece);
        // Where the system gives no thread, this one does the work.
        let hashing: Vec<_> = pieces
            .map(|piece| {
                let thread = thread::Builder::new().spawn_scoped(scope, move || hash(piece));
                thread.map_err(|_| hash(piece))
            })
            .collect();
        let hashes = hashing.into_iter().map(|hashing| {
            let hash = match hashing.map(ScopedJoinHandle::join) {
                Ok(Ok(hash)) | Err(hash) => hash,
                Ok(Err(panic)) => resume_unwind(panic),
            };
            hash.to_ne_bytes()
        });
        hashes.flatten().collect()
    });
    format!("{:016x}", hash(&pieces))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp12_title_is_not_taken_from_the_words_of_the_first_prompt() {
        for (prompt, title) in [
            ("", ""),
            ("\n\n## 작업\n내용", "작업"),
            ("> - 목록을 고쳐 줘", "목록을 고쳐 줘"),
            ("```rust\n---\n이 코드를 봐 줘", "이 코드를 봐 줘"),
            (
                "README를 고쳐 주세요. 그리고 시험도",
                "README를 고쳐 주세요",
            ),
            (
                "이 시험이 왜 실패하지? 어제는 됐어",
                "이 시험이 왜 실패하지?",
            ),
            ("고쳐 주세요.", "고쳐 주세요"),
            ("1. 시험을 더한다", "1. 시험을 더한다"),
            ("v1.2로 올려 줘", "v1.2로 올려 줘"),
            ("abcdefghij. 다음", "abcdefghij"),
            ("abcdefghi. 다음", "abcdefghi. 다음"),
            (
                "이 저장소의 시험을 모두 돌려 줘",
                "이 저장소의 시험을 모두 돌려 줘",
            ),
            // Pasted blocks say nothing, and of a path only the name does.
            (
                "```\nerror: at line 3\n```\n이 오류를 고쳐 줘",
                "이 오류를 고쳐 줘",
            ),
            ("```\nls -la\n```", "ls -la"),
            ("```x``` 를 설명해 줘", "```x``` 를 설명해 줘"),
            (
                "@crates/boundary/src/start.rs를 읽어 줘",
                "start.rs를 읽어 줘",
            ),
            ("/Users/someone/work/notes.md 정리", "notes.md 정리"),
            ("src/main.rs 고쳐 줘", "main.rs 고쳐 줘"),
            (
                "TUI/GUI 둘 다, and/or 하나만",
                "TUI/GUI 둘 다, and/or 하나만",
            ),
            // Cut at a word, and in the middle of one only if it is all there is.
            (
                "세션 목록에서 제목이 너무 길면 화면이 지저분해 보이니까 낱말 단위로 잘라서 보여 주고 나머지는 말줄임표로 표시해 줘",
                "세션 목록에서 제목이 너무 길면 화면이 지저분해 보이니까 낱말 단위로 잘라서 보여 주고 나머지는 말줄임표로…",
            ),
        ] {
            assert_eq!(heading(prompt), title, "{prompt:?}");
        }
        assert_eq!(heading(&"가".repeat(70)), format!("{}…", "가".repeat(60)));
        let entry = SessionEntry {
            id: SessionId::new(1),
            workspace: Text::new("/work"),
            branch: None,
            name: Some(Text::new("## 내가 지은 이름. 그대로")),
            first_prompt: Text::new("다른 말"),
            last_used: 0,
            running: false,
            approvals: 0,
            part: None,
        };
        assert_eq!(entry.title(), "## 내가 지은 이름. 그대로");
    }
}
