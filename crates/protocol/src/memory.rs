//! The notes that the user keeps for the workspace, and what may be done with them. The session
//! process keeps them where nothing inside a sandbox reads or writes.

use piecrust_core::{Source, Sourced, Text};
use serde::{Deserialize, Serialize};

use crate::SessionId;

/// What the user does with the notes. Each of them may come twice with the same outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Remember {
    List,
    /// The text as the screen showed it. It is refused if it could not be shown like that.
    Keep(String),
    /// The note with this text.
    Forget(String),
    /// Every note from this session.
    ForgetFrom(SessionId),
}

/// All the notes, as they are after what was asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    pub entries: Vec<Note>,
    /// Bytes that are left for more.
    pub room: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub text: Text,
    /// The session whose conversation it came from. It may be deleted since.
    pub session: SessionId,
    /// Seconds since 1970.
    pub kept: u64,
}

impl Sourced for Memory {
    const SOURCE: Source = Source::Outside;
}
