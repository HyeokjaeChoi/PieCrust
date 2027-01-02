//! The window: which pages are in it, where a key goes, and what the session process hears.

mod branch;
mod choices;
mod commands;
mod inbox;
mod key_page;
mod panels;
mod ui;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant, SystemTime};

use branch::{Branching, Place};
#[cfg(test)]
pub(crate) use choices::Outside;
use choices::{Choices, chord, latin};
pub(crate) use inbox::{Forward, Inbox};
use key_page::{KeyPage, Keys};
use panels::{Beside, Layout, PANELS, Panel, Side};
use piecrust_client::approval::{Answer, Event as Decision};
use piecrust_client::attach::{Attachment, Folders, Upload};
use piecrust_client::branching::Prompt;
use piecrust_client::browser::{Copied as FromPage, Input, Mouse, ToBrowser};
use piecrust_client::jobs::{self, Inside};
use piecrust_client::parts::{self, Made};
use piecrust_client::plugins::Manage;
use piecrust_client::points::At;
use piecrust_client::pull::PullFound;
use piecrust_client::review::Review;
use piecrust_client::voice::Dictation;
use piecrust_client::{
    Ask, Command, Desk, Found, Kept, KeptAnswer, KeyStore, LayoutFile, Link, NOT_LISTED, Notice,
    Open, Pause, Servers, SessionEntry, SessionId, SettingsFile, SignInCard, State, Update, Watch,
    Weighed, export_name, mcp_follow,
};
use piecrust_core::cost::Switch;
use piecrust_core::images::{self, Choice};
use piecrust_core::status::{Order, Report};
use piecrust_core::{Event, FilePath, SECRETS, Session, Text, Turn};

use crate::features::approval::{self, Approval};
use crate::pages::browser;
use crate::pages::chat::{self, Chat};
use crate::pages::environment;
use crate::pages::files;
use crate::pages::pull;
use crate::pages::sessions::{self, Sessions};
use crate::pages::terminal;
use crate::shared::kit::theme::{PATIENCE, S2, SMALLEST, WINDOW};
use crate::shared::kit::{
    AppSpec, Copied, FAMILIES, FONTS, FileDialogOptions, FileDialogResult, Ime, Key, KeyEvent,
    MenuState, Sign, Spring, Steps, TextEdit, Tx, Window, on_click, speak_korean,
};
use crate::shared::sight::{Held, Sight, hold, pressed_at};
use crate::shared::{Change, Port, Request, Seat, panel};

/// What the panel of the browser says when something of a page is in the message and the message
/// is out of its sight.
const TAKEN_IN: &str = "대화에 넣었습니다";
/// Updates that one frame takes in. The rest waits for the next.
const AT_ONCE: usize = 4096;
/// How long a closed window waits until the last commands are written.
const LAST_COMMANDS: Duration = Duration::from_secs(1);
/// Seconds after which the reading aloud goes on to its next sentence.
const READ_AGAIN: f64 = 0.2;

pub(crate) struct App {
    chat: Chat,
    sessions: Sessions,
    beside: Beside,
    /// Where the body of the panel of the instructions is, as last laid out. It stays when
    /// another session comes: nothing lays it out again then.
    guidance_body: [f32; 4],
    /// Of the open session.
    servers: Servers,
    layout: Layout,
    /// How high what lies below the page and the panels is.
    foot: f32,
    /// Whether the start takes so long that the window says what it waits for.
    waited: bool,
    dialog: Option<Dialog>,
    /// The menu of what is needed now and then is open.
    menu: MenuState,
    /// The menu of the panels that have no icon of their own in the rail is open.
    more_panels: MenuState,
    choices: Choices,
    /// Where the key of a maker is put.
    keys: Keys,
    /// Over everything else.
    approval: Approval,
    /// When something from the session last changed what the window shows.
    changed: f64,
    /// When the app last moved the keyboard by itself.
    moved: Option<f64>,
    /// The last key, wherever it went. `None` is what an input method made of some.
    pause: Pause<Option<KeyEvent>>,
    /// The clock of the keys counts from this one on.
    first_key: Option<Instant>,
    /// The terminal went from under the fingers. What was meant for the shell goes nowhere, until
    /// the pointer is pressed, or the keys have paused and something has the keyboard.
    strays: bool,
    /// The last press was one of a key and not of the pointer.
    by_keys: bool,
    /// The pointer has not moved since the last key.
    rests: bool,
    /// Where a control was that had the keyboard and is gone.
    lost: Option<&'static str>,
    inbox: Inbox,
    desk: Desk,
    /// The list was asked for to see whether another session runs in this folder.
    looks_around: bool,
    /// When the list of sessions is asked for again, while a part runs, on the clock of the
    /// window.
    parts_due: Option<f64>,
    /// The words that a session was picked for, until it is there.
    looks_for: Option<(String, String)>,
    /// The request for a new session that is on its way.
    branching: Option<Branching>,
    /// The message that goes into the input of this session once it is there, and whether files
    /// were put back for it.
    brings: Option<(SessionId, Prompt, bool)>,
    /// The place opens if files can be put back, though there is no message to branch before.
    looks_back: bool,
    /// The button beside the branch of the session.
    copied: Copied,
}

enum Dialog {
    /// Asks before this address is opened.
    Link(String, Held),
    /// Asks before the server on this port is opened to the user's own browser.
    Offer(u16, Held),
    /// Asks before the user's own browser opens the page of this card.
    SignIn(Box<SignInCard>, Yes),
    /// Asks before the web search is turned on, with the switch whose words are shown.
    Search(Box<Switch>, Yes),
    /// Asks before images are made, and of which company: those that were offered, and the marked
    /// one.
    Images(Vec<Choice>, usize, Yes),
    /// What becomes of what a maker gets, and the field for its key.
    Key(Box<KeyPage>),
    Shortcuts,
    Ask(Question, Held),
    /// The name that this session gets, as it is typed.
    Name(SessionId, Box<TextEdit>),
    /// A new session from an earlier message, and putting files back.
    Branch(Box<Place>),
    Settings,
    Doctor,
}

impl Dialog {
    /// The question that it asks, if it asks one.
    fn held(&mut self) -> Option<&mut Held> {
        match self {
            Self::Link(_, held) | Self::Offer(_, held) | Self::Ask(_, held) => Some(held),
            Self::SignIn(_, yes) | Self::Search(_, yes) | Self::Images(_, _, yes) => {
                Some(&mut yes.held)
            }
            Self::Branch(place) => Some(&mut place.held),
            Self::Key(_) | Self::Shortcuts | Self::Name(..) | Self::Settings | Self::Doctor => None,
        }
    }
}

/// When the yes of a dialog counts: as [`Held`] says, and not before the end of what it is about
/// was in sight.
#[derive(Default)]
struct Yes {
    held: Held,
    /// Whether all was in sight once. `None` until it is known whether it is.
    read: Option<bool>,
}

impl Yes {
    fn counts(&self, tx: &Tx) -> bool {
        self.read == Some(true) && self.held.meant(tx)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Question {
    End,
    /// What is lost.
    Delete(SessionId, Weighed),
    /// The session runs in a process of another build.
    Restart,
    /// The plugin of this name goes.
    RemovePlugin(Text),
}

/// Draws until the window is closed. `connect` makes a link that begins with a session, as
/// `piecrust_client::connect` does: with `open` at first, and again after a link was lost.
/// The layout file remembers which panels are open and how wide, the settings file what the user
/// chose. `keys` takes the key that the user puts in, and without it the window has no field for
/// one: `piecrust_client::system_keys` in the program itself, and never in a test.
pub fn run(
    connect: impl Fn(Option<Open>) -> Link + 'static,
    open: Option<Open>,
    layout: Option<LayoutFile>,
    settings: Option<SettingsFile>,
    keys: Option<KeyStore>,
) {
    let layout = Layout::new(PANELS, layout);
    show_window(connect, open, layout, settings, system_voice(), keys);
}

fn system_voice() -> Option<Dictation> {
    std::env::home_dir().map(|home| Dictation::new(&home))
}

/// With this voice input in the place of the one of the system.
#[cfg(feature = "tooling")]
pub fn run_with_voice(
    connect: impl Fn(Option<Open>) -> Link + 'static,
    open: Option<Open>,
    voice: Dictation,
) {
    let layout = Layout::new(PANELS, None);
    show_window(connect, open, layout, None, Some(voice), None);
}

/// With an icon for every panel that is planned. They lead nowhere.
#[cfg(feature = "tooling")]
pub fn run_with_planned_panels(
    connect: impl Fn(Option<Open>) -> Link + 'static,
    open: Option<Open>,
) {
    let layout = Layout::new(&panels::planned::PLANNED, None);
    show_window(connect, open, layout, None, system_voice(), None);
}

fn show_window(
    connect: impl Fn(Option<Open>) -> Link + 'static,
    open: Option<Open>,
    layout: Layout,
    settings: Option<SettingsFile>,
    voice: Option<Dictation>,
    keys: Option<KeyStore>,
) {
    let (inbox, forward) = Inbox::new();
    let (desk, ended) = real_desk(forward, connect, open);
    let choices = Choices::new(layout.panels, settings);
    // Before the window runs, so that a click that starts it is heard too.
    let clicked = inbox.clicks();
    on_click(move |click| clicked(click.id));
    // On this thread the window draws, so code is coloured beside it from here on.
    piecrust_colour::work_beside(inbox.wakes());
    window(inbox, desk, layout, voice, choices, keys).run();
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

/// The window as it is without a file of its layout. It tells `outside` in place of the system.
#[cfg(test)]
pub(crate) fn test_window(
    inbox: Inbox,
    desk: Desk,
    settings: Option<SettingsFile>,
    outside: std::rc::Rc<dyn Fn(Outside<'_>)>,
    keys: Option<KeyStore>,
) -> Window<App> {
    let mut choices = Choices::new(PANELS, settings);
    choices.outside = outside;
    window(inbox, desk, Layout::new(PANELS, None), None, choices, keys)
}

fn window(
    inbox: Inbox,
    desk: Desk,
    layout: Layout,
    voice: Option<Dictation>,
    choices: Choices,
    keys: Option<KeyStore>,
) -> Window<App> {
    speak_korean();
    let mut app = App {
        chat: Chat::new(commands::all(layout.panels, &choices)),
        sessions: Sessions::default(),
        beside: Beside::default(),
        guidance_body: [0.0; 4],
        servers: Servers::default(),
        layout,
        foot: 0.0,
        waited: false,
        dialog: None,
        menu: MenuState::default(),
        more_panels: MenuState::default(),
        choices,
        keys: Keys::new(keys),
        approval: Approval::default(),
        changed: -1.0,
        moved: None,
        pause: Pause::default(),
        first_key: None,
        strays: false,
        by_keys: false,
        rests: false,
        lost: None,
        inbox,
        desk,
        looks_around: false,
        parts_due: None,
        looks_for: None,
        branching: None,
        brings: None,
        looks_back: false,
        copied: Copied::default(),
    };
    app.chat.status = app.choices.settings.status.clone();
    app.chat.set_vim(app.choices.settings.vim);
    app.listens(voice);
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
        setup: Some(|app: &mut App, waker| {
            app.chat.decodes(waker.clone());
            app.beside.browser.wakes(waker.clone());
            app.inbox.open(waker);
        }),
        poll: Some(App::poll),
        on_key: Some(App::key),
        ..AppSpec::without_init("PieCrust", WINDOW, ui::view)
    };
    let scheme = app.choices.scheme();
    spec.with_state(app)
        .color_scheme(scheme)
        // Before whatever has the keyboard.
        .on_key_capture(App::hushed)
        // For the one place that draws its own caret: the terminal.
        .on_ime(App::ime)
        // A quit ends the process without dropping anything: what records or reads ends here.
        .on_quit(|app, _| app.listens(None))
}

impl App {
    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        let mut signs = None;
        for _ in 0..AT_ONCE {
            let Ok(update) = self.inbox.updates.try_recv() else {
                break;
            };
            signs.get_or_insert_with(|| (self.signs(), self.beside.job_rows()));
            changed = true;
            // Text that grows moves nothing under the keyboard.
            let grows = matches!(
                &update,
                Some(Update::Event(
                    Event::BlockGrew { .. } | Event::ToolOutput { .. }
                ))
            );
            if !grows {
                self.changed = now;
            }
            match update {
                Some(update) => self.update(update, tx),
                None => self.link_lost(tx),
            }
        }
        // Nothing moves for what only arrived. A sign that changes does, and a list that gets other
        // rows than it had. With the first answer about the host commands all of their panel is at
        // its place at once: it had nothing there to make way for them.
        if signs.is_some_and(|(before, rows)| {
            let now = self.beside.job_rows();
            let first = rows.is_none() && now.is_some();
            !first && (before != self.signs() || rows != now)
        }) {
            tx.animated();
        }
        changed |= piecrust_colour::here().take();
        self.follow_desk();
        if let Some(session) = self.inbox.take_click() {
            changed = true;
            (self.choices.outside)(choices::Outside::Front);
            // It may show another one by now.
            if self.desk.id() != Some(session.as_str()) {
                self.send(Command::Open(Open::Existing(session)), tx);
            }
        }
        if !self.waited {
            let patience = f64::from(PATIENCE);
            self.waited = now >= patience;
            changed |= self.waited;
            tx.wake_at(patience);
        }
        changed |= self.approval.tick(now, Self::approval_port(), tx);
        // Whatever the press was for has taken the keyboard by now, if it takes it.
        if let Some(place) = self.lost.take()
            && tx.focused().is_none()
            && !self.approval.is_open()
            && self.dialog.is_none()
        {
            panel::keep_keyboard(place, tx);
        }
        if let Some(waits) = self.approval.take_news() {
            // No word of the request: the system may show the title anywhere.
            tx.set_title(if waits {
                "(승인 1) PieCrust"
            } else {
                "PieCrust"
            });
        }
        changed |= self.beside.follow();
        changed |= self.follow_store(now, tx);
        // Behind a page or a dialog nothing would say that the microphone is on.
        if self.is_covered() {
            changed |= self.chat.cover_dictation();
        }
        changed |= panels::tick(self, now, tx);
        // Under a card nothing of the question is seen.
        if !self.approval.is_open()
            && let Some(held) = self.dialog.as_mut().and_then(Dialog::held)
        {
            held.turn(tx, |app: &mut Self| {
                app.dialog.as_mut().and_then(Dialog::held)
            });
        }
        changed |= self.choices.steps.copied.tick(now);
        changed |= self.copied.tick(now);
        if let Some(ask) = self.chat.asks() {
            changed = true;
            self.look(ask);
        }
        changed |= self.chat.tick(now, tx);
        let covered = self.approval.is_open() || self.is_covered();
        changed |= self
            .chat
            .files(now, covered, tx, |app: &mut App| app.chat.sight());
        let visible = !covered && tx.window_visible();
        self.chat
            .look_at_log(visible, tx, |app: &mut Self| &mut app.chat);
        if let Some(request) = self.chat.send_heard(self.approval.is_open()) {
            changed = true;
            self.ask(request, tx);
        }
        // The card takes the keys, so a recording ends with what it has. Words under it are
        // not seen.
        if self.approval.is_open() {
            self.chat.cut_dictation();
        } else {
            self.chat.words_seen();
        }
        changed |= self.chat.read_aloud(self.approval.waits());
        if self.chat.is_reading() {
            tx.wake_at(now + READ_AGAIN);
        }
        // After the card: beside an open one the page hears nothing more.
        changed |= self.follow_browser(now, tx);
        changed
    }

    /// The press on the button of a file: the panel of the browser comes forward, and hears which
    /// file it is to ask for.
    fn view_file(&mut self, file: FilePath, tx: &mut Tx) {
        if !self.approval.is_open() && !self.desk.is_opening() {
            self.beside.browser.view_file(file);
            self.open("browser", tx);
        }
    }

    /// Says what the browser of the session process is to hear of this window by itself: that it
    /// watches, where the pointer has gone, and what was drawn.
    fn follow_browser(&mut self, now: f64, tx: &mut Tx) -> bool {
        let seen = panels::sees_browser(&self.layout);
        // Nor does a press wait over into another session.
        if self.desk.is_opening() {
            self.beside.browser.unasked();
        }
        let covered = self.approval.is_open();
        let asked = seen && !covered && self.dialog.is_none() && !self.panel_covered();
        let asked = asked && self.choices.in_front;
        fn sight(app: &mut App) -> &mut Sight {
            &mut app.beside.browser.sight
        }
        let counts = self.beside.browser.tick(now, asked, sight, tx);
        let (say, changed) = self.beside.browser.follow(seen, covered, now, tx);
        for message in say {
            match message {
                // The next one may come when this one is on the screen.
                ToBrowser::Drawn(_) => {
                    tx.after_presented(move |app: &mut Self, _, _| app.tell(message));
                }
                message => self.tell(message),
            }
        }
        changed || counts
    }

    /// For the browser. Beside an open card it hears only that this window looks or looks no more:
    /// nothing that the user does, not even a press on a button that had the keyboard before.
    fn tell(&mut self, message: ToBrowser) {
        let looks = matches!(
            message,
            ToBrowser::Watch { .. }
                | ToBrowser::Leave
                | ToBrowser::Drawn(_)
                | ToBrowser::Input(Input::LetGo)
        );
        if looks || !self.approval.is_open() {
            // What the panel itself said is over with the next thing that the user does. A move
            // is nothing done, and letting a button or a key go is the end of what was done.
            let goes_on = matches!(
                message,
                ToBrowser::Input(
                    Input::Mouse {
                        does: Mouse::Moves | Mouse::LetsGo,
                        ..
                    } | Input::Key { down: false, .. }
                )
            );
            if !looks && !goes_on {
                self.beside.browser.said = None;
            }
            // Without a link there is nobody to hear it.
            self.desk.send(Command::Browser(message)).ok();
        }
    }

    /// What the icons of the panels show.
    fn signs(&self) -> Vec<Option<Sign>> {
        let shown = |panel: &Panel| panel.sign.and_then(|sign| sign(self));
        self.layout.panels.iter().map(shown).collect()
    }

    /// The pages show what the desk knows.
    fn follow_desk(&mut self) {
        self.chat.seat = Seat {
            state: self.desk.state(),
            opening: self.desk.is_opening(),
            known: self.desk.id().is_some(),
        };
        self.sessions.mark(self.desk.id(), self.chat.goes_on());
        self.approval.leave(self.desk.is_opening());
    }

    /// The conversation stays, and so does what was typed.
    fn link_lost(&mut self, tx: &mut Tx) {
        self.desk.lost();
        self.beside.browser.unwatched();
        // There was no session yet that would have given it the keyboard, and Enter tries again.
        if self.desk.id().is_none() {
            self.follow_desk();
            self.to_input(tx);
        }
        self.sessions.failed();
        self.looks_around = false;
        self.looks_back = false;
        self.beside.parts.lost();
        if let Some(page) = &mut self.beside.pull {
            page.state.lost();
        }
        if let Some(asked) = self.branching.take() {
            self.chat.tell(asked.unanswered());
        }
        if self.approval.forget() {
            self.chat.tell(Text::new(
                "연결이 끊겨 승인에 답할 수 없습니다. 아직 기다리면 다시 연결했을 때 다시 묻습니다.",
            ));
        }
        self.sessions.failed();
        self.looks_around = false;
        if matches!(
            self.dialog,
            Some(
                Dialog::Ask(..)
                    | Dialog::Branch(_)
                    | Dialog::Offer(..)
                    | Dialog::SignIn(..)
                    | Dialog::Search(..)
                    | Dialog::Images(..)
            )
        ) {
            self.dialog = None;
        }
    }

    fn update(&mut self, update: Update, tx: &mut Tx) {
        self.desk.take(&update);
        self.servers.take(&update);
        match update {
            Update::Attached {
                id,
                workspace,
                folder,
                session,
            } => {
                let again = self.layout.attached(&id);
                // What was typed for a pull request outlives the connection.
                let typed = self.beside.pull.take().filter(|_| again);
                self.show(workspace, folder, *session, tx);
                self.beside.pull = typed.map(pull::Page::again);
                self.list();
                self.looks_around = self.desk.is_new();
            }
            Update::Event(event) => {
                let before = self.choices.watch.before(self.chat.session(), &event);
                let settled = matches!(event, Event::RunSettled | Event::Announced(_));
                let named = matches!(event, Event::UserMessage(_)) && self.chat.title().is_none();
                // Something new came or changed its state. Text that grows does not move.
                if !matches!(event, Event::BlockGrew { .. } | Event::ToolOutput { .. }) {
                    tx.animated();
                }
                // Nothing is offered any more, and what is still on its way opens nothing.
                if matches!(event, Event::HarnessExited) {
                    self.beside.browser.unoffered();
                    self.dialog
                        .take_if(|dialog| matches!(dialog, Dialog::Offer(..) | Dialog::SignIn(..)));
                }
                self.apply(event);
                if let Some(notice) = self.choices.watch.after(before, self.chat.session()) {
                    self.choices.tell(notice, self.desk.id());
                }
                let ended = self.chat.turn() == Turn::Ended;
                // Another window has ended it.
                if ended && matches!(self.dialog, Some(Dialog::Ask(Question::End, _))) {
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
            // Nobody wrote it, so it does not go into the input.
            Update::Returned(prompt) if jobs::stops(&prompt) => {
                self.chat.say(jobs::NOT_STOPPED);
            }
            Update::Returned(prompt) => {
                self.chat.refused(&prompt);
                self.chat.tell(Text::new(
                    "세션이 받지 않은 글을 입력란에 돌려놓았습니다. 확인하고 다시 보내세요.",
                ));
            }
            Update::Found(Ask::Branch(asked), Found::Branch(answer)) => {
                self.branched(At::Message(asked.before), Some(&asked.id), answer);
            }
            Update::Found(Ask::TakeBack { run, .. }, Found::TakeBack(answer)) => {
                self.branched(At::Restore(run), None, answer);
            }
            // The user asked for it: it goes behind what is in the input, and they send it or
            // not.
            Update::Found(_, Found::Pull(PullFound::Log(Ok(log)))) => {
                self.chat.returned(&log);
                self.chat.log_came();
                if self.layout.covers() {
                    self.go_back(tx);
                }
                self.to_input(tx);
                self.chat
                    .report("로그를 입력란에 넣었습니다. 읽고 고친 뒤 보내세요");
            }
            Update::Found(_, Found::Points(at, look)) => self.files_arrived(at, look),
            Update::Found(_, Found::WaysBack(ways)) => self.ways_arrived(ways),
            Update::Found(ask @ Ask::Aside(_), found) => self.aside_arrived(&ask, &found),
            Update::Found(ask, found) => {
                let next = mcp_follow(&found);
                if let Some((port, address)) = self.found(&ask, found) {
                    // The user's browser would get the keyboard, and the rest of the key.
                    if self.takes_a_key() {
                        let why = "API key 창이 열려 있어 열지 않았습니다. 다시 누르세요";
                        self.beside.browser.why = Some((port, Text::new(why)));
                    } else {
                        self.open_server(port, &address, tx);
                    }
                }
                // The question does not outlive what it was about.
                if matches!(&self.dialog, Some(Dialog::SignIn(card, ..)) if !self.beside.mcp.has(card))
                {
                    self.close_dialog(tx);
                }
                if let Some(next) = next {
                    self.look(next);
                }
                // The workspace is another one now.
                if matches!(ask, Ask::Review(Review::Discard(_) | Review::Undo(_))) {
                    self.read_again();
                }
            }
            // `servers` has them.
            Update::Servers(_) => {}
            Update::Browser(browser) => self.beside.browser.take(*browser),
            Update::Picture(picture) => self.beside.browser.pictured(picture),
            Update::Copied(FromPage(text)) => {
                let card = self.approval.is_open();
                browser::copied(self, panels::BROWSER_PORT, &text, card, tx);
            }
            // Of a session that is being left, and the input stays for the next one.
            Update::Taken(_) if self.desk.is_opening() => {}
            Update::Taken(taken) => {
                let words = taken.quoted();
                let picture = Upload {
                    name: String::new(),
                    data: taken.jpeg,
                };
                let picture = picture.bytes().filter(|jpeg| !jpeg.is_empty());
                self.take_in(Some(&words), picture.map(|jpeg| ("요소.jpg", jpeg)));
            }
            Update::Sessions(entries) => self.listed(entries),
            Update::PartOpened(id, opened) => {
                self.beside.parts.opened(id, opened);
                // A link that is gone has no list, and the page says it otherwise.
                self.desk.send(Command::ListSessions).ok();
            }
            Update::Kept(kept, answer) => self.kept(kept, answer),
            Update::Approval(event) => {
                // What was approved may have changed it, too.
                if matches!(event, Decision::Ended { .. }) {
                    self.read_again();
                }
                // A host command starts with the yes.
                if matches!(event, Decision::Approved(_)) {
                    self.look(Ask::Commands);
                }
                let was_open = self.approval.is_open();
                let at_a_shell = self.beside.terminal.takes_input()
                    || (was_open && self.approval.is_over_shell());
                // It says yes also when a question is gone.
                let other = self.approval.take(event);
                if other && self.approval.waits() {
                    self.choices.tell(Notice::Approval, self.desk.id());
                }
                // Whoever writes goes on writing, and opens it from the row below. Over a key that
                // is being typed it would take the rest of it, so the page of the key says that
                // it waits, and gives way when it closes.
                if other && !self.chat.has_draft() && !self.takes_a_key() {
                    self.approval.show_over(at_a_shell);
                }
                if self.approval.is_open() {
                    self.dialog = None;
                    self.close_menus();
                } else if was_open {
                    self.leave_card(tx);
                }
            }
            Update::OtherBuild => {
                self.show(Text::default(), Folders::default(), Session::default(), tx);
                // The line above the input asks it too.
                if !self.takes_a_key() {
                    self.dialog = Some(Dialog::Ask(Question::Restart, Held::default()));
                }
            }
            Update::Problem(problem) => {
                self.sessions.failed();
                if problem.as_str().starts_with(NOT_LISTED) {
                    self.sessions.not_read();
                }
                self.chat.tell(problem);
            }
            Update::Diagnosis(checks) => {
                self.choices.checks = Some(checks);
                // It was waited for, so it fades in where it was asked for.
                tx.animated();
            }
        }
        // What the question was asked with is not there any more: somebody else turned it on, or
        // the session takes no order. Another session or an approval that came up has dropped the
        // question above, and the keyboard stays with them.
        let session = self.chat.session();
        let moot = match &self.dialog {
            Some(Dialog::Search(asked, _)) => {
                environment::switch(session).as_ref() != Some(asked.as_ref())
            }
            Some(Dialog::Images(asked, ..)) => {
                environment::painters(session).as_ref() != Some(asked)
            }
            _ => false,
        };
        if moot {
            self.close_dialog(tx);
        }
    }

    /// Takes the event in, and says so if it tells that a job inside has ended.
    fn apply(&mut self, event: Event) {
        let of_jobs = matches!(
            &event,
            Event::Reported(Report::Note { key, .. }) if key == jobs::NOTE
        );
        let before = of_jobs.then(|| Inside::read(self.chat.session()));
        // The session has taken a goal: the form that asked for it begins anew.
        if matches!(event, Event::Ordered(Order::Goal { .. })) {
            self.beside.new_goal();
        }
        self.chat.apply(event);
        if let Some(Ok(before)) = before
            && let Ok(after) = Inside::read(self.chat.session())
            && after.ended_since(&before)
        {
            self.chat.report(jobs::ENDED);
        }
    }

    /// Something of a page into the message that is being written. The user reads it there and
    /// sends it, or not. Where the panel lies over the message, the panel says what became of it.
    fn take_in(&mut self, words: Option<&str>, picture: Option<(&str, Vec<u8>)>) {
        let (mut went, mut whys) = (false, Vec::new());
        if let Some(words) = words {
            match self.chat.quote(words) {
                Ok(()) => went = true,
                Err(why) => {
                    self.chat.say(why);
                    whys.push(why.to_owned());
                }
            }
        }
        if let Some((name, bytes)) = picture {
            match self
                .chat
                .attach_file(Attachment::new(name.to_owned(), bytes))
            {
                None => went = true,
                Some(why) => whys.push(why),
            }
        }
        let said = went.then(|| TAKEN_IN.to_owned()).into_iter().chain(whys);
        let said = said.collect::<Vec<_>>().join("\n");
        self.beside.browser.said = self.layout.covers().then(|| Text::new(&said));
    }

    /// The extension takes the prompt, so it is no message of the conversation, and what is in the
    /// input stays there.
    fn stop_job(&mut self, stop: String) {
        // The session would drop it without a word.
        if !self.chat.session().takes_prompts() {
            self.chat.say(jobs::NOT_STOPPED);
        } else if let Err(why) = self.desk.send(Command::Submit(stop)) {
            self.chat.say(why);
        }
    }

    fn show(&mut self, workspace: Text, folder: Folders, session: Session, tx: &mut Tx) {
        self.approval.forget();
        self.choices.watch = Watch::default();
        self.chat.attach(workspace, folder, session);
        // The answer to a click, only later. Nothing else that arrives moves.
        tx.animated();
        let browser = std::mem::take(&mut self.beside.browser);
        self.beside = self.beside.anew();
        self.beside.browser = browser.forgotten();
        // A host command may run already, and the icon of the jobs has to count it.
        if self.chat.turn() == Turn::Running {
            self.read_again();
        } else if let Some(panel) = self.layout.right() {
            (panel.read)(self);
        }
        if !self.takes_a_key() {
            self.dialog = None;
        }
        self.close_menus();
        self.layout.page = false;
        self.looks_around = false;
        self.to_input(tx);
        if let Some((id, words)) = self.looks_for.take()
            && self.desk.id() == Some(&id)
        {
            self.chat.find(Some(&words), tx);
        }
        // What was asked of another session is not answered here.
        let of = self.desk.id();
        if let Some(asked) = self.branching.take_if(|asked| asked.of() != of) {
            self.chat.tell(asked.unanswered());
        }
        self.looks_back = false;
        if let Some((id, prompt, files)) = self.brings.take()
            && self.desk.id() == Some(id.as_str())
        {
            if self.chat.has_draft() {
                self.chat.tell(Text::new(
                    "쓰던 글이 있어 메시지를 입력란에 넣지 않았습니다. 메시지는 앞 세션에 있습니다",
                ));
                return;
            }
            self.chat.returned(&prompt.written);
            if prompt.had_files {
                self.chat.tell(Text::new(
                    "그때 첨부한 파일은 함께 오지 않습니다. 필요하면 다시 첨부하세요",
                ));
            } else if !files {
                self.chat.report(branch::OPENED);
            }
        }
    }

    /// What came of a request about a session that is kept.
    fn kept(&mut self, kept: Kept, answer: KeptAnswer) {
        match (kept, answer) {
            (Kept::Search(typed), KeptAnswer::Hits { hits, unread }) => {
                self.sessions.found(&typed, hits, unread);
            }
            (_, KeptAnswer::Renamed) => self.list(),
            (_, KeptAnswer::Exported(file)) => {
                self.sessions.go_on();
                let said = format!("저장했습니다. {SECRETS}: {}", file.as_str());
                self.chat.tell(Text::new(&said));
            }
            (_, KeptAnswer::Imported(id)) => {
                self.sessions.go_on();
                self.list();
                let sent = self.desk.open(Open::Existing(id.to_string()));
                self.sent(sent);
            }
            // The list may be out of sight.
            (Kept::Export { .. } | Kept::Import { .. }, KeptAnswer::Refused(why)) => {
                self.sessions.go_on();
                self.chat.tell(why);
            }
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
                    self.dialog = Some(Dialog::Ask(Question::Delete(id, weighed), Held::default()));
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
                "이 폴더에서 다른 세션도 실행 중입니다. 서로의 변경을 덮어쓸 수 있습니다.",
            ));
        }
        self.tell_of_parts(&entries);
        self.sessions.arrived(entries, SystemTime::now());
    }

    /// Tells of an approval that a part of this session waits for now, as of one of this session.
    fn tell_of_parts(&self, entries: &[SessionEntry]) {
        let before = self.sessions.entries();
        let waited = |id: &SessionId| {
            let entry = before.iter().find(|entry| entry.id == *id);
            entry.map_or(0, |entry| entry.approvals)
        };
        let lead = self.desk.id().unwrap_or_default();
        for part in parts::running(entries, lead) {
            if part.approvals > waited(&part.id) {
                self.choices.tell(Notice::Approval, Some(part.id.as_str()));
            }
        }
    }

    /// Asks with the dialog of the system where the conversation of this session goes.
    fn export(&mut self, id: SessionId, tx: &mut Tx) {
        let title = self.sessions.title(id.as_str()).unwrap_or_default();
        let options = FileDialogOptions {
            title: "대화 내보내기".to_owned(),
            file_name: Some(export_name(&title)),
            message: Some(format!("새 파일로만 저장합니다. {SECRETS}")),
            ..FileDialogOptions::default()
        };
        tx.save_file(options, move |app: &mut Self, answer, tx| {
            app.picked(answer, |file| Kept::Export { id, file }, tx);
        });
    }

    fn export_open(&mut self, tx: &mut Tx) {
        match self.desk.id().and_then(|id| id.parse().ok()) {
            Some(id) => self.export(id, tx),
            None => self.chat.say("내보낼 대화가 없습니다"),
        }
    }

    /// Asks with the dialog of the system which file of another tool makes a new session in the
    /// folder of this window.
    fn import(&mut self, tx: &mut Tx) {
        let Some(folder) = self.desk.folder() else {
            return self
                .chat
                .say("프로젝트 폴더에서 연 세션이 있어야 가져올 수 있습니다");
        };
        let workspace = folder.as_str().to_owned();
        let options = FileDialogOptions {
            title: "대화 가져오기".to_owned(),
            message: Some(
                "Claude Code나 Codex의 세션 파일(.jsonl)을 고릅니다. 읽기만 합니다".to_owned(),
            ),
            ..FileDialogOptions::default()
        };
        tx.open_file(options, move |app: &mut Self, answer, tx| {
            app.picked(answer, |file| Kept::Import { workspace, file }, tx);
        });
    }

    /// What the user chose in a dialog for a file.
    fn picked(&mut self, answer: FileDialogResult, kept: impl FnOnce(String) -> Kept, tx: &mut Tx) {
        match answer.map(|path| path.map(|path| path.into_os_string().into_string())) {
            Ok(Some(Ok(file))) => self.send(Command::Kept(kept(file)), tx),
            Ok(Some(Err(_))) => self.chat.say("경로가 UTF-8이 아닙니다"),
            // The user closed it.
            Ok(None) => {}
            Err(_) => self.chat.say("파일을 고르는 창을 열 수 없습니다"),
        }
    }

    fn ask(&mut self, request: Request, tx: &mut Tx) {
        match request {
            Request::Send(command) => self.send(command, tx),
            Request::Resend(message) => {
                let sent = self.desk.send(Command::Submit(message));
                if self.sent(sent) {
                    chat::scroll_to_end(tx);
                } else {
                    self.chat.not_resent();
                }
            }
            Request::Browser(ToBrowser::View(file)) => self.view_file(file, tx),
            Request::Browser(message) => self.tell(message),
            // Beside an open card nothing goes into the message either.
            Request::TakeIn { .. } if self.approval.is_open() => {}
            Request::TakeIn { words, picture } => self.take_in(words.as_deref(), picture),
            Request::Run(name) => self.run(name, tx),
            Request::Open(name) => self.open(name, tx),
            Request::With(name, words) => self.run_with(name, &words, tx),
            Request::Stop => self.stop(),
            Request::StopJob(id) => self.stop_job(jobs::stop(id)),
            Request::StopExplorer(id) => self.stop_job(jobs::stop_explorer(id)),
            Request::New if self.desk.folder().is_none() => self.pick_folder(Open::New, tx),
            Request::New => {
                let sent = self.desk.open_new();
                self.sent(sent);
            }
            Request::Again => {
                let sent = self.desk.open_again();
                self.sent(sent);
            }
            Request::Restart => {
                self.dialog = Some(Dialog::Ask(Question::Restart, Held::default()));
            }
            Request::Branch(before) => self.ask_to_branch(Some(before)),
            Request::Undo => self.ask_to_undo(),
            Request::List => self.list(),
            Request::Name(id) => {
                let title = self.sessions.title(id.as_str()).unwrap_or_default();
                let mut name = TextEdit::new(title);
                name.set_selection(0, name.text.len());
                self.dialog = Some(Dialog::Name(id, Box::new(name)));
            }
            Request::Export(id) => self.export(id, tx),
            Request::OpenLink(address) => {
                self.dialog = Some(Dialog::Link(address, Held::default()));
            }
            Request::Visit(page) => self.visit(&page, tx),
            Request::Pull(repository, branch) => self.open_pull(repository, branch, tx),
            Request::ClosePull => {
                if let Some(page) = &mut self.beside.pull {
                    page.shown = false;
                }
            }
            Request::CloseFile => {
                self.beside.files.close();
                files::focus(tx);
            }
            Request::Browse(port) => self.browse(port, tx),
            Request::SignIn(card) => self.dialog = Some(Dialog::SignIn(card, Yes::default())),
            Request::Key(maker) => {
                self.choices.steps = Steps::default();
                self.dialog = Some(Dialog::Key(Box::new(KeyPage::new(maker))));
            }
            // Off is sent at once, and on is asked first.
            Request::Search(switch) if switch.on => self.send(Command::Order(switch.order), tx),
            Request::Search(switch) => self.dialog = Some(Dialog::Search(switch, Yes::default())),
            Request::Images(true) => self.send(Command::Order(images::off()), tx),
            Request::Images(false) => self.ask_to_paint(),
            Request::Show(file) => self.show_file(file, tx),
            Request::Look(ask) => drop(self.look(ask)),
            Request::Mention(file) => {
                self.chat.mention(&file);
                // Where the panel is beside the conversation, it stays.
                if self.layout.covers() {
                    self.go_back(tx);
                }
                chat::focus(tx);
            }
            Request::Compose(message) => {
                self.chat.returned(&message);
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
            Request::Proceed(prompt) => {
                self.send(Command::Order(Order::Plan(false)), tx);
                // Not `send`: what is in the input stays.
                let sent = self.desk.send(Command::Submit(prompt.into()));
                self.sent(sent);
            }
            Request::Edit(prompt) => {
                let sent = self.desk.order(self.chat.session(), Order::Plan(false));
                if self.sent(sent) {
                    self.chat.returned(&prompt);
                    self.go_back(tx);
                    chat::focus(tx);
                    self.chat
                        .report("계획 모드를 껐습니다. 계획을 고친 뒤 Enter로 보내세요");
                }
            }
            Request::Moved => self.moved = Some(tx.clock()),
            Request::Leave => {
                if !self.go_back(tx) {
                    chat::focus(tx);
                }
            }
            Request::Answer(answer) => {
                self.decide(answer, tx);
            }
            Request::RefuseAndStop => {
                if self.decide(Answer::Deny, tx) && self.chat.is_busy() {
                    self.stop();
                }
            }
            Request::PutDown => {
                self.approval.put_down();
                self.leave_card(tx);
            }
            Request::Change(change) => self.change(change, tx),
            Request::Diagnose => self.diagnose(),
            Request::PickPlugin => self.pick_plugin(tx),
            Request::RemovePlugin(name) => {
                self.dialog = Some(Dialog::Ask(Question::RemovePlugin(name), Held::default()));
            }
        }
        self.follow_desk();
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "only for the user's own press, and only a page that the engine made of its own"
    )]
    fn visit(&mut self, page: &str, tx: &mut Tx) {
        if tx.open_url(page).is_err() {
            self.chat.say("이 주소는 열 수 없습니다");
        }
    }

    /// The page of a pushed branch, as it was left, or a new one that asks for its form and CI.
    fn open_pull(&mut self, repository: Text, branch: Text, tx: &mut Tx) {
        panel::focus(None, tx);
        if let Some(page) = &mut self.beside.pull
            && page.is_of(&repository, &branch)
        {
            page.shown = true;
            return;
        }
        let mut page = pull::Page::new(repository, branch);
        let asks = page.state.opens();
        self.beside.pull = Some(page);
        for ask in asks {
            self.look(Ask::Pull(ask));
        }
    }

    /// A new session with a folder of its own, made from where this one would start.
    fn new_apart(&mut self, tx: &mut Tx) {
        if self.desk.folder().is_none() {
            return self.pick_folder(Open::Apart, tx);
        }
        let sent = self.desk.open_apart();
        self.sent(sent);
        self.follow_desk();
    }

    /// A new session in a folder that the user picks. An app that was started from Finder is in
    /// none.
    fn pick_folder(&mut self, open: fn(PathBuf) -> Open, tx: &mut Tx) {
        let mut options = FileDialogOptions::new().confirm_label("이 폴더에서 시작");
        options.message = Some("에이전트가 일할 폴더를 고르세요".to_owned());
        tx.open_folder(options, move |app: &mut App, picked, _| match picked {
            Ok(Some(folder)) => {
                let sent = app.desk.open(open(folder));
                app.sent(sent);
                app.follow_desk();
            }
            Ok(None) => {}
            Err(problem) => app.chat.tell(Text::new(&format!(
                "폴더를 고를 창을 열지 못했습니다: {problem}"
            ))),
        });
    }

    /// A folder that may be a plugin, which the user picks. It is read, and nothing more yet.
    fn pick_plugin(&mut self, tx: &mut Tx) {
        let mut options = FileDialogOptions::new().confirm_label("읽어 보기");
        options.message = Some("플러그인이 있는 폴더를 고르세요".to_owned());
        tx.open_folder(options, |app: &mut App, picked, tx| {
            match picked.map(|path| path.map(|path| path.into_os_string().into_string())) {
                Ok(Some(Ok(folder))) => {
                    let ask = app.beside.plugins.read(&folder);
                    panel::focus(None, tx);
                    app.look(ask);
                }
                Ok(Some(Err(_))) => app.chat.say("경로가 UTF-8이 아닙니다"),
                // The user closed it.
                Ok(None) => {}
                Err(problem) => app.chat.tell(Text::new(&format!(
                    "폴더를 고를 창을 열지 못했습니다: {problem}"
                ))),
            }
        });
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
            Some(Some(address)) => {
                let address = self.beside.browser.whole(port, &address);
                self.open_server(port, &address, tx);
            }
            Some(None) => {
                self.dialog = Some(Dialog::Offer(port, Held::default()));
            }
            None => {
                let why = Text::new("실행 중인 서버가 없습니다");
                self.beside.browser.why = Some((port, why));
            }
        }
    }

    fn ask_to_paint(&mut self) {
        let session = self.chat.session();
        if let Some(choices) = environment::painters(session) {
            let first = images::first(session);
            self.dialog = Some(Dialog::Images(choices, first, Yes::default()));
        }
    }

    /// Another company in the question about images: other words, so its yes begins anew.
    fn mark_painter(&mut self, at: usize, tx: &mut Tx) {
        let Some(Dialog::Images(_, picked, yes)) = &mut self.dialog else {
            return;
        };
        if *picked != at {
            (*picked, *yes) = (at, Yes::default());
            // The list is new with the words, and the keyboard stays where it was.
            tx.focus(ui::painter(at), tx.by_keys());
        }
    }

    /// Opens the file in the panel of the files.
    fn show_file(&mut self, file: FilePath, tx: &mut Tx) {
        let ask = self.beside.files.open(file);
        let Some(panel) = self.layout.of_id("files") else {
            return;
        };
        // Opening the panel asks for its file, too.
        match self.layout.shows(panel) {
            true => drop(self.look(ask)),
            false => self.toggle(panel, tx),
        }
    }

    /// Something of what the open dialog says lies below, or nothing any more. Returns whether that
    /// changes what it shows. What was read once stays read.
    fn dialog_goes_on(&mut self, more: bool) -> bool {
        let Some(Dialog::SignIn(_, yes) | Dialog::Search(_, yes) | Dialog::Images(_, _, yes)) =
            &mut self.dialog
        else {
            return false;
        };
        let before = yes.read;
        yes.read = Some(before == Some(true) || !more);
        yes.read != before
    }

    /// The user has seen the whole card and said yes.
    #[expect(
        clippy::disallowed_methods,
        reason = "only for the user's own press, and only what the card was about"
    )]
    fn open_sign_in(&mut self, tx: &mut Tx) {
        let Some(Dialog::SignIn(card, yes)) = &self.dialog else {
            return;
        };
        if !yes.counts(tx) {
            return;
        }
        let page = card.page.clone();
        self.close_dialog(tx);
        let failed = tx.open_url(&page).is_err();
        self.beside.mcp.unopened = failed.then_some(page);
    }

    /// The user has read what the search means and said yes.
    fn turn_search_on(&mut self, tx: &mut Tx) {
        let Some(Dialog::Search(asked, yes)) = &self.dialog else {
            return;
        };
        if !yes.counts(tx) {
            return;
        }
        let order = asked.order.clone();
        self.close_dialog(tx);
        self.send(Command::Order(order), tx);
    }

    /// The user has read what the images mean with the marked company and said yes.
    fn turn_images_on(&mut self, tx: &mut Tx) {
        let Some(Dialog::Images(choices, picked, yes)) = &self.dialog else {
            return;
        };
        let marked = choices.get(*picked).filter(|_| yes.counts(tx));
        let Some(order) = marked.map(Choice::order) else {
            return;
        };
        self.close_dialog(tx);
        self.send(Command::Order(order), tx);
    }

    /// The user has seen the address and said yes.
    #[expect(
        clippy::disallowed_methods,
        reason = "only for the user's own press, and only the address that was shown"
    )]
    fn open_link(&mut self, tx: &mut Tx) {
        let Some(Dialog::Link(address, held)) = &self.dialog else {
            return;
        };
        if !held.meant(tx) {
            return;
        }
        let address = address.clone();
        self.close_dialog(tx);
        if tx.open_url(&address).is_err() {
            self.chat.say("이 주소는 열 수 없습니다");
        }
    }

    /// The user has read the warning and said yes.
    fn offer(&mut self, tx: &mut Tx) {
        let Some(Dialog::Offer(port, held)) = &self.dialog else {
            return;
        };
        if !held.meant(tx) {
            return;
        }
        let port = *port;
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
    fn open_server(&mut self, port: u16, address: &str, tx: &mut Tx) {
        let failed = tx.open_url(address).is_err();
        self.beside.browser.why = failed.then(|| (port, Text::new("브라우저를 열지 못했습니다")));
    }

    /// The keyboard goes back to where the card took it.
    fn leave_card(&mut self, tx: &mut Tx) {
        match self.approval.is_over_shell() {
            true => {
                terminal::focus(tx);
                // Its sheet may have gone meanwhile.
                self.strays = self.layout.width_of(Side::Bottom) <= 0.0;
            }
            false => chat::focus(tx),
        }
    }

    /// Returns whether the answer is on its way.
    fn decide(&mut self, answer: Answer, tx: &Tx) -> bool {
        let Some(command) = self.approval.answer(answer, tx) else {
            return false;
        };
        let sent = self.desk.send(command);
        self.approval.sent(sent);
        sent.is_ok()
    }

    fn send(&mut self, command: Command, tx: &mut Tx) {
        let prompt = matches!(
            command,
            Command::Submit(_) | Command::Steer(_) | Command::Attach { .. }
        );
        // A choice that was clicked leaves what is written.
        // So does a command: the files stay with the next message.
        let answers = matches!(
            &command,
            Command::Reply { answer: Some(answer), .. } if self.chat.is_written(answer)
        ) || matches!(command, Command::Shell(_));
        let sent = match command {
            Command::Open(Open::Existing(id))
                if self.desk.state() == State::Attached
                    && self.desk.id() == Some(&id)
                    && self.chat.turn() != Turn::Ended =>
            {
                self.layout.page = false;
                match self.sessions.words(&id) {
                    Some(words) => self.chat.find(Some(&words), tx),
                    None => self.to_input(tx),
                }
                return;
            }
            Command::Open(open) => {
                self.looks_for = match &open {
                    Open::Existing(id) => Some(id.clone()).zip(self.sessions.words(id)),
                    Open::New(_) | Open::Apart(_) | Open::Last(_) => None,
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
        let sent = self.sent(sent);
        if sent && answers {
            self.chat.answered();
        }
        if sent && prompt {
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

    /// The yes of the question that is open.
    fn answer(&mut self, question: Question, tx: &mut Tx) {
        if !matches!(&self.dialog, Some(Dialog::Ask(asked, held)) if *asked == question && held.meant(tx))
        {
            return;
        }
        self.close_dialog(tx);
        let command = match question {
            Question::End => Command::End,
            Question::Delete(id, told) => Command::Kept(Kept::Delete { id, told }),
            Question::Restart => Command::Restart,
            // The page hears why if nobody can be asked.
            Question::RemovePlugin(name) => {
                self.look(Ask::Plugins(Manage::Remove(name)));
                return;
            }
        };
        self.send(command, tx);
        self.follow_desk();
    }

    /// The keyboard goes back to where the dialog came from.
    fn close_dialog(&mut self, tx: &mut Tx) {
        // Enter twice shall not answer the dialog and then send what waits in the input.
        self.moved = self.dialog.as_ref().map(|_| tx.clock());
        match self.dialog.take() {
            Some(Dialog::Name(id, _) | Dialog::Ask(Question::Delete(id, _), _)) => {
                sessions::focus_on(&id, tx);
            }
            // Its panel may cover the conversation, and a second Enter shall not land in the input.
            Some(
                Dialog::Offer(..) | Dialog::SignIn(..) | Dialog::Ask(Question::RemovePlugin(_), _),
            ) => panel::focus(None, tx),
            // Held back for as long as a key could be typed.
            Some(Dialog::Key(_)) if self.approval.waits() && !self.chat.has_draft() => {
                self.close_menus();
                self.approval.show_over(false);
            }
            // Opened from a panel that covers the conversation.
            Some(Dialog::Key(_)) if self.layout.covers() => panel::focus(None, tx),
            Some(Dialog::Search(..)) => {
                let there = environment::switch(self.chat.session()).is_some();
                self.back_to(there.then_some(environment::SWITCH), tx);
            }
            Some(Dialog::Images(..)) => {
                let there = environment::images_switch(self.chat.session()).is_some();
                self.back_to(there.then_some(environment::IMAGES_SWITCH), tx);
            }
            _ => self.to_input(tx),
        }
    }

    /// The keyboard goes to the input, unless a key is being typed.
    fn to_input(&self, tx: &mut Tx) {
        match chat::without_a_key(&self.chat) {
            _ if self.takes_a_key() => {}
            Some(_) => chat::focus_on_key(tx),
            None => chat::focus(tx),
        }
    }

    /// Back to the switch, if its panel is still there.
    fn back_to(&mut self, switch: Option<&'static str>, tx: &mut Tx) {
        let panel = self.layout.of_id("environment");
        match switch {
            _ if !panel.is_some_and(|panel| self.layout.shows(panel)) => chat::focus(tx),
            Some(switch) => tx.focus(switch, tx.by_keys()),
            None => panel::focus(None, tx),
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
            self.found(&ask, Found::failed(&ask, Text::new(why)));
        }
        sent.is_ok()
    }

    fn found(&mut self, ask: &Ask, found: Found) -> Option<(u16, String)> {
        if let Found::Files(files) = &found
            && self.chat.waits_for_files()
        {
            self.chat.files_arrived(files.clone());
        }
        // Also with the panel closed, what was made shall begin.
        if let Found::PartsStarted(Ok(made)) = &found
            && let Made::Sessions(ids) = made.as_ref()
        {
            self.desk.send(Command::OpenParts(ids.clone())).ok();
        }
        let started = matches!(found, Found::PartsStarted(_));
        let open = self.beside.arrived(ask, found);
        if started {
            self.read_parts();
        }
        open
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
        self.slide(panel, open, tx);
        self.layout.save();
        if open {
            (panel.read)(self);
        }
        // Beside the conversation, what belongs to it leaves it the keyboard. The shell at the
        // bottom is typed into.
        if open && (panel.side != Side::Right || self.layout.covers()) {
            // The Enter that was on its way to the input shall not press what the panel has.
            if tx.by_keys() {
                self.moved = Some(tx.clock());
            }
            (panel.focus)(self, tx);
        } else {
            chat::focus(tx);
        }
    }

    fn slide(&mut self, panel: &'static Panel, open: bool, tx: &mut Tx) {
        // Only the sheet of the panel moves. The page is laid out once.
        tx.motion(Spring::NONE);
        // For less motion rune fades what would move. The shell is not to be seen through.
        if panel.side == Side::Bottom && self.layout.still.get() {
            tx.instant();
        }
        self.layout.show(panel, open);
    }

    /// How much of the height of the window is neither for the conversation nor for a sheet.
    fn taken(&self) -> f32 {
        let margin = if self.layout.narrow() { 0.0 } else { S2 };
        self.chat.around() + margin + self.foot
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
            self.dialog = Some(Dialog::Ask(Question::End, Held::default()));
        }
    }

    fn change(&mut self, change: Change, tx: &mut Tx) {
        // A theme that fades over is grey on grey half of the way.
        if matches!(change, Change::Theme(_)) {
            tx.instant();
        }
        self.choices.change(change);
        self.chat.status = self.choices.settings.status.clone();
        self.chat.set_vim(self.choices.settings.vim);
        self.chat
            .commands(commands::all(self.layout.panels, &self.choices));
        tx.set_color_scheme(self.choices.scheme());
    }

    fn window_is_in_front(&mut self, in_front: bool) {
        self.choices.in_front = in_front;
        self.approval.window_is_active(in_front);
        self.chat.files_moved();
    }

    fn open_settings(&mut self) {
        self.choices.forget();
        self.close_menus();
        self.dialog = Some(Dialog::Settings);
    }

    /// Looks at the machine, and shows what it finds.
    fn diagnose(&mut self) {
        self.close_menus();
        self.dialog = Some(Dialog::Doctor);
        (self.choices.checks, self.choices.steps) = (None, Steps::default());
        let folder = self.desk.folder();
        let folder = folder.as_ref().map_or(self.chat.workspace(), Text::as_str);
        let sent = self.desk.diagnose(folder);
        if !self.sent(sent) {
            self.dialog = None;
        }
    }

    /// The next key is the shortcut that the settings wait for, and Esc is the card's.
    fn takes_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(id) = self.choices.takes_key else {
            return false;
        };
        if !matches!(self.dialog, Some(Dialog::Settings)) {
            return false;
        }
        match &key.key {
            Key::Command(letter) => {
                let chord = chord(*letter, key.mods.shift);
                self.change(Change::Key(id, Some(chord)), tx);
            }
            Key::Text(_) => {
                self.choices.refuse(id, "명령 키와 글자를 함께 누르세요");
            }
            _ => return false,
        }
        true
    }

    /// Whether a page or a dialog lies over the conversation.
    fn is_covered(&self) -> bool {
        self.dialog.is_some() || self.layout.hides_conversation()
    }

    /// What a shortcut does. Unlike the same after a `/`, it leaves what is written alone.
    fn press(&mut self, id: &str, tx: &mut Tx) {
        // What a key opens or closes beside the page or over it is there at once.
        if let Some(panel) = self.layout.of_id(id) {
            self.toggle(panel, tx);
            tx.instant();
        } else if id == "memory" {
            // The second tab of a panel: its key closes it again, as the key of a panel does.
            self.memory(true, tx);
            tx.instant();
        } else {
            // A card that a key opens is there at once too.
            if matches!(id, "settings" | "help")
                || (id == "find" && (self.layout.covers() || self.layout.page))
            {
                tx.instant();
            }
            self.does(id, tx);
        }
    }

    /// Esc stops the reading first, wherever the keyboard is but at a shell. A card gets it all
    /// the same, once somebody can have seen it.
    fn hushed(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        // The fields and the shortcuts know the letter on the key, not the Hangul beside it.
        if let Key::Command(letter) = key.key
            && let Some(letter) = latin(letter)
        {
            tx.send_key(KeyEvent {
                key: Key::Command(letter),
                mods: key.mods,
            });
            return true;
        }
        (self.by_keys, self.rests) = (true, true);
        let at = self.since_first_key(tx);
        let paused = self.pause.press(Some(key.clone()), at, at);
        if self.approval.drops(&key.key, paused, tx) {
            return true;
        }
        if self.strays {
            // A key after a pause is meant for the window. If something has the keyboard by then,
            // so are those that follow.
            self.strays = !(paused && tx.focused().is_some());
            if !paused {
                return true;
            }
        }
        if self.is_early(&key.key, tx) {
            return true;
        }
        let stops = key.key == Key::Escape && !self.beside.terminal.takes_input();
        stops && self.chat.hush() && !self.approval.is_open()
    }

    /// Whether a key that presses was given before what it would press was there: each key that
    /// waited is handled against the window as it is by then. The card has rules of its own.
    fn is_early(&self, key: &Key, tx: &Tx) -> bool {
        let presses = matches!(key, Key::Enter) || matches!(key, Key::Text(text) if text == " ");
        if !presses || self.approval.is_open() || self.beside.terminal.takes_input() {
            return false;
        }
        let pressed = pressed_at(tx);
        let time = |at: f64| Duration::try_from_secs_f64(at).ok();
        let moved = (self.moved.and_then(time)).is_some_and(|at| pressed < at + hold(tx));
        // What is typed into a field is meant for it, whatever else changes.
        let changed = !tx.text_focused() && time(self.changed).is_some_and(|at| pressed <= at);
        moved || changed
    }

    fn ime(&mut self, event: &Ime, tx: &mut Tx) -> bool {
        // The keys that it takes are told of nowhere else.
        if matches!(event, Ime::Preedit(..) | Ime::Commit(_)) {
            let at = self.since_first_key(tx);
            self.pause.press(None, at, at);
        }
        // Beside an open card the page hears nothing.
        let page = !self.approval.is_open() && browser::ime(self, panels::BROWSER_PORT, event, tx);
        page || panels::ime(self, event)
    }

    /// When the key was pressed that a handler has now, to tell a pause between two of them: only
    /// the times of the system are exact enough. Behind a slow frame many wait, each with its own
    /// time. A window without a display has only the clock of its frames.
    fn since_first_key(&mut self, tx: &Tx) -> Duration {
        match tx.input_time() {
            Some(at) => at.saturating_duration_since(*self.first_key.get_or_insert(at)),
            None => Duration::try_from_secs_f64(tx.clock()).unwrap_or_default(),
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
        if self.takes_key(key, tx) {
            return true;
        }
        if self.dialog.is_some() {
            return false;
        }
        match &key.key {
            // What is on top goes first. What a key does to a panel is done at once.
            Key::Escape if self.chat.drop_dictation() => {}
            Key::Escape if self.go_back(tx) => tx.instant(),
            Key::Escape if self.chat.close_find() => chat::focus(tx),
            Key::Escape => self.stop(),
            // The panel at the right scrolls from all that is in it. Where it lies over the
            // conversation it is the page.
            Key::PageUp
            | Key::PageDown
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::Text(_)
                if tx.focus_within(if self.layout.covers() {
                    "page"
                } else {
                    "right"
                }) =>
            {
                // A list with a scroll of its own keeps them: rune pages what has the keyboard.
                let own = tx.focus_within("tree") || tx.focus_within("changed files");
                if own || !self.scrolls_panel(key, tx) {
                    return false;
                }
            }
            Key::PageUp => chat::scroll(-1, tx),
            Key::PageDown => chat::scroll(1, tx),
            Key::Command(letter)
                if let Some(id) = self.choices.action(&chord(*letter, key.mods.shift)) =>
            {
                self.press(id, tx);
            }
            Key::Command(letter) if tx.focus_within("browser") => {
                if !browser::chord(self, panels::BROWSER_PORT, *letter, key, tx) {
                    return false;
                }
            }
            _ => return false,
        }
        self.close_menus();
        true
    }

    pub(crate) fn listens(&mut self, voice: Option<Dictation>) {
        self.chat.listens(voice);
    }

    /// Whether something lies over the panel at the right, so that not all of it is seen: the
    /// page of the left panel, or the menu of the rail. Whatever draws over that panel, or asks
    /// whether it was seen, asks here.
    fn panel_covered(&self) -> bool {
        self.layout.hides_right() || self.more_panels.is_open()
    }

    fn close_menus(&mut self) {
        self.menu.close();
        self.more_panels.close();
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
    pub(crate) fn seat(&self) -> State {
        self.desk.state()
    }

    #[cfg(test)]
    pub(crate) fn chat(&mut self) -> &mut Chat {
        &mut self.chat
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
