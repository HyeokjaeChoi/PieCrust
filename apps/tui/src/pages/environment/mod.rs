//! What the sandbox of the session opens.

use crossterm::event::KeyEvent;
use piecrust_client::{Ask, Environment, Found};
use piecrust_core::{Session, Source, Sourced, Text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["실행 환경", "environment"],
    key: Some(keys::ENVIRONMENT),
    about: "샌드박스가 여는 곳",
    does: Does::Open(|| Box::<Page>::default()),
};

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Environment>, Text>>,
    scroll: Scroll,
}

impl Page {
    fn lines(&self, chosen: Option<&Text>) -> Vec<(String, Style)> {
        let environment = match &self.found {
            None => return vec![("실행 환경을 읽는 중입니다".into(), theme::QUIET)],
            Some(Err(why)) => return vec![(why.as_str().into(), theme::PLAIN)],
            Some(Ok(environment)) => environment,
        };
        let mut lines = Vec::new();
        for section in environment.sections(chosen) {
            lines.push((section.title.into(), theme::STRONG));
            if section.lines.is_empty() {
                lines.push(("없음".into(), theme::PLAIN));
            }
            let shown = section.lines.into_iter();
            lines.extend(shown.map(|line| (line, theme::PLAIN)));
            lines.push((section.note.into(), theme::QUIET));
            lines.push((String::new(), theme::PLAIN));
        }
        lines
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "실행 환경"
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Environment)
    }

    fn arrived(&mut self, found: Found) {
        if let Found::Environment(found) = found {
            self.found = Some(found);
        }
    }

    fn source(&self) -> Option<Source> {
        matches!(self.found, Some(Ok(_))).then_some(Environment::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        self.scroll.hint().into_iter().collect()
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        let area = indent(area, theme::INDENT);
        let chosen = session.status().model.as_ref().map(|model| &model.id);
        let lines = self.lines(chosen);
        let mut rows = Vec::new();
        for (line, style) in &lines {
            wrap(line, 0, area.width.into(), |start, end| {
                rows.push((line.get(start..end).unwrap_or_default(), *style));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        for (at, (line, style)) in self.scroll.shown(&rows) {
            paint(frame.buffer_mut(), row(area, at + 1), line, *style);
        }
    }
}
