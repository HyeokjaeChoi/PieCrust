//! Looking for words in the conversation. It begins at the last place, where the reader is, and
//! goes up.

use crossterm::event::KeyEvent;
use piecrust_core::find::Words;
use piecrust_core::{Item, ItemId, Session};

use super::layout::{Part, can_unfold};
use super::model::{Chat, Place};
use crate::shared::draft::Draft;
use crate::shared::{Reply, keys};

/// Where words begin: in which text of an item, as `Item::texts` counts them, and the byte there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Found {
    item: ItemId,
    text: usize,
    start: usize,
}

#[derive(Default)]
pub(super) struct Find {
    pub(super) field: Draft,
    pub(super) words: Option<Words>,
    at: Option<Found>,
    /// Which of the places that one is, from 1 on, and how many there were at the last key.
    number: usize,
    count: usize,
    /// It was folded before.
    unfolded: Option<ItemId>,
    /// The words are new, and the size of the screen may not be known yet.
    begins: bool,
}

enum To {
    Last,
    Older,
    Newer,
}

impl Find {
    pub(super) fn item(&self) -> Option<ItemId> {
        self.at.map(|at| at.item)
    }

    pub(super) fn paste(&mut self, pasted: &str) {
        self.field.insert_line(pasted);
        self.begins = true;
    }

    /// Beside the words.
    pub(super) fn position(&self) -> String {
        match (&self.words, self.count) {
            (None, _) => String::new(),
            (Some(_), 0) => "없습니다".to_owned(),
            (Some(_), count) => format!("{count}개 중 {}번째", self.number),
        }
    }
}

impl Chat {
    pub(crate) fn find(&mut self, words: &str) {
        self.picked = None;
        let mut find = Find {
            begins: true,
            ..Find::default()
        };
        find.field.insert_line(words);
        self.find = Some(find);
    }

    /// Returns whether it was open. The conversation stays where it is.
    pub(crate) fn close_find(&mut self) -> bool {
        self.find.take().is_some()
    }

    /// Call it when the size of the screen is known.
    pub(super) fn begin_find(&mut self, session: &Session) {
        let begins = |find: &mut Find| std::mem::take(&mut find.begins);
        if self.find.as_mut().is_some_and(begins) {
            self.look(session, &To::Last);
        }
    }

    pub(super) fn find_key(&mut self, key: &KeyEvent, session: &Session) -> Reply {
        let to = if keys::ENTER.is(key) || keys::UP.is(key) {
            To::Older
        } else if keys::DOWN.is(key) {
            To::Newer
        } else if keys::ESCAPE.is(key) {
            return Reply::redraw_if(self.close_find());
        } else {
            let Some(find) = &mut self.find else {
                return Reply::Nothing;
            };
            let before = find.field.text().to_owned();
            let used = find.field.line_key(key);
            find.begins = before != find.field.text();
            return Reply::redraw_if(used);
        };
        self.look(session, &to);
        Reply::Redraw
    }

    /// Goes to a place with the words. After the first one comes the last one again.
    // ponytail: looks through the whole conversation for each key, some milliseconds for each
    // megabyte. Keep the places if a key gets slow in the longest ones.
    fn look(&mut self, session: &Session, to: &To) {
        let Some(find) = &mut self.find else {
            return;
        };
        find.words = Words::new(find.field.text());
        let mut places = Vec::new();
        if let Some(words) = &find.words {
            for (item, found) in session.transcript().iter() {
                for (text, shown) in found.texts().enumerate() {
                    let starts = words.find(shown.as_str()).map(|range| range.start);
                    places.extend(starts.map(|start| Found { item, text, start }));
                }
            }
        }
        let next = match (to, find.at) {
            (To::Older, Some(at)) => places.iter().rposition(|place| *place < at),
            (To::Newer, Some(at)) => {
                let newer = places.iter().position(|place| *place > at);
                newer.or((!places.is_empty()).then_some(0))
            }
            _ => None,
        };
        let next = next.or(places.len().checked_sub(1));
        find.at = next.and_then(|next| places.get(next).copied());
        (find.count, find.number) = (places.len(), next.map_or(0, |next| next + 1));
        let at = find.at;
        // Whatever it has unfolded on the way is folded again.
        let keeps = |id: &ItemId| at.is_some_and(|at| at.item == *id);
        if let Some(id) = find.unfolded.take_if(|id| !keeps(id)) {
            self.shelf.toggle(id);
        }
        let Some((at, item)) = at.and_then(|at| Some((at, session.transcript().get(at.item)?)))
        else {
            return;
        };
        let part = match (item, at.text) {
            (Item::Tool(_), 0) => Part::Label,
            (Item::Tool(_), 1) => Part::Input,
            (Item::Tool(_), _) => Part::Output,
            _ => Part::Body,
        };
        if part != Part::Label && can_unfold(item) && !self.shelf.is_unfolded(at.item) {
            self.shelf.toggle(at.item);
            find.unfolded = Some(at.item);
        }
        let rows = self.shelf.rows(at.item, item);
        let row = rows
            .iter()
            .rposition(|row| row.part == part && row.start <= at.start);
        self.show_row(
            session,
            Place {
                item: at.item,
                row: row.unwrap_or_default(),
            },
        );
    }
}
