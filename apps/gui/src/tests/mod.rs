//! The whole window without a display: updates go in, frames are drawn, and the accessibility tree
//! says what is there. Names say what is broken when a test fails.

mod budget;
mod chat;
mod pages;
mod untrusted;

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, SystemTime};

use piecrust_core::{Block, Event, PromptAnswer, Session, Text};
use piecrust_testkit::{CountingAllocator, fixtures};

use crate::app::{App, Inbox, window};
use crate::shared::kit::{Color, Env, Ime, Key, KeyEvent, Mods, Runtime, clipboard, over};
use crate::shared::link::{Command, SessionEntry, Update};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// What a release of the primary key gives on every system.
const COMMAND: Mods = Mods {
    cmd: true,
    ..Mods::NONE
};

/// The size at first, one with room for all three columns, and the smallest.
const USUAL: (f32, f32) = (1120.0, 760.0);
const WIDE: (f32, f32) = (1600.0, 900.0);
const SMALL: (f32, f32) = (480.0, 520.0);
const FRAME: f64 = 1.0 / 60.0;

struct Ui {
    size: (f32, f32),
    window: Runtime<App>,
    updates: SyncSender<Option<Update>>,
    commands: Receiver<Command>,
}

impl Ui {
    /// Attached to a new session.
    fn new(size: (f32, f32)) -> Self {
        Self::with(size, false, Session::default())
    }

    fn with(size: (f32, f32), dark: bool, session: Session) -> Self {
        let (updates, inbox) = sync_channel(100_000);
        let (sender, commands) = sync_channel(4);
        let window = window(Inbox::Open(inbox), sender).headless_runtime(size, Env::new(dark, 1.0));
        let mut ui = Self {
            size,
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

    /// Every page over the same session, as an app would show them.
    fn open_all(&mut self) {
        self.update(Update::Sessions(sessions()));
        self.chord(
            Key::Command('d'),
            Mods {
                shift: true,
                ..COMMAND
            },
        );
        self.update(Update::Diff(Text::new(&fixtures::large_diff(3, 20))));
        drop(self.sent());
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

    /// Everything that is built, as assistive technology reads it: names and texts in the order of
    /// the screen, one per line.
    fn texts(&self) -> Vec<String> {
        let elements = self.window.elements();
        let shown = elements.iter().filter(|element| !element.exiting);
        shown
            .filter_map(|element| {
                element
                    .text
                    .clone()
                    .or_else(|| element.accessible_name.clone())
            })
            // rune puts these around paths and numbers. It does not copy them.
            .map(|text| text.replace(['\u{2066}', '\u{2069}'], ""))
            .collect()
    }

    fn shows(&self, text: &str) -> bool {
        self.texts().iter().any(|shown| shown.contains(text))
    }

    /// The names of all elements with this role.
    fn names(&self, role: &str) -> Vec<String> {
        let elements = self.window.elements();
        let with_role = elements
            .into_iter()
            .filter(|element| element.role == role && !element.exiting);
        with_role
            .map(|element| element.accessible_name.unwrap_or_default())
            .collect()
    }
}

/// Two workspaces, newest first, as the session index gives them.
fn sessions() -> Vec<SessionEntry> {
    let entry = |id: &str, workspace: &str, prompt: &str, minutes: u64, running| SessionEntry {
        id: id.into(),
        workspace: Text::new(workspace),
        first_prompt: Text::new(prompt),
        last_used: SystemTime::now() - Duration::from_secs(minutes * 60),
        running,
    };
    vec![
        entry("a", "~/work/parser", "파서를 고쳐 줘", 5, true),
        entry("b", "~/work/site", "문구를 다듬어 줘", 180, false),
        entry("c", "~/work/parser", "", 3000, false),
    ]
}
