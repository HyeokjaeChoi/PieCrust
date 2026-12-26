//! What the answer of the LLM API says about its cost and about who gave it.
//!
//! The answer is a stream of events on its way to the client. Only the few that carry usage are
//! read, and nothing is changed or held back.

use std::time::Duration;

use crate::cost::{End, Tokens};
use crate::llm::{Json, parse};

/// Bytes of a line that is read. Those that carry usage are far shorter.
const LINE: usize = 64 << 10;

/// Reads the answer as it passes.
#[derive(Debug, Default)]
pub struct Meter {
    line: Vec<u8>,
    /// The line is too long, and its end is not there yet.
    skips: bool,
    /// It is a stream of events, as pi asks for it.
    streams: bool,
    /// Who answers, and what the API has said of the input.
    model: Option<String>,
    begun: Option<Tokens>,
    counted: Option<Vec<(String, Tokens)>>,
    refused: bool,
}

impl Meter {
    pub fn feed(&mut self, bytes: &[u8]) {
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let (line, after) = rest.split_at(end);
            self.keep(line);
            if !self.skips {
                let line = std::mem::take(&mut self.line);
                self.read(&line);
            }
            self.line.clear();
            self.skips = false;
            rest = after.get(1..).unwrap_or_default();
        }
        self.keep(rest);
    }

    fn keep(&mut self, part: &[u8]) {
        self.skips |= self.line.len() + part.len() > LINE;
        if !self.skips {
            self.line.extend_from_slice(part);
        }
    }

    fn read(&mut self, line: &[u8]) {
        let Some(data) = line.strip_prefix(b"data:") else {
            return;
        };
        self.streams = true;
        let Ok(data) = std::str::from_utf8(data) else {
            return;
        };
        // Most lines are pieces of text and need no more than this.
        if !["message_start", "message_delta", "fallback"]
            .iter()
            .any(|word| data.contains(word))
        {
            return;
        }
        let Ok(event) = parse(data.trim()) else {
            return;
        };
        match event.member("type") {
            Some(Json::Text(tag)) if tag == "message_start" => {
                let message = event.member("message");
                let model = message.and_then(|message| text(message.member("model")));
                self.model = model.map(str::to_owned);
                self.begun = message.and_then(|message| tokens(message.member("usage")?));
            }
            // Another model goes on where the first one stopped.
            Some(Json::Text(tag)) if tag == "content_block_start" => {
                let block = event.member("content_block");
                let block = block.filter(|block| text(block.member("type")) == Some("fallback"));
                let to = block.and_then(|block| text(block.member("to")?.member("model")));
                if let Some(to) = to {
                    (self.model, self.begun) = (Some(to.to_owned()), None);
                }
            }
            Some(Json::Text(tag)) if tag == "message_delta" => self.end(&event),
            _ => {}
        }
    }

    /// The counts of `message_delta` are those of the whole answer. The last one has a reason.
    fn end(&mut self, event: &Json<'_>) {
        let reason = event.member("delta").and_then(|delta| {
            let reason = delta.member("stop_reason");
            text(reason)
        });
        let (Some(reason), Some(usage)) = (reason, event.member("usage")) else {
            return;
        };
        let model = self.model.as_deref().unwrap_or_default();
        self.refused = reason == "refusal";
        // Every attempt, also of the models that refused before another one answered.
        let attempts = usage.member("iterations").map_or(&[][..], Json::items);
        let attempts: Option<Vec<_>> = attempts
            .iter()
            .map(|attempt| {
                let by = text(attempt.member("model")).unwrap_or(model);
                Some((by.to_owned(), tokens(attempt)?))
            })
            .collect();
        let Some(mut attempts) = attempts else {
            return;
        };
        if attempts.is_empty() {
            let count = |name: &str| usage.member(name).and_then(Json::count);
            // What it does not say again is as it was at the beginning.
            let (Some(output), Some(begun)) = (count("output_tokens"), self.begun) else {
                return;
            };
            let tokens = Tokens {
                input: count("input_tokens").unwrap_or(begun.input),
                write: count("cache_creation_input_tokens").unwrap_or(begun.write),
                read: count("cache_read_input_tokens").unwrap_or(begun.read),
                output,
                searches: 0,
            };
            attempts.push((model.to_owned(), tokens));
        }
        self.counted = Some(attempts);
    }

    /// The model that answers, once it is known, as the API names it.
    pub fn answered(&self) -> Option<&str> {
        let counted = self.counted.as_ref().and_then(|attempts| attempts.last());
        let model = counted.map(|(model, _)| model).or(self.model.as_ref());
        model.map(String::as_str)
    }

    /// Whether the last model that was asked refused to answer.
    pub fn refused(&self) -> bool {
        self.refused
    }

    /// `whole` says that the answer came to its end, `after` is the time since the request was sent.
    pub fn end_of(self, whole: bool, after: Duration, by_user: bool) -> End {
        match self.counted {
            Some(attempts) => End::Counted(attempts),
            // Only code inside asks for an answer in one piece.
            None if whole && !self.streams => End::Unsaid,
            None => End::Cut {
                by: self.model,
                begun: self.begun,
                after,
                by_user,
            },
        }
    }
}

pub(crate) fn text<'a>(value: Option<&'a Json<'_>>) -> Option<&'a str> {
    match value? {
        Json::Text(text) => Some(text),
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::List(_) | Json::Object(_) => None,
    }
}

/// Only with the two counts that every usage has. The others may be left out or `null`. The LLM route
/// lets no search through, and [`search`](crate::search) counts its own.
pub(crate) fn tokens(usage: &Json<'_>) -> Option<Tokens> {
    let count = |name: &str| usage.member(name).and_then(Json::count);
    Some(Tokens {
        input: count("input_tokens")?,
        write: count("cache_creation_input_tokens").unwrap_or_default(),
        read: count("cache_read_input_tokens").unwrap_or_default(),
        output: count("output_tokens")?,
        searches: 0,
    })
}
