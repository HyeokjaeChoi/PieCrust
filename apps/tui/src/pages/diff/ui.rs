//! How the diff looks.

use crossterm::event::KeyEvent;
use piecrust_client::{Ask, Changes, Found};
use piecrust_core::{Session, Source, Sourced};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use unicode_segmentation::UnicodeSegmentation;

use super::model::{Diff, Kind};
use crate::shared::keys::Key;
use crate::shared::menu::Overlay;
use crate::shared::text::{
    from, indent, paint, paint_clipped, paint_path, paint_wrapped, row, width,
};
use crate::shared::{Reply, keys, theme};

impl Overlay for Diff {
    fn title(&self) -> &'static str {
        "바뀐 내용"
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Changes)
    }

    fn arrived(&mut self, found: Found) {
        let Found::Changes(found) = found else {
            return;
        };
        self.show(found);
    }

    fn source(&self) -> Option<Source> {
        (!self.lines.is_empty()).then_some(Changes::SOURCE)
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        self.press(key)
    }

    fn hints(&self) -> Vec<Key> {
        if self.lines.is_empty() {
            return Vec::new();
        }
        let mut hints = vec![keys::NEXT_FILE, keys::NEXT_HUNK, keys::PAGE_DOWN];
        if self.left > 0 {
            hints.push(keys::LEFT.to("왼쪽으로"));
        }
        if self.hidden() > self.left {
            hints.push(keys::RIGHT.to("긴 줄 보기"));
        }
        hints
    }

    /// Which file the screen starts in, and how much changed.
    fn about(&self) -> String {
        let Some(changes) = self.changes().filter(|_| !self.lines.is_empty()) else {
            return String::new();
        };
        // First, because a narrow screen cuts the end off.
        let part = if changes.cut.is_some() {
            "앞부분만 · "
        } else {
            ""
        };
        format!(
            "{part}파일 {}/{} · 추가 {}줄 · 삭제 {}줄",
            self.file().map_or(0, |at| at + 1),
            self.files.len(),
            self.added,
            self.removed
        )
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let buffer = frame.buffer_mut();
        let mut below = 0;
        let mut note = |note: &str, style| {
            below = paint_wrapped(buffer, indent(area, theme::INDENT), below, note, style);
        };
        match &self.found {
            None => note("바뀐 내용을 읽는 중입니다", theme::QUIET),
            Some(Err(why)) => note(why.as_str(), theme::PLAIN),
            Some(Ok(changes)) => {
                if let Some(cut) = &changes.cut {
                    note(cut.as_str(), theme::STRONG);
                }
                if self.lines.is_empty() {
                    note("바뀐 것이 없습니다", theme::PLAIN);
                }
                if self.lines.is_empty() || area.height >= theme::HEADER_FROM {
                    note(Changes::LEFT_OUT, theme::QUIET);
                }
            }
        }
        // The notes stay while the lines scroll.
        let below = u16::try_from(below).unwrap_or(area.height).min(area.height);
        let area = Rect {
            y: area.y + below,
            height: area.height - below,
            ..area
        };
        self.height = area.height.into();
        if self.lines.is_empty() {
            return;
        }
        let area = if self.files.len() > theme::FEW_FILES && area.width >= theme::FILES_FROM {
            self.draw_files(buffer, area);
            indent(area, theme::FILES)
        } else {
            area
        };
        let shown = || self.lines.iter().skip(self.top).take(self.height);
        // As wide as the longest number here, but still while small ones scroll by.
        let digits = shown().map(|line| line.old.max(line.new)).max();
        let digits = digits.unwrap_or(0).to_string().len().max(3);
        let numbered = area.width >= theme::NUMBERS_FROM;
        // The numbers with a space behind each, then the sign and a space.
        let gutter = if numbered { 2 * digits + 2 } else { 0 } + 2;
        let wide_columns = usize::from(indent(area, theme::INDENT).width);
        for (at, line) in shown().enumerate() {
            let place = indent(row(area, at), theme::INDENT);
            let text = self.line_text(line);
            let (sign, sign_style, style) = match line.kind {
                Kind::File => ("", theme::PLAIN, theme::STRONG),
                Kind::About => ("", theme::PLAIN, theme::QUIET),
                Kind::Hunk => ("", theme::PLAIN, theme::HUNK),
                Kind::Added => ("+", theme::ADDED, theme::PLAIN),
                Kind::Removed => ("-", theme::REMOVED, theme::PLAIN),
                Kind::Same => (" ", theme::PLAIN, theme::PLAIN),
            };
            if sign.is_empty() {
                // Moves only as far as it must to show its end.
                let hidden = width(text).saturating_sub(wide_columns);
                let text = skip_columns(text, self.left.min(hidden));
                paint_clipped(buffer, place, text, style);
                continue;
            }
            let mut x = place.x;
            if numbered {
                let number = |at: usize| match at {
                    0 => String::new(),
                    at => at.to_string(),
                };
                let numbers = format!(
                    "{:>digits$} {:>digits$} ",
                    number(line.old),
                    number(line.new)
                );
                x = paint(buffer, place, &numbers, theme::QUIET);
            }
            let rest = |x: u16| indent(place, x - place.x);
            x = paint(buffer, rest(x), sign, sign_style);
            let text = skip_columns(text, self.left);
            paint_clipped(buffer, rest(x + 1), text, style);
        }
        self.wide_columns = wide_columns;
        self.columns = wide_columns.saturating_sub(gutter);
    }
}

impl Diff {
    /// The changed files, with a mark on the one at the top of the screen.
    fn draw_files(&self, buffer: &mut Buffer, area: Rect) {
        let area = Rect {
            width: theme::FILES,
            ..area
        };
        let seen = self.file().unwrap_or(0);
        // Whole screens of files, so that the list stands still while the mark moves.
        let first = seen / self.height.max(1) * self.height;
        for (at, file) in (first..self.files.len()).take(self.height).enumerate() {
            let place = row(area, at);
            let style = if first + at == seen {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
                theme::STRONG
            } else {
                theme::PLAIN
            };
            paint_path(buffer, indent(place, theme::INDENT), self.name(file), style);
        }
    }
}

/// What is left of a text that is scrolled out by some columns.
fn skip_columns(text: &str, columns: usize) -> &str {
    let mut left = columns;
    for (at, grapheme) in text.grapheme_indices(true) {
        if left == 0 {
            return from(text, at);
        }
        left = left.saturating_sub(width(grapheme));
    }
    if left == 0 && columns == 0 { text } else { "" }
}
