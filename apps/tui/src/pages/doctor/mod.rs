//! What would stop a session on this machine, and how to mend it.

use crossterm::event::KeyEvent;
use piecrust_client::{Check, Health};
use piecrust_core::{Session, Source};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_clipped, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["진단", "doctor"],
    key: None,
    about: "세션이 열리지 않는 까닭과 고치는 법",
    does: Does::Open(|| Box::<Page>::default()),
};

#[derive(Default)]
struct Page {
    /// `None` while the machine is looked at.
    checks: Option<Vec<Check>>,
    scroll: Scroll,
}

/// What each row says, and how.
fn rows(checks: &[Check], columns: usize) -> Vec<(u16, String, Style)> {
    let mut rows = Vec::new();
    let mut wrapped = |from: u16, text: &str, style| {
        let columns = columns.saturating_sub(from.into()).max(1);
        wrap(text, 0, columns, |start, end| {
            let words = text.get(start..end).unwrap_or_default();
            rows.push((from, words.to_owned(), style));
        });
    };
    for check in checks {
        let style = match check.health {
            Health::Ok => theme::GOOD,
            Health::Warn => theme::BUSY,
            Health::Fail => theme::BAD,
        };
        let name = check.name.as_str();
        wrapped(0, &format!("[{}] {name}", check.health.words()), style);
        wrapped(2, check.said.as_str(), theme::PLAIN);
        if let Some(fix) = &check.fix {
            wrapped(4, fix.as_str(), theme::QUIET);
        }
    }
    rows
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "진단"
    }

    fn source(&self) -> Option<Source> {
        None
    }

    fn diagnoses(&self) -> bool {
        true
    }

    fn diagnosed(&mut self, checks: Vec<Check>) {
        self.checks = Some(checks);
    }

    fn hints(&self) -> Vec<Key> {
        let again = self.checks.is_some().then(|| keys::ENTER.to("다시 확인"));
        again.into_iter().chain(self.scroll.hint()).collect()
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if keys::ENTER.is(key) && self.checks.is_some() {
            self.checks = None;
            return Reply::Diagnose;
        }
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let buffer = frame.buffer_mut();
        let area = indent(area, theme::INDENT);
        let Some(checks) = &self.checks else {
            let words = "확인하는 중입니다. 몇 초 걸립니다";
            paint_clipped(buffer, row(area, 1), words, theme::BUSY);
            return;
        };
        let rows = rows(checks, area.width.into());
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        for (at, (from, words, style)) in self.scroll.shown(&rows) {
            paint(buffer, indent(row(area, at + 1), *from), words, *style);
        }
    }
}
