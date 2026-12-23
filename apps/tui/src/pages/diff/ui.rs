//! How the diff looks.

use ratatui::Frame;
use ratatui::layout::Rect;
use unicode_segmentation::UnicodeSegmentation;

use super::model::{Diff, Kind};
use crate::shared::keys::Key;
use crate::shared::text::{from, indent, paint, paint_clipped, paint_wrapped, row, width};
use crate::shared::{keys, theme};

impl Diff {
    pub(crate) fn hints(&self) -> Vec<Key> {
        if self.lines.is_empty() {
            return vec![keys::ESCAPE.to("돌아가기")];
        }
        let mut hints = vec![keys::NEXT_FILE, keys::NEXT_HUNK, keys::PAGE_DOWN];
        if self.left > 0 {
            hints.push(keys::LEFT.to("왼쪽으로"));
        }
        if self.hidden() > self.left {
            hints.push(keys::RIGHT.to("긴 줄 보기"));
        }
        hints.push(keys::ESCAPE.to("돌아가기"));
        hints
    }

    /// Which file the screen starts in, and how much changed.
    pub(crate) fn about(&self) -> String {
        let Some(text) = self.text.as_ref().filter(|_| !self.lines.is_empty()) else {
            return String::new();
        };
        // First, because a narrow screen cuts the end off.
        let part = if text.dropped() > 0 {
            "너무 길어서 앞부분만 · "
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

    pub(crate) fn draw(&mut self, frame: &mut Frame, area: Rect) {
        self.height = area.height.into();
        let buffer = frame.buffer_mut();
        if self.lines.is_empty() {
            let notes: &[&str] = if self.text.is_some() {
                &["바뀐 것이 없습니다"]
            } else {
                &[
                    "바뀐 내용은 아직 여기서 볼 수 없습니다",
                    "지금은 대화에서 에이전트에게 git diff를 보여 달라고 하세요.",
                ]
            };
            let mut at = 1;
            for note in notes {
                at = paint_wrapped(buffer, indent(area, theme::INDENT), at, note, theme::QUIET);
            }
            return;
        }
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
