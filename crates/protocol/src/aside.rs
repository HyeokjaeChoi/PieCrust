//! Side questions: the model reads the conversation and answers beside it. Only the session process
//! holds them, in its memory. They are in no [`Session`](piecrust_core::Session), so neither the
//! view that is kept nor a later request has them.

use piecrust_core::{Source, Sourced, Text};
use serde::{Deserialize, Serialize};

/// Bytes of a question.
pub const MAX_QUESTION: usize = 4 << 10;
/// Bytes of an answer.
pub const MAX_ANSWER: usize = 16 << 10;
/// Those that are answered at the same time.
pub const MOST_OPEN: usize = 3;
/// Those that are kept. The oldest goes first.
pub const MOST_KEPT: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum AsideAsk {
    Look,
    /// The same, once something has changed since the answer with this [`version`](Asides::version).
    Follow(u64),
    /// Asks. The UI chooses the number at random, and the same one asked twice is asked once.
    Put {
        id: u64,
        question: String,
    },
    /// Stops the answer, or takes a finished one away.
    Drop(u64),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asides {
    /// Another one after every change.
    pub version: u64,
    /// The oldest first.
    pub all: Vec<Aside>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aside {
    pub id: u64,
    /// The words of the user.
    pub question: Text,
    /// As much as there is.
    pub answer: Text,
    pub state: State,
}

/// What code inside says of it, but for [`Asked`](Self::Asked) and [`Stopped`](Self::Stopped).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum State {
    /// Nothing of the answer is there yet.
    Asked,
    Answers,
    Done,
    /// The answer goes on, and this is its beginning.
    Cut,
    /// By the user.
    Stopped,
    Failed(Text),
}

impl State {
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Asked | Self::Answers)
    }
}

/// The answers come from inside.
impl Sourced for Asides {
    const SOURCE: Source = Source::Inside;
}
