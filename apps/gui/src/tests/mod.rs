//! The whole window without a display: updates go in, frames are drawn, and the accessibility tree
//! says what is there. Names say what is broken when a test fails.

mod approval;
mod aside;
mod attach;
mod browser;
mod browser_page;
mod budget;
mod chat;
mod code;
mod connection;
mod costs;
mod files;
mod goal;
mod guidance;
mod images;
mod jobs;
mod key;
mod makers;
mod memory;
mod motion;
mod pages;
mod panels;
mod parts;
mod plugins;
mod pull;
mod rail;
#[cfg(unix)]
mod real;
mod review;
mod search;
mod sessions;
mod settings;
mod standing;
mod terminal;
mod undo;
mod untrusted;
mod vim;
#[cfg(unix)]
mod voice;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use piecrust_client::review::Review;
use piecrust_client::{
    Ask, Changes, Command, Found, KeyStore, Open, SessionEntry, SettingsFile, Update,
};
use piecrust_core::{Block, Event, PromptAnswer, Session, Text};
use piecrust_testkit::replay::{Links, attached, desk, entry, id};
use piecrust_testkit::{CountingAllocator, fixtures};

use crate::app::{App, Inbox, Outside, test_window};
use crate::shared::kit::{
    Color, Env, Ime, Key, KeyEvent, Mods, PresentedOutcome, Runtime, clipboard, over,
};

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
const SMALLEST: (f32, f32) = (360.0, 480.0);
const FRAME: f64 = 1.0 / 60.0;

/// The keys that were put in, by the names of their entries, and why the next one is refused.
#[derive(Default)]
struct Stored {
    put: Vec<(String, String)>,
    refuses: Option<String>,
}

struct Ui {
    size: (f32, f32),
    window: Runtime<App>,
    updates: SyncSender<Option<Update>>,
    links: Links,
    /// What left the window: a notification, or the wish to come to the front.
    outside: Rc<RefCell<Vec<String>>>,
    /// What a click on a notification calls.
    clicks: Box<dyn Fn(String)>,
    /// What plays the credential store of the system.
    keys: Arc<Mutex<Stored>>,
    /// Prompts that were answered.
    answers: u64,
}

impl Ui {
    /// Before anything came over the link.
    fn begin(size: (f32, f32), dark: bool, open: Option<Open>) -> Self {
        Self::kept(size, dark, open, None)
    }

    /// With a file of the settings.
    fn kept(
        size: (f32, f32),
        dark: bool,
        open: Option<Open>,
        settings: Option<SettingsFile>,
    ) -> Self {
        let keys = Arc::new(Mutex::new(Stored::default()));
        let kept = Arc::clone(&keys);
        let store: KeyStore = Arc::new(move |maker, key| {
            let mut kept = kept.lock().unwrap();
            let key = String::from_utf8(key.bytes().to_vec()).unwrap();
            kept.put.push((maker.account(), key));
            kept.refuses.take().map_or(Ok(()), Err)
        });
        let ui = Self::made(size, dark, open, settings, Some(store));
        Self { keys, ..ui }
    }

    /// Of a system that has nothing that takes a key, or with this in its place.
    fn with_store(size: (f32, f32), store: Option<KeyStore>) -> Self {
        Self::made(size, false, None, None, store)
    }

    fn made(
        size: (f32, f32),
        dark: bool,
        open: Option<Open>,
        settings: Option<SettingsFile>,
        store: Option<KeyStore>,
    ) -> Self {
        let (updates, inbox) = sync_channel(100_000);
        let (inbox, _) = Inbox::of(updates.clone(), inbox);
        let (desk, links) = desk(open);
        let clicks = Box::new(inbox.clicks());
        let outside = Rc::new(RefCell::new(Vec::new()));
        let told = Rc::clone(&outside);
        let tell = move |out: Outside<'_>| {
            told.borrow_mut().push(match out {
                Outside::Tell(notice, session) => format!("{session} {}", notice.words()),
                Outside::Front => "front".to_owned(),
            });
        };
        let window = test_window(inbox, desk, settings, Rc::new(tell), store)
            .headless_runtime(size, Env::new(dark, 1.0));
        let mut ui = Self {
            size,
            window,
            updates,
            links,
            outside,
            clicks,
            keys: Arc::default(),
            answers: 0,
        };
        ui.settle();
        ui
    }

    /// Attached to a session without a prompt.
    fn new(size: (f32, f32)) -> Self {
        Self::with(size, false, Session::default())
    }

    fn with(size: (f32, f32), dark: bool, session: Session) -> Self {
        let mut ui = Self::begin(size, dark, Some(Open::Existing(id(9))));
        ui.update(attached(9, "~/work", session));
        assert_eq!(ui.sent(), [Command::ListSessions]);
        ui
    }

    fn after(size: (f32, f32), events: impl IntoIterator<Item = Event>) -> Self {
        let mut ui = Self::new(size);
        ui.events(events);
        // The first prompt names the session in the list.
        drop(ui.sent());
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
        self.changes(&fixtures::large_diff(3, 20));
        drop(self.sent());
    }

    fn update(&mut self, update: Update) {
        self.updates.try_send(Some(update)).unwrap();
        self.settle();
    }

    fn changes(&mut self, diff: &str) {
        self.update(Update::Found(
            Ask::Changes,
            Found::Changes(Ok(fixtures::changes(diff))),
        ));
    }

    fn lose_link(&mut self) {
        self.updates.try_send(None).unwrap();
        self.settle();
    }

    fn events(&mut self, events: impl IntoIterator<Item = Event>) {
        for event in events {
            let event = fixtures::numbered(&mut self.answers, event);
            self.updates.try_send(Some(Update::Event(event))).unwrap();
        }
        self.settle();
    }

    /// Long enough for every motion to end.
    fn settle(&mut self) {
        for _ in 0..60 {
            self.frame(PresentedOutcome::Presented(None));
        }
    }

    /// Plays the display too, which says what became of a frame.
    fn frame(&mut self, outcome: PresentedOutcome) {
        self.window.frame(FRAME);
        let core = self.window.core_mut();
        for waiting in core.take_after_presented() {
            core.answer_after_presented(waiting, outcome);
        }
    }

    /// Until the files that were named have been read and are on the screen, but not for long.
    fn taken(&mut self) {
        let end = Instant::now() + Duration::from_secs(30);
        while self.window.state.chat().waits_for_reads() {
            assert!(
                Instant::now() < end,
                "a file is not read: {:#?}",
                self.texts()
            );
            std::thread::yield_now();
        }
        self.frame(PresentedOutcome::Presented(None));
        self.frame(PresentedOutcome::Presented(None));
    }

    /// Until nothing is being read, and what came has been in sight for a while.
    fn read(&mut self) {
        self.taken();
        self.settle();
    }

    /// A click that the window has not heard yet.
    fn click_waits(&mut self, role: &str, name: &str) {
        let place = (self.window.core()).find_click_point_by_role(None, role, name);
        let (x, y) = place.unwrap();
        self.window.pointer_move(x, y);
        self.window.pointer_down(x, y);
        self.window.pointer_up(x, y);
    }

    /// What waits for the window was pressed as long ago.
    fn pressed(&mut self, ago: Duration) {
        let core = self.window.core_mut();
        let at = Instant::now().checked_sub(ago).unwrap();
        for mut waiting in std::mem::take(&mut core.frame.queue) {
            waiting.at = Some(at);
            core.frame.queue.push_queued(waiting);
        }
    }

    /// The window has stood still for as long, and what waits for it was pressed before that.
    fn stood(&mut self, still: Duration) {
        self.pressed(still);
        self.window.frame(still.as_secs_f64());
        self.frame(PresentedOutcome::Presented(None));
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

    /// Presses the icon of a panel, or its line in the menu of the rail.
    fn press_panel(&mut self, name: &str) {
        let buttons = self.names("button");
        if !buttons.iter().any(|button| button == name) {
            let menu = buttons
                .iter()
                .find(|button| button.starts_with("패널 더 보기"));
            self.click("button", menu.unwrap());
            return self.window.click_by_role("menuitemradio", name);
        }
        self.window.click_by_role("button", name);
    }

    /// Presses it, and waits for the panel.
    fn open_panel(&mut self, name: &str) {
        self.press_panel(name);
        self.settle();
    }

    fn click(&mut self, role: &str, name: &str) {
        self.window.click_by_role(role, name);
        self.settle();
    }

    /// Picks something from the menu of the window.
    fn choose(&mut self, name: &str) {
        self.click("button", "더 보기");
        self.click("menuitem", name);
    }

    fn sent(&self) -> Vec<Command> {
        let mut links = self.links.borrow_mut();
        links.last_mut().unwrap().1.sent()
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
            // rune puts the last two around paths and numbers and does not copy them. The first
            // keeps a Korean word whole, and copying takes it out.
            .map(|text| text.replace(['\u{2060}', '\u{2066}', '\u{2069}'], ""))
            .collect()
    }

    /// Where the panel with this name is.
    fn region(&self, name: &str) -> [f32; 4] {
        let mut elements = self.window.elements().into_iter();
        let found = elements.find(|element| {
            element.role == "region"
                && !element.exiting
                && element.accessible_name.as_deref() == Some(name)
        });
        found.unwrap().rect
    }

    fn shows(&self, text: &str) -> bool {
        self.texts().iter().any(|shown| shown.contains(text))
    }

    /// What a switch means, which the user reads before the yes: the first sentence stands apart.
    fn warns(&self, about: &str) -> bool {
        let (first, rest) = about.split_once(". ").unwrap();
        self.shows(&format!("{first}.")) && self.shows(rest)
    }

    /// The name of what has the keyboard.
    fn keyboard(&self) -> String {
        let mut elements = self.window.elements().into_iter();
        let focused = elements.find(|element| element.focused);
        focused.and_then(|e| e.accessible_name).unwrap_or_default()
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
/// What the panel of the diff asks for.
fn asked_for_the_diff() -> [Command; 2] {
    [
        Command::Ask(Ask::Changes),
        Command::Ask(Ask::Review(Review::Discarded)),
    ]
}

fn sessions() -> Vec<SessionEntry> {
    vec![
        entry(1, "~/work/parser", "파서를 고쳐 줘", 5, true),
        entry(2, "~/work/site", "문구를 다듬어 줘", 180, false),
        entry(3, "~/work/parser", "", 3000, false),
    ]
}
