//! Measuring, breaking and painting text. Nothing here makes text safe: what comes from the
//! session process is `DisplayText` already, and the input cleans what is typed.

use std::ops::Range;
use std::time::{Duration, SystemTime};

use piecrust_core::find::Words;
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::Style;
use unicode_segmentation::UnicodeSegmentation;

use crate::shared::keys::Key;
use crate::shared::theme;

pub(crate) fn width(text: &str) -> usize {
    text.graphemes(true)
        .map(|grapheme| usize::from(grapheme.cell_width()))
        .sum()
}

/// The part of `text` that starts at a byte. Empty if there is no character boundary.
pub(crate) fn from(text: &str, start: usize) -> &str {
    text.get(start..).unwrap_or_default()
}

/// Breaks `text`, from the byte `start` on, into rows that fit `width` columns, and calls `row`
/// with the start and end of each. Breaks at a space where it can, and else between any two
/// characters. The space at a break belongs to no row.
///
/// Where a row starts depends only on the text before it, so text that grows at the end keeps
/// all its rows but those of its last line.
pub(crate) fn wrap(text: &str, start: usize, width: usize, mut row: impl FnMut(usize, usize)) {
    let width = width.max(1);
    let mut row_start = start;
    let mut used = 0;
    // The last space after a word: where it is, and the columns up to and with it.
    let mut space = None;
    let mut word_seen = false;
    for (at, grapheme) in from(text, start).grapheme_indices(true) {
        let at = start + at;
        if grapheme == "\n" {
            row(row_start, at);
            (row_start, used, space, word_seen) = (at + 1, 0, None, false);
            continue;
        }
        let columns = usize::from(grapheme.cell_width());
        if grapheme == " " && used >= width && word_seen {
            row(row_start, at);
            (row_start, used, space, word_seen) = (at + 1, 0, None, false);
            continue;
        }
        while used > 0 && used + columns > width {
            if let Some((end, columns_with_it)) = space.take() {
                row(row_start, end);
                row_start = end + 1;
                used -= columns_with_it;
            } else {
                row(row_start, at);
                row_start = at;
                used = 0;
                word_seen = false;
            }
        }
        used += columns;
        if grapheme != " " {
            word_seen = true;
        } else if word_seen {
            space = Some((at, used));
        }
    }
    row(row_start, text.len());
}

/// In the cell behind a wide character. A space there would equal the space of the next frame,
/// and ratatui would not send it: its releases up to 0.30.2 forget that the terminal blanks
/// what is left of a wide character, in the colours of what is written over the other half
/// (ratatui #2804 and #2968). No visible cell holds this, so the next one always differs.
const COVERED: &str = "";

/// Paints one row and returns the column after it. What does not fit is left out.
///
/// All text goes through here. ratatui's own widgets would not mark the covered cells.
pub(crate) fn paint(buffer: &mut Buffer, area: Rect, text: &str, style: Style) -> u16 {
    if area.is_empty() || !buffer.area.contains(area.as_position()) {
        return area.x;
    }
    // The first cell may be the second half of a wide character, which then goes as a whole.
    if buffer[(area.x, area.y)].symbol() == COVERED {
        buffer[(area.x - 1, area.y)].set_symbol(" ");
    }
    let (end, _) = buffer.set_stringn(area.x, area.y, text, area.width.into(), style);
    let mut x = area.x;
    while x < end {
        let next = x + buffer[(x, area.y)].symbol().cell_width().max(1);
        for covered in x + 1..next.min(end) {
            buffer[(covered, area.y)].set_symbol(COVERED);
        }
        x = next;
    }
    if let Some(after) = buffer.cell_mut((end, area.y))
        && after.symbol() == COVERED
    {
        after.set_symbol(" ");
    }
    end
}

/// Like [`paint`], with an ellipsis if something was left out.
pub(crate) fn paint_clipped(buffer: &mut Buffer, area: Rect, text: &str, style: Style) -> u16 {
    if area.is_empty() {
        return area.x;
    }
    let end = paint(buffer, area, text, style);
    if usize::from(end.saturating_sub(area.x)) + 2 <= usize::from(area.width)
        || width(text) <= area.width.into()
    {
        return end;
    }
    let last = Rect {
        x: area.right() - 1,
        width: 1,
        ..area
    };
    paint(buffer, last, theme::ELLIPSIS, style)
}

/// Paints a short text at the right end and returns what is left of the area before it.
pub(crate) fn paint_right(buffer: &mut Buffer, area: Rect, text: &str) -> Rect {
    let columns = u16::try_from(width(text)).unwrap_or(u16::MAX);
    let left = area.width.saturating_sub(columns);
    paint(buffer, indent(area, left), text, theme::QUIET);
    Rect {
        width: left.saturating_sub(u16::from(columns > 0)),
        ..area
    }
}

/// Marks the words in a row that shows the part `shown` of `text`, which has been painted.
pub(crate) fn mark(
    buffer: &mut Buffer,
    area: Rect,
    text: &str,
    shown: Range<usize>,
    words: &Words,
) {
    // Words are on one line, and may have been broken between two rows.
    let before = text.get(..shown.start).unwrap_or_default();
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    let line = from(text, start).split('\n').next().unwrap_or_default();
    for found in words.find(line) {
        let found = start + found.start..start + found.end;
        restyle(buffer, area, text, shown.clone(), found, theme::FOUND);
    }
}

/// Gives the bytes `part` of `text` a style, in a row that shows `shown` of it and has been
/// painted.
pub(crate) fn restyle(
    buffer: &mut Buffer,
    area: Rect,
    text: &str,
    shown: Range<usize>,
    part: Range<usize>,
    style: Style,
) {
    let columns = |end| {
        let columns = width(text.get(shown.start..end).unwrap_or_default());
        u16::try_from(columns).unwrap_or(u16::MAX)
    };
    let (first, end) = (part.start.max(shown.start), part.end.min(shown.end));
    if first < end && text.get(first..end).is_some() {
        let place = indent(area, columns(first));
        let width = place.width.min(columns(end).saturating_sub(columns(first)));
        buffer.set_style(Rect { width, ..place }, style);
    }
}

/// Paints a text over as many rows as it takes, from the row `at` on. Returns the row after it.
pub(crate) fn paint_wrapped(
    buffer: &mut Buffer,
    area: Rect,
    mut at: usize,
    text: &str,
    style: Style,
) -> usize {
    wrap(text, 0, area.width.into(), |start, end| {
        let words = text.get(start..end).unwrap_or_default();
        paint(buffer, row(area, at), words, style);
        at += 1;
    });
    at
}

/// Paints a path. If it does not fit, its beginning is left out: the end names the folder.
pub(crate) fn paint_path(buffer: &mut Buffer, area: Rect, path: &str, style: Style) -> u16 {
    let mut left = usize::from(area.width);
    if width(path) <= left {
        return paint(buffer, area, path, style);
    }
    left = left.saturating_sub(width(theme::ELLIPSIS));
    let mut start = path.len();
    for (at, grapheme) in path.grapheme_indices(true).rev() {
        let columns = width(grapheme);
        if columns > left {
            break;
        }
        left -= columns;
        start = at;
    }
    let end = format!("{}{}", theme::ELLIPSIS, from(path, start));
    paint(buffer, area, &end, style)
}

/// A line across the whole area.
pub(crate) fn paint_rule(buffer: &mut Buffer, area: Rect) {
    // Not one string: a terminal may count the sign as two columns.
    for x in area.left()..area.right() {
        let cell = Rect {
            x,
            width: 1,
            ..area
        };
        paint(buffer, cell, theme::RULE, theme::QUIET);
    }
}

/// Paints as many hints as fit, the first ones first. Returns the column for the next.
pub(crate) fn paint_hints(buffer: &mut Buffer, area: Rect, hints: &[Key]) -> u16 {
    let mut x = area.x;
    for hint in hints.iter().map(|hint| hint.now()) {
        if hint.label.is_empty() {
            continue;
        }
        let columns = width(hint.label) + 1 + width(hint.meaning);
        let left = area.right().saturating_sub(x);
        if columns > left.into() {
            break;
        }
        let rest = |x| Rect {
            x,
            width: area.right().saturating_sub(x),
            ..area
        };
        let style = if hint.waits {
            theme::QUIET
        } else {
            theme::ACCENT
        };
        x = paint(buffer, rest(x), hint.label, style) + 1;
        x = paint(buffer, rest(x), hint.meaning, theme::QUIET) + theme::HINT_GAP;
    }
    x
}

/// One row of an area, counted from its top. Empty below its end.
pub(crate) fn row(area: Rect, at: usize) -> Rect {
    let at = u16::try_from(at).unwrap_or(u16::MAX);
    Rect {
        y: area.y.saturating_add(at),
        height: u16::from(at < area.height),
        ..area
    }
}

/// The area without its first columns.
pub(crate) fn indent(area: Rect, columns: u16) -> Rect {
    let columns = columns.min(area.width);
    Rect {
        x: area.x + columns,
        width: area.width - columns,
        ..area
    }
}

/// What is left of a text that is scrolled out by some columns.
pub(crate) fn skip_columns(text: &str, columns: usize) -> &str {
    let mut left = columns;
    for (at, grapheme) in text.grapheme_indices(true) {
        if left == 0 {
            return from(text, at);
        }
        left = left.saturating_sub(width(grapheme));
    }
    if left == 0 && columns == 0 { text } else { "" }
}

/// How long ago a time in seconds since 1970 was.
pub(crate) fn age(now: Option<SystemTime>, last_used: u64) -> String {
    let now = now.and_then(|now| now.duration_since(SystemTime::UNIX_EPOCH).ok());
    let age = now.unwrap_or(Duration::ZERO).as_secs();
    let minutes = age.saturating_sub(last_used) / 60;
    match minutes {
        0 => "방금".into(),
        1..60 => format!("{minutes}분 전"),
        60..1440 => format!("{}시간 전", minutes / 60),
        _ => format!("{}일 전", minutes / 1440),
    }
}
