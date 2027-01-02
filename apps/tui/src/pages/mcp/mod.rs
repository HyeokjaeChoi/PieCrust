//! The MCP servers of the session, and the way to sign in at one in the user's own browser.
//!
//! The server names the place to sign in. So all that speaks for or against it comes first, and
//! only a key that Enter does not give agrees to it.

use crossterm::event::KeyEvent;
use piecrust_client::{
    Ask, COMMAND_NOTE, Command, Found, MISSING_TOOLS, Mcp, McpServer, NO_SERVERS, NOT_READ,
    SCHEMA_NOTE, SIGN_OUT, SignIn, SignInCard, Tone, Yes, mcp_servers,
};
use piecrust_core::status::Status;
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
    names: ["MCP 서버", "mcp"],
    key: None,
    about: "서버의 상태와 도구",
    does: Does::Open(|| Box::<Page>::default()),
};

#[derive(Default)]
struct Page {
    found: Option<Result<Box<Mcp>, Text>>,
    scroll: Scroll,
    /// The servers where the user signs in, as last drawn.
    accounts: Vec<(String, SignIn)>,
    /// The name of the picked one.
    picked: Option<String>,
    confirm: Option<Confirm>,
    /// The page that went to the browser last. The browser may be on another machine.
    opened: Option<String>,
}

/// The card, before its page opens.
struct Confirm {
    card: SignInCard,
    consent: Consent,
}

impl Confirm {
    fn draw(&mut self, buffer: &mut Buffer, area: Rect) {
        let place = indent(area, theme::INDENT);
        let mut at = paint_wrapped(buffer, place, 1, SignInCard::QUESTION, theme::STRONG);
        let server = format!("MCP 서버 {}", self.card.server);
        at = paint_wrapped(buffer, place, at, &server, theme::PLAIN) + 1;
        for (what, says) in &self.card.lines {
            at = paint_wrapped(buffer, place, at, what, theme::QUIET);
            at = paint_wrapped(buffer, indent(place, 2), at, says, theme::PLAIN);
        }
        at += 1;
        for note in &self.card.notes {
            at = paint_wrapped(buffer, place, at, note, theme::PLAIN);
        }
        // A wide character has no room in one column.
        let whole = place.width >= 4 && at <= usize::from(area.height);
        self.consent.drawn(whole);
    }
}

/// One paragraph: what it says, how, and how many columns in.
type Line = (String, Style, u16);

fn server(shown: McpServer, picked: bool, opened: Option<&str>, lines: &mut Vec<Line>) {
    let style = match shown.tone {
        Tone::Good | Tone::Runs => theme::GOOD,
        Tone::Bad => theme::BAD,
        Tone::Plain | Tone::Off => theme::PLAIN,
    };
    let mark = if picked { theme::PICKED } else { "" };
    let name = format!("{mark}{} · {}", shown.name, shown.place);
    lines.push((name, theme::STRONG, 0));
    lines.push((format!("{} ({})", shown.state, shown.source), style, 2));
    lines.push((shown.how, theme::QUIET, 2));
    let missing = (!shown.missing.is_empty())
        .then(|| format!("{MISSING_TOOLS} {}", shown.missing.join(", ")));
    let trouble = shown.trouble.into_iter().chain(missing);
    lines.extend(trouble.map(|line| (format!("{} {line}", theme::QUOTE), theme::PLAIN, 2)));
    lines.extend(shown.advice.map(|advice| (advice, theme::PLAIN, 2)));
    if let Some(sign_in) = shown.sign_in {
        let notes = sign_in.notes.into_iter();
        lines.extend(notes.map(|note| (note, theme::PLAIN, 2)));
        let page = sign_in.card.map(|card| card.page);
        if let Some(page) = page.filter(|page| Some(&**page) == opened) {
            let words = "브라우저가 열리지 않았으면 이 컴퓨터의 브라우저에서 이 주소를 여세요:";
            lines.push((words.to_owned(), theme::PLAIN, 2));
            lines.push((Text::new(&page).as_str().to_owned(), theme::QUIET, 2));
        }
    }
    for tool in shown.tools {
        let mark = tool.mark.map(|mark| format!(" · {mark}"));
        let name = format!("{}{}", tool.name, mark.unwrap_or_default());
        lines.push((name, theme::PLAIN, 4));
        if !tool.about.is_empty() {
            lines.push((tool.about, theme::QUIET, 6));
        }
    }
    lines.extend(shown.more.map(|more| (more, theme::QUIET, 4)));
    lines.push((String::new(), theme::PLAIN, 0));
}

impl Page {
    /// What there is to do at the servers, which the hints and keys go by.
    fn read(&mut self, session: &Session) {
        let Some(Ok(mcp)) = &self.found else {
            return;
        };
        let servers = mcp_servers(mcp, session.status()).into_iter();
        let accounts = servers.filter_map(|server| Some((server.name, server.sign_in?)));
        self.accounts = accounts.collect();
        if self.account().is_none() {
            self.picked = self.accounts.first().map(|(name, _)| name.clone());
        }
    }

    fn account(&self) -> Option<&(String, SignIn)> {
        let is_picked = |(name, _): &&(String, SignIn)| self.picked.as_ref() == Some(name);
        self.accounts.iter().find(is_picked)
    }

    fn press_on_account(&mut self, key: &KeyEvent) -> Option<Reply> {
        let (name, now) = self.account()?;
        let server = Text::new(name);
        if keys::ENTER.is(key) {
            if let Some(card) = now.card.clone() {
                let consent = Consent::default();
                self.confirm = Some(Confirm { card, consent });
                return Some(Reply::Redraw);
            }
            now.begins?;
            return Some(Reply::Send(Command::Ask(Ask::McpSignIn(server))));
        }
        if keys::WITHDRAW.is(key) && now.ends {
            return Some(Reply::Send(Command::Ask(Ask::McpSignOut(server))));
        }
        if keys::NEXT_FILE.is(key) && self.accounts.len() > 1 {
            let at = self.accounts.iter().position(|(other, _)| other == name)?;
            let next = self.accounts.iter().cycle().nth(at + 1)?;
            self.picked = Some(next.0.clone());
            return Some(Reply::Redraw);
        }
        None
    }

    fn lines(&self, session: &Session) -> Vec<Line> {
        let mcp = match &self.found {
            None => return vec![("MCP 서버를 읽는 중입니다".into(), theme::QUIET, 0)],
            Some(Err(why)) => return vec![(why.as_str().into(), theme::PLAIN, 0)],
            Some(Ok(mcp)) => mcp,
        };
        let mut lines = vec![
            (format!("설정 {}", mcp.file.as_str()), theme::QUIET, 0),
            (COMMAND_NOTE.into(), theme::QUIET, 0),
            (String::new(), theme::PLAIN, 0),
        ];
        if !mcp.not_read.is_empty() {
            lines.push((NOT_READ.into(), theme::STRONG, 0));
            let found = mcp.not_read.iter();
            lines.extend(found.map(|path| (path.as_str().into(), theme::PLAIN, 2)));
            lines.push((String::new(), theme::PLAIN, 0));
        }
        let servers = mcp_servers(mcp, session.status());
        if servers.is_empty() {
            lines.push((NO_SERVERS.into(), theme::PLAIN, 0));
            lines.push((String::new(), theme::PLAIN, 0));
        }
        for shown in servers {
            let picked = shown.sign_in.is_some() && self.picked.as_ref() == Some(&shown.name);
            server(shown, picked, self.opened.as_deref(), &mut lines);
        }
        lines.push((SCHEMA_NOTE.into(), theme::QUIET, 0));
        lines
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "MCP 서버"
    }

    fn ask(&self) -> Option<Ask> {
        Some(Ask::Mcp)
    }

    fn arrived(&mut self, found: Found) {
        if let Found::Mcp(found) = found {
            // The question does not outlive what it was about.
            self.confirm.take_if(|confirm| {
                let servers = found
                    .iter()
                    .flat_map(|mcp| mcp_servers(mcp, &Status::default()));
                let mut cards = servers.filter_map(|server| server.sign_in?.card);
                !cards.any(|card| card == confirm.card)
            });
            self.found = Some(found);
        }
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        self.confirm.as_mut().map(|confirm| &mut confirm.consent)
    }

    /// Each server says it for itself.
    fn source(&self) -> Option<Source> {
        None
    }

    fn hints(&self) -> Vec<Key> {
        if let Some(confirm) = &self.confirm {
            let yes = keys::YES.once(confirm.consent.counts());
            return vec![yes, keys::ESCAPE.to("취소")];
        }
        let mut hints = Vec::new();
        if let Some((_, now)) = self.account() {
            let opens = now.card.as_ref().map(|_| "로그인 계속");
            hints.extend(opens.or(now.begins).map(|does| keys::ENTER.to(does)));
            if now.ends {
                hints.push(keys::WITHDRAW.to(SIGN_OUT));
            }
            if self.accounts.len() > 1 {
                hints.push(keys::NEXT_FILE.to("다음 서버"));
            }
        }
        hints.extend(self.scroll.hint());
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        let Some(confirm) = &self.confirm else {
            let pressed = self.press_on_account(key);
            return pressed.unwrap_or_else(|| self.scroll.key(key));
        };
        if keys::ESCAPE.is(key) {
            self.confirm = None;
            return Reply::Redraw;
        }
        // Nothing else means anything here, Enter least of all.
        match confirm.consent.given() {
            Yes::Counts if keys::YES.is(key) => {
                let page = confirm.card.page.clone();
                self.opened = Some(page.clone());
                self.confirm = None;
                Reply::Open(page)
            }
            // One short row: it is read on the narrow screen that brought it.
            Yes::Unread if keys::YES.is(key) => Reply::Say("창을 키워야 열립니다"),
            _ => Reply::Nothing,
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        self.read(session);
        if let Some(confirm) = &mut self.confirm {
            return confirm.draw(frame.buffer_mut(), area);
        }
        let area = indent(area, theme::INDENT);
        let lines = self.lines(session);
        let mut rows = Vec::new();
        for (line, style, deep) in &lines {
            let width = usize::from(area.width.saturating_sub(*deep));
            wrap(line, 0, width, |start, end| {
                rows.push((line.get(start..end).unwrap_or_default(), *style, *deep));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        for (at, (line, style, deep)) in self.scroll.shown(&rows) {
            paint(
                frame.buffer_mut(),
                indent(row(area, at + 1), *deep),
                line,
                *style,
            );
        }
    }
}
