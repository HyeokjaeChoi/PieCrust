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
    pub(crate) terminal: bool,
    /// Whether nobody reads stdout any more.
    pub(crate) closed: bool,
    /// Every line beside the answer, and every event, for the tests.
    #[cfg(test)]
    pub(crate) said: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
}

/// Safe for a terminal: no control sequence and no character that turns text around.
pub(crate) fn clean(text: &str) -> String {
    Text::new(text).as_str().to_owned()
}

/// Puts a text that may be long into an event: as much as [`clean`] keeps, and in `dropped` how
/// many bytes it left out.
pub(crate) fn long(event: &mut Value, key: &str, text: &str) {
    let shown = Text::new(text);
    event[key] = json!(shown.as_str());
    if shown.dropped() > 0 {
        event["dropped"] = json!(shown.dropped());
    }
}

impl Report {
    pub(crate) fn new(json: bool) -> Self {
        Self {
            json,
            terminal: io::stdout().is_terminal(),
            closed: false,
            #[cfg(test)]
            said: std::rc::Rc::default(),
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
    pub(crate) fn aside(&mut self, sentence: &str) {
        if !self.json {
            let sentence = clean(sentence);
            #[cfg(test)]
            self.said.borrow_mut().push(sentence.clone());
            drop(writeln!(io::stderr(), "{sentence}"));
        }
    }

    /// Without `--json`, the answer itself. In a pipe it is as the model wrote it.
    pub(crate) fn answer(&mut self, answer: &str) {
        if self.json || answer.is_empty() {
            return;
        }
        let (mut answer, cut) = if self.terminal {
            let shown = Text::new(answer);
            (shown.as_str().to_owned(), shown.dropped())
        } else {
            (answer.to_owned(), 0)
        };
        if !answer.ends_with('\n') {
            answer.push('\n');
        }
        self.write(&answer);
        if cut > 0 {
            self.aside(&format!(
                "답이 길어 끝의 {cut}바이트는 보이지 않았습니다. 모두 보려면 파이프나 파일로 \
                 받으세요."
            ));
        }
    }

    fn line(&mut self, line: &str) {
        #[cfg(test)]
        self.said.borrow_mut().push(line.to_owned());
        self.write(&format!("{line}\n"));
    }

    fn write(&mut self, text: &str) {
        let mut out = io::stdout().lock();
        let written = out.write_all(text.as_bytes()).and_then(|()| out.flush());
        self.closed |= written.is_err();
    }
}
