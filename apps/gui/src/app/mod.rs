//! The window: which pages are in it, where a key goes, and what the session process hears.

mod commands;
mod inbox;
mod panels;
mod ui;

use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, SystemTime};

pub(crate) use inbox::{Forward, Inbox};
use panels::{Beside, Layout, PANELS, Panel, Side};
use piecrust_client::approval::{Answer, Event as Decision};
use piecrust_client::{
    Ask, Command, Desk, Found, Kept, KeptAnswer, LayoutFile, Link, Open, Servers, SessionEntry,
    SessionId, State, Update,
};
use piecrust_core::{Event, Session, Text, Turn};

use crate::features::approval::{self, Approval};
use crate::pages::browser;
use crate::pages::chat::{self, Chat};
use crate::pages::sessions::{self, Sessions};
use crate::shared::kit::theme::{PATIENCE, SMALLEST, WINDOW};
use crate::shared::kit::{
    AppSpec, FAMILIES, FONTS, Key, KeyEvent, MenuState, TextEdit, Tx, Window, speak_korean,
};
use crate::shared::{Port, Request, Seat};

/// Updates that one frame takes in. The rest waits for the next.
const AT_ONCE: usize = 4096;
/// How long a closed window waits until the last commands are written.
const LAST_COMMANDS: Duration = Duration::from_secs(1);

pub(crate) struct App {
    chat: Chat,
    sessions: Sessions,
    beside: Beside,
    /// Of the open session.
    servers: Servers,
    layout: Layout,
    /// Whether the start takes so long that the window says what it waits for.
    waited: bool,
    dialog: Option<Dialog>,
    /// The menu of what is needed now and then is open.
    menu: MenuState,
    /// Over everything else.
    approval: Approval,
    inbox: Inbox,
    desk: Desk,
    /// The list was asked for to see whether another session runs in this folder.
    looks_around: bool,
    /// The words that a session was picked for, until it is there.
    looks_for: Option<(String, String)>,
}

enum Dialog {
    /// Asks before this address is opened.
    Link(String),
    /// Asks before the server on this port is opened to the user's own browser. A yes counts from
    /// this time of the window's clock on.
    Offer(u16, f64),
    Shortcuts,
    Ask(Question),
    /// The name that this session gets, as it is typed.
    Name(SessionId, Box<TextEdit>),
}

#[derive(Clone, PartialEq, Eq)]
enum Question {
    End,
    /// The commits that are lost, as `KeptAnswer::Weighed` says it.
    Delete(SessionId, Option<u32>),
    /// The session runs in a process of another build.
    Restart,
}

/// Draws until the window is closed. `connect` makes a link that begins with a session, as
/// `piecrust_client::connect` does: with `open` at first, and again after a link was lost.
/// The file remembers which panels are open and how wide.
pub fn run(
    connect: impl Fn(Option<Open>) -> Link + 'static,
    open: Option<Open>,
    layout: Option<LayoutFile>,
) {
    show_window(connect, open, Layout::new(PANELS, layout));
}

/// With an icon for every panel that is planned. They lead nowhere.
#[cfg(feature = "tooling")]
pub fn run_with_planned_panels(
    connect: impl Fn(Option<Open>) -> Link + 'static,
    open: Option<Open>,
) {
    show_window(connect, open, Layout::new(&panels::planned::PLANNED, None));
}

fn show_window(
    connect: impl Fn(Option<Open>) -> Link + 'static,
    open: Option<Open>,
    layout: Layout,
) {
    let (inbox, forward) = Inbox::new();
    let (desk, ended) = real_desk(forward, connect, open);
    window(inbox, desk, layout).run();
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

/// The window as it is without a file of its layout.
#[cfg(test)]
pub(crate) fn test_window(inbox: Inbox, desk: Desk) -> Window<App> {
    window(inbox, desk, Layout::new(PANELS, None))
}

fn window(inbox: Inbox, desk: Desk, layout: Layout) -> Window<App> {
    speak_korean();
    let mut app = App {
        chat: Chat::new(commands::all(layout.panels)),
        sessions: Sessions::default(),
        beside: Beside::default(),
        servers: Servers::default(),
        layout,
        waited: false,
        dialog: None,
        menu: MenuState::default(),
        approval: Approval::default(),
        inbox,
        desk,
        looks_around: false,
        looks_for: None,
    };
    app.follow_desk();
    if app.desk.state() == State::Choosing {
        // The window cannot be too narrow for the list yet.
        app.layout.page = true;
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
        changed |= self.beside.follow();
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
        self.approval.leave(self.desk.is_opening());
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
        if matches!(self.dialog, Some(Dialog::Ask(_) | Dialog::Offer(..))) {
            self.dialog = None;
        }
    }

    fn update(&mut self, update: Update, tx: &mut Tx) {
        self.desk.take(&update);
        self.servers.take(&update);
        match update {
            Update::Attached {
                workspace, session, ..
            } => {
                self.show(workspace, *session, tx);
                self.list();
                self.looks_around = self.desk.is_new();
            }
            Update::Event(event) => {
                let settled = matches!(event, Event::RunSettled | Event::Announced(_));
                let named = matches!(event, Event::UserMessage(_)) && self.chat.title().is_none();
                // Something new came or changed its state. Text that grows does not move.
                if !matches!(event, Event::BlockGrew { .. } | Event::ToolOutput { .. }) {
                    tx.animated();
                }
                // Nothing is offered any more, and what is still on its way opens nothing.
                if matches!(event, Event::HarnessExited) {
                    self.beside.browser = Default::default();
                    self.dialog
                        .take_if(|dialog| matches!(dialog, Dialog::Offer(..)));
                }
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
                // The run may have changed what is on the page, and so may what PieCrust did after
                // it and tells of.
                if settled {
                    self.read_again();
                }
            }
            Update::Returned(prompt) => {
                self.chat.returned(&prompt);
                self.chat.tell(Text::new(
                    "세션이 받지 않은 글을 입력란에 돌려놓았습니다. 확인하고 다시 보내세요.",
                ));
            }
            Update::Found(_, found) => {
                if let Some(address) = self.beside.arrived(found) {
                    self.open_server(&address, tx);
                }
            }
            // `servers` has them.
            Update::Servers(_) => {}
            Update::Sessions(entries) => self.listed(entries),
            Update::Kept(kept, answer) => self.kept(kept, answer),
            Update::Approval(event) => {
                // What was approved may have changed it, too.
                if matches!(event, Decision::Ended { .. }) {
                    self.read_again();
                }
                let was_open = self.approval.is_open();
                // Whoever writes goes on writing, and opens it from the row below.
                if self.approval.take(event) && !self.chat.has_draft() {
                    self.approval.show();
                }
                if self.approval.is_open() {
                    self.dialog = None;
                    self.close_menus();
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
        self.beside = Beside::default();
        if let Some(panel) = self.layout.right() {
            (panel.read)(self);
        }
        self.dialog = None;
        self.close_menus();
        self.layout.page = false;
        self.looks_around = false;
        chat::focus(tx);
        if let Some((id, words)) = self.looks_for.take()
            && self.desk.id() == Some(&id)
        {
            self.chat.find(Some(&words), tx);
        }
    }

    /// What came of a request about a session that is kept.
    fn kept(&mut self, kept: Kept, answer: KeptAnswer) {
        match (kept, answer) {
            (Kept::Search(typed), KeptAnswer::Hits { hits, unread }) => {
                self.sessions.found(&typed, hits, unread);
            }
            (_, KeptAnswer::Renamed) => self.list(),
            (kept, KeptAnswer::Deleted(lines)) => {
                let said = lines.iter().map(Text::as_str);
                let said: Vec<&str> = ["세션을 지웠습니다"].into_iter().chain(said).collect();
                self.sessions.tell(Text::new(&said.join("\n")));
                self.list();
                if let Kept::Delete { id, .. } = kept
                    && let Some(sent) = self.desk.deleted(id.as_str())
                {
                    self.sent(sent);
                }
            }
            // More may have come since the user was asked the last time.
            (Kept::Weigh(id) | Kept::Delete { id, .. }, KeptAnswer::Weighed(weighed)) => {
                if self.approval.is_open() || self.dialog.is_some() {
                    // The user has gone on to something else.
                    self.sessions.tell(Text::new("세션을 지우지 않았습니다"));
                } else {
                    self.sessions.go_on();
                    self.close_menus();
                    self.dialog = Some(Dialog::Ask(Question::Delete(id, weighed)));
                }
            }
            (_, KeptAnswer::Refused(why)) => {
                self.sessions.failed();
                self.sessions.tell(why);
            }
            // No answer to what was asked.
            (_, KeptAnswer::Weighed(_) | KeptAnswer::Hits { .. }) => {}
        }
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
            Request::Run(name) => self.run(name, tx),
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
            Request::Name(id) => {
                let title = self.sessions.title(id.as_str()).unwrap_or_default();
                let mut name = TextEdit::new(title);
                name.set_selection(0, title.len());
                self.dialog = Some(Dialog::Name(id, Box::new(name)));
            }
            Request::OpenLink(address) => self.dialog = Some(Dialog::Link(address)),
            Request::Browse(port) => self.browse(port, tx),
            Request::Look(ask) => drop(self.look(ask)),
            Request::Mention(file) => {
                self.chat.mention(&file);
                // Where the panel is beside the conversation, it stays.
                if self.layout.covers() {
                    self.go_back(tx);
                }
                chat::focus(tx);
            }
            Request::Write(prompt) => {
                self.chat.returned(prompt);
                self.go_back(tx);
                chat::focus(tx);
            }
            Request::Leave => {
                if !self.go_back(tx) {
                    chat::focus(tx);
                }
            }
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

    /// Opens a server that the user has agreed to offer before, and otherwise asks first.
    fn browse(&mut self, port: u16, tx: &mut Tx) {
        let server = self
            .servers
            .list()
            .iter()
            .find(|server| server.port == port);
        let running = server.filter(|server| server.running);
        match running.map(|server| server.address.clone()) {
            Some(Some(address)) => self.open_server(&address, tx),
            Some(None) => {
                let from = tx.clock() + tx.double_click_interval();
                // A frame then, so that the clock of the window has got there.
                tx.wake_at(from);
                self.dialog = Some(Dialog::Offer(port, from));
            }
            None => {}
        }
    }

    /// The user has read the warning and said yes.
    fn offer(&mut self, tx: &mut Tx) {
        let Some(Dialog::Offer(port, from)) = self.dialog else {
            return;
        };
        // The second click of a double click may land on the button before anything was read.
        if tx.clock() < from {
            return;
        }
        self.close_dialog(tx);
        self.beside.browser.why = None;
        if self.look(Ask::Offer(port)) {
            self.beside.browser.asked = Some(port);
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "only for the user's own press, and only what was offered after the warning"
    )]
    fn open_server(&mut self, address: &str, tx: &mut Tx) {
        let failed = tx.open_url(address).is_err();
        self.beside.browser.why = failed.then(|| Text::new("브라우저를 열지 못했습니다"));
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
                self.layout.page = false;
                match self.sessions.words(&id) {
                    Some(words) => self.chat.find(Some(&words), tx),
                    None => chat::focus(tx),
                }
                return;
            }
            Command::Open(open) => {
                self.looks_for = match &open {
                    Open::Existing(id) => Some(id.clone()).zip(self.sessions.words(id)),
                    Open::New(_) => None,
                };
                self.desk.open(open)
            }
            Command::Kept(kept) => {
                self.sessions.asked(&kept);
                let sent = self.desk.send(Command::Kept(kept));
                if let Err(why) = sent {
                    self.sessions.failed();
                    self.sessions.tell(Text::new(why));
                }
                return;
            }
            Command::Order(order) => self.desk.order(self.chat.session(), order),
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
                .say("멈출 작업이 없습니다. 띄워 둔 서버까지 끝내려면 더 보기에서 세션을 끝내세요");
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
        self.close_dialog(tx);
        self.send(
            match question {
                Question::End => Command::End,
                Question::Delete(id, told) => Command::Kept(Kept::Delete { id, told }),
                Question::Restart => Command::Restart,
            },
            tx,
        );
        self.follow_desk();
    }

    /// The keyboard goes back to where the dialog came from.
    fn close_dialog(&mut self, tx: &mut Tx) {
        match self.dialog.take() {
            Some(Dialog::Name(id, _) | Dialog::Ask(Question::Delete(id, _))) => {
                sessions::focus_on(&id, tx);
            }
            // Its panel may cover the conversation, and a second Enter shall not land in the input.
            Some(Dialog::Offer(..)) => browser::focus(tx),
            _ => chat::focus(tx),
        }
    }

    fn rename(&mut self, tx: &mut Tx) {
        let Some(Dialog::Name(id, name)) = &self.dialog else {
            return;
        };
        let (id, name) = (id.clone(), name.text.clone());
        self.close_dialog(tx);
        self.send(Command::Kept(Kept::Rename { id, name }), tx);
    }

    /// Opens the field over the conversation, which has to be in sight.
    fn find(&mut self, tx: &mut Tx) {
        while self.go_back(tx) {}
        self.chat.find(None, tx);
    }

    /// Asks for what a panel shows, or tells the panel why nobody can be asked. Returns whether
    /// an answer will come.
    fn look(&mut self, ask: Ask) -> bool {
        let sent = self.desk.send(Command::Ask(ask.clone()));
        if let Err(why) = sent {
            self.beside.arrived(Found::failed(&ask, Text::new(why)));
        }
        sent.is_ok()
    }

    /// What the open panel on the right shows, and what the icons there say.
    fn read_again(&mut self) {
        for panel in self.layout.on(Side::Right) {
            if panel.sign.is_some() || self.layout.shows(panel) {
                (panel.read)(self);
            }
        }
    }

    /// What the icon of a panel does, and its shortcut.
    fn toggle(&mut self, panel: &'static Panel, tx: &mut Tx) {
        let open = !self.layout.shows(panel);
        self.layout.show(panel, open);
        self.layout.save();
        if open {
            (panel.read)(self);
        }
        // Beside the conversation, what belongs to it leaves it the keyboard.
        if open && (panel.side == Side::Left || self.layout.covers()) {
            (panel.focus)(tx);
        } else {
            chat::focus(tx);
        }
    }

    /// Leaves the page that hides the conversation, if one does.
    fn go_back(&mut self, tx: &mut Tx) -> bool {
        let layout = &self.layout;
        let page = layout.left().filter(|_| layout.narrow());
        let over = layout.right().filter(|_| layout.covers());
        let Some(panel) = page.or(over) else {
            return false;
        };
        self.toggle(panel, tx);
        true
    }

    /// Whether the session still runs, so that it can be ended.
    fn lives(&self) -> bool {
        self.desk.state() == State::Attached && self.chat.turn() != Turn::Ended
    }

    /// Asks first. Nothing in the window ends a session at once.
    fn ask_to_end(&mut self) {
        if self.lives() {
            self.dialog = Some(Dialog::Ask(Question::End));
        }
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
            Key::Escape if self.chat.close_find() => chat::focus(tx),
            Key::Escape => self.stop(),
            Key::PageUp => chat::scroll(-1, tx),
            Key::PageDown => chat::scroll(1, tx),
            Key::Command('n') => self.ask(Request::New, tx),
            Key::Command('f') if !key.mods.shift => self.find(tx),
            Key::Command('/') => self.dialog = Some(Dialog::Shortcuts),
            Key::Command(letter)
                if let Some(panel) = self.layout.of_key(*letter, key.mods.shift) =>
            {
                self.toggle(panel, tx);
            }
            _ => return false,
        }
        self.close_menus();
        true
    }

    fn close_menus(&mut self) {
        self.menu.close();
        self.chat.menus.close();
        self.sessions.close_menu();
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
    #[cfg(all(test, unix))]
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
}
