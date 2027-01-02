//! The servers that run in the sandbox, the way of one of them into the user's own browser, and
//! the tabs of the browser of the panel, without pictures. That a server runs is the word of code
//! in the sandbox, and what a page says is the word of its writer.
//!
//! Code in there wrote the page that opens, and reaches it once it is open. So a warning comes
//! first, and only a key that Enter does not give agrees to it.

use crossterm::event::KeyEvent;
use piecrust_client::browser::Browser;
use piecrust_client::{Ask, Command, Found, MAX_SERVERS, OFFER_WARNING, Server, Servers, Yes};
use piecrust_core::{Session, Source, Text};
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
    names: ["브라우저", "browser"],
    key: None,
    about: "샌드박스 안에서 실행 중인 서버를 보고 내 브라우저에서 열기",
    does: Does::Open(|| Box::<Page>::default()),
};

/// Characters of a title, and of an address or of an error.
const TITLE: usize = 200;
const LINE: usize = 500;
/// Entries of a list of the shown tab.
const ENTRIES: usize = 20;

/// What a page wrote, on one line and cut short.
fn one_line(text: &Text, most: usize) -> String {
    let words = text.as_str().chars().take(most);
    words.map(|c| if c == '\n' { ' ' } else { c }).collect()
}

/// The warning, for the server on this port.
struct Confirm {
    port: u16,
    consent: Consent,
}

#[derive(Default)]
struct Page {
    list: Vec<Server>,
    hint: Option<&'static str>,
    /// The picked server.
    at: usize,
    confirm: Option<Confirm>,
    /// Why the last try failed.
    why: Option<Text>,
    browser: Browser,
    scroll: Scroll,
    /// The user turned the pages away from the picked server.
    away: bool,
}

/// One row of the list.
struct Line {
    /// The server that it belongs to.
    of: Option<usize>,
    words: String,
    /// Columns before the words.
    from: u16,
    style: Style,
}

impl Page {
    fn pick(&mut self, at: usize) -> Reply {
        let at = at.min(self.list.len().saturating_sub(1));
        Reply::redraw_if(std::mem::replace(&mut self.at, at) != at)
    }

    fn press_on_list(&mut self, key: &KeyEvent) -> Reply {
        if keys::MENTION.is(key) {
            let errors = self.browser.quoted_errors();
            return errors.map_or(Reply::Nothing, Reply::Quote);
        }
        if keys::PAGE_UP.is(key) || keys::PAGE_DOWN.is(key) {
            self.away = true;
            return self.scroll.key(key);
        }
        // The first press goes back to the picked one.
        if (keys::UP.is(key) || keys::DOWN.is(key)) && std::mem::take(&mut self.away) {
            return Reply::Redraw;
        }
        if keys::UP.is(key) {
            return self.pick(self.at.saturating_sub(1));
        }
        if keys::DOWN.is(key) {
            return self.pick(self.at + 1);
        }
        let Some(server) = self.list.get(self.at) else {
            return Reply::Nothing;
        };
        let port = server.port;
        if keys::ENTER.is(key) && server.running {
            self.why = None;
            if let Some(address) = &server.address {
                return Reply::Open(address.clone());
            }
            let consent = Consent::default();
            self.confirm = Some(Confirm { port, consent });
            Reply::Redraw
        } else if keys::WITHDRAW.is(key) && server.address.is_some() {
            self.why = None;
            Reply::Send(Command::Ask(Ask::Withdraw(port)))
        } else {
            Reply::Nothing
        }
    }

    fn lines(&self, columns: u16) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut add = |of, words: &str, from: u16, style| {
            let width = columns.saturating_sub(from);
            wrap(words, 0, width.into(), |start, end| {
                let words = words.get(start..end).unwrap_or_default().to_owned();
                lines.push(Line {
                    of,
                    words,
                    from,
                    style,
                });
            });
        };
        if self.list.is_empty() {
            let none = "샌드박스 안에서 실행 중인 서버가 없습니다. 에이전트에게 개발 서버를 켜 달라고 \
                        하세요.";
            add(None, none, 0, theme::QUIET);
        }
        for (at, server) in self.list.iter().enumerate() {
            let state = if server.running {
                "실행 중"
            } else {
                "멈춤"
            };
            let style = if at == self.at {
                theme::STRONG
            } else {
                theme::PLAIN
            };
            let name = format!("localhost:{}  {state}", server.port);
            add(Some(at), &name, 0, style);
            // All of it, for who is on another machine and copies it.
            if let Some(address) = &server.address {
                let address = Text::new(address);
                add(Some(at), address.as_str(), theme::INDENT, theme::PLAIN);
            }
        }
        let full = self.list.len() >= MAX_SERVERS;
        let full = full.then(|| format!("{MAX_SERVERS}개까지만 보입니다"));
        for note in self.hint.into_iter().chain(full.as_deref()) {
            add(None, "", 0, theme::PLAIN);
            add(None, note, 0, theme::QUIET);
        }
        self.add_tabs(&mut add);
        lines
    }

    /// The tabs, and of the shown one what was blocked and what went wrong.
    fn add_tabs(&self, add: &mut impl FnMut(Option<usize>, &str, u16, Style)) {
        if self.browser.tabs.is_empty() {
            return;
        }
        add(None, "", 0, theme::PLAIN);
        add(None, "브라우저의 탭", 0, theme::STRONG);
        for tab in &self.browser.tabs {
            let mut name = one_line(&tab.title, TITLE);
            // A row of its own, or the marks would stand under the address before it.
            if name.is_empty() {
                name.push_str("제목 없음");
            }
            if tab.of_agent {
                name.push_str(" (에이전트의 탭)");
            }
            if tab.web {
                name.push_str(" (웹 탭)");
            }
            if self.browser.shown == Some(tab.id) {
                name.push_str(" (보는 탭)");
            }
            add(None, &name, theme::INDENT, theme::PLAIN);
            let address = one_line(&tab.address, LINE);
            add(None, &address, theme::INDENT * 2, theme::QUIET);
        }
        let lists = [
            ("막은 곳", &self.browser.blocked),
            ("오류", &self.browser.errors),
        ];
        for (name, entries) in lists {
            if entries.is_empty() {
                continue;
            }
            add(None, "", 0, theme::PLAIN);
            add(None, &format!("{name} {}", entries.len()), 0, theme::STRONG);
            for entry in entries.iter().take(ENTRIES) {
                add(None, &one_line(entry, LINE), theme::INDENT, theme::PLAIN);
            }
        }
    }

    fn draw_list(&mut self, buffer: &mut Buffer, area: Rect) {
        let place = indent(area, theme::INDENT);
        // The first row stays empty, as in the other lists.
        let mut top = 1;
        if let Some(why) = &self.why {
            top = paint_wrapped(buffer, place, top, why.as_str(), theme::BAD) + 1;
        }
        let lines = self.lines(place.width);
        let height = usize::from(area.height).saturating_sub(top);
        self.scroll.fit(lines.len(), height);
        let is_picked = |line: &Line| line.of == Some(self.at);
        // The picked one is in sight, from its first row on if it does not fit, and with the last
        // one what follows the list.
        if !self.away {
            let tabs = !self.browser.tabs.is_empty();
            // With tabs below, the end of the page is for who turns to it.
            if self.at + 1 >= self.list.len() && !tabs {
                self.scroll.show(lines.len().saturating_sub(1));
            }
            if let Some(last) = lines.iter().rposition(is_picked) {
                self.scroll.show(last);
            }
            if let Some(first) = lines.iter().position(is_picked) {
                self.scroll.show(first);
            }
        }
        for (at, line) in self.scroll.shown(&lines) {
            let place = row(area, top + at);
            if is_picked(line) {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
            }
            let place = indent(place, theme::INDENT + line.from);
            paint(buffer, place, &line.words, line.style);
        }
    }
}

impl Confirm {
    fn draw(&mut self, buffer: &mut Buffer, area: Rect) {
        let place = indent(area, theme::INDENT);
        let server = format!("샌드박스 안의 서버 localhost:{}", self.port);
        let at = paint_wrapped(buffer, place, 1, "내 브라우저에서 열까요?", theme::STRONG);
        let at = paint_wrapped(buffer, place, at, &server, theme::PLAIN);
        let end = paint_wrapped(buffer, place, at + 1, OFFER_WARNING, theme::PLAIN);
        // A wide character has no room in one column.
        let whole = place.width >= 2 && end <= usize::from(area.height);
        self.consent.drawn(whole);
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "브라우저"
    }

    fn arrived(&mut self, found: Found) {
        match found {
            Found::Offered(_, Err(why)) => self.why = Some(why),
            Found::Withdrawn(_, withdrawn) => self.why = withdrawn.err(),
            _ => {}
        }
    }

    /// The same server stays picked, wherever it is now.
    fn servers(&mut self, servers: &Servers) {
        let picked = self.list.get(self.at).map(|server| server.port);
        self.list = servers.list().to_vec();
        self.hint = servers.hint();
        let same = self
            .list
            .iter()
            .position(|server| Some(server.port) == picked);
        self.at = same
            .unwrap_or(self.at)
            .min(self.list.len().saturating_sub(1));
        // The warning was about a server that is gone.
        let runs = |port| {
            let is_it = |server: &Server| server.port == port && server.running;
            self.list.iter().any(is_it)
        };
        self.confirm.take_if(|confirm| !runs(confirm.port));
    }

    fn browser(&mut self, browser: &Browser) {
        self.browser = browser.clone();
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        self.confirm.as_mut().map(|confirm| &mut confirm.consent)
    }

    fn source(&self) -> Option<Source> {
        let shows = !self.list.is_empty() || !self.browser.tabs.is_empty();
        shows.then_some(Source::Inside)
    }

    fn hints(&self) -> Vec<Key> {
        if let Some(confirm) = &self.confirm {
            let yes = keys::YES.once(confirm.consent.counts());
            return vec![yes, keys::ESCAPE.to("취소")];
        }
        // Before the keys that only move: on a narrow screen those go first.
        let errors = self.browser.quoted_errors();
        let errors = errors.map(|_| keys::MENTION.to("오류를 대화에 넣기"));
        let mut pages = Vec::new();
        if !self.browser.tabs.is_empty() {
            pages.extend([keys::PAGE_UP, keys::PAGE_DOWN]);
        }
        let Some(server) = self.list.get(self.at) else {
            return errors.into_iter().chain(pages).collect();
        };
        let mut hints = Vec::new();
        let offered = server.address.is_some();
        if server.running {
            let opens = if offered {
                "열기"
            } else {
                "내 브라우저에서 열기"
            };
            hints.push(keys::ENTER.to(opens));
        }
        if offered {
            hints.push(keys::WITHDRAW);
        }
        hints.extend(errors);
        if self.list.len() > 1 {
            hints.extend([keys::UP, keys::DOWN]);
        }
        hints.extend(pages);
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        let Some(Confirm { port, consent }) = &self.confirm else {
            return self.press_on_list(key);
        };
        if keys::ESCAPE.is(key) {
            self.confirm = None;
            return Reply::Redraw;
        }
        // Nothing else means anything here, Enter least of all.
        match consent.given() {
            Yes::Counts if keys::YES.is(key) => {
                let offer = Ask::Offer(*port);
                self.confirm = None;
                Reply::Send(Command::Ask(offer))
            }
            // One short row: it is read on the narrow screen that brought it.
            Yes::Unread if keys::YES.is(key) => Reply::Say("창을 키워야 열립니다"),
            _ => Reply::Nothing,
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let buffer = frame.buffer_mut();
        match &mut self.confirm {
            Some(confirm) => confirm.draw(buffer, area),
            None => self.draw_list(buffer, area),
        }
    }
}
