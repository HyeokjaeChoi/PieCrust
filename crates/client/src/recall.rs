//! Earlier prompts of a session, back into the input of a UI.

use piecrust_core::{Item, ItemId, Session};

/// Where the user is among the earlier prompts.
#[derive(Debug, Default)]
pub struct Recall {
    /// The prompt that is in the input, and what was written there before.
    at: Option<(ItemId, String)>,
}

impl Recall {
    /// Whether an earlier prompt is in the input.
    pub fn goes_on(&self) -> bool {
        self.at.is_some()
    }

    /// The input is another one now.
    pub fn end(&mut self) {
        self.at = None;
    }

    /// What goes into the input in place of `written`: the prompt before or after the recalled
    /// one. After the last one comes what was being written. `None` if there is no such one.
    // ponytail: takes the prompts from the transcript, so they are there after coming back to a
    // session. A line of more than 4,096 characters returns broken in pieces, as it is shown.
    pub fn step(&mut self, session: &Session, written: &str, older: bool) -> Option<String> {
        let at = self.at.as_ref().map(|(id, _)| *id);
        let mut prompts = session
            .transcript()
            .iter()
            .filter_map(|(id, item)| match item {
                Item::User(text) => Some((id, text)),
                _ => None,
            });
        let next = if older {
            prompts.rfind(|(id, _)| at.is_none_or(|at| *id < at))
        } else {
            prompts.find(|(id, _)| at.is_some_and(|at| *id > at))
        };
        if older && next.is_none() {
            return None;
        }
        let before = self.at.take().map(|(_, before)| before);
        match next {
            Some((id, text)) => {
                self.at = Some((id, before.unwrap_or_else(|| written.to_owned())));
                Some(text.as_str().to_owned())
            }
            None => before,
        }
    }
}
