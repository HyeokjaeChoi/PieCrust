//! The MCP servers of the session.

use crossterm::event::KeyEvent;
use piecrust_client::{
    Ask, COMMAND_NOTE, Found, MISSING_TOOLS, Mcp, McpServer, NO_SERVERS, NOT_READ, SCHEMA_NOTE,
    Tone, mcp_servers,
};
use piecrust_core::{Session, Source, Text};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, theme};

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
}

/// One paragraph: what it says, how, and how many columns in.
type Line = (String, Style, u16);

fn server(shown: McpServer, lines: &mut Vec<Line>) {
    let style = match shown.tone {
        Tone::Good => theme::GOOD,
        Tone::Bad => theme::BAD,
        Tone::Plain => theme::PLAIN,
    };
    let name = format!("{} · {}", shown.name, shown.place);
    lines.push((name, theme::STRONG, 0));
    lines.push((format!("{} ({})", shown.state, shown.source), style, 2));
    lines.push((shown.how, theme::QUIET, 2));
    let missing = (!shown.missing.is_empty())
        .then(|| format!("{MISSING_TOOLS} {}", shown.missing.join(", ")));
    let trouble = shown.trouble.into_iter().chain(missing);
    lines.extend(trouble.map(|line| (format!("{} {line}", theme::QUOTE), theme::PLAIN, 2)));
    lines.extend(shown.advice.map(|advice| (advice, theme::PLAIN, 2)));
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
            server(shown, &mut lines);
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
            self.found = Some(found);
        }
    }

    /// Each server says it for itself.
    fn source(&self) -> Option<Source> {
        None
    }

    fn hints(&self) -> Vec<Key> {
        self.scroll.hint().into_iter().collect()
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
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
