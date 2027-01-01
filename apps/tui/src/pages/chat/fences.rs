//! The fenced code blocks of an answer, and their colours. An answer is shown as it was written,
//! so only the code between the fences changes, and only its colours.

use std::cell::OnceCell;
use std::ops::Range;
use std::rc::Rc;

use piecrust_colour::{Lang, Spans, of_tag, within};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::shared::text::restyle;
use crate::shared::theme;

/// The code between two fences.
pub(super) struct Code {
    bytes: Range<usize>,
    lang: Lang,
    /// Asked for once in a frame, when the first row of it is drawn.
    colours: OnceCell<Option<Rc<Spans>>>,
}

/// The blocks of `text` that are closed and name a language. One that is still being written
/// stays plain, so that its colours never change while it grows.
pub(super) fn find(text: &str) -> Vec<Code> {
    let mut found = Vec::new();
    // The fence that is open: its character, its length, where its code begins and its language.
    let mut open: Option<(char, usize, usize, Option<Lang>)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let fence = line.trim_start();
        let Some(mark @ ('`' | '~')) = fence.chars().next() else {
            continue;
        };
        let length = fence.len() - fence.trim_start_matches(mark).len();
        if length < 3 {
            continue;
        }
        let rest = fence.trim_start_matches(mark).trim();
        match open {
            None => {
                let tag = rest.split([' ', ',', '{']).next().unwrap_or_default();
                open = Some((mark, length, at, of_tag(tag)));
            }
            Some((open_mark, open_length, code, lang))
                if mark == open_mark && length >= open_length && rest.is_empty() =>
            {
                found.extend(lang.map(|lang| Code {
                    bytes: code..start,
                    lang,
                    colours: OnceCell::new(),
                }));
                open = None;
            }
            Some(_) => {}
        }
    }
    found
}

/// Colours what a row, which shows `shown` of `text` and has been painted, has of the code.
pub(super) fn colour(
    buffer: &mut Buffer,
    area: Rect,
    text: &str,
    shown: Range<usize>,
    code: &[Code],
) {
    let first = code.partition_point(|block| block.bytes.end <= shown.start);
    let Some(block) = code
        .get(first)
        .filter(|block| block.bytes.start < shown.end)
    else {
        return;
    };
    let ask = || {
        let source = text.get(block.bytes.clone()).unwrap_or_default();
        piecrust_colour::here().get(block.lang, source)
    };
    let Some(spans) = block.colours.get_or_init(ask) else {
        return;
    };
    let from = shown.start.max(block.bytes.start);
    let start = from - block.bytes.start;
    let end = shown.end.min(block.bytes.end) - block.bytes.start;
    for (part, ink) in within(spans, start..end) {
        let part = from + part.start..from + part.end;
        restyle(buffer, area, text, shown.clone(), part, theme::code(ink));
    }
}
