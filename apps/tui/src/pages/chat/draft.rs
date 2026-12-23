//! The message that is being written.

use crossterm::event::KeyEvent;
use piecrust_core::Text;
use unicode_segmentation::UnicodeSegmentation;

use crate::shared::{keys, text};

/// Added by the conversion before a mark that has no letter.
const CIRCLE: char = '◌';

/// The cursor is a byte position between two characters as a person sees them.
#[derive(Default)]
pub(super) struct Draft {
    text: String,
    cursor: usize,
}

/// The draft in rows of a width.
pub(super) struct Shape {
    pub(super) rows: Vec<(usize, usize)>,
    pub(super) cursor_row: usize,
    pub(super) cursor_column: usize,
}

impl Draft {
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn replace(&mut self, text: &str) {
        self.clear();
        self.insert(text);
    }

    /// Adds a text on lines of its own at the end.
    pub(super) fn append(&mut self, text: &str) {
        self.cursor = self.text.len();
        if !self.text.is_empty() {
            self.insert("\n");
        }
        self.insert(text);
    }

    /// What is typed or pasted is shown and sent the same, so what cannot be shown becomes
    /// visible here: an escape character turns into its picture, a tab into spaces.
    ///
    /// Each character is converted by itself. The conversion of a whole text also breaks lines
    /// at its length limit, which would change a long line that was pasted.
    pub(super) fn insert(&mut self, typed: &str) {
        let typed = typed.replace("\r\n", "\n").replace('\r', "\n");
        let mut clean: String = typed
            .graphemes(true)
            .map(|grapheme| Text::new(grapheme).as_str().to_owned())
            .collect();
        // A mark alone gets a circle to stand on. Typed after a letter it stands on that: some
        // input methods send a Korean syllable as its parts.
        let on_letter = self.cursor > self.line_start();
        if on_letter && !typed.starts_with(CIRCLE) && clean.starts_with(CIRCLE) {
            clean.remove(0);
        }
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
        // A mark joins the character before it, so the cursor may now be inside of one.
        self.cursor = self
            .text
            .grapheme_indices(true)
            .map(|(at, grapheme)| at + grapheme.len())
            .find(|end| *end >= self.cursor)
            .unwrap_or_default();
    }

    /// Returns whether the key was for the draft.
    pub(super) fn key(&mut self, key: &KeyEvent) -> bool {
        let cursor = self.cursor;
        if keys::NEWLINE.is(key) {
            self.insert("\n");
        } else if let Some(c) = keys::typed(key) {
            self.insert(c.encode_utf8(&mut [0; 4]));
        } else if keys::BACKSPACE.is(key) {
            self.delete(self.left(), cursor);
        } else if keys::DELETE.is(key) {
            self.delete(cursor, self.right());
        } else if keys::DELETE_WORD.is(key) {
            self.delete(self.word_left(), cursor);
        } else if keys::DELETE_LINE.is(key) {
            self.delete(self.line_start(), cursor);
        } else if keys::DELETE_REST.is(key) {
            self.delete(cursor, self.line_end());
        } else if keys::LEFT.is(key) {
            self.cursor = self.left();
        } else if keys::RIGHT.is(key) {
            self.cursor = self.right();
        } else if keys::WORD_LEFT.is(key) {
            self.cursor = self.word_left();
        } else if keys::WORD_RIGHT.is(key) {
            self.cursor = self.word_right();
        } else if keys::HOME.is(key) {
            self.cursor = self.line_start();
        } else if keys::END.is(key) {
            self.cursor = self.line_end();
        } else {
            return false;
        }
        true
    }

    /// Moves the cursor by one row. Returns false at the first or last one.
    pub(super) fn move_row(&mut self, up: bool, width: usize) -> bool {
        let shape = self.shape(width);
        let target = if up {
            shape.cursor_row.checked_sub(1)
        } else {
            Some(shape.cursor_row + 1)
        };
        let Some((start, end)) = target.and_then(|row| shape.rows.get(row).copied()) else {
            return false;
        };
        let mut columns = 0;
        self.cursor = end;
        for (at, grapheme) in text::from(&self.text, start).grapheme_indices(true) {
            if columns >= shape.cursor_column || start + at >= end {
                self.cursor = start + at;
                break;
            }
            columns += text::width(grapheme);
        }
        true
    }

    // ponytail: breaks the whole draft again for each key and frame. A pasted text of some
    // megabytes makes typing slow; keep the rows then, as the transcript does.
    pub(super) fn shape(&self, width: usize) -> Shape {
        let mut rows = Vec::new();
        text::wrap(&self.text, 0, width, |start, end| rows.push((start, end)));
        let cursor_row = rows
            .iter()
            .rposition(|(start, _)| *start <= self.cursor)
            .unwrap_or_default();
        let (start, end) = rows.get(cursor_row).copied().unwrap_or_default();
        // Behind the space at a break the cursor stays at the end of the row.
        let before = self.text.get(start..self.cursor.min(end));
        Shape {
            cursor_column: before.map_or(0, text::width),
            cursor_row,
            rows,
        }
    }

    /// Whether the cursor is right behind a word.
    pub(super) fn ends_word(&self) -> bool {
        self.before().ends_with(|c: char| !c.is_whitespace())
    }

    fn before(&self) -> &str {
        self.text.get(..self.cursor).unwrap_or_default()
    }

    fn after(&self) -> &str {
        text::from(&self.text, self.cursor)
    }

    fn left(&self) -> usize {
        let last = self.before().graphemes(true).next_back();
        self.cursor - last.map_or(0, str::len)
    }

    fn right(&self) -> usize {
        let next = self.after().graphemes(true).next();
        self.cursor + next.map_or(0, str::len)
    }

    fn word_left(&self) -> usize {
        let word = self.before().trim_end();
        word.rfind(char::is_whitespace).map_or(0, |space| {
            space
                + text::from(word, space)
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8)
        })
    }

    fn word_right(&self) -> usize {
        let after = self.after();
        let word = after.len() - after.trim_start().len();
        let end = text::from(after, word).find(char::is_whitespace);
        self.cursor + end.map_or(after.len(), |length| word + length)
    }

    fn line_start(&self) -> usize {
        self.before().rfind('\n').map_or(0, |at| at + 1)
    }

    fn line_end(&self) -> usize {
        let after = self.after();
        self.cursor + after.find('\n').unwrap_or(after.len())
    }

    fn delete(&mut self, start: usize, end: usize) {
        self.text.replace_range(start..end, "");
        self.cursor = start;
    }
}
