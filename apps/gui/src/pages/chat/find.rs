//! Looking for words in the conversation. It begins at the last place, where the reader is, and
//! goes up.

use std::ops::Range;

use piecrust_client::tool_row;
use piecrust_core::find::Words;
use piecrust_core::{Item, ItemId, Text};

use super::call::parts;
use super::model::{Chat, LONG_PROMPT};
use crate::shared::kit::{Kit, TextEdit, TextHighlight, Tx};

pub(super) const FIELD: &str = "words to find";
/// The place that the user is at.
pub(super) const HERE: &str = "found here";

/// A text of an item, in the order in which they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Part {
    /// The name of a tool, or all of anything else.
    Text,
    Input(usize),
    Output,
}

/// Where words begin: in which text, and the byte there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    item: ItemId,
    part: Part,
    start: usize,
}

#[derive(Default)]
pub(super) struct Find {
    pub(super) field: TextEdit,
    words: Option<Words>,
    at: Option<Place>,
    /// Which of the places that one is, and how many there were at the last step.
    pub(super) number: Option<usize>,
    pub(super) count: usize,
}

#[derive(Clone, Copy)]
pub(super) enum To {
    Last,
    Older,
    Newer,
}

impl Find {
    fn places(&self, chat: &Chat) -> Vec<Place> {
        let mut places = Vec::new();
        let Some(words) = &self.words else {
            return places;
        };
        let mut look = |item: ItemId, part: Part, text: &Text| {
            let found = words.find(text.as_str());
            places.extend(found.map(|found| Place {
                item,
                part,
                start: found.start,
            }));
        };
        // JSON writes these in another way than they are shown.
        let escaped = words.has(|c| matches!(c, '"' | '\\') || c.is_control());
        for (id, item) in chat.session().transcript().iter() {
            let mut texts = item.texts();
            texts
                .next()
                .into_iter()
                .for_each(|text| look(id, Part::Text, text));
            let Item::Tool(tool) = item else { continue };
            if escaped || words.are_in(tool.input.as_str()) {
                for (nth, part) in parts(&tool.name, &tool.input).iter().enumerate() {
                    look(id, Part::Input(nth), &part.text);
                }
            }
            look(id, Part::Output, &tool.output);
        }
        places
    }
}

impl Chat {
    /// Opens the field, or goes back to it.
    pub(crate) fn find(&mut self, words: Option<&str>, tx: &mut Tx) {
        let find = self.find.get_or_insert_default();
        if let Some(words) = words {
            find.field.replace_text(words);
        }
        find.field.set_selection(0, find.field.text.len());
        self.look(To::Last, tx);
        tx.focus_when_shown(FIELD, false);
    }

    /// Returns whether it was open. The conversation stays where it is.
    pub(crate) fn close_find(&mut self) -> bool {
        self.find.take().is_some()
    }

    /// Goes to a place with the words. After the first one comes the last one again.
    // ponytail: looks through the whole conversation for each step, some milliseconds for each
    // megabyte. Keep the places if a step gets slow in the longest ones.
    pub(super) fn look(&mut self, to: To, tx: &mut Tx) {
        let Some(mut find) = self.find.take() else {
            return;
        };
        find.words = Words::new(&find.field.text);
        let places = find.places(self);
        let next = match (to, find.at) {
            (To::Older, Some(at)) => places.iter().rposition(|place| *place < at),
            (To::Newer, Some(at)) => {
                let newer = places.iter().position(|place| *place > at);
                newer.or((!places.is_empty()).then_some(0))
            }
            _ => None,
        };
        find.number = next.or(places.len().checked_sub(1));
        find.count = places.len();
        find.at = find.number.and_then(|number| places.get(number).copied());
        if let Some(at) = find.at {
            self.reveal(at, tx);
        }
        self.find = Some(find);
    }

    /// Unfolds what the place is in, and brings it into sight.
    fn reveal(&mut self, at: Place, tx: &mut Tx) {
        let id = at.item;
        let folded = match self.session().transcript().get(id) {
            // A row with our word for the tool shows its name only when it is open.
            Some(Item::Tool(tool)) => {
                at.part != Part::Text || tool_row(tool.name.as_str(), &tool.input, false).is_some()
            }
            // What the model's provider answered is below the words that say what it means.
            Some(Item::Thinking(..) | Item::Problem(_)) => true,
            Some(Item::User(_)) => at.start >= LONG_PROMPT,
            _ => false,
        };
        let mut unfolds = false;
        if folded && !self.unfolded.contains_key(&id) {
            self.toggle(id);
            unfolds = true;
        }
        if let Some(fold) = self.folds(id).filter(|fold| !fold.open) {
            self.toggle_work(fold.work);
            unfolds = true;
        }
        let Some(row) = self.row_key(id) else { return };
        tx.release_stick_bottom(super::ui::TRANSCRIPT);
        // A long text has rows of its own in a box.
        let starts = self.unfolded.get(&id).and_then(|unfolded| match at.part {
            Part::Text => None,
            Part::Input(nth) => unfolded.parts.get(nth).map(|part| &part.starts),
            Part::Output => Some(&unfolded.starts),
        });
        if let Some((starts, scope)) = starts.zip(self.box_key(id, at.part)) {
            let line = starts.partition_point(|start| *start <= at.start);
            let line = line.saturating_sub(1).to_string();
            tx.scroll_center_highlight_unless_visible_in(scope, line, HERE);
        }
        // After the box, so that the conversation sees where the line ends up in it. What a fold
        // hid is brought to the middle: a mere look whether it is in sight would leave the
        // transcript holding the row at its top, and the unfolding would push the word away.
        if unfolds {
            tx.scroll_center_highlight_in(super::ui::TRANSCRIPT, row, HERE);
        } else {
            tx.scroll_center_highlight_unless_visible_in(super::ui::TRANSCRIPT, row, HERE);
        }
    }

    pub(super) fn row_key(&self, id: ItemId) -> Option<String> {
        let at = self.items.binary_search(&id).ok()?;
        Some((self.forgotten + at as u64).to_string())
    }

    /// The key of the box that a long text scrolls in.
    pub(super) fn box_key(&self, id: ItemId, part: Part) -> Option<String> {
        Some(format!("{part:?} of {}", self.row_key(id)?))
    }

    /// Where the words are in this text, and whether the user is at one of these places. `from`
    /// is where `text` begins in the whole one.
    pub(super) fn found(
        &self,
        id: ItemId,
        part: Part,
        from: usize,
        text: &str,
    ) -> Vec<(Range<usize>, bool)> {
        let Some(find) = &self.find else {
            return Vec::new();
        };
        let words = find.words.iter().flat_map(|words| words.find(text));
        let here = |start| {
            find.at
                == Some(Place {
                    item: id,
                    part,
                    start: from + start,
                })
        };
        words
            .map(|range| (range.clone(), here(range.start)))
            .collect()
    }
}

/// How they are drawn.
pub(super) fn marks(k: &Kit, found: Vec<(Range<usize>, bool)>) -> Vec<TextHighlight> {
    let mark = |(range, here)| {
        let mark = k.find_highlight(range, here);
        if here { mark.key(HERE) } else { mark }
    };
    found.into_iter().map(mark).collect()
}
