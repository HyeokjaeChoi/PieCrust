//! The window: which pages are in it, where a key goes, and what the session process hears.

mod inbox;
mod ui;

use std::cell::Cell;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, SystemTime};

pub(crate) use inbox::{Forward, Inbox};
use piecrust_client::approval::Answer;
use piecrust_client::{Command, Desk, Link, Open, SessionEntry, State, Update};
use piecrust_core::{Event, Session, Text, Turn};

use crate::features::approval::{self, Approval};
use crate::pages::chat::{self, Chat};
use crate::pages::diff::{self, Diff};
use crate::pages::sessions::{self, Sessions};
use crate::shared::kit::theme::{PATIENCE, SMALLEST, THREE_COLUMNS, TWO_COLUMNS, WINDOW};
use crate::shared::kit::{AppSpec, FAMILIES, FONTS, Key, KeyEvent, Tx, Window, speak_korean};
use crate::shared::{Port, Request, Seat};

/// Updates that one frame takes in. The rest waits for the next.
const AT_ONCE: usize = 4096;
/// How long a closed window waits until the last commands are written.
const LAST_COMMANDS: Duration = Duration::from_secs(1);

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
    /// Over everything else.
    approval: Approval,
    inbox: Inbox,
    desk: Desk,
    /// The list was asked for to see whether another session runs in this folder.
    looks_around: bool,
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
    Ask(Question),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Question {
    End,
    /// The session runs in a process of another build.
    Restart,
}

/// Draws until the window is closed. `connect` makes a link that begins with a session, as
/// `piecrust_client::connect` does: with `open` at first, and again after a link was lost.
pub fn run(connect: impl Fn(Option<Open>) -> Link + 'static, open: Option<Open>) {
    let (inbox, forward) = Inbox::new();
    let (desk, ended) = real_desk(forward, connect, open);
    window(inbox, desk).run();
    let _ended = ended.recv_timeout(LAST_COMMANDS);
}

/// The receiver gets nothing. It ends when the desk is gone and its last link has ended.
pub(crate) fn real_desk(
    forward: Forward,
    connect: impl Fn(Option<Open>) -> Link + 'static,
    open: Option<Open>,
) -> (Desk, Receiver<()>) {
    let (lives, ended) = sync_channel(0);
    let dial = move |open| forward.follow(connect(open), lives.clone());
    (Desk::new(Box::new(dial), open), ended)
}

pub(crate) fn window(inbox: Inbox, desk: Desk) -> Window<App> {
    speak_korean();
    let mut app = App {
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
        approval: Approval::default(),
        inbox,
        desk,
        looks_around: false,
    };
    app.follow_desk();
    if app.desk.state() == State::Choosing {
        // The window cannot be too narrow for the list yet.
        app.layout.list = true;
        app.list();
    }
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
            let Ok(update) = self.inbox.updates.try_recv() else {
                break;
            };
            changed = true;
            match update {
                Some(update) => self.update(update, tx),
                None => self.link_lost(tx),
            }
        }
        self.follow_desk();
        if !self.waited {
            let patience = f64::from(PATIENCE);
            self.waited = now >= patience;
            changed |= self.waited;
            tx.wake_at(patience);
        }
        changed |= self.approval.tick(now, Self::approval_port(), tx);
        if let Some(waits) = self.approval.take_news() {
            // No word of the request: the system may show the title anywhere.
            tx.set_title(if waits {
                "(승인 1) PieCrust"
            } else {
                "PieCrust"
            });
        }
        self.chat.tick(now, tx) || changed
    }

    /// The pages show what the desk knows.
    fn follow_desk(&mut self) {
        self.chat.seat = Seat {
            state: self.desk.state(),
            opening: self.desk.is_opening(),
            known: self.desk.id().is_some(),
        };
        self.sessions.mark(self.desk.id());
    }

    /// The conversation stays, and so does what was typed.
    fn link_lost(&mut self, tx: &mut Tx) {
        self.desk.lost();
        // There was no session yet that would have given it the keyboard, and Enter tries again.
        if self.desk.id().is_none() {
            chat::focus(tx);
        }
        if self.approval.forget() {
            self.chat.tell(Text::new(
                "연결이 끊겨 승인에 답할 수 없습니다. 아직 기다리면 다시 연결했을 때 다시 묻습니다.",
            ));
        }
        self.sessions.failed();
        self.looks_around = false;
        if matches!(self.dialog, Some(Dialog::Ask(_))) {
            self.dialog = None;
        }
    }

    fn update(&mut self, update: Update, tx: &mut Tx) {
        self.desk.take(&update);
        match update {
            Update::Attached {
                workspace, session, ..
            } => {
                self.show(workspace, *session, tx);
                self.list();
                self.looks_around = self.desk.is_new();
            }
            Update::Event(event) => {
                let settled = event == Event::RunSettled;
                let named = matches!(event, Event::UserMessage(_)) && self.chat.title().is_none();
                self.chat.apply(event);
                let ended = self.chat.turn() == Turn::Ended;
                // Another window has ended it.
                if ended && matches!(self.dialog, Some(Dialog::Ask(Question::End))) {
                    self.dialog = None;
                }
                // The list says it otherwise now.
                if named || ended {
                    self.list();
                }
                // The run may have changed what is on the page.
                if settled {
                    self.read_changes();
                }
            }
            Update::Returned(prompt) => {
                self.chat.returned(&prompt);
                self.chat.tell(Text::new(
                    "세션이 받지 않은 글을 입력란에 돌려놓았습니다. 확인하고 다시 보내세요.",
                ));
            }
            Update::Changes(found) => self.diff.arrived(found),
            Update::Sessions(entries) => self.listed(entries),
            Update::Approval(event) => {
                let was_open = self.approval.is_open();
                // Whoever writes goes on writing, and opens it from the row below.
                if self.approval.take(event) && !self.chat.has_draft() {
                    self.approval.show();
                }
                if self.approval.is_open() {
                    self.dialog = None;
                } else if was_open {
                    chat::focus(tx);
                }
            }
            Update::OtherBuild => {
                self.show(Text::default(), Session::default(), tx);
                self.dialog = Some(Dialog::Ask(Question::Restart));
            }
            Update::Problem(problem) => {
                self.sessions.failed();
                self.chat.tell(problem);
            }
        }
    }

    fn show(&mut self, workspace: Text, session: Session, tx: &mut Tx) {
        self.approval.forget();
        self.chat.attach(workspace, session);
        // The answer to a click, only later. Nothing else that arrives moves.
        tx.animated();
        self.read_changes();
        self.dialog = None;
        self.layout.list = false;
        self.looks_around = false;
        chat::focus(tx);
    }

    fn listed(&mut self, entries: Vec<SessionEntry>) {
        let workspace = Text::new(self.chat.workspace());
        if std::mem::take(&mut self.looks_around) && self.desk.has_neighbour(&entries, &workspace) {
            self.chat.tell(Text::new(
                "이 폴더에서 다른 세션도 돌고 있습니다. 서로의 변경을 덮어쓸 수 있습니다.",
            ));
        }
        self.sessions.arrived(entries, SystemTime::now());
    }

    fn ask(&mut self, request: Request, tx: &mut Tx) {
        match request {
            Request::Send(command) => self.send(command, tx),
            Request::Stop => self.stop(),
            Request::New => {
                let sent = self.desk.open_new();
                self.sent(sent);
            }
            Request::Again => {
                let sent = self.desk.open_again();
                self.sent(sent);
            }
            Request::Restart => self.dialog = Some(Dialog::Ask(Question::Restart)),
            Request::List => self.list(),
            Request::OpenLink(address) => self.dialog = Some(Dialog::Link(address)),
            Request::Leave => self.show_diff(false, tx),
            Request::Answer(answer) => {
                self.decide(answer);
            }
            Request::RefuseAndStop => {
                if self.decide(Answer::Deny) && self.chat.is_busy() {
                    self.stop();
                }
            }
            Request::PutDown => {
                self.approval.put_down();
                chat::focus(tx);
            }
        }
        self.follow_desk();
    }

    /// Returns whether the answer is on its way.
    fn decide(&mut self, answer: Answer) -> bool {
        let Some(command) = self.approval.answer(answer) else {
            return false;
        };
        let sent = self.desk.send(command);
        self.approval.sent(sent);
        sent.is_ok()
    }

    fn send(&mut self, command: Command, tx: &mut Tx) {
        let prompt = matches!(command, Command::Submit(_));
        let sent = match command {
            Command::Open(Open::Existing(id))
                if self.desk.state() == State::Attached
                    && self.desk.id() == Some(&id)
                    && self.chat.turn() != Turn::Ended =>
            {
                self.layout.list = false;
                chat::focus(tx);
                return;
            }
            Command::Open(open) => self.desk.open(open),
            command => self.desk.send(command),
        };
        if self.sent(sent) && prompt {
            self.chat.sent();
            // The button may have it.
            chat::focus(tx);
            chat::scroll_to_end(tx);
        }
    }

    /// Returns whether the command is on its way. If not, the window says why.
    fn sent(&mut self, sent: Result<(), &'static str>) -> bool {
        match sent {
            Ok(()) => self.chat.go_on(),
            Err(why) => self.chat.say(why),
        }
        // An answer to the session that is left would go nowhere. It asks again when it is back.
        if self.desk.is_opening() {
            self.approval.forget();
        }
        sent.is_ok()
    }

    /// An abort while the session is idle would end what earlier runs left running, so then a
    /// sentence comes in its place.
    fn stop(&mut self) {
        if !self.chat.is_busy() && self.chat.told.take().is_some() {
            return;
        }
        let sent = self.desk.stop(self.chat.session());
        if sent.is_err() && self.desk.state() == State::Attached && self.chat.turn() == Turn::Idle {
            self.chat
                .say("멈출 작업이 없습니다. 띄워 둔 서버까지 끝내려면 세션을 종료하세요");
        } else if let Err(why) = sent {
            self.chat.say(why);
        }
    }

    fn list(&mut self) {
        self.looks_around = false;
        match self.desk.list() {
            Ok(()) => self.sessions.requested(),
            Err(why) => {
                self.sessions.failed();
                self.chat.say(why);
            }
        }
    }

    fn answer(&mut self, question: Question, tx: &mut Tx) {
        self.dialog = None;
        self.send(
            match question {
                Question::End => Command::End,
                Question::Restart => Command::Restart,
            },
            tx,
        );
        self.follow_desk();
        chat::focus(tx);
    }

    /// Forgets the changes on the page, and asks for new ones if the user sees it.
    fn read_changes(&mut self) {
        self.diff.forget();
        if self.layout.diff
            && let Err(why) = self.desk.send(Command::Changes)
        {
            self.diff.arrived(Err(Text::new(why)));
        }
    }

    fn show_diff(&mut self, show: bool, tx: &mut Tx) {
        self.layout.diff = show;
        self.layout.list = false;
        if show {
            self.read_changes();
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
            self.list();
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
        // No key of the pages means anything here. The card itself takes Tab, Enter and Esc.
        if self.approval.is_open() {
            match &key.key {
                Key::PageUp => approval::scroll(&self.approval, -1, tx),
                Key::PageDown => approval::scroll(&self.approval, 1, tx),
                _ => return false,
            }
            return true;
        }
        if self.dialog.is_some() {
            return false;
        }
        match &key.key {
            // What is on top goes first.
            Key::Escape if self.go_back(tx) => {}
            Key::Escape => self.stop(),
            Key::PageUp => chat::scroll(-1, tx),
            Key::PageDown => chat::scroll(1, tx),
            Key::Command('n') => self.ask(Request::New, tx),
            Key::Command('b') => self.show_sessions(tx),
            Key::Command('d') if key.mods.shift => self.show_diff(!self.layout.diff, tx),
            Key::Command('/') => self.dialog = Some(Dialog::Shortcuts),
            _ => return false,
        }
        true
    }

    fn approval_port() -> Port<Self, Approval> {
        Port {
            get: |app| &app.approval,
            get_mut: |app| &mut app.approval,
            ask: Self::ask,
        }
    }

    #[cfg(test)]
    pub(crate) fn draft(&self) -> &str {
        self.chat.draft()
    }

    /// The id of the session, for the tests with a real one.
    #[cfg(all(test, target_os = "macos"))]
    pub(crate) fn session(&self) -> Option<&str> {
        self.desk.id()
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
