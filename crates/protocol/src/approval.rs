//! Questions for the user, the answers, and what became of what was asked for.
//!
//! All text in here is safe to draw, and what a person approves is never changed for it. Draw it
//! as it is: every field of a question, whole, and with every warning.
//!
//! # What a UI does
//!
//! | [`Event`] | What the UI does |
//! |---|---|
//! | [`Unknown`](Event::Unknown) | shows what ran or may have run and nobody knows how it went. It comes first, if there is any |
//! | [`Asked`](Event::Asked) | draws this question in place of any other. For [`Question::hold`] after it is drawn an approval is dropped, not kept for later. A refusal counts at once |
//! | [`Approved`](Event::Approved) | takes the question off the screen, whoever answered. Its `Ended` follows |
//! | [`Ended`](Event::Ended) | takes the question off the screen if it is still there, and says how it ended. `Refused` may be the answer of another UI |
//! | [`TooLate`](Event::TooLate) | says that the abort did not stop this one: it goes on until its `Ended` |
//! | [`Stopping`](Event::Stopping) | says that this host command is being ended, which may take 15 seconds. Its `Ended` follows |
//! | [`NotCounted`](Event::NotCounted) | says that the approval did not count, because nothing can be recorded. The question stays |
//! | [`CannotRecord`](Event::CannotRecord), [`Records`](Event::Records) | says that nothing can be approved now, and why, or that it works again |
//! | [`Over`](Event::Over) | takes every question off the screen: nothing can be approved in this session any more |
//!
//! There is one question at a time, for all UIs the same one. The next comes when it is settled.
//! An event about a request that this UI never showed is still news to the user, except
//! `Approved`.
//!
//! A UI that attaches gets all of it anew, right after [`ToUi::Attached`](crate::ToUi::Attached):
//! the unknown results, and the question that waits. So whatever it held before is to be
//! forgotten with every `Attached`. How a request ended while the UI was away is not told again.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// Characters of a command in one line.
const SHORT: usize = 160;

/// What a UI is told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Event {
    Unknown(Vec<(RequestId, What)>),
    Asked(Question),
    Approved(RequestId),
    Ended {
        id: RequestId,
        ending: Ending,
    },
    TooLate(RequestId),
    Stopping(RequestId),
    NotCounted(RequestId),
    /// With the reason of the system.
    CannotRecord(String),
    Records,
    Over,
}

/// Names one request among those of all sessions, for as long as the journal of its session is
/// kept. The numbers alone do not: every session counts from 1.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestId {
    pub session: SessionId,
    /// Differs for every start of the session process.
    pub process: u64,
    pub number: u64,
}

/// One request that waits for an answer. Show all of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id: RequestId,
    pub what: What,
    /// Whole sentences. They belong to the question.
    pub warnings: Vec<String>,
    /// How many actions ran or may have run without a known result. This may be one of them
    /// again. Show it if it is not 0, and send it back with the answer.
    pub unknown: usize,
    /// How the question before this one ended if nobody answered it. The user may have been
    /// reading that one.
    pub unanswered: Option<Ending>,
    /// When it is refused if nobody answers, in seconds since 1970. Show it as a time of day,
    /// which stays true without another frame.
    pub expires: u64,
    pub hold: Duration,
}

/// What is asked for, or was carried out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum What {
    Push {
        /// `github.com/owner/name`.
        repository: String,
        branch: String,
        /// Where the branch is now. `None` if the push creates it.
        old: Option<String>,
        new: String,
        /// The size of the upload, whatever is in it.
        bytes: u64,
    },
    /// Connections to this host for the rest of the session.
    Host(String),
    /// One run of a program outside the sandbox.
    Command {
        /// The path that was found, and under whose name it runs.
        program: String,
        /// The file that runs, if the path leads to another one.
        real: Option<String>,
        /// Show each one apart from the others, with a mark where one goes on after a line
        /// break. Empty ones and spaces at the ends have to be seen.
        arguments: Vec<String>,
        directory: Directory,
    },
    /// One call of a tool of a remote MCP server.
    McpCall {
        /// The user's name for it.
        server: String,
        address: String,
        tool: String,
        /// The JSON object that is sent, in one line. Every character in it is seen as it is.
        /// Break it only where that shows, and show all of it.
        arguments: String,
    },
}

impl What {
    /// What it is about, in one short line for the user. A question shows each field instead.
    pub fn in_short(&self) -> String {
        match self {
            Self::Push {
                repository, branch, ..
            } => format!("git push · {branch} · {repository}"),
            Self::Host(host) => format!("도메인 · {host}"),
            Self::McpCall { server, tool, .. } => format!("MCP · {server} · {tool}"),
            Self::Command {
                program, arguments, ..
            } => {
                let whole = command_line(program, arguments);
                let short: String = whole.chars().take(SHORT).collect();
                let cut = if short.len() < whole.len() { "…" } else { "" };
                format!("호스트 명령 · {short}{cut}")
            }
        }
    }
}

/// A command in one line, with the borders of its arguments as in a question.
pub fn command_line(program: &str, arguments: &[String]) -> String {
    arguments.iter().fold(program.to_owned(), |whole, one| {
        let plain = !one.is_empty() && !one.contains([' ', '\n', '"', '\'', '\\']);
        if plain {
            format!("{whole} {one}")
        } else {
            format!("{whole} {one:?}")
        }
    })
}

/// Where a host command runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Directory {
    /// The root of the workspace.
    Workspace,
    /// An empty directory that is made for this one run, outside the sandbox.
    Empty,
}

/// One line for a log or a stream. A question on a screen shows each field by itself.
impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Push {
                repository,
                branch,
                old,
                new,
                bytes,
            } => {
                let old = old.as_deref().unwrap_or("nothing");
                write!(
                    f,
                    "git push to {repository}, {branch} from {old} to {new}, {bytes} bytes"
                )
            }
            Self::Host(host) => write!(f, "connections to {host}"),
            Self::Command {
                program,
                real,
                arguments,
                directory,
            } => {
                let real = real.as_deref().unwrap_or(program);
                let directory = match directory {
                    Directory::Workspace => "the workspace",
                    Directory::Empty => "an empty directory",
                };
                write!(f, "{program} ({real}) {arguments:?} in {directory}")
            }
            Self::McpCall {
                server,
                address,
                tool,
                arguments,
            } => write!(
                f,
                "a call of {tool} of {server} at {address} with {arguments}"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Ending {
    Refused,
    Expired,
    Aborted,
    /// Whoever asked is gone.
    Left,
    /// It was approved, and the intent could not be written. It did not run.
    NotRecorded,
    Done,
    /// It ran and did not succeed. What the other side gave as the reason.
    Failed(String),
    /// A host command that was ended while it ran because the work was stopped. Nothing of it is
    /// left.
    AbortedRunning,
    /// The same because whoever asked is gone.
    LeftRunning,
    /// It ran or may have run. It is never done again by itself.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Approve,
    Deny,
}
