//! What the answer of the LLM API says about its cost and about who gave it.
//!
//! The answer is a stream of events on its way to the client. Only the few that carry usage are
//! read, and nothing is changed or held back.

use std::time::Duration;

use crate::cost::{End, Tokens};
use crate::llm::{Json, parse};
use crate::makers;

/// Bytes of a line that is read. Those that carry usage are far shorter.
const LINE: usize = 64 << 10;

/// Reads the answer as it passes.
#[derive(Debug, Default)]
pub struct Meter {
    line: Vec<u8>,
    /// The line is too long, and its end is not there yet.
    skips: bool,
    /// The API has given up in the middle of the answer.
    failed: bool,
    /// Whether the first event says what was read, as [`Maker`](makers::Maker) has it.
    begins: bool,
    /// Who answers, and what the API has said of the input.
    model: Option<String>,
    begun: Option<Tokens>,
    /// [`Tokens::everywhere`], as the first event says it.
    everywhere: bool,
    counted: Option<Vec<(String, Tokens)>>,
    refused: bool,
}

impl Meter {
    /// For the answer of this model.
    pub fn of(model: &str) -> Self {
        Self {
            // One without a row has no price either.
            begins: makers::of(model).is_none_or(|maker| maker.begins),
            ..Self::default()
        }
    }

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
        let Ok(data) = std::str::from_utf8(data) else {
            return;
        };
        // Most lines are pieces of text and need no more than this.
        if !["message_start", "message_delta", "fallback", "error"]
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
                let usage = message.and_then(|message| message.member("usage"));
                self.everywhere = usage.and_then(everywhere).unwrap_or_default();
                let begun = usage.and_then(|usage| tokens(usage, self.everywhere));
                self.begun = begun.filter(|begun| self.begins && begun.prompt() > 0);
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
            Some(Json::Text(tag)) if tag == "error" => self.failed = true,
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
        let everywhere = everywhere(usage).unwrap_or(self.everywhere);
        // Every attempt, also of the models that refused before another one answered.
        let attempts = usage.member("iterations").map_or(&[][..], Json::items);
        let attempts: Option<Vec<_>> = attempts
            .iter()
            .map(|attempt| {
                let by = text(attempt.member("model")).unwrap_or(model);
                Some((by.to_owned(), tokens(attempt, everywhere)?))
            })
            .collect();
        let Some(mut attempts) = attempts else {
            return;
        };
        if attempts.is_empty() {
            let Some(tokens) = tokens(usage, everywhere).or_else(|| again(usage, self.begun?))
            else {
                return;
            };
            attempts.push((model.to_owned(), tokens));
        }
        // Nobody has asked for nothing.
        if attempts.iter().any(|(_, tokens)| tokens.prompt() > 0) {
            self.counted = Some(attempts);
        }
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
            // It was written to its end, and what it cost is not there or in another form. Or it
            // came in one piece, which only code inside asks for.
            None if whole && !self.failed => End::Unsaid,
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

/// [`Tokens::everywhere`], or `None` if nothing is said of it.
fn everywhere(usage: &Json<'_>) -> Option<bool> {
    let place = usage.member("inference_geo")?;
    (!matches!(place, Json::Null)).then(|| text(Some(place)) == Some("global"))
}

/// Only with all four counts. Those of the cache may be `null`, which is none. The LLM route lets no
/// search through, and [`search`](crate::search) counts its own.
fn tokens(usage: &Json<'_>, by_default: bool) -> Option<Tokens> {
    let count = |name: &str| usage.member(name)?.count();
    let cached = |name: &str| {
        let value = usage.member(name)?;
        let none = matches!(value, Json::Null);
        value.count().or(none.then_some(0))
    };
    Some(Tokens {
        input: count("input_tokens")?,
        write: cached("cache_creation_input_tokens")?,
        read: cached("cache_read_input_tokens")?,
        output: count("output_tokens")?,
        searches: 0,
        everywhere: everywhere(usage).unwrap_or(by_default),
    })
}

/// The same for a request that asks for no cache. Then nothing may be said of it.
pub(crate) fn uncached(usage: &Json<'_>) -> Option<Tokens> {
    usage.member("input_tokens")?.count()?;
    again(usage, Tokens::default())
}

/// What the end does not say again is as it was at the beginning. What it says in a form that is
/// not read here is not.
fn again(usage: &Json<'_>, begun: Tokens) -> Option<Tokens> {
    let count = |name: &str, begun: u64| match usage.member(name) {
        None | Some(Json::Null) => Some(begun),
        Some(value) => value.count(),
    };
    Some(Tokens {
        input: count("input_tokens", begun.input)?,
        write: count("cache_creation_input_tokens", begun.write)?,
        read: count("cache_read_input_tokens", begun.read)?,
        output: usage.member("output_tokens")?.count()?,
        searches: 0,
        everywhere: everywhere(usage).unwrap_or(begun.everywhere),
    })
}
