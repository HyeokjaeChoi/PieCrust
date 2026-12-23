//! How the diff looks.

use ratatui::Frame;
use ratatui::layout::Rect;
use unicode_segmentation::UnicodeSegmentation;

use super::model::{Diff, Kind};
use crate::shared::keys::Key;
use crate::shared::text::{from, indent, paint, paint_clipped, row, width};
use crate::shared::{keys, theme};

impl Diff {
    pub(crate) fn hints() -> Vec<Key> {
        vec![
            keys::ESCAPE.to("돌아가기"),
            keys::NEXT_FILE,
            keys::PREVIOUS_FILE,
            keys::PAGE_DOWN,
            keys::RIGHT.to("긴 줄 보기"),
        ]
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame, area: Rect) {
        let buffer = frame.buffer_mut();
        // The first row tells which file the screen starts in.
        let body = Rect {
            y: area.y.saturating_add(1),
            height: area.height.saturating_sub(1),
            ..area
        };
        self.height = body.height.into();
        let Some(text) = self.text.as_ref() else {
            let note = "바뀐 내용을 불러오는 중입니다";
            paint_clipped(
                buffer,
                indent(row(body, 0), theme::INDENT),
                note,
                theme::QUIET,
            );
            return;
        };
        if self.lines.is_empty() {
            let note = "바뀐 것이 없습니다";
            paint_clipped(
                buffer,
                indent(row(body, 0), theme::INDENT),
                note,
                theme::QUIET,
            );
            return;
        }
        let file = self.file().map_or(0, |at| at + 1);
        let mut about = format!(
            "파일 {file}/{} · 추가 {}줄 · 삭제 {}줄",
            self.files.len(),
            self.added,
            self.removed
        );
        if text.dropped() > 0 {
            about += &format!(" · 너무 길어서 뒤의 {}바이트를 버렸습니다", text.dropped());
        }
        if self.left > 0 {
            about += &format!(" · 왼쪽 {}칸 가려짐", self.left);
        }
        paint_clipped(
            buffer,
            indent(row(area, 0), theme::INDENT),
            &about,
            theme::QUIET,
        );

        for (at, line) in self
            .lines
            .iter()
            .skip(self.top)
            .take(self.height)
            .enumerate()
        {
            let place = row(body, at);
            let (sign, style) = match line.kind {
                Kind::File => ("", theme::STRONG),
                Kind::About => ("", theme::QUIET),
                Kind::Hunk => ("", theme::HUNK),
                Kind::Added => ("+", theme::ADDED),
                Kind::Removed => ("-", theme::REMOVED),
                Kind::Same => ("", theme::PLAIN),
            };
            paint(buffer, place, sign, style);
            let text = skip_columns(self.line_text(line), self.left);
            paint_clipped(buffer, indent(place, theme::INDENT), text, style);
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
