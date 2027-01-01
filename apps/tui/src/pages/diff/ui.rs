//! How the diff looks.

use crossterm::event::KeyEvent;
use piecrust_client::review::Review;
use piecrust_client::{Ask, Changes, DiffKind as Kind, DiffRow as Line, Found};
use piecrust_core::{Session, Source, Sourced};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::model::Diff;
use crate::shared::consent::Consent;
use crate::shared::keys::Key;
use crate::shared::menu::Overlay;
use crate::shared::text::{
    indent, paint, paint_clipped, paint_path, paint_wrapped, restyle, row, skip_columns, width,
};
use crate::shared::{Reply, keys, theme};

impl Overlay for Diff {
    fn title(&self) -> &'static str {
        "바뀐 내용"
    }

    fn asks(&self) -> Vec<Ask> {
        vec![Ask::Changes, Ask::Review(Review::Discarded)]
    }

    fn arrived(&mut self, found: Found) {
        match found {
            Found::Changes(found) => self.show(found),
            Found::Review(Ok(discarded)) => self.review.discarded = discarded,
            Found::Review(Err(why)) => self.review.problem = Some(why),
            _ => {}
        }
    }

    fn stays(&self) -> bool {
        true
    }

    fn paste(&mut self, pasted: &str) -> Reply {
        if let Some(writing) = &mut self.review.writing {
            writing.field.insert_line(pasted);
        }
        Reply::redraw_if(self.review.writing.is_some())
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        Some(&mut self.consent)
    }

    fn source(&self) -> Option<Source> {
        (!self.lines.is_empty()).then_some(Changes::SOURCE)
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        self.press(key)
    }

    fn hints(&self) -> Vec<Key> {
        if self.review.writing.is_some() {
            return vec![keys::ENTER.to("의견 저장"), keys::ESCAPE.to("그만")];
        }
        let mut hints = Vec::new();
        if !self.review.discarded.is_empty() {
            hints.push(keys::UNDO);
        }
        if self.lines.is_empty() {
            return hints;
        }
        if !self.review.comments.0.is_empty() {
            hints.extend([
                keys::PICK.to("의견 넣기"),
                keys::DELETE_LINE.to("의견 지우기"),
            ]);
        }
        hints.extend([
            keys::ENTER.to("의견"),
            keys::DISCARD.once(self.would_go().is_some() && self.consent.counts()),
            keys::TOGGLE.to("봤음"),
            keys::NEXT_FILE,
            keys::NEXT_HUNK,
            keys::PAGE_DOWN,
        ]);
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
        ) + &self.reviewed()
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        self.consent.drawn(!self.lines.is_empty());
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
                // Also on a low screen: a new file may be there that the lines do not show.
                if let Some(hiding) = changes.hiding() {
                    note(&hiding, theme::QUIET);
                }
            }
        }
        if let Some(why) = &self.review.problem {
            note(why.as_str(), theme::STRONG);
        }
        for comment in self.review.comments.0.iter().filter(|comment| comment.gone) {
            let words = format!("의견의 줄이 이제 없습니다: {}", comment.place());
            note(&words, theme::STRONG);
        }
        // The notes stay while the lines scroll.
        let below = u16::try_from(below).unwrap_or(area.height).min(area.height);
        let area = Rect {
            y: area.y + below,
            height: area.height - below,
            ..area
        };
        // What is written, or the comment on this line, below the lines.
        let here = self
            .comment_here()
            .and_then(|at| self.review.comments.0.get(at));
        let here = here.map(|comment| format!("의견 · {}", comment.note));
        let beside = self.review.writing.is_some() || here.is_some();
        let whole = area;
        let area = Rect {
            height: area.height.saturating_sub(beside.into()),
            ..area
        };
        let below = indent(row(whole, area.height.into()), theme::INDENT);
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
        let (first, last) = self.picked();
        for (at, line) in shown().enumerate() {
            let number = self.top + at;
            let file = line.file.and_then(|file| self.review.files.get(file));
            let seen = file
                .zip(line.hunk)
                .is_some_and(|(file, hunk)| self.review.seen.has(file, hunk));
            let commented =
                file.is_some_and(|file| self.commented(&file.name, line.old, line.new).is_some());
            if commented {
                paint(buffer, row(area, at), theme::PICKED, theme::ACCENT);
            }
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
            let under = (first..=last).contains(&number).then(|| row(area, at));
            if sign.is_empty() {
                // Moves only as far as it must to show its end.
                let hidden = width(text).saturating_sub(wide_columns);
                let text = skip_columns(text, self.left.min(hidden));
                if seen && line.kind == Kind::Hunk {
                    let marked = format!("✓ 봄 {text}");
                    paint_clipped(buffer, place, &marked, theme::QUIET);
                } else {
                    paint_clipped(buffer, place, text, style);
                }
                if let Some(under) = under {
                    buffer.set_style(under, theme::CURSOR);
                }
                continue;
            }
            let mut x = place.x;
            if numbered {
                let number = |at: u32| match at {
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
            let shown = skip_columns(text, self.left);
            let style = if seen { theme::QUIET } else { style };
            paint_clipped(buffer, rest(x + 1), shown, style);
            // What was seen stays quiet.
            if !seen && !line.continued {
                self.colour(buffer, rest(x + 1), line, text, text.len() - shown.len());
            }
            if let Some(under) = under {
                buffer.set_style(under, theme::CURSOR);
            }
        }
        self.wide_columns = wide_columns;
        self.columns = wide_columns.saturating_sub(gutter);
        if let Some(writing) = &self.review.writing {
            let x = paint(buffer, below, "의견 ", theme::STRONG);
            writing
                .field
                .draw_line(frame, indent(below, x - below.x), "쓰고 Enter");
        } else if let Some(here) = here {
            paint_clipped(buffer, below, &here, theme::STRONG);
        }
    }
}

impl Diff {
    /// The colours of a line of code, whose row shows `text` from the byte `from` on.
    fn colour(&self, buffer: &mut Buffer, area: Rect, line: &Line, text: &str, from: usize) {
        let after = line.kind != Kind::Removed;
        let number = if after { line.new } else { line.old };
        let spans = line.file.and_then(|file| {
            let place = (file, after, number);
            self.colours.line(&piecrust_colour::here(), place, text)
        });
        for (part, ink) in spans.unwrap_or_default() {
            restyle(buffer, area, text, from..text.len(), part, theme::code(ink));
        }
    }

    /// What the user has done with them so far.
    fn reviewed(&self) -> String {
        let mut words = String::new();
        let (seen, hunks) = self.review.seen.count(&self.review.files);
        if seen > 0 {
            words += &format!(" · 본 묶음 {seen}/{hunks}");
        }
        if !self.review.comments.0.is_empty() {
            words += &format!(" · 의견 {}개", self.review.comments.0.len());
        }
        if !self.review.discarded.is_empty() {
            words += &format!(" · 버린 것 {}개", self.review.discarded.len());
        }
        words
    }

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
