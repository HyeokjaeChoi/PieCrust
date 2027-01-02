//! Translates between the bytes of pi 1.10.0's RPC mode and the events and effects of
//! `piecrust-core`. Pure: it never touches the process.
//!
//! ```
//! use piecrust_core::{Effect, Event};
//! use piecrust_pi::{Decoder, encode};
//!
//! // To pi's stdin.
//! let line = encode(&Effect::SendPrompt(0, "hi".into()));
//! assert!(line.ends_with(b"\n"));
//!
//! // From pi's stdout, in whatever pieces it arrives.
//! let mut decoder = Decoder::default();
//! assert_eq!(decoder.feed(b"{\"type\":\"agent_st"), []);
//! assert_eq!(decoder.feed(b"art\"}\n"), [Ok(Event::RunStarted)]);
//! ```
//!
//! **pi's output is not authority.** An extension can write any line to pi's stdout. A well-formed
//! event only says what some code in the sandbox wants shown.
//!
//! - A record ends at LF and nowhere else. U+2028 inside a string is text. A line that never ends
//!   is not a record.
//! - A record longer than [`MAX_LINE`] is skipped and not stored.
//! - A record that is not understood yields a [`Rejected`] and changes nothing. The next one is
//!   read as usual.
//! - Unknown fields are ignored. Records that are known but have no use yet yield nothing.
//!
//! The types of pi's protocol stay in this crate.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

pub mod aside;
mod entry;
mod frame;
mod import;
mod rpc;
mod status;

use std::fmt;

use piecrust_core::{Effect, Event};

pub use entry::{Entry, EntryKind, entry};
pub use frame::MAX_LINE;
pub use import::{Foreign, foreign, record};
pub use rpc::Image;

/// Turns pi's stdout into events. Keep one for the life of the process.
#[derive(Debug, Default)]
pub struct Decoder {
    lines: frame::Lines,
}

impl Decoder {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Result<Event, Rejected>> {
        let mut records = Vec::new();
        self.lines.feed(bytes, |line| {
            let record = match line {
                frame::Line::Whole(line) => rpc::decode(line),
                frame::Line::TooLong { start } if rpc::is_summary(start) => Ok(None),
                frame::Line::TooLong { .. } => Err(Rejected::TooLong),
            };
            records.extend(record.transpose());
        });
        records
    }
}

/// The lines that tell pi to do this.
pub fn encode(effect: &Effect) -> Vec<u8> {
    rpc::encode(effect, &[])
}

/// Has pi ask an MCP server for its tools again. It answers nothing that is an event: the server's
/// state is known outside, and pi says to the user what came of it. No model is asked.
pub fn reconnect(server: &str) -> Vec<u8> {
    rpc::reconnect(server)
}

/// Like [`encode`], and a prompt takes these images along.
pub fn encode_with(effect: &Effect, images: &[Image]) -> Vec<u8> {
    rpc::encode(effect, images)
}

/// A word of `PieCrust` to its extension, which takes it before the model could see it. No event
/// says what came of it.
pub fn to_extension(word: &str) -> Vec<u8> {
    rpc::to_extension(word)
}

/// Why a record was skipped. Shows nothing of the record itself except the name of its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejected {
    /// More than [`MAX_LINE`] bytes.
    TooLong,
    /// Not one JSON object in UTF-8.
    NotJson,
    /// A type, role or method that pi 1.10.0 does not have. The name is untrusted text.
    Unknown(String),
    /// A known type with missing, repeated or wrong fields.
    Malformed(&'static str),
}

impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => write!(f, "a record longer than {MAX_LINE} bytes"),
            Self::NotJson => f.write_str("a line that is not a JSON object"),
            Self::Unknown(name) => write!(f, "a record of the unknown type {name:?}"),
            Self::Malformed(kind) => write!(f, "a malformed {kind} record"),
        }
    }
}
