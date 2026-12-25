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
use piecrust_client::branching::{self, Prompt};
use piecrust_client::jobs::{self, Inside};
use piecrust_client::review::Review;
use piecrust_client::voice::Dictation;
use piecrust_client::{
    Ask, Command, Desk, Found, Kept, KeptAnswer, LayoutFile, Link, Open, SessionEntry, SessionId,
    State, Update, export_name,
};
use piecrust_core::status::{Order, Report};
use piecrust_core::{Event, ItemId, SECRETS, Session, Text, Turn};

use crate::features::approval::{self, Approval};
use crate::pages::chat::{self, Chat};
use crate::pages::sessions::{self, Sessions};
use crate::shared::kit::theme::{PATIENCE, SMALLEST, WINDOW};
use crate::shared::kit::{
    AppSpec, FAMILIES, FONTS, FileDialogOptions, FileDialogResult, Key, KeyEvent, MenuState,
    TextEdit, Tx, Window, speak_korean,
};
use crate::shared::{Port, Request, Seat};

/// Updates that one frame takes in. The rest waits for the next.
const AT_ONCE: usize = 4096;
/// How long a closed window waits until the last commands are written.
const LAST_COMMANDS: Duration = Duration::from_secs(1);
const BRANCH_LISTED: &str = "갈라낸 새 세션은 세션 목록에서 열 수 있습니다";

pub(crate) struct App {
    chat: Chat,
    sessions: Sessions,
    beside: Beside,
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
    /// The request for a new session that is on its way.
    branching: Option<Branching>,
    /// The message that goes into the input of this session once it is there.
    brings: Option<(SessionId, Prompt)>,
}

struct Branching {
    id: SessionId,
    before: ItemId,
    /// The session that was asked.
    of: Option<String>,
}

enum Dialog {
    /// Asks before this address is opened.
    Link(String),
    Shortcuts,
    Ask(Question),
    /// The name that this session gets, as it is typed.
    Name(SessionId, Box<TextEdit>),
    /// Asks whether a new session begins before this message, and says why it was refused.
    Branch(Prompt, Option<Text>),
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
    let voice = std::env::home_dir().map(|home| Dictation::new(&home));
    let window = window(inbox, desk, layout, voice);
    window.run();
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
    window(inbox, desk, Layout::new(PANELS, None), None)
}

fn window(inbox: Inbox, desk: Desk, layout: Layout, voice: Option<Dictation>) -> Window<App> {
    speak_korean();
    let mut app = App {
        chat: Chat::new(commands::all(layout.panels)),
        sessions: Sessions::default(),
        beside: Beside::default(),
        layout,
        waited: false,
        dialog: None,
        menu: MenuState::default(),
        approval: Approval::default(),
        inbox,
        desk,
        looks_around: false,
        looks_for: None,
        branching: None,
        brings: None,
    };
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
            app.inbox.open(waker);
        }),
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
        // The card takes the keys, so a recording ends with what it has.
        if self.approval.is_open() {
            self.chat.stop_dictating();
        }
        changed |= panels::tick(self, now, tx);
        if let Some(ask) = self.chat.asks() {
            changed = true;
            self.look(ask);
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
        self.branching = None;
        if matches!(self.dialog, Some(Dialog::Ask(_) | Dialog::Branch(..))) {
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
                let settled = matches!(event, Event::RunSettled | Event::Announced(_));
                let named = matches!(event, Event::UserMessage(_)) && self.chat.title().is_none();
                // Something new came or changed its state. Text that grows does not move.
                if !matches!(event, Event::BlockGrew { .. } | Event::ToolOutput { .. }) {
                    tx.animated();
                }
                self.apply(event);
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
                self.branched(&asked.id, answer);
            }
            Update::Found(ask, found) => {
                self.found(found);
                // The workspace is another one now.
                if matches!(ask, Ask::Review(Review::Discard(_) | Review::Undo(_))) {
                    self.read_again();
                }
            }
            Update::Sessions(entries) => self.listed(entries),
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

    /// Takes the event in, and says so if it tells that a job inside has ended.
    fn apply(&mut self, event: Event) {
        let of_jobs = matches!(
            &event,
            Event::Reported(Report::Note { key, .. }) if key == jobs::NOTE
        );
        let before = of_jobs.then(|| Inside::read(self.chat.session()));
        self.chat.apply(event);
        if let Some(Ok(before)) = before
            && let Ok(after) = Inside::read(self.chat.session())
            && after.ended_since(&before)
        {
            self.chat.say(jobs::ENDED);
        }
    }

    /// The extension takes the prompt, so it is no message of the conversation, and what is in the
    /// input stays there.
    fn stop_job(&mut self, id: u32) {
        // The session would drop it without a word.
        if !self.chat.session().takes_prompts() {
            self.chat.say(jobs::NOT_STOPPED);
        } else if let Err(why) = self.desk.send(Command::Submit(jobs::stop(id))) {
            self.chat.say(why);
        }
    }

    fn show(&mut self, workspace: Text, session: Session, tx: &mut Tx) {
        self.approval.forget();
        self.chat.attach(workspace, session);
        // The answer to a click, only later. Nothing else that arrives moves.
        tx.animated();
        self.beside = Beside::default();
        // A host command may run already, and the icon of the jobs has to count it.
        if self.chat.turn() == Turn::Running {
            self.read_again();
        } else if let Some(panel) = self.layout.right() {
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
        // What was asked of another session is not answered here.
        let of = self.desk.id();
        if self
            .branching
            .take_if(|branching| branching.of.as_deref() != of)
            .is_some()
        {
            self.chat.tell(Text::new(
                "갈라낸 새 세션이 만들어졌다면 세션 목록에 있습니다",
            ));
        }
        if let Some((id, prompt)) = self.brings.take()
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
            }
        }
    }

    /// Opens the dialog for the message before which this is, or for the newest one.
    fn ask_to_branch(&mut self, before: Option<ItemId>) {
        let mut prompts = branching::prompts(self.chat.session()).into_iter();
        match prompts.find(|prompt| before.is_none_or(|before| prompt.before == before)) {
            Some(prompt) => self.dialog = Some(Dialog::Branch(prompt, None)),
            None => self.chat.say("아직 보낸 메시지가 없습니다"),
        }
    }

    /// The yes of the dialog. It stays until the answer is there.
    fn branch(&mut self) {
        let Some(Dialog::Branch(prompt, refused)) = &mut self.dialog else {
            return;
        };
        if self.branching.is_some() {
            return;
        }
        let asked = branching::branch(prompt.before);
        match self.desk.send(Command::Ask(Ask::Branch(asked.clone()))) {
            Ok(()) => {
                *refused = None;
                self.branching = Some(Branching {
                    id: asked.id,
                    before: asked.before,
                    of: self.desk.id().map(str::to_owned),
                });
            }
            Err(why) => *refused = Some(Text::new(why)),
        }
    }

    /// The new session is opened only if the user still waits for it in the dialog.
    fn branched(&mut self, id: &SessionId, answer: Result<SessionId, Text>) {
        let Some(asked) = self.branching.take_if(|branching| branching.id == *id) else {
            return;
        };
        match (answer, &mut self.dialog) {
            (Err(why), Some(Dialog::Branch(prompt, refused))) if prompt.before == asked.before => {
                *refused = Some(why);
            }
            (Err(why), _) => self.chat.tell(why),
            (Ok(new), Some(Dialog::Branch(prompt, _))) if prompt.before == asked.before => {
                let prompt = prompt.clone();
                self.dialog = None;
                self.list();
                let sent = self.desk.open(Open::Existing(new.to_string()));
                if self.sent(sent) {
                    self.brings = Some((new, prompt));
                }
            }
            (Ok(_), _) => {
                self.list();
                self.chat.tell(Text::new(BRANCH_LISTED));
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

    /// Asks with the dialog of the system where the conversation of this session goes.
    fn export(&mut self, id: SessionId, tx: &mut Tx) {
        let title = self.sessions.title(id.as_str()).unwrap_or_default();
        let options = FileDialogOptions {
            title: "대화 내보내기".to_owned(),
            file_name: Some(export_name(title)),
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
            Request::Run(name) => self.run(name, tx),
            Request::Stop => self.stop(),
            Request::StopJob(id) => self.stop_job(id),
            Request::New if self.desk.folder().is_none() => self.pick_folder(tx),
            Request::New => {
                let sent = self.desk.open_new();
                self.sent(sent);
            }
            Request::Again => {
                let sent = self.desk.open_again();
                self.sent(sent);
            }
            Request::Restart => self.dialog = Some(Dialog::Ask(Question::Restart)),
            Request::Branch(before) => self.ask_to_branch(Some(before)),
            Request::List => self.list(),
            Request::Name(id) => {
                let title = self.sessions.title(id.as_str()).unwrap_or_default();
                let mut name = TextEdit::new(title);
                name.set_selection(0, title.len());
                self.dialog = Some(Dialog::Name(id, Box::new(name)));
            }
            Request::Export(id) => self.export(id, tx),
            Request::OpenLink(address) => self.dialog = Some(Dialog::Link(address)),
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
                        .say("계획 모드를 껐습니다. 계획을 고친 뒤 Enter로 보내세요");
                }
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

    /// A new session in a folder that the user picks. An app that was started from Finder is in
    /// none.
    fn pick_folder(&mut self, tx: &mut Tx) {
        let mut options = FileDialogOptions::new().confirm_label("이 폴더에서 시작");
        options.message = Some("에이전트가 일할 폴더를 고르세요".to_owned());
        tx.open_folder(options, |app: &mut App, picked, _| match picked {
            Ok(Some(folder)) => {
                let sent = app.desk.open(Open::New(folder));
                app.sent(sent);
                app.follow_desk();
            }
            Ok(None) => {}
            Err(problem) => app.chat.tell(Text::new(&format!(
                "폴더를 고를 창을 열지 못했습니다: {problem}"
            ))),
        });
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
                    None => chat::focus(tx),
                }
                return;
            }
            Command::Open(open) => {
                self.looks_for = match &open {
                    Open::Existing(id) => Some(id.clone()).zip(self.sessions.words(id)),
                    Open::New(_) | Open::Last(_) => None,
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
            self.found(Found::failed(&ask, Text::new(why)));
        }
        sent.is_ok()
    }

    fn found(&mut self, found: Found) {
        if let Found::Files(files) = &found
            && self.chat.waits_for_files()
        {
            self.chat.files_arrived(files.clone());
        }
        self.beside.arrived(found);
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
            Key::Escape if self.chat.drop_dictation() => {}
            Key::Escape if self.go_back(tx) => {}
            Key::Escape if self.chat.close_find() => chat::focus(tx),
            Key::Escape => self.stop(),
            Key::PageUp => chat::scroll(-1, tx),
            Key::PageDown => chat::scroll(1, tx),
            Key::Command('n') => self.ask(Request::New, tx),
            Key::Command('f') if !key.mods.shift => self.find(tx),
            Key::Command('/') => self.dialog = Some(Dialog::Shortcuts),
            Key::Command('r' | 'R') if key.mods.shift => {
                self.chat.dictate();
                chat::focus(tx);
            }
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

    pub(crate) fn listens(&mut self, voice: Option<Dictation>) {
        self.chat.listens(voice);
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
