//! What the sandbox of the session opens, and the switch of the web search, which opens one thing
//! more. Turning that on is the user's only yes to every search, so what goes where stands before
//! it, and only a key that Enter does not give agrees.

use std::time::{SystemTime, UNIX_EPOCH};

use crossterm::event::KeyEvent;
use piecrust_client::{Ask, Command, Environment, Found, Yes};
use piecrust_core::cost::Switch;
use piecrust_core::{Session, Source, Sourced, Text, search};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::consent::Consent;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_wrapped, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["실행 환경", "environment"],
    key: Some(keys::ENVIRONMENT),
    about: "샌드박스가 여는 곳, 웹 검색 켜기",
    does: Does::Open(|| Box::<Page>::default()),
};

/// What the user reads before the search is on.
struct Confirm {
    /// What the words on the screen are about. The yes is for this and nothing else.
    of: Switch,
    consent: Consent,
}

impl Confirm {
    fn about(of: &Switch) -> Self {
        Self {
            of: of.clone(),
            consent: Consent::default(),
        }
    }
}

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Environment>, Text>>,
    /// When that came, in seconds since 1970.
    now: u64,
    /// As last drawn. `None` if the session takes no order.
    switch: Option<Switch>,
    confirm: Option<Confirm>,
    scroll: Scroll,
}

impl Page {
    fn lines(&self, session: &Session) -> Vec<(String, Style)> {
        let environment = match &self.found {
            None => return vec![("실행 환경을 읽는 중입니다".into(), theme::QUIET)],
            Some(Err(why)) => return vec![(why.as_str().into(), theme::PLAIN)],
            Some(Ok(environment)) => environment,
        };
        let mut lines = Vec::new();
        if self.switch.is_some() {
            let state = match session.searches() {
                Some(by) if session.search_waits() => {
                    format!(
                        "웹 검색을 켜는 중: {}의 API key를 읽고 있습니다",
                        by.as_str()
                    )
                }
                Some(by) => format!("웹 검색이 켜져 있습니다 ({})", by.as_str()),
                None => "웹 검색이 꺼져 있습니다".to_owned(),
            };
            lines.extend([(state, theme::STRONG), (String::new(), theme::PLAIN)]);
        } else if let Some(missing) = search::missing(session) {
            lines.extend([(missing, theme::QUIET), (String::new(), theme::PLAIN)]);
        }
        let chosen = session.status().model.as_ref().map(|model| &model.id);
        for section in environment.sections(chosen, self.now) {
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

impl Confirm {
    fn draw(&mut self, buffer: &mut Buffer, area: Rect, about: &str) {
        let place = indent(area, theme::INDENT);
        let at = paint_wrapped(buffer, place, 1, "웹 검색을 켤까요?", theme::STRONG);
        let end = paint_wrapped(buffer, place, at + 1, about, theme::PLAIN);
        // A wide character has no room in one column.
        let whole = place.width >= 2 && end <= usize::from(area.height);
        self.consent.drawn(whole);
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
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            self.now = now.map_or(0, |now| now.as_secs());
            self.found = Some(found);
        }
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        self.confirm.as_mut().map(|confirm| &mut confirm.consent)
    }

    fn source(&self) -> Option<Source> {
        matches!(self.found, Some(Ok(_))).then_some(Environment::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        if let Some(confirm) = &self.confirm {
            let yes = keys::YES.to("켜기").once(confirm.consent.counts());
            return vec![yes, keys::ESCAPE.to("취소")];
        }
        let switch = self.switch.as_ref();
        let switch = switch.map(|switch| match switch.on {
            true => keys::ENTER.to("웹 검색 끄기"),
            false => keys::ENTER.to("웹 검색 켜기"),
        });
        switch.into_iter().chain(self.scroll.hint()).collect()
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        let Some(switch) = &self.switch else {
            return self.scroll.key(key);
        };
        let Some(confirm) = &self.confirm else {
            if !keys::ENTER.is(key) {
                return self.scroll.key(key);
            }
            if switch.on {
                return Reply::Send(Command::Order(switch.order.clone()));
            }
            self.confirm = Some(Confirm::about(switch));
            return Reply::Redraw;
        };
        if keys::ESCAPE.is(key) {
            self.confirm = None;
            return Reply::Redraw;
        }
        // Nothing else means anything here, Enter least of all.
        match confirm.consent.given() {
            Yes::Counts if keys::YES.is(key) => {
                self.confirm = None;
                Reply::Switch(switch.order.clone())
            }
            Yes::Unread if keys::YES.is(key) => Reply::Say("창을 키워야 켜집니다"),
            _ => Reply::Nothing,
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        let switch = search::switch(session);
        self.switch = switch.filter(|switch| session.takes(&switch.order));
        // Somebody else has turned it on, or the session is over.
        let asks = |switch: &&Switch| !switch.on;
        let Some(asked) = self.switch.as_ref().filter(asks) else {
            self.confirm = None;
            return self.draw_all(frame, area, session);
        };
        // Of another company the user has read nothing yet: it is asked anew.
        if self
            .confirm
            .as_ref()
            .is_some_and(|confirm| confirm.of != *asked)
        {
            self.confirm = Some(Confirm::about(asked));
        }
        match &mut self.confirm {
            Some(confirm) => confirm.draw(frame.buffer_mut(), area, &asked.about),
            None => self.draw_all(frame, area, session),
        }
    }
}

impl Page {
    fn draw_all(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        let area = indent(area, theme::INDENT);
        let lines = self.lines(session);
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
