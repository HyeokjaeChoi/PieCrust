//! What a folder would bring as a plugin, for the user to read to its end before turning it on.

use std::time::Duration;

use crossterm::event::KeyEvent;
use piecrust_client::{Command, Installing, Looks, Paragraph, Yes};
use piecrust_core::Text;
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::shared::keys::Key;
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

const UNREAD: &str = "끝까지 읽어야 켤 수 있습니다. PgDn으로 넘기세요";

#[derive(Default)]
pub(super) struct Reading {
    pub(super) installing: Installing,
    scroll: Scroll,
    /// The file that Space opens.
    picked: Option<Text>,
    /// The mark has moved, so the next frame goes to it.
    follows: bool,
    /// The mark was on the screen when last drawn.
    marked: bool,
    /// Whether the last draw showed the end, and how many error rows sat above it.
    at_end: bool,
    above: usize,
}

impl Reading {
    /// Reads this folder, from its first line on.
    pub(super) fn of(path: &str) -> (Self, Reply) {
        let mut reading = Self::default();
        let ask = reading.installing.look(path);
        (reading, Reply::Send(Command::Ask(ask)))
    }

    fn files(&self) -> impl Iterator<Item = &Text> {
        let paragraphs = self.installing.paragraphs().iter();
        paragraphs.filter_map(|it| it.path.as_ref())
    }

    pub(super) fn hints(&self) -> Vec<Key> {
        let mut hints = Vec::new();
        if let Some(offer) = self.installing.offer() {
            hints.push(keys::TURN_ON.to(offer));
        }
        hints.push(keys::ESCAPE.to("그만두기"));
        if self.files().next().is_some() {
            hints.push(keys::NEXT_FILE);
        }
        if self.picked.is_some() {
            hints.push(keys::TOGGLE.to("내용 보기"));
        }
        let more = self.scroll.hint();
        hints.extend(more.map(|_| keys::PAGE_DOWN));
        hints
    }

    pub(super) fn key(&mut self, key: &KeyEvent, now: Duration) -> Reply {
        if keys::TURN_ON.is(key) {
            if self.installing.offer().is_none() {
                return Reply::Nothing;
            }
            return match self.installing.yes(now) {
                Yes::Unread => Reply::Say(UNREAD),
                _ => match self.installing.install(now) {
                    Some(ask) => Reply::Send(Command::Ask(ask)),
                    None => Reply::Nothing,
                },
            };
        }
        if keys::NEXT_FILE.is(key) || keys::PREVIOUS_FILE.is(key) {
            let files: Vec<&Text> = self.files().collect();
            let at = files
                .iter()
                .position(|it| Some(*it) == self.picked.as_ref());
            let next = match at {
                None => 0,
                Some(at) if keys::NEXT_FILE.is(key) => (at + 1).min(files.len() - 1),
                Some(at) => at.saturating_sub(1),
            };
            let next = files.get(next).map(|it| (*it).clone());
            (self.picked, self.follows) = (next, true);
            return Reply::Redraw;
        }
        if keys::TOGGLE.is(key)
            && let Some(path) = self.picked.clone()
        {
            // Not one that was scrolled away: the next frame brings it back.
            if !self.marked {
                self.follows = true;
                return Reply::Redraw;
            }
            return match self.installing.open(&path) {
                Some(ask) => Reply::Send(Command::Ask(ask)),
                None => Reply::Redraw,
            };
        }
        self.scroll.key(key)
    }

    // ponytail: breaks all of it into rows again for each frame, at most a megabyte of text to
    // read. Keep the rows by width if that is ever felt.
    pub(super) fn draw(&mut self, frame: &mut Frame, area: Rect, now: Duration) {
        let width = usize::from(area.width);
        let mut above = 0;
        if self.installing.waits() {
            paint(
                frame.buffer_mut(),
                row(area, 1),
                "폴더를 읽는 중입니다",
                theme::QUIET,
            );
        }
        // What became of the last key stays above the text, wherever that is scrolled to.
        if let Some(why) = self.installing.problem() {
            wrap(why, 0, width, |start, end| {
                let words = why.get(start..end).unwrap_or_default();
                paint(frame.buffer_mut(), row(area, above), words, theme::BAD);
                above += 1;
            });
        }
        let mut rows: Vec<(&Paragraph, &str, bool)> = Vec::new();
        for paragraph in self.installing.paragraphs() {
            let (_, deep) = look(paragraph.looks);
            let width = usize::from(area.width.saturating_sub(deep));
            let mut first = true;
            wrap(&paragraph.words, 0, width, |start, end| {
                let words = paragraph.words.get(start..end).unwrap_or_default();
                rows.push((paragraph, words, first));
                first = false;
            });
        }
        // The first row stays empty, as in the other lists.
        let top = above + 1;
        let height = usize::from(area.height).saturating_sub(top);
        self.scroll.fit(rows.len(), height);
        if self.at_end && above > self.above && !rows.is_empty() {
            self.scroll.show(rows.len() - 1);
        }
        self.above = above;
        if std::mem::take(&mut self.follows) && self.picked.is_some() {
            let is = |(it, ..): &(&Paragraph, &str, bool)| it.path == self.picked;
            if let Some(at) = rows.iter().position(is) {
                self.scroll.show(at);
            }
        }
        self.marked = false;
        let mut last = None;
        for (at, (paragraph, words, first)) in self.scroll.shown(&rows) {
            let (style, deep) = look(paragraph.looks);
            let place = row(area, at + top);
            let buffer = frame.buffer_mut();
            if paragraph.looks == Looks::Code {
                // The words of the plugin stand behind a line, so that they cannot look like ours.
                let before = indent(place, deep - theme::INDENT);
                paint(buffer, before, theme::QUOTE, theme::QUIET);
            }
            if *first && paragraph.path.is_some() && paragraph.path == self.picked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
                self.marked = true;
            }
            paint(buffer, indent(place, deep), words, style);
            last = Some(at);
        }
        let end = last.is_some() && self.scroll.hint().is_none();
        self.at_end = end;
        self.installing.on_screen(now, end);
    }
}

/// The style, and how many columns in.
fn look(looks: Looks) -> (ratatui::style::Style, u16) {
    match looks {
        Looks::Title => (theme::STRONG, 0),
        Looks::Plain | Looks::File => (theme::PLAIN, 2),
        Looks::Quiet => (theme::QUIET, 2),
        Looks::Code => (theme::PLAIN, 6),
        Looks::Bad => (theme::BAD, 2),
        Looks::Warning => (theme::BUSY, 0),
    }
}
