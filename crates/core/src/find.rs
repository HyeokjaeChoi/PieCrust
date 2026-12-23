//! Finds words in the texts of a conversation. The search over all sessions and both UIs use it,
//! so that what one of them shows the others find.

use std::ops::Range;

use crate::{Item, Text};

/// Characters of a line that [`excerpt`] keeps, and how many of them come before the words.
const EXCERPT: usize = 160;
const BEFORE: usize = 40;

/// What the user looks for. Upper and lower case are the same.
///
/// ponytail: `é` and `e` with an accent after it are different, and so is Hangul in single
/// letters, as macOS spells the names of files. Normalize both sides if anybody misses one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    lower: Vec<char>,
    /// Nothing in it has another case, so the text can be searched as it is.
    plain: Option<String>,
}

impl Words {
    /// `None` if nothing but space was typed.
    pub fn new(typed: &str) -> Option<Self> {
        let typed = typed.trim();
        let lower: Vec<char> = typed.chars().flat_map(char::to_lowercase).collect();
        let caseless = |c: char| c.to_uppercase().eq([c]) && c.to_lowercase().eq([c]);
        (!lower.is_empty()).then(|| Self {
            lower,
            plain: typed.chars().all(caseless).then(|| typed.to_owned()),
        })
    }

    /// Where the words are in `text`, in bytes. No two places overlap.
    pub fn find<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        let mut from = 0;
        std::iter::from_fn(move || {
            let found = self.next(text, from)?;
            from = found.end;
            Some(found)
        })
    }

    /// Whether one of the characters is like this.
    pub fn has(&self, like: impl Fn(char) -> bool) -> bool {
        self.lower.iter().copied().any(like)
    }

    pub fn are_in(&self, text: &str) -> bool {
        self.next(text, 0).is_some()
    }

    fn next(&self, text: &str, from: usize) -> Option<Range<usize>> {
        let rest = text.get(from..)?;
        if let Some(plain) = &self.plain {
            let start = from + rest.find(plain)?;
            return Some(start..start + plain.len());
        }
        let first = *self.lower.first()?;
        let mut starts = rest.char_indices().filter(|(_, c)| {
            // Most characters are told apart without the table of cases.
            let folded = if c.is_ascii() {
                Some(c.to_ascii_lowercase())
            } else {
                c.to_lowercase().next()
            };
            folded == Some(first)
        });
        starts.find_map(|(at, _)| {
            let length = self.length_at(rest.get(at..)?)?;
            Some(from + at..from + at + length)
        })
    }

    /// The bytes that the words take at the beginning of `text`, if they are there. A character
    /// that becomes several counts only as a whole.
    fn length_at(&self, text: &str) -> Option<usize> {
        let mut wanted = self.lower.iter();
        for (at, c) in text.char_indices() {
            if wanted.as_slice().is_empty() {
                return Some(at);
            }
            if !c.to_lowercase().all(|c| wanted.next() == Some(&c)) {
                return None;
            }
        }
        wanted.as_slice().is_empty().then_some(text.len())
    }
}

/// The line of `text` that `found` begins in, or the part of it around that place.
pub fn excerpt(text: &str, found: &Range<usize>) -> Text {
    let (before, after) = text.split_at_checked(found.start).unwrap_or(("", text));
    let before = before.rsplit('\n').next().unwrap_or("").trim_start();
    let line = after.split('\n').next().unwrap_or("");
    let cut = before.char_indices().rev().nth(BEFORE - 1);
    let (dots, before) = match cut {
        Some((at, _)) if at > 0 => ("…", before.get(at..).unwrap_or(before)),
        _ => ("", before),
    };
    let shown: String = before.chars().chain(line.chars()).take(EXCERPT).collect();
    let more = shown.len() < before.len() + line.len();
    Text::new(&format!(
        "{dots}{}{}",
        shown.trim_end(),
        if more { "…" } else { "" }
    ))
}

impl Item {
    /// Everything that it says, in the order in which it is shown.
    pub fn texts(&self) -> impl Iterator<Item = &Text> {
        let texts = match self {
            Self::User(text)
            | Self::Answer(text, _)
            | Self::Thinking(text, _)
            | Self::Dismissed(text)
            | Self::Notice(text)
            | Self::Problem(text)
            | Self::HarnessStderr(text)
            | Self::Announcement(text) => [Some(text), None, None],
            Self::Tool(tool) => [&tool.name, &tool.input, &tool.output].map(Some),
        };
        texts.into_iter().flatten()
    }
}
