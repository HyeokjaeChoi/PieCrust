//! Translates between the bytes of pi 1.10.0's RPC mode and the events and effects of
//! `piecrust-core`. Pure: it never touches the process.
//!
//! ```
//! use piecrust_core::{Effect, Event};
//! use piecrust_pi::{Decoder, Encoder};
//!
//! // To pi's stdin.
//! let line = Encoder::default().encode(&Effect::SendPrompt("hi".into()), &[]);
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
//! - pi may answer a later prompt before an earlier one. The answers come out in the order in which
//!   the prompts were sent.
//! - Unknown fields are ignored. Records that are known but have no use yet yield nothing.
//!
//! The types of pi's protocol stay in this crate.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

mod frame;
mod import;
mod rpc;
mod status;

use std::collections::BTreeMap;
use std::fmt;

use piecrust_core::{Effect, Event};

pub use frame::MAX_LINE;
pub use import::{Foreign, foreign, record};
pub use rpc::Image;

/// Answers to prompts that can wait for the one to an earlier prompt. More than can be sent and not
/// answered. Code inside can write any number of them.
const MAX_EARLY: u64 = 64;

/// Turns pi's stdout into events. Keep one for the life of the process.
#[derive(Debug, Default)]
pub struct Decoder {
    lines: frame::Lines,
    answers: Answers,
}

impl Decoder {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Result<Event, Rejected>> {
        let mut records = Vec::new();
        self.lines.feed(bytes, |line| {
            let record = match line {
                frame::Line::Whole(line) => match rpc::decode(line) {
                    Ok(Some(answer @ Event::PromptAnswered(_))) => match rpc::answered(line) {
                        Some(prompt) => return self.answers.take(prompt, answer, &mut records),
                        None => Ok(Some(answer)),
                    },
                    record => record,
                },
                frame::Line::TooLong { start } if rpc::is_summary(start) => Ok(None),
                frame::Line::TooLong { .. } => Err(Rejected::TooLong),
            };
            records.extend(record.transpose());
        });
        records
    }
}

/// The answers to prompts, held until it is their turn.
#[derive(Debug, Default)]
struct Answers {
    /// The number of the prompt whose answer comes out next.
    next: u64,
    early: BTreeMap<u64, Event>,
}

impl Answers {
    fn take(&mut self, prompt: u64, answer: Event, out: &mut Vec<Result<Event, Rejected>>) {
        let ahead = prompt.checked_sub(self.next);
        if ahead.is_none_or(|ahead| ahead >= MAX_EARLY) || self.early.contains_key(&prompt) {
            out.push(Err(Rejected::Malformed("response")));
            return;
        }
        self.early.insert(prompt, answer);
        while let Some(answer) = self.early.remove(&self.next) {
            out.push(Ok(answer));
            self.next += 1;
        }
    }
}

/// Turns effects into the lines that tell pi to do them. Keep one for the life of the process: it
/// numbers the prompts.
#[derive(Debug, Default)]
pub struct Encoder {
    prompts: u64,
}

impl Encoder {
    /// A prompt takes the images along.
    pub fn encode(&mut self, effect: &Effect, images: &[Image]) -> Vec<u8> {
        let number = self.prompts.to_string();
        if matches!(effect, Effect::SendPrompt(_) | Effect::SendSteer(_)) {
            self.prompts += 1;
        }
        rpc::encode(effect, &number, images)
    }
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
