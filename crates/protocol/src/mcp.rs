//! The MCP servers of a session, as the session process knows them. What a local server does and
//! offers is not here: only code inside the sandbox sees that, and reports it in a note of the
//! status.

use piecrust_core::{Source, Sourced, Text};
use serde::{Deserialize, Serialize};

/// The servers of `mcp.toml`, as they were read when the session began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mcp {
    /// Where the user writes them, with `~` for the home.
    pub file: Text,
    pub servers: Vec<Server>,
    /// Configurations of MCP servers in the workspace. Nothing reads them.
    pub not_read: Vec<Text>,
    /// Another number after each step of a sign-in.
    pub version: u64,
}

impl Sourced for Mcp {
    const SOURCE: Source = Source::Outside;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Server {
    pub name: Text,
    pub place: Place,
    /// The plugin that brings it. The others are in the user's configuration.
    pub plugin: Option<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Place {
    /// pi starts it inside the sandbox.
    Inside {
        command: Vec<Text>,
    },
    Remote(Box<Remote>),
}

/// A server that is called from outside, so that all of this is known out there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remote {
    pub address: Text,
    pub token: Token,
    /// If the user signs in at it.
    pub sign_in: Option<SignIn>,
    pub state: State,
    pub tools: Vec<Tool>,
    /// Names that the user has allowed and the server does not offer: a typing error, or a tool
    /// that is gone.
    pub missing: Vec<Text>,
    /// Tools that the server offers and the session does not.
    pub left_out: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Token {
    NotUsed,
    NotRead,
    /// The credential store has none under this account.
    Missing {
        account: Text,
    },
    Stored,
    SignedOut,
    SignedIn {
        /// The login server, as it calls itself.
        at: Text,
        scope: Text,
        /// Whether the credential store has it. If not, it ends with the session.
        kept: bool,
        /// What the server has asked for beyond it.
        missing: Option<Text>,
    },
}

/// A sign-in that the user has started, or how the last one or a sign-out ended.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignIn {
    /// `None` if nothing is under way.
    pub step: Option<Step>,
    /// What did not go as the user wanted.
    pub said: Option<Text>,
    /// The harness has asked for the tools in vain before. They come once it rests,
    /// or with the next session.
    pub tools_come_later: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Step {
    FindingOut,
    Ready(Box<Ready>),
}

/// What the user has to see before their browser opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    /// The host where the user signs in.
    pub at: Text,
    /// The host that gets what the browser comes back with, if it is another one.
    pub result_to: Option<Text>,
    pub scope: Text,
    /// The whole host for which the token is good, if it is good for more than the one address.
    pub whole_host: Option<Text>,
    /// Whether the sign-in is still there after this session.
    pub lasts: bool,
    /// For the user's browser, and for nothing else.
    pub page: String,
}

/// How the last request to the server went. `at` is in seconds since 1970.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum State {
    NotCalled,
    Works { at: u64 },
    TokenRefused { at: u64 },
    Failed { why: Text, at: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    pub name: Text,
    /// What the server says of it.
    pub about: Text,
    /// Whether the user is asked before a call.
    pub asks: bool,
    /// Calls that went out without a question.
    pub sent: u64,
}
