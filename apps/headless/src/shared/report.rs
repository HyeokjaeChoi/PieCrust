//! What a run prints. Text in lines of its own, or with `--json` one event on each line.
//!
//! The JSON is for programs and stays: `format` in the first line changes if a field goes or
//! changes its meaning. It is not the protocol between a UI and the session process.

use std::io::{self, IsTerminal, Write};

use piecrust_core::Text;
use serde_json::{Value, json};

pub(crate) struct Report {
    json: bool,
    /// Whether stdout is a terminal.
    terminal: bool,
    /// Whether nobody reads stdout any more.
    pub(crate) closed: bool,
}

/// Safe for a terminal: no control sequence and no character that turns text around.
pub(crate) fn clean(text: &str) -> String {
    Text::new(text).as_str().to_owned()
}

impl Report {
    pub(crate) fn new(json: bool) -> Self {
        Self {
            json,
            terminal: io::stdout().is_terminal(),
            closed: false,
        }
    }

    /// With `--json`, an event of this type. Every string in it must be clean already.
    pub(crate) fn event(&mut self, kind: &str, mut event: Value) {
        if self.json {
            if let Value::Object(fields) = &mut event {
                fields.insert("type".to_owned(), json!(kind));
            }
            self.line(&event.to_string());
        }
    }

    /// Without `--json`, a sentence beside the answer.
    pub(crate) fn aside(&self, sentence: &str) {
        if !self.json {
            drop(writeln!(io::stderr(), "{}", clean(sentence)));
        }
    }

    /// Without `--json`, the answer itself. In a pipe it is as the model wrote it.
    pub(crate) fn answer(&mut self, answer: &str) {
        if self.json || answer.is_empty() {
            return;
        }
        let mut answer = if self.terminal {
            clean(answer)
        } else {
            answer.to_owned()
        };
        if !answer.ends_with('\n') {
            answer.push('\n');
        }
        self.write(&answer);
    }

    fn line(&mut self, line: &str) {
        self.write(&format!("{line}\n"));
    }

    fn write(&mut self, text: &str) {
        let mut out = io::stdout().lock();
        let written = out.write_all(text.as_bytes()).and_then(|()| out.flush());
        self.closed |= written.is_err();
    }
}
