//! The terminal of the session: a shell of the user in a sandbox. `piecrust_client::terminal`
//! keeps its state and knows the bytes of each key.
//!
//! What it shows is what programs inside wrote. It starts behind the columns that are PieCrust's,
//! stays in its place whatever the screen says, and the warning above it is always there.

use std::mem;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use piecrust_client::terminal::{
    self, BOLD, COLORS, DIM, Held, INVERSE, ITALIC, MAX_COLUMNS, MAX_ROWS, Run, Screen, Shell,
    Terminal, TerminalAsk, UNDERLINE,
};
use piecrust_client::{Ask, Command, Found};
use piecrust_core::{Session, Source, Sourced};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::text::{indent, paint, paint_wrapped, row};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["터미널", "terminal"],
    key: None,
    about: "샌드박스 안의 셸",
    does: Does::Open(|| Box::<Page>::default()),
};

pub(crate) const CLOSE: Entry = Entry {
    names: ["터미널끄기", "close-terminal"],
    key: None,
    about: "터미널의 셸과 그 안의 것 끝내기",
    does: Does::Send(|| Command::Ask(Ask::Terminal(TerminalAsk::Close))),
};

#[derive(Default)]
struct Page {
    terminal: Terminal,
    /// Rows of the grid as last drawn.
    rows: u16,
    /// For the session process, until the app takes them.
    wanted: Vec<Ask>,
}

impl Page {
    /// What a frame depends on. The version stands for all of the screen.
    fn seen(&self) -> (String, Option<(u64, u16)>) {
        let screen = self.terminal.screen();
        let screen = screen.map(|screen| (screen.version, screen.back));
        (format!("{:?}", self.terminal.shell()), screen)
    }

    /// Why the last keys did not go in, if they did not.
    fn said(&self) -> Reply {
        self.terminal.note().map_or(Reply::Nothing, Reply::Say)
    }
}

/// Sends the shell what it gets for this key, if it has bytes for it.
fn press(terminal: &mut Terminal, key: &KeyEvent) -> Vec<Ask> {
    let mut sign = [0; 4];
    let held = Held {
        shift: key.modifiers.contains(KeyModifiers::SHIFT) || key.code == KeyCode::BackTab,
        alt: key.modifiers.contains(KeyModifiers::ALT),
        ctrl: key.modifiers.contains(KeyModifiers::CONTROL),
    };
    let key = match key.code {
        KeyCode::Char(c) => terminal::Key::Text(c.encode_utf8(&mut sign)),
        KeyCode::Enter => terminal::Key::Enter,
        KeyCode::Tab | KeyCode::BackTab => terminal::Key::Tab,
        KeyCode::Esc => terminal::Key::Escape,
        KeyCode::Backspace => terminal::Key::Backspace,
        KeyCode::Delete => terminal::Key::Delete,
        KeyCode::Insert => terminal::Key::Insert,
        KeyCode::Up => terminal::Key::Up,
        KeyCode::Down => terminal::Key::Down,
        KeyCode::Right => terminal::Key::Right,
        KeyCode::Left => terminal::Key::Left,
        KeyCode::Home => terminal::Key::Home,
        KeyCode::End => terminal::Key::End,
        KeyCode::PageUp => terminal::Key::PageUp,
        KeyCode::PageDown => terminal::Key::PageDown,
        KeyCode::F(number) => terminal::Key::Function(number),
        _ => return Vec::new(),
    };
    terminal.press(key, held)
}

/// In the sixteen colours of the terminal, and no other.
fn style_of(run: &Run) -> Style {
    let colour = |number| match number {
        1..=COLORS => Color::Indexed(number - 1),
        _ => Color::Reset,
    };
    let all = [
        (BOLD, Modifier::BOLD),
        (DIM, Modifier::DIM),
        (ITALIC, Modifier::ITALIC),
        (UNDERLINE, Modifier::UNDERLINED),
        (INVERSE, Modifier::REVERSED),
    ];
    let plain = Style::new().fg(colour(run.ink)).bg(colour(run.paper));
    let on = all.iter().filter(|(bit, _)| run.style & bit != 0);
    on.fold(plain, |style, (_, adds)| style.add_modifier(*adds))
}

/// Each sign by itself into its own cells. So one that the real terminal counts otherwise moves
/// none of the others, and nothing is painted outside the grid, whatever the screen says.
fn paint_screen(buffer: &mut Buffer, grid: Rect, from: usize, rows: &[Vec<Run>]) {
    let shown = rows.iter().enumerate().take(grid.height.into()).skip(from);
    for (at, runs) in shown {
        let mut rest = row(grid, at);
        let signs = runs.iter().flat_map(|run| {
            let signs = run.text.as_str().chars();
            signs.map(move |sign| (sign, run))
        });
        for (sign, run) in signs {
            let columns = 1 + u16::from(run.wide);
            if rest.width < columns {
                break;
            }
            let cells = Rect {
                width: columns,
                ..rest
            };
            let style = style_of(run);
            // Also the cells that the sign leaves empty.
            buffer.set_style(cells, style);
            paint(buffer, cells, sign.encode_utf8(&mut [0; 4]), style);
            rest = indent(rest, columns);
        }
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "터미널"
    }

    fn takes_all(&self) -> bool {
        self.terminal.shell() == Shell::Runs
    }

    fn wants(&mut self) -> Vec<Ask> {
        mem::take(&mut self.wanted)
    }

    fn answered(&mut self, ask: &Ask, found: Found) -> bool {
        let before = self.seen();
        let asks = self.terminal.arrived(ask, found);
        self.wanted.extend(asks);
        before != self.seen()
    }

    fn anew(&mut self) {
        *self = Self::default();
    }

    fn paste(&mut self, pasted: &str) -> Reply {
        // Without a shell the last note would be said again.
        if !self.takes_all() {
            return Reply::Nothing;
        }
        let asks = self.terminal.paste(pasted);
        self.wanted.extend(asks);
        self.said()
    }

    fn source(&self) -> Option<Source> {
        Some(Screen::SOURCE)
    }

    fn about(&self) -> String {
        match self.terminal.shell() {
            Shell::Opens => "여는 중".to_owned(),
            Shell::Runs => match self.terminal.screen().map_or(0, |screen| screen.back) {
                0 => String::new(),
                back => format!("{back}줄 위"),
            },
            Shell::Ended(status) => format!("끝남 · {status}"),
            Shell::Failed(_) => String::new(),
        }
    }

    fn hints(&self) -> Vec<Key> {
        match self.terminal.shell() {
            Shell::Opens => Vec::new(),
            Shell::Runs => vec![keys::LEAVE_TERMINAL, keys::SCROLL_BACK],
            Shell::Ended(_) | Shell::Failed(_) => vec![keys::ENTER.to("다시 열기")],
        }
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if keys::LEAVE_TERMINAL.is(key) {
            return Reply::Leave;
        }
        let up = keys::SCROLL_BACK.is(key);
        if up || keys::SCROLL_ON.is(key) {
            let page = i32::from(self.rows.saturating_sub(1).max(1));
            let asks = self.terminal.scroll(if up { page } else { -page });
            self.wanted.extend(asks);
            return Reply::Nothing;
        }
        match self.terminal.shell() {
            Shell::Runs => {
                let asks = press(&mut self.terminal, key);
                self.wanted.extend(asks);
                self.said()
            }
            Shell::Ended(_) | Shell::Failed(_) if keys::ENTER.is(key) => {
                self.wanted.extend(self.terminal.open());
                Reply::Redraw
            }
            _ => Reply::Nothing,
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let buffer = frame.buffer_mut();
        // In the first column, where nothing of the shell can be. A narrow screen breaks it.
        let warned = paint_wrapped(buffer, area, 0, terminal::WARNING, theme::QUIET);
        let warned = u16::try_from(warned).unwrap_or(u16::MAX).min(area.height);
        let below = Rect {
            y: area.y + warned,
            height: area.height - warned,
            ..area
        };
        let behind = indent(below, theme::INDENT);
        let grid = Rect {
            width: behind.width.min(MAX_COLUMNS),
            height: behind.height.min(MAX_ROWS),
            ..behind
        };
        self.rows = grid.height;
        let asks = self.terminal.show(grid.height, grid.width);
        self.wanted.extend(asks);

        let shell = self.terminal.shell();
        if shell == Shell::Opens {
            paint_wrapped(buffer, grid, 0, "터미널을 여는 중입니다", theme::QUIET);
            return;
        }
        // The sentence takes the first rows, and the rest of the last screen stays below.
        let mut covered = 0;
        if let Shell::Failed(why) = shell {
            paint(buffer, row(below, 0), "!", theme::BAD);
            covered = paint_wrapped(buffer, grid, 0, why, theme::PLAIN);
        }
        let Some(screen) = self.terminal.screen() else {
            return;
        };
        paint_screen(buffer, grid, covered, &screen.rows);
        let cursor = screen.cursor;
        let cursor = cursor.filter(|_| shell == Shell::Runs && screen.back == 0);
        if let Some((down, right)) = cursor
            && down < grid.height
            && right < grid.width
        {
            frame.set_cursor_position(Position::new(grid.x + right, grid.y + down));
        }
    }
}
