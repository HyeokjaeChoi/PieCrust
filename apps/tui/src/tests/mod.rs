//! The UI driven by updates and keys, and drawn into a buffer. Names say what is broken when a
//! test fails. They look at words and places, not at colours and signs.

mod budget;
mod chat;
mod connection;
mod input;
mod other_pages;
mod redraw;

use std::cell::RefCell;
use std::rc::Rc;

use crossterm::event::{Event as Input, KeyCode, KeyEvent, KeyModifiers};
use piecrust_client::{Command, Desk, Open, Update};
use piecrust_core::{Event, Session, Text};
use piecrust_testkit::CountingAllocator;
use piecrust_testkit::replay::{FarEnd, id, link};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Position;

use crate::app::App;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const NONE: KeyModifiers = KeyModifiers::NONE;
const CTRL: KeyModifiers = KeyModifiers::CONTROL;

struct Ui {
    app: App,
    terminal: Terminal<TestBackend>,
    links: Links,
}

/// The links that the UI has made, with what each began with.
type Links = Rc<RefCell<Vec<(Option<Open>, FarEnd)>>>;

/// With room for four commands on each link.
fn desk(open: Option<Open>) -> (Desk, Links) {
    let links = Links::default();
    let made = Rc::clone(&links);
    let dial = move |open| {
        let (link, far) = link(4);
        made.borrow_mut().push((open, far));
        link.commands
    };
    (Desk::new(Box::new(dial), open), links)
}

fn attached(number: u64, workspace: &str, session: Session) -> Update {
    Update::Attached {
        id: id(number),
        workspace: Text::new(workspace),
        session: Box::new(session),
    }
}

impl Ui {
    /// Before anything came over the link.
    fn begin(width: u16, height: u16, open: Option<Open>) -> Self {
        let (desk, links) = desk(open);
        let mut ui = Self {
            app: App::new(desk, true),
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            links,
        };
        ui.draw();
        ui
    }

    fn update(&mut self, update: Update) {
        self.app.update(update);
        self.draw();
    }

    /// Attached to a session without a prompt.
    fn new(width: u16, height: u16) -> Self {
        Self::with(width, height, Session::default())
    }

    fn with(width: u16, height: u16, session: Session) -> Self {
        let mut ui = Self::begin(width, height, Some(Open::Existing(id(1))));
        ui.update(attached(1, "~/work", session));
        ui
    }

    fn after(width: u16, height: u16, events: impl IntoIterator<Item = Event>) -> Self {
        let mut ui = Self::new(width, height);
        ui.events(events);
        ui
    }

    fn events(&mut self, events: impl IntoIterator<Item = Event>) {
        for event in events {
            self.app.update(Update::Event(event));
        }
        self.draw();
    }

    fn draw(&mut self) {
        self.terminal.draw(|frame| self.app.draw(frame)).unwrap();
    }

    fn resize(&mut self, width: u16, height: u16) {
        self.terminal.backend_mut().resize(width, height);
        self.app.input(Input::Resize(width, height));
        self.draw();
    }

    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.app.input(Input::Key(KeyEvent::new(code, modifiers)));
        self.draw();
    }

    fn ctrl(&mut self, c: char) {
        self.key(KeyCode::Char(c), CTRL);
    }

    fn write(&mut self, text: &str) {
        for c in text.chars() {
            self.app
                .input(Input::Key(KeyEvent::new(KeyCode::Char(c), NONE)));
        }
        self.draw();
    }

    fn paste(&mut self, text: &str) {
        self.app.input(Input::Paste(text.into()));
        self.draw();
    }

    fn sent(&self) -> Vec<Command> {
        let mut links = self.links.borrow_mut();
        links.last_mut().unwrap().1.sent()
    }

    /// The rows as text. The cell behind a wide character is left out, as on a terminal.
    fn rows(&self) -> Vec<String> {
        let buffer = self.terminal.backend().buffer();
        let cells: Vec<&str> = buffer.content.iter().map(|cell| cell.symbol()).collect();
        cells
            .chunks(buffer.area.width.into())
            .map(|row| {
                let mut text = String::new();
                let mut covered = 0;
                for symbol in row {
                    if covered > 0 {
                        covered -= 1;
                        continue;
                    }
                    text += symbol;
                    covered = crate::shared::text::width(symbol).saturating_sub(1);
                }
                text.trim_end().to_owned()
            })
            .collect()
    }

    fn screen(&self) -> String {
        self.rows().join("\n")
    }

    /// The row and column where `text` starts.
    fn find(&self, text: &str) -> Option<(usize, usize)> {
        let rows = self.rows();
        let row = rows.iter().rposition(|row| row.contains(text))?;
        let before = rows[row].split(text).next().unwrap();
        Some((row, crate::shared::text::width(before)))
    }

    fn cursor(&self) -> (usize, usize) {
        let Position { x, y } = self.terminal.backend().cursor_position();
        (y.into(), x.into())
    }
}
