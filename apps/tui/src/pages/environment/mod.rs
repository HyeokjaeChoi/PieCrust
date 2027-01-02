//! What the sandbox of the session opens, and the switches of the web search and of the making of
//! images, each of which opens one thing more. Turning one on is the user's only yes to all that
//! goes out that way, so what goes where stands before it, and only a key that Enter does not give
//! agrees.

use std::time::{SystemTime, UNIX_EPOCH};

use crossterm::event::KeyEvent;
use piecrust_client::{Ask, Command, Environment, Found, Yes};
use piecrust_core::cost::Switch;
use piecrust_core::images::{self, Choice};
use piecrust_core::makers::Maker;
use piecrust_core::{Session, Source, Sourced, Text, search};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::consent::Consent;
use crate::shared::key_page;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_wrapped, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["실행 환경", "environment"],
    key: Some(keys::ENVIRONMENT),
    about: "샌드박스가 여는 곳, 웹 검색과 이미지 만들기 켜기",
    does: Does::Open(|| Box::<Page>::default()),
};

/// What the user reads before a switch is on.
struct Confirm {
    /// What the words on the screen are about. The yes is for this and nothing else.
    of: Asked,
    consent: Consent,
}

enum Asked {
    Search(Switch),
    /// The companies as they were offered, and the marked one.
    Images(Vec<Choice>, usize),
}

/// What the key of the images does, as last drawn.
enum Painting {
    On,
    /// The companies to ask about, and which is marked at first.
    Off(Vec<Choice>, usize),
}

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Environment>, Text>>,
    /// When that came, in seconds since 1970.
    now: u64,
    /// As last drawn. `None` if the session takes no order.
    switch: Option<Switch>,
    /// The same for the images. `None` too if nobody could make them.
    painting: Option<Painting>,
    confirm: Option<Confirm>,
    /// The maker without a key that is looked at from the question about images.
    about: Option<&'static Maker>,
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
            lines.push((state, theme::STRONG));
        } else if let Some(missing) = search::missing(session) {
            lines.push((missing, theme::QUIET));
        }
        if self.painting.is_some() {
            let name = images::NAME;
            let state = match session.images() {
                Some(by) if session.images_wait() => {
                    format!(
                        "{name}를 켜는 중: {}의 API key를 읽고 있습니다",
                        by.as_str()
                    )
                }
                Some(by) => format!("{name}가 켜져 있습니다 ({})", by.as_str()),
                None => format!("{name}가 꺼져 있습니다"),
            };
            lines.push((state, theme::STRONG));
        } else if let Some(missing) = images::missing(session) {
            lines.push((missing, theme::QUIET));
        }
        if !lines.is_empty() {
            lines.push((String::new(), theme::PLAIN));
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

/// What the key of the images does now. Nothing if the session takes no order, or if they are
/// off and no company has its key.
fn painting(session: &Session) -> Option<Painting> {
    if !session.takes(&images::off()) {
        return None;
    }
    if session.images().is_some() {
        return Some(Painting::On);
    }
    let choices = images::choices(session);
    let open = choices.iter().any(|choice| choice.has_key);
    open.then(|| Painting::Off(choices, images::first(session)))
}

impl Confirm {
    fn about(of: Asked) -> Self {
        let consent = Consent::default();
        Self { of, consent }
    }

    /// The marked company, in the question about images.
    fn marked(&self) -> Option<&Choice> {
        match &self.of {
            Asked::Search(_) => None,
            Asked::Images(choices, picked) => choices.get(*picked),
        }
    }

    fn draw(&mut self, buffer: &mut Buffer, area: Rect) {
        const NO_KEY: &str = "API key가 없어 켤 수 없습니다. Enter를 누르면 넣는 법이 나옵니다.";
        let place = indent(area, theme::INDENT);
        let title = match self.of {
            Asked::Search(_) => "웹 검색을 켤까요?".to_owned(),
            Asked::Images(..) => format!("{}를 켤까요?", images::NAME),
        };
        let mut at = paint_wrapped(buffer, place, 1, &title, theme::STRONG);
        if let Asked::Images(choices, picked) = &self.of {
            for (nth, choice) in choices.iter().enumerate() {
                // After the empty row.
                let line = row(area, at + 1 + nth);
                if nth == *picked {
                    paint(buffer, line, theme::PICKED, theme::ACCENT);
                }
                let name = choice.by.maker.name;
                let (words, style) = match choice.has_key {
                    true => (name.to_owned(), theme::PLAIN),
                    false => (format!("{name} · API key 없음"), theme::QUIET),
                };
                paint(buffer, indent(line, theme::INDENT), &words, style);
            }
            at += 1 + choices.len();
        }
        let about = match (&self.of, self.marked()) {
            (Asked::Search(switch), _) => switch.about.as_str(),
            (_, Some(choice)) if choice.has_key => choice.about.as_str(),
            _ => NO_KEY,
        };
        let end = paint_wrapped(buffer, place, at + 1, about, theme::PLAIN);
        // A wide character has no room in one column.
        let whole = place.width >= 2 && end <= usize::from(area.height);
        self.consent.drawn(whole);
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        match self.about {
            Some(_) => key_page::TITLE,
            None => "실행 환경",
        }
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
        let shows = self.about.is_none() && matches!(self.found, Some(Ok(_)));
        shows.then_some(Environment::SOURCE)
    }

    fn hints(&self) -> Vec<Key> {
        if self.about.is_some() {
            return key_page::hints(&self.scroll);
        }
        if let Some(confirm) = &self.confirm {
            let yes = match confirm.marked() {
                Some(choice) if !choice.has_key => keys::ENTER.to("API key 넣는 법"),
                _ => keys::YES.to("켜기").once(confirm.consent.counts()),
            };
            let moves = matches!(confirm.of, Asked::Images(..));
            let moves = moves.then(|| [keys::UP.to("위로"), keys::DOWN.to("아래로")]);
            let moves = moves.into_iter().flatten();
            let hints = std::iter::once(yes).chain(moves);
            return hints.chain([keys::ESCAPE.to("취소")]).collect();
        }
        let switch = self.switch.as_ref();
        let switch = switch.map(|switch| match switch.on {
            true => keys::ENTER.to("웹 검색 끄기"),
            false => keys::ENTER.to("웹 검색 켜기"),
        });
        let painting = self.painting.as_ref().map(|painting| match painting {
            Painting::On => keys::IMAGES.to("이미지 끄기"),
            Painting::Off(..) => keys::IMAGES.to("이미지 켜기"),
        });
        let switches = switch.into_iter().chain(painting);
        switches.chain(self.scroll.hint()).collect()
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if let Some(maker) = self.about {
            if keys::ESCAPE.is(key) {
                (self.about, self.scroll) = (None, Scroll::default());
                return Reply::Redraw;
            }
            return key_page::key(key, maker, &mut self.scroll);
        }
        if self.confirm.is_none() {
            return self.press(key);
        }
        if keys::ESCAPE.is(key) {
            self.confirm = None;
            return Reply::Redraw;
        }
        let Some(confirm) = &mut self.confirm else {
            return Reply::Nothing;
        };
        if let Asked::Images(choices, picked) = &mut confirm.of {
            let to = if keys::UP.is(key) {
                picked.saturating_sub(1)
            } else if keys::DOWN.is(key) {
                (*picked + 1).min(choices.len().saturating_sub(1))
            } else {
                *picked
            };
            if to != *picked {
                *picked = to;
                // Other words: they have to be read before a yes to them.
                confirm.consent.gone();
                return Reply::Redraw;
            }
        }
        let order = match (&confirm.of, confirm.marked()) {
            (Asked::Search(switch), _) => switch.order.clone(),
            (_, None) => return Reply::Nothing,
            (_, Some(choice)) if !choice.has_key => {
                if !keys::ENTER.is(key) {
                    return Reply::Nothing;
                }
                (self.about, self.scroll) = (Some(choice.by.maker), Scroll::default());
                confirm.consent.gone();
                return Reply::Redraw;
            }
            (_, Some(choice)) => choice.order(),
        };
        // Nothing else means anything here, Enter least of all.
        match confirm.consent.given() {
            Yes::Counts if keys::YES.is(key) => {
                self.confirm = None;
                Reply::Switch(order)
            }
            Yes::Unread if keys::YES.is(key) => Reply::Say("창을 키워야 켜집니다"),
            _ => Reply::Nothing,
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        let switch = search::switch(session);
        self.switch = switch.filter(|switch| session.takes(&switch.order));
        self.painting = painting(session);
        // Somebody else has turned it on, or the session is over.
        let mut moot = false;
        if let Some(confirm) = &mut self.confirm {
            match (&confirm.of, &self.switch) {
                (Asked::Images(asked, _), _) => {
                    moot = !matches!(&self.painting, Some(Painting::Off(now, _)) if now == asked);
                }
                // Of another company the user has read nothing yet: it is asked anew.
                (Asked::Search(asked), Some(now)) if !now.on => {
                    if asked != now {
                        *confirm = Confirm::about(Asked::Search(now.clone()));
                    }
                }
                (Asked::Search(_), _) => moot = true,
            }
        }
        if moot {
            (self.confirm, self.about) = (None, None);
        }
        if let Some(maker) = self.about {
            return key_page::draw(frame, area, maker, &mut self.scroll);
        }
        match &mut self.confirm {
            Some(confirm) => confirm.draw(frame.buffer_mut(), area),
            None => self.draw_all(frame, area, session),
        }
    }
}

impl Page {
    /// A key while nothing is asked. Off needs no question.
    fn press(&mut self, key: &KeyEvent) -> Reply {
        if keys::ENTER.is(key)
            && let Some(switch) = &self.switch
        {
            if switch.on {
                return Reply::Send(Command::Order(switch.order.clone()));
            }
            self.confirm = Some(Confirm::about(Asked::Search(switch.clone())));
            return Reply::Redraw;
        }
        match &self.painting {
            Some(Painting::On) if keys::IMAGES.is(key) => {
                Reply::Send(Command::Order(images::off()))
            }
            Some(Painting::Off(choices, first)) if keys::IMAGES.is(key) => {
                let asked = Asked::Images(choices.clone(), *first);
                self.confirm = Some(Confirm::about(asked));
                Reply::Redraw
            }
            _ => self.scroll.key(key),
        }
    }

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
