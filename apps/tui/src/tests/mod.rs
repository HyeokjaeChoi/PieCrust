//! The UI driven by updates and keys, and drawn into a buffer. Names say what is broken when a
//! test fails. They look at words and places, not at colours and signs.

mod approval;
mod aside;
mod attach;
mod branch;
mod browser;
mod budget;
mod chat;
mod code;
mod connection;
mod cost;
mod files;
mod goal;
mod guidance;
mod images;
mod input;
mod jobs;
mod makers;
mod memory;
mod other_pages;
mod parts;
mod plugins;
mod pull;
mod redraw;
mod review;
mod search;
mod sessions;
mod settings;
mod terminal;
mod vim;
#[cfg(unix)]
mod voice;

use std::time::Instant;

use crossterm::event::{Event as Input, KeyCode, KeyEvent, KeyModifiers};
use piecrust_client::memory::HOLD;
use piecrust_client::{Command, Open, Update};
use piecrust_core::{Event, Session};
use piecrust_testkit::replay::{Links, attached, desk, id};
use piecrust_testkit::{CountingAllocator, fixtures};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Cell;
use ratatui::layout::Position;

use crate::app::App;
use crate::shared::theme;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const NONE: KeyModifiers = KeyModifiers::NONE;
const CTRL: KeyModifiers = KeyModifiers::CONTROL;

struct Ui {
    app: App,
    terminal: Terminal<TestBackend>,
    links: Links,
    /// Prompts that were answered.
    answers: u64,
    /// The last time that the app was told.
    now: Instant,
}

impl Ui {
    /// Before anything came over the link.
    fn begin(width: u16, height: u16, open: Option<Open>) -> Self {
        let (desk, links) = desk(open);
        let mut ui = Self {
            app: App::new(desk, true),
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
            links,
            answers: 0,
            now: Instant::now(),
        };
        // One clock for both: the app has taken its time a little earlier.
        ui.app.tick(ui.now);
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
            let event = fixtures::numbered(&mut self.answers, event);
            self.app.update(Update::Event(event));
        }
        self.draw();
    }

    fn draw(&mut self) {
        self.terminal.draw(|frame| self.app.draw(frame)).unwrap();
        self.app.written();
    }

    /// Turns of the loop until the files that were named have been read.
    fn read(&mut self) {
        let end = Instant::now() + std::time::Duration::from_secs(30);
        while self.app.waits_for_reads() {
            assert!(
                Instant::now() < end,
                "a file is not read: {}",
                self.screen()
            );
            std::thread::yield_now();
        }
        self.app.tick(self.now);
        self.draw();
    }

    /// The same, and what came has been in sight for a while.
    fn read_and_seen(&mut self) {
        self.read();
        self.at(self.now + piecrust_client::attach::SEEN);
    }

    /// Takes the turns until then that the app has asked for, as the loop does.
    fn at(&mut self, now: Instant) {
        while let Some(turn) = self.app.next_change().filter(|turn| *turn < now) {
            self.turn(turn);
        }
        self.turn(now);
        self.now = now;
    }

    /// Until a key agrees to what is on the screen.
    fn wait(&mut self) {
        let now = self.now;
        self.at(now);
        self.at(now + HOLD);
    }

    /// Presses a key that agrees to what came onto the screen just now, at every time that is too
    /// early for it. Leaves the app at the first time that is not.
    fn press_too_early(&mut self, code: KeyCode) {
        // Its hint is quiet for as long, and comes up by itself.
        let quiet = self.bright_hints();
        let shown = self.now;
        let half = shown + HOLD / 2;
        self.at(shown);
        // In one go with the key that brought it.
        self.pressed(shown, code, NONE);
        self.at(half);
        self.pressed(half, code, NONE);
        self.at(shown + HOLD);
        // The app comes to it only when another one would count.
        self.pressed(half, code, NONE);
        assert_eq!(self.sent(), [], "{code:?}");
        assert_eq!(self.app.take_to_open(), None, "{code:?}");
        assert!(self.bright_hints() > quiet, "{}", self.screen());
    }

    /// Cells of the keys at the bottom that are not dimmed.
    fn bright_hints(&self) -> usize {
        let buffer = self.terminal.backend().buffer();
        let last = buffer.content.rchunks(buffer.area.width.into()).next();
        let bright = |cell: &&Cell| Some(cell.fg) == theme::ACCENT.fg;
        last.unwrap_or_default().iter().filter(bright).count()
    }

    fn turn(&mut self, now: Instant) {
        self.app.tick(now);
        if self.app.needs_frame() {
            self.draw();
        }
    }

    /// The terminal has read this key at that time.
    fn pressed(&mut self, at: Instant, code: KeyCode, modifiers: KeyModifiers) {
        let key = KeyEvent::new(code, modifiers);
        self.app.input_at(at, Input::Key(key));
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
