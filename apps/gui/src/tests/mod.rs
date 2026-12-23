//! The whole window without a display: updates go in, frames are drawn, and the accessibility tree
//! says what is there. Names say what is broken when a test fails.

mod chat;

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use piecrust_core::{Event, Session, Text};
use piecrust_testkit::CountingAllocator;

use crate::app::{App, Inbox, window};
use crate::shared::kit::{Env, Ime, Key, KeyEvent, Mods, Runtime};
use crate::shared::link::{Command, Update};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// The size at first, one with room for all three columns, and the smallest.
const USUAL: (f32, f32) = (1120.0, 760.0);
const WIDE: (f32, f32) = (1600.0, 900.0);
const SMALL: (f32, f32) = (480.0, 520.0);
const FRAME: f64 = 1.0 / 60.0;

struct Ui {
    window: Runtime<App>,
    updates: SyncSender<Option<Update>>,
    commands: Receiver<Command>,
}

impl Ui {
    /// Attached to a new session.
    fn new(size: (f32, f32)) -> Self {
        Self::with(size, Session::default())
    }

    fn with(size: (f32, f32), session: Session) -> Self {
        let (updates, inbox) = sync_channel(100_000);
        let (sender, commands) = sync_channel(4);
        let window =
            window(Inbox::Open(inbox), sender).headless_runtime(size, Env::new(false, 1.0));
        let mut ui = Self {
            window,
            updates,
            commands,
        };
        ui.update(Update::Attached {
            workspace: Text::new("~/work"),
            session: Box::new(session),
        });
        assert_eq!(ui.sent(), [Command::ListSessions]);
        ui
    }

    fn after(size: (f32, f32), events: impl IntoIterator<Item = Event>) -> Self {
        let mut ui = Self::new(size);
        ui.events(events);
        ui
    }

    fn update(&mut self, update: Update) {
        self.updates.try_send(Some(update)).unwrap();
        self.settle();
    }

    fn events(&mut self, events: impl IntoIterator<Item = Event>) {
        for event in events {
            self.updates.try_send(Some(Update::Event(event))).unwrap();
        }
        self.settle();
    }

    /// Long enough for every motion to end.
    fn settle(&mut self) {
        for _ in 0..60 {
            self.window.frame(FRAME);
        }
    }

    fn press(&mut self, key: Key) {
        self.chord(key, Mods::NONE);
    }

    fn chord(&mut self, key: Key, mods: Mods) {
        self.window.key(KeyEvent { key, mods });
        self.settle();
    }

    /// Hangul as an input method sends it: composed, then committed.
    fn write(&mut self, text: &str) {
        self.window.ime(Ime::Preedit(text.into(), None, Vec::new()));
        self.settle();
        self.window.ime(Ime::Commit(text.into()));
        self.settle();
    }

    fn click(&mut self, role: &str, name: &str) {
        self.window.click_by_role(role, name);
        self.settle();
    }

    fn sent(&self) -> Vec<Command> {
        self.commands.try_iter().collect()
    }

    /// Everything that assistive technology can read, as JSON.
    fn tree(&self) -> String {
        self.window.accessibility_json().to_string()
    }

    fn shows(&self, text: &str) -> bool {
        self.tree().contains(text)
    }
}
