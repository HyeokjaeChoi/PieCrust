//! The window: which pages are in it, where a key goes, and what the session process hears.

mod inbox;
mod ui;

use std::cell::Cell;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::SystemTime;

pub(crate) use inbox::Inbox;
use piecrust_core::Event;

use crate::pages::chat::{self, Chat};
use crate::pages::diff::{self, Diff};
use crate::pages::sessions::{self, Sessions};
use crate::shared::kit::theme::{PATIENCE, SMALLEST, THREE_COLUMNS, TWO_COLUMNS, WINDOW};
use crate::shared::kit::{AppSpec, FAMILIES, FONTS, Key, KeyEvent, Tx, Window, speak_korean};
use crate::shared::link::{Command, Link, Update};
use crate::shared::{Port, Request};

/// Updates that one frame takes in. The rest waits for the next.
const AT_ONCE: usize = 4096;

pub(crate) struct App {
    chat: Chat,
    sessions: Sessions,
    diff: Diff,
    layout: Layout,
    /// How wide the last frame was. What a key does depends on what it covers.
    width: Cell<f32>,
    /// Whether the start takes so long that the window says what it waits for.
    waited: bool,
    dialog: Option<Dialog>,
    inbox: Inbox,
    commands: SyncSender<Command>,
}

/// What the user opened. How it is laid out depends on the width of the window.
struct Layout {
    sidebar: bool,
    /// The list of sessions is a page of its own in a narrow window.
    list: bool,
    diff: bool,
}

enum Dialog {
    /// Asks before this address is opened.
    Link(String),
    Shortcuts,
}

/// Draws until the window is closed.
pub fn run(link: Link) {
    window(Inbox::new(link.updates), link.commands).run();
}

pub(crate) fn window(inbox: Inbox, commands: SyncSender<Command>) -> Window<App> {
    speak_korean();
    let app = App {
        chat: Chat::default(),
        sessions: Sessions::default(),
        diff: Diff::default(),
        layout: Layout {
            sidebar: true,
            list: false,
            diff: false,
        },
        width: Cell::new(WINDOW.0),
        waited: false,
        dialog: None,
        inbox,
        commands,
    };
    let spec = AppSpec {
        min_size: Some(SMALLEST),
        fonts: FONTS,
        families: FAMILIES,
        setup: Some(|app: &mut App, waker| app.inbox.open(waker)),
        poll: Some(App::poll),
        on_key: Some(App::key),
        ..AppSpec::without_init("PieCrust", WINDOW, ui::view)
    };
    spec.with_state(app)
}

impl App {
    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        for _ in 0..AT_ONCE {
            let Some(update) = self.inbox.next() else {
                break;
            };
            changed = true;
            match update {
                Some(update) => self.update(update, tx),
                None => self.chat.lose_connection(),
            }
        }
        if !self.waited {
            let patience = f64::from(PATIENCE);
            self.waited = now >= patience;
            changed |= self.waited;
            tx.wake_at(patience);
        }
        self.chat.tick(now, tx) || changed
    }

    fn update(&mut self, update: Update, tx: &mut Tx) {
        match update {
            Update::Attached { workspace, session } => {
                self.chat.attach(workspace, *session);
                // The answer to a click, only later. Nothing else that arrives moves.
                tx.animated();
                self.diff.forget();
                self.sessions.attached();
                self.mark_session();
                self.layout.list = false;
                chat::focus(tx);
                self.send(Command::ListSessions, tx);
                if self.layout.diff {
                    self.send(Command::ShowDiff, tx);
                }
            }
            Update::Event(event) => {
                let (named, settled) = (
                    matches!(event, Event::UserMessage(_)),
                    event == Event::RunSettled,
                );
                self.chat.apply(event);
                if named {
                    self.mark_session();
                }
                // The run may have changed what is on the page.
                if settled && self.layout.diff {
                    self.send(Command::ShowDiff, tx);
                }
            }
            Update::Sessions(entries) => {
                self.sessions.arrived(entries, SystemTime::now());
                self.mark_session();
            }
            Update::Diff(text) => self.diff.arrived(text),
        }
    }

    fn mark_session(&mut self) {
        self.sessions.mark(self.chat.workspace(), self.chat.title());
    }

    fn ask(&mut self, request: Request, tx: &mut Tx) {
        match request {
            Request::Send(command) => self.send(command, tx),
            Request::OpenLink(address) => self.dialog = Some(Dialog::Link(address)),
            Request::Leave => self.show_diff(false, tx),
        }
    }

    fn send(&mut self, command: Command, tx: &mut Tx) {
        let prompt = matches!(command, Command::Submit(_));
        let diff = command == Command::ShowDiff;
        if let Command::OpenSession(id) = &command {
            self.sessions.asked_for(id);
        }
        match self.commands.try_send(command) {
            Ok(()) if prompt => {
                self.chat.sent();
                // The button may have it.
                chat::focus(tx);
                chat::scroll_to_end(tx);
            }
            Ok(()) if diff => self.diff.requested(),
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.chat
                    .say("세션 프로세스가 응답하지 않습니다. 다시 시도하세요");
            }
            Err(TrySendError::Disconnected(_)) => self.chat.lose_connection(),
        }
    }

    fn show_diff(&mut self, show: bool, tx: &mut Tx) {
        self.layout.diff = show;
        self.layout.list = false;
        if show {
            self.send(Command::ShowDiff, tx);
        }
        if show && self.width.get() < THREE_COLUMNS {
            diff::focus(tx);
        } else {
            chat::focus(tx);
        }
    }

    /// The list is a page in a narrow window and a column in a wide one.
    fn show_sessions(&mut self, tx: &mut Tx) {
        let shown = if self.width.get() < TWO_COLUMNS {
            &mut self.layout.list
        } else {
            &mut self.layout.sidebar
        };
        *shown = !*shown;
        if *shown {
            self.send(Command::ListSessions, tx);
            sessions::focus(tx);
        } else {
            chat::focus(tx);
        }
    }

    /// Leaves the page that hides the conversation, if one does.
    fn go_back(&mut self, tx: &mut Tx) -> bool {
        let width = self.width.get();
        if width < TWO_COLUMNS && self.layout.list {
            self.show_sessions(tx);
        } else if width < THREE_COLUMNS && self.layout.diff {
            self.show_diff(false, tx);
        } else {
            return false;
        }
        true
    }

    /// Keys that the focused control does not take.
    fn key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        // M3: while an approval is open it takes every key before anything else does.
        if self.dialog.is_some() {
            return false;
        }
        match &key.key {
            // What is on top goes first.
            Key::Escape if self.go_back(tx) => {}
            Key::Escape if self.chat.is_busy() => self.send(Command::Abort, tx),
            Key::PageUp => chat::scroll(-1, tx),
            Key::PageDown => chat::scroll(1, tx),
            Key::Command('b') => self.show_sessions(tx),
            Key::Command('d') if key.mods.shift => self.show_diff(!self.layout.diff, tx),
            Key::Command('/') => self.dialog = Some(Dialog::Shortcuts),
            _ => return false,
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn draft(&self) -> &str {
        self.chat.draft()
    }

    fn chat_port() -> Port<Self, Chat> {
        Port {
            get: |app| &app.chat,
            get_mut: |app| &mut app.chat,
            ask: Self::ask,
        }
    }

    fn sessions_port() -> Port<Self, Sessions> {
        Port {
            get: |app| &app.sessions,
            get_mut: |app| &mut app.sessions,
            ask: Self::ask,
        }
    }

    fn diff_port() -> Port<Self, Diff> {
        Port {
            get: |app| &app.diff,
            get_mut: |app| &mut app.diff,
            ask: Self::ask,
        }
    }
}
