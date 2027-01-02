//! What the answer of the LLM API says about its cost and about who gave it.
//!
//! The answer is a stream of events on its way to the client. Only the few that carry usage are
//! read, and nothing is changed or held back.

use std::time::Duration;

use crate::cost::{End, Tokens};
use crate::llm::{Json, parse};
use crate::makers::{self, Way};

/// Bytes of a line that is read. Those of Claude's API that carry usage are far shorter.
const LINE: usize = 64 << 10;
/// With the usage of the other APIs there can be a whole input of a tool.
const LONG_LINE: usize = 8 << 20;

/// Reads the answer as it passes.
#[derive(Debug, Default)]
pub struct Meter {
    line: Vec<u8>,
    /// The line is too long, and its end is not there yet.
    skips: bool,
    /// The API has given up in the middle of the answer.
    failed: bool,
    /// It has said why the answer ends here.
    ended: bool,
    /// A present `usage` could not be read, so no earlier count is trusted.
    poisoned: bool,
    way: Option<Way>,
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
            way: makers::of(model).map(|maker| maker.way),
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
        let most = match self.way {
            Some(Way::Chat { .. } | Way::Mistral { .. } | Way::Responses | Way::Google) => {
                LONG_LINE
            }
            Some(Way::Messages { .. }) | None => LINE,
        };
        self.skips |= self.line.len() + part.len() > most;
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
        match self.way {
            Some(Way::Chat { .. } | Way::Mistral { .. }) => return self.piece(data),
            Some(Way::Responses) => return self.response(data),
            Some(Way::Google) => return self.chunk(data),
            Some(Way::Messages { .. }) | None => {}
        }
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
                // One without a row has no price either.
                let begins = !matches!(self.way, Some(Way::Messages { begins: false, .. }));
                self.begun = begun.filter(|begun| begins && begun.prompt() > 0);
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

    /// One piece of an answer of the Chat kind. The usage comes with the last one or after it, and
    /// from some makers with every one.
    fn piece(&mut self, data: &str) {
        let Ok(piece) = parse(data.trim()) else {
            return;
        };
        self.failed |= matches!(piece.member("error"), Some(Json::Object(_) | Json::Text(_)));
        if self.model.is_none() {
            self.model = text(piece.member("model")).map(str::to_owned);
        }
        let choices = piece.member("choices").map_or(&[][..], Json::items);
        let reasons = choices.iter().map(|choice| choice.member("finish_reason"));
        self.ended |= reasons.filter_map(text).any(|reason| !reason.is_empty());
        fn present<'a, 'b>(value: Option<&'a Json<'b>>) -> Option<&'a Json<'b>> {
            value.filter(|usage| !matches!(usage, Json::Null))
        }
        let usage = present(piece.member("usage")).or_else(|| {
            choices
                .iter()
                .find_map(|choice| present(choice.member("usage")))
        });
        let Some(usage) = usage else {
            return;
        };
        let Some(tokens) = in_chat(usage) else {
            self.counted = None;
            self.begun = None;
            self.poisoned = true;
            return;
        };
        if self.ended {
            let model = self.model.clone().unwrap_or_default();
            self.counted = Some(vec![(model, tokens)]);
        } else if self.way.is_some_and(|way| way.begins()) {
            self.begun = Some(tokens);
        }
    }

    /// One event of an answer of the Responses kind. The last one has the usage, whether the answer is
    /// whole or not.
    fn response(&mut self, data: &str) {
        const LAST: [&str; 3] = [
            "response.completed",
            "response.incomplete",
            "response.failed",
        ];
        let Ok(event) = parse(data.trim()) else {
            return;
        };
        let tag = text(event.member("type")).unwrap_or_default();
        self.failed |= ["error", "response.failed"].contains(&tag);
        let last = LAST.contains(&tag);
        let Some(response) = event
            .member("response")
            .filter(|value| matches!(value, Json::Object(_)))
        else {
            if tag == "response.failed" && self.counted.is_some() {
                self.counted = None;
                self.begun = None;
                self.poisoned = true;
            }
            return;
        };
        let model = text(response.member("model")).map(str::to_owned);
        self.model = model.or_else(|| self.model.take());
        if !last {
            return;
        }
        let Some(usage) = response
            .member("usage")
            .filter(|value| !matches!(value, Json::Null))
        else {
            return;
        };
        let Some(tokens) = in_responses(usage) else {
            self.counted = None;
            self.begun = None;
            self.poisoned = true;
            return;
        };
        let model = self.model.clone().unwrap_or_default();
        self.counted = Some(vec![(model, tokens)]);
    }

    /// One piece of an answer of Google. Each has the usage so far, and the last one a reason, also
    /// where Google does not let the question through.
    fn chunk(&mut self, data: &str) {
        let Ok(chunk) = parse(data.trim()) else {
            return;
        };
        self.failed |= matches!(chunk.member("error"), Some(Json::Object(_)));
        let model = text(chunk.member("modelVersion")).map(str::to_owned);
        self.model = model.or_else(|| self.model.take());
        let candidates = chunk.member("candidates").map_or(&[][..], Json::items);
        let reasons = candidates
            .iter()
            .map(|candidate| candidate.member("finishReason"));
        let blocked = || chunk.member("promptFeedback")?.member("blockReason");
        self.ended |= reasons.chain([blocked()]).any(|why| text(why).is_some());
        let Some(usage) = chunk
            .member("usageMetadata")
            .filter(|value| !matches!(value, Json::Null))
        else {
            return;
        };
        let Some(tokens) = in_google(usage) else {
            self.counted = None;
            self.begun = None;
            self.poisoned = true;
            return;
        };
        // What stands before a reason is not trusted before a real key has shown it.
        if self.ended {
            let model = self.model.clone().unwrap_or_default();
            self.counted = Some(vec![(model, tokens)]);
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
        if self.poisoned {
            return End::Unsaid;
        }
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

/// What was read from the cache is part of the prompt here. Of the rest nobody says whether it was
/// written to the cache, and that never costs less. What the model has thought is part of the
/// completion, and if a maker counts it beside that, the total still has it.
fn in_chat(usage: &Json<'_>) -> Option<Tokens> {
    let details = match usage.member("prompt_tokens_details") {
        None | Some(Json::Null) => None,
        Some(value @ Json::Object(_)) => Some(value),
        Some(_) => return None,
    };
    let prompt = usage.member("prompt_tokens")?.count()?;
    let read = part(details.and_then(|details| details.member("cached_tokens")))?
        .max(part(usage.member("prompt_cache_hit_tokens"))?)
        .max(part(usage.member("cached_tokens"))?);
    let completion = usage.member("completion_tokens")?.count()?;
    let beside = usage.member("total_tokens")?.count()?.checked_sub(prompt)?;
    Some(Tokens {
        input: 0,
        write: prompt.checked_sub(read)?,
        read,
        output: completion.max(beside),
        searches: 0,
        everywhere: false,
    })
    .filter(|tokens| tokens.prompt() > 0)
}

/// One that is left out or `null` is none.
pub(crate) fn part(value: Option<&Json<'_>>) -> Option<u64> {
    match value {
        None | Some(Json::Null) => Some(0),
        Some(value) => value.count(),
    }
}

/// The same for the Responses kind. If it does not say what was written to the cache, all of the rest
/// may have been.
pub(crate) fn in_responses(usage: &Json<'_>) -> Option<Tokens> {
    let details = match usage.member("input_tokens_details") {
        None | Some(Json::Null) => None,
        Some(value @ Json::Object(_)) => Some(value),
        Some(_) => return None,
    };
    let detail = |name: &str| details.and_then(|details| details.member(name));
    let prompt = usage.member("input_tokens")?.count()?;
    let read = part(detail("cached_tokens"))?;
    let rest = prompt.checked_sub(read)?;
    let write = match detail("cache_write_tokens") {
        None | Some(Json::Null) => rest,
        Some(write) => write.count()?,
    };
    let beside = usage.member("total_tokens")?.count()?.checked_sub(prompt)?;
    Some(Tokens {
        input: rest.checked_sub(write)?,
        write,
        read,
        output: usage.member("output_tokens")?.count()?.max(beside),
        searches: 0,
        everywhere: false,
    })
    .filter(|tokens| tokens.prompt() > 0)
}

/// The same for Google, which counts what the model has thought beside the answer, and leaves out a
/// number that is zero. The total has it all.
fn in_google(usage: &Json<'_>) -> Option<Tokens> {
    let more = |name: &str| part(usage.member(name));
    let of_tools = more("toolUsePromptTokenCount")?;
    let prompt = usage
        .member("promptTokenCount")?
        .count()?
        .checked_add(of_tools)?;
    let read = more("cachedContentTokenCount")?;
    let output = more("candidatesTokenCount")?.checked_add(more("thoughtsTokenCount")?)?;
    let beside = usage
        .member("totalTokenCount")?
        .count()?
        .checked_sub(prompt)?;
    Some(Tokens {
        input: 0,
        write: prompt.checked_sub(read)?,
        read,
        output: output.max(beside),
        searches: 0,
        everywhere: false,
    })
    .filter(|tokens| tokens.prompt() > 0)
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
    let cached = |name: &str| part(Some(usage.member(name)?));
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
