//! Which page is open, where a key goes, and what the session process hears.

mod approval;
mod ask;
mod help;
pub(crate) mod menu;
mod terminal;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crossterm::event::{Event as Input, KeyCode, KeyEvent, KeyModifiers};
use piecrust_client::approval::Event as Decision;
use piecrust_client::attach::{Folders, Picked};
use piecrust_client::beside::{self, Beside};
use piecrust_client::branching::{self, Prompt};
use piecrust_client::browser::Browser;
use piecrust_client::jobs::{self, Inside};
use piecrust_client::plugins;
use piecrust_client::pull::{LOG_UNREAD, PullFound};
use piecrust_client::terminal::TerminalAsk;
use piecrust_client::voice::Dictation;
use piecrust_client::{
    Action, Ask as Asked, Command, Desk, Found, Kept, KeptAnswer, Notice, OPENING, Open, Pause,
    Servers, SessionEntry, SessionId, Settings, SettingsFile, State, Update, VimKey, Watch,
    Weighed, bound, mcp_follow, parts::Made, rebind, review::Review, taken_back,
};
use piecrust_core::status::{Order, Report};
use piecrust_core::{Event, SECRETS, Session, Source, Text, Turn, step};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::app::approval::{Approval, Did};
use crate::app::ask::{Answer, Ask, Question};
use crate::pages::chat::{About, Chat, attached_path};
use crate::pages::pull;
use crate::pages::sessions::Sessions;
use crate::pages::{aside, branch, cost, doctor, parts};
use crate::shared::consent::Consent;
use crate::shared::menu::{Does, Entry, Overlay, Shown};
use crate::shared::team::Team;
use crate::shared::text::{
    indent, paint, paint_clipped, paint_hints, paint_path, paint_right, row, width, wrap,
};
use crate::shared::{Change, Place, Reply, keys, theme};

#[cfg(test)]
pub(crate) use terminal::restore_on_panic;
pub use terminal::run;
#[cfg(test)]
pub(crate) use terminal::{Message, drive, read_inputs};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Chat,
    Sessions,
    /// The overlay that was opened last.
    Over,
    Ask,
}

/// Stands at the end of the last row while a voice conversation is on.
const TALKS: &str = "● 음성 대화";

/// How soon voice input is asked again while it works.
const HEARD_AGAIN: Duration = Duration::from_millis(200);

/// What was asked of the page that branches, until the answer is there.
struct Pending {
    ask: Asked,
    /// The message of a branch. `None` while files that were put back are being undone.
    prompt: Option<Prompt>,
    /// Files are put back, which the next start of a session does.
    files: bool,
}

impl Pending {
    fn unanswered(&self) -> &'static str {
        match self.prompt {
            Some(_) => "새 세션 요청의 답을 받지 못했습니다. 만들어졌다면 세션 목록에 있습니다",
            None => {
                "파일을 다시 살리는 요청의 답을 받지 못했습니다. 접수됐다면 다음에 시작할 때 살립니다"
            }
        }
    }
}

/// What stays on the screen until the user closes it or goes on.
enum Told {
    /// Something failed.
    Problem(Text),
    /// The same of a session that is gone. The one that comes in its place leaves it there.
    Left(Text),
    /// Where a file was saved.
    Saved(Text),
    Hint(&'static str),
}

pub(crate) struct App {
    page: Page,
    chat: Chat,
    sessions: Sessions,
    /// With its key, which closes it.
    over: Option<(&'static Entry, Box<dyn Overlay>)>,
    /// The one that stays while others are opened, and the session it is about.
    kept: Option<(&'static Entry, Box<dyn Overlay>)>,
    kept_for: Option<String>,
    /// The proposals of notes that the user has put away in this session.
    put_away: BTreeSet<String>,
    ask: Ask,
    /// Over the page, whichever it is.
    approval: Approval,
    workspace: Text,
    /// The same as it is named on the disk, for the files that are attached. Empty before.
    folder: Folders,
    session: Session,
    desk: Desk,
    told: Option<Told>,
    /// The words that a session was picked for, until it is there.
    looks_for: Option<(String, String)>,
    pending: Option<Pending>,
    /// The session that was made of it, and the message, until that session is there.
    brings: Option<(String, Prompt, bool)>,
    /// The list was asked for to see whether another session runs in this folder.
    looks_around: bool,
    /// The parts of the session on the screen.
    team: Team,
    /// When the list of sessions is asked for again, while a part runs.
    parts_due: Option<Instant>,
    /// Said in place of the hints until the next key.
    note: Option<&'static str>,
    /// Ctrl+C was the last key and there was nothing to stop or to empty.
    leaving: bool,
    /// The time of the last message, and when the work that goes on began. Nothing if it began
    /// before this UI came.
    now: Instant,
    busy_since: Option<Instant>,
    /// The last key, wherever it went, on a clock that counts from `began`.
    pause: Pause<(KeyCode, KeyModifiers)>,
    began: Instant,
    /// When the key was pressed that comes now, if that is not now.
    pressed: Option<Instant>,
    /// When the last key was pressed: the one that names a file.
    named: Instant,
    /// When the overlay last moved on by itself.
    moved: Instant,
    /// `NO_COLOR` is not set.
    colour: bool,
    settings: Settings,
    /// Without one they hold as long as this UI does.
    file: Option<SettingsFile>,
    /// Whether the terminal is in front. `None` while it has not said, as some never do.
    focused: Option<bool>,
    watch: Watch,
    /// What the user is to be told of outside the screen.
    notice: Option<Notice>,
    /// The next frame sends every cell, for a terminal that something else wrote to.
    repaint: bool,
    /// The screen no longer shows what is here.
    changed: bool,
    /// For the clipboard, with the next frame.
    copied: Option<String>,
    /// Of the open session.
    servers: Servers,
    /// The browser of the panel, without its pictures: a terminal does not watch it.
    browser: Browser,
    beside: Beside,
    /// The port that the user said yes to, until the answer comes.
    offering: Option<u16>,
    /// For the user's own browser. The loop opens it: the app alone opens nothing.
    to_open: Option<String>,
    done: bool,
}

impl App {
    pub(crate) fn new(desk: Desk, colour: bool) -> Self {
        let mut app = Self {
            page: Page::Chat,
            chat: Chat::new(menu::MENU),
            sessions: Sessions::default(),
            over: None,
            kept: None,
            kept_for: None,
            put_away: BTreeSet::new(),
            ask: Ask::new(Question::End),
            approval: Approval::new(Instant::now()),
            workspace: Text::default(),
            folder: Folders::default(),
            session: Session::default(),
            desk,
            told: None,
            looks_for: None,
            pending: None,
            brings: None,
            looks_around: false,
            team: Team::default(),
            parts_due: None,
            note: None,
            leaving: false,
            now: Instant::now(),
            busy_since: None,
            pause: Pause::default(),
            began: Instant::now(),
            pressed: None,
            named: Instant::now(),
            moved: Instant::now(),
            colour,
            settings: Settings::default(),
            file: None,
            focused: None,
            watch: Watch::default(),
            notice: None,
            repaint: false,
            changed: true,
            copied: None,
            servers: Servers::default(),
            browser: Browser::default(),
            beside: Beside::default(),
            offering: None,
            to_open: None,
            done: false,
        };
        if app.link() == State::Choosing {
            app.go(Place::Sessions);
        }
        app
    }

    /// Takes the settings of this file, and keeps them there.
    pub(crate) fn settings_from(&mut self, file: SettingsFile) {
        self.settings = file.read();
        self.file = Some(file);
        self.bind();
        self.chat.set_vim(self.settings.vim);
    }

    /// The keys as the settings have them.
    fn bind(&self) {
        let actions = menu::actions();
        let actions: Vec<Action> = actions.iter().map(menu::Named::action).collect();
        let chords = bound(&actions, &self.settings.keys, keys::reserved);
        let chosen: Vec<(&str, Option<&str>)> = menu::actions()
            .iter()
            .zip(chords)
            .filter(|(named, chord)| named.default.as_deref() != *chord)
            .map(|(named, chord)| (named.entry.names[1], chord))
            .collect();
        keys::choose(&chosen);
    }

    /// Makes one change of the settings. The error is for the page.
    fn change(&mut self, change: Change) -> Option<String> {
        let mut refused = None;
        let apply = |settings: &mut Settings| match change {
            Change::Theme(theme) => settings.theme = theme,
            Change::Notify(notify) => settings.notify = notify,
            Change::Vim(vim) => settings.vim = vim,
            Change::Status(part, shows) => {
                if shows {
                    settings.status.insert(part);
                } else {
                    settings.status.remove(&part);
                }
            }
            Change::Key(id, chord) => {
                let actions = menu::actions();
                let actions: Vec<Action> = actions.iter().map(menu::Named::action).collect();
                let chord = chord.as_deref();
                let done = rebind(&actions, &mut settings.keys, keys::reserved, id, chord);
                refused = done.err();
            }
        };
        let kept = match &self.file {
            Some(file) => file.change(apply),
            None => {
                let mut settings = self.settings.clone();
                apply(&mut settings);
                Ok(settings)
            }
        };
        let problem = match kept {
            Ok(settings) => {
                self.settings = settings;
                refused
            }
            Err(problem) => Some(problem),
        };
        self.bind();
        self.chat.set_vim(self.settings.vim);
        // The terminal has the colours of the other theme on every cell.
        self.changed = true;
        problem
    }

    /// Gives the overlay the settings as they are now.
    fn configure(&mut self, problem: Option<String>) {
        let keys = menu::actions().into_iter().map(|named| {
            let entry = named.entry;
            let key = keys::of(entry.names[1], entry.key);
            (entry, key.map_or("", |key| key.label))
        });
        let shown = Shown {
            settings: self.settings.clone(),
            keys: keys.collect(),
            problem,
        };
        if let Some(over) = self.over() {
            over.configure(shown);
        }
    }

    fn diagnose(&mut self) {
        let sent = self.desk.diagnose(self.workspace.as_str());
        self.sent(sent);
    }

    /// What the status line shows of the session.
    fn status_words(&self) -> String {
        let parts = self.settings.status.iter();
        let words: Vec<String> = parts.filter_map(|part| part.of(&self.session)).collect();
        words.join(" · ")
    }

    /// Tells of it, if the terminal is not in front and the user wants to hear.
    fn tell_outside(&mut self, notice: Notice) {
        if self.settings.notify && self.focused == Some(false) {
            self.notice = Some(notice);
            self.changed = true;
        }
    }

    pub(crate) fn take_notice(&mut self) -> Option<Notice> {
        self.notice.take()
    }

    /// Whether a bell for an approval is all that can be done: the terminal has not said whether
    /// it is in front.
    pub(crate) fn rings_blind(&self) -> bool {
        self.focused.is_none() && self.settings.notify
    }

    pub(crate) fn listens(&mut self, voice: Option<Dictation>) {
        self.chat.listens(voice);
    }

    pub(crate) fn link(&self) -> State {
        self.desk.state()
    }

    /// For the normal screen, after the UI has left it.
    pub(crate) fn farewell(&self) -> Option<String> {
        let id = self.desk.id()?;
        // The id is ours: 16 digits.
        let command = format!("piecrust --resume {id}");
        match self.session.turn() {
            Turn::Ended => None,
            Turn::Waiting | Turn::Running if self.link() == State::Attached => {
                Some(format!("작업은 계속됩니다. 돌아오려면: {command}"))
            }
            _ => Some(format!("이 대화를 이어서 하려면: {command}")),
        }
    }

    /// The overlay on the screen.
    fn over(&mut self) -> Option<&mut dyn Overlay> {
        match &mut self.over {
            Some((_, over)) if self.page == Page::Over => Some(over.as_mut()),
            _ => None,
        }
    }

    /// Whether a key agrees to what is on the screen, on a page where one does.
    fn consent(&mut self) -> Option<&mut Consent> {
        if self.page == Page::Ask {
            return Some(&mut self.ask.consent);
        }
        self.over()?.consent()
    }

    /// Asks for what the overlay shows, or tells it why nobody can be asked.
    fn look(&mut self) {
        let asks = self.over().map(|over| over.asks());
        for ask in asks.unwrap_or_default() {
            self.look_for(ask);
        }
    }

    fn look_for(&mut self, ask: Asked) {
        if let Err(why) = self.desk.send(Command::Ask(ask.clone())) {
            self.found(&ask, Found::failed(&ask, Text::new(why)));
        }
    }

    /// Sends what the overlay on the screen has to ask.
    fn send_wanted(&mut self) {
        let asks = self.over().map(|over| over.wants());
        for ask in asks.unwrap_or_default() {
            self.look_for(ask);
        }
    }

    pub(crate) fn found(&mut self, ask: &Asked, found: Found) {
        if let Found::Files(files) = &found
            && self.chat.waits_for_files()
        {
            self.chat.files_arrived(files.clone());
            self.changed = true;
        }
        if let Found::Terminal(closed) = &found
            && *ask == Asked::Terminal(TerminalAsk::Close)
        {
            match closed {
                Ok(_) => self.say("터미널을 끝냈습니다"),
                Err(why) => self.tell(Told::Problem(why.clone())),
            }
        }
        let (next, answered) = self.beside.arrived(ask, &found);
        if matches!(found, Found::Asides(_)) {
            self.show_beside(answered);
        }
        if let Some(next) = next {
            self.look_for(next);
        }
        if let Found::Branch(answer) | Found::TakeBack(answer) = &found
            && let Some(pending) = self.pending.take()
        {
            self.started(answer, pending);
        }
        if let Found::PartsStarted(made) = &found {
            self.parts_started(made);
        }
        if let Found::Pull(answer) = &found {
            self.pull_answered(answer);
        }
        if let Some(over) = self.over() {
            let news = over.answered(ask, found);
            self.changed |= news;
        }
    }

    /// Opens what was made, also if the user has left the page meanwhile.
    fn parts_started(&mut self, made: &Result<Box<Made>, Text>) {
        self.team.starting = false;
        self.team.trouble = match made.as_deref() {
            Ok(Made::Sessions(ids)) => {
                // A link that is gone makes no part: opening it later starts it.
                self.desk.send(Command::OpenParts(ids.clone())).ok();
                None
            }
            Ok(Made::Changed(_)) => Some(Text::new(piecrust_client::parts::CHANGED)),
            Err(why) => Some(why.clone()),
        };
        self.desk.send(Command::ListSessions).ok();
        self.team_changed();
    }

    /// Tells the page on the screen how the parts stand.
    fn team_changed(&mut self) {
        if let (Page::Over, Some((_, over))) = (self.page, &mut self.over) {
            over.team(&self.team);
            self.changed = true;
        }
    }

    /// What of an answer about a pull request concerns the user wherever they are.
    fn pull_answered(&mut self, answer: &PullFound) {
        let on_page = matches!(&self.over, Some((own, _)) if own.names == pull::ENTRY.names)
            && self.page == Page::Over;
        match answer {
            // The user asked for it: it goes behind what is in the input, and they send it or not.
            PullFound::Log(Ok(log)) => {
                self.chat.returned(log);
                self.chat.log.came();
                self.tell(Told::Hint(
                    "로그를 입력란에 넣었습니다. 읽고 고친 뒤 보내세요",
                ));
                if on_page {
                    self.page = Page::Chat;
                }
                self.changed = true;
            }
            PullFound::Open(opening) if !on_page => {
                self.tell(Told::Problem(Text::new(&opening.words())));
            }
            _ => {}
        }
    }

    /// Opens the session that the answer names, unless the user has gone on to something else.
    fn started(&mut self, answer: &Result<SessionId, Text>, pending: Pending) {
        let own = matches!(&self.over, Some((own, _)) if own.names == branch::ENTRY.names);
        let on_page = self.page == Page::Over && own;
        let here = (on_page || self.page == Page::Chat)
            && !self.desk.is_opening()
            && !self.approval.waits();
        match answer {
            // Else the page says it.
            Err(why) if !on_page => self.tell(Told::Problem(why.clone())),
            Err(_) => {}
            Ok(id) if here => self.go_to(id.to_string(), pending),
            Ok(_) => self.tell(Told::Hint(match pending.prompt {
                Some(_) => "새 세션은 세션 목록에 있습니다",
                None => "되돌린 파일은 그 세션을 다음에 시작할 때 다시 살립니다",
            })),
        }
    }

    /// Files are put back when a session starts, and the one here has to be over by then. The
    /// new one waits for that by itself.
    fn go_to(&mut self, id: String, pending: Pending) {
        self.page = Page::Chat;
        let open = Open::Existing(id.clone());
        if self.desk.id() == Some(id.as_str()) {
            // Only files that were put back are undone in the session itself.
            if self.send(Command::Restart) {
                return;
            }
        } else if pending.files {
            // If it cannot be said, the user still gets the other session.
            self.send(Command::End);
        }
        self.brings = pending.prompt.map(|prompt| (id, prompt, pending.files));
        let sent = self.desk.open(open);
        self.sent(sent);
    }

    pub(crate) fn needs_frame(&self) -> bool {
        self.changed
    }

    pub(crate) fn is_done(&self) -> bool {
        self.done
    }

    pub(crate) fn take_copied(&mut self) -> Option<String> {
        self.copied.take()
    }

    pub(crate) fn take_to_open(&mut self) -> Option<String> {
        self.to_open.take()
    }

    pub(crate) fn could_not_open(&mut self, why: &str) {
        self.tell(Told::Problem(Text::new(why)));
    }

    /// Nothing that was asked for opens any more.
    fn forget_offer(&mut self) {
        (self.offering, self.to_open) = (None, None);
    }

    fn show_servers(&mut self) {
        if let (Page::Over, Some((_, over))) = (self.page, &mut self.over) {
            over.servers(&self.servers);
            over.browser(&self.browser);
            self.changed = true;
        }
    }

    /// `answered`: an answer is there that was not before.
    fn show_beside(&mut self, answered: bool) {
        match &mut self.over {
            Some((own, over)) if self.page == Page::Over => {
                over.beside(&self.beside);
                if answered && own.names != aside::ENTRY.names {
                    self.say(beside::ANSWERED);
                }
            }
            _ if answered => self.say(beside::ANSWERED),
            _ => {}
        }
        self.changed = true;
    }

    pub(crate) fn take_repaint(&mut self) -> bool {
        std::mem::take(&mut self.repaint)
    }

    fn seconds(&self) -> Option<u64> {
        let since = self.busy_since?;
        Some(self.now.saturating_duration_since(since).as_secs())
    }

    /// The last frame has reached the terminal.
    pub(crate) fn written(&mut self) {
        self.approval.written();
        let sees = self.page == Page::Chat && !self.approval.is_open();
        let now = self.since_began(self.now);
        let empty = !self.chat.has_draft();
        self.chat.log.look(sees.then_some(now), empty);
        // Not under a card, which is all that is there.
        if !self.approval.is_open() {
            self.chat.words_seen();
            if self.page == Page::Chat {
                self.chat.files_written(now);
            }
            if let Some(over) = self.over()
                && over.written()
            {
                self.changed = true;
            }
            let now = self.now;
            if let Some(consent) = self.consent() {
                if !consent.born() {
                    consent.tick(now);
                }
                consent.written();
            }
        }
    }

    /// Whether the terminal has to be told that an approval waits now, or none.
    pub(crate) fn take_news(&mut self) -> Option<bool> {
        self.approval.take_news()
    }

    /// When the overlay on the screen has to be drawn again because time goes on.
    fn moves_at(&self) -> Option<Instant> {
        let (_, over) = self.over.as_ref()?;
        let moves = self.page == Page::Over && over.moves();
        moves.then(|| self.moved + Duration::from_secs(1))
    }

    /// When the screen changes by itself: with each second of work, and when an approval can be
    /// given. A yes begins to count then, so the loop wants a turn whatever changes.
    pub(crate) fn next_change(&mut self) -> Option<Instant> {
        let busy = self.chat.is_dictating() || self.chat.is_reading();
        let heard = busy.then(|| self.now + HEARD_AGAIN);
        let heard = heard.into_iter().chain(self.parts_due).min();
        if self.approval.is_open() {
            // The reading aloud goes on under the card, and so does what the parts wait for.
            return self.approval.next_change().into_iter().chain(heard).min();
        }
        let since = self.busy_since.filter(|_| self.page == Page::Chat);
        let second = since
            .zip(self.seconds())
            .map(|(since, seconds)| since + Duration::from_secs(seconds + 1));
        let over = self.over.as_ref().filter(|_| self.page == Page::Over);
        let opens = over.and_then(|(_, over)| over.opens_at());
        let agrees = self.consent().and_then(|consent| consent.opens_at());
        let files = (self.page == Page::Chat)
            .then(|| self.chat.files_change_at(self.since_began(self.now)))
            .flatten()
            .map(|at| self.began + at);
        let moves = self.moves_at().into_iter().chain(opens).chain(agrees);
        let moves = moves.chain(files);
        moves.chain(heard).chain(second).min()
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        let before = self.seconds();
        self.now = now;
        let card = self.approval.is_open();
        if let Some(over) = self.over() {
            let again = over.tick(now);
            if card {
                over.covered();
            }
            self.changed |= again;
        }
        // A page that reads something again by itself, while it is there to be seen.
        if !card {
            self.send_wanted();
        }
        if let Some(consent) = self.consent() {
            let again = consent.tick(now);
            if card {
                consent.gone();
            }
            self.changed |= again;
        }
        self.changed |= self.page == Page::Chat && self.seconds() != before;
        if self.moves_at().is_some_and(|at| now >= at) {
            (self.moved, self.changed) = (now, true);
        }
        self.changed |= self.approval.tick(now);
        if self.parts_due.is_some_and(|at| now >= at) {
            self.desk.send(Command::ListSessions).ok();
            self.parts_due = Some(now + piecrust_client::parts::AGAIN);
        }
        self.read_done();
        let covered = self.page != Page::Chat || self.approval.is_open();
        self.changed |= self.chat.turn_files(self.since_began(now), covered);
        if self.page != Page::Chat {
            self.chat.cover_dictation();
        }
        // The card takes the keys, so a recording ends with what it has.
        if self.approval.is_open() {
            self.chat.cut_dictation();
        }
        self.changed |= self.chat.hear();
        let card = self.approval.is_open();
        if let Some(reply) = self.chat.send_heard(&self.session, card) {
            self.obey(reply);
            self.changed = true;
        }
        self.read_aloud();
    }

    fn read_aloud(&mut self) {
        let waits = self.approval.waits();
        self.changed |= self.chat.read_aloud(&self.session, waits);
    }

    /// Whether there is work that a key can stop.
    fn is_busy(&self) -> bool {
        self.link() == State::Attached && self.session.works()
    }

    fn has_ended(&self) -> bool {
        self.link() == State::Attached && self.session.turn() == Turn::Ended
    }

    /// The conversation stays, and so does what was typed.
    pub(crate) fn link_lost(&mut self) {
        self.desk.lost();
        self.sessions.failed();
        self.busy_since = None;
        self.looks_around = false;
        (self.team.starting, self.parts_due) = (false, None);
        if let Some((_, over)) = &mut self.over {
            over.anew();
        }
        if let Some(pending) = &self.pending {
            let (ask, why) = (pending.ask.clone(), Text::new(pending.unanswered()));
            self.found(&ask, Found::failed(&ask, why));
        }
        if self.page == Page::Ask {
            self.page = Page::Chat;
        }
        if self.approval.forget() {
            self.tell(Told::Hint(
                "연결이 끊겨 승인에 답할 수 없습니다. 아직 기다리면 다시 연결했을 때 다시 묻습니다",
            ));
        }
        self.changed = true;
    }

    pub(crate) fn update(&mut self, update: Update) {
        self.desk.take(&update);
        let hint = self.servers.hint();
        self.servers.take(&update);
        let exited = matches!(update, Update::Event(Event::HarnessExited));
        let servers = exited || matches!(update, Update::Servers(_)) || hint != self.servers.hint();
        if exited {
            self.forget_offer();
        }
        self.approval.leave(self.desk.is_opening());
        match update {
            Update::Attached {
                workspace,
                folder,
                session,
                ..
            } => {
                // Files were judged by the folder they were picked for, and another one does not
                // get them unasked.
                let other = folder != self.folder;
                let left = other.then(|| self.chat.leave_files()).flatten();
                self.folder = folder;
                self.show(workspace, *session);
                if let Some(why) = left {
                    self.tell(Told::Problem(Text::new(&why)));
                }
                // A list that the user is waiting for says it as well. It has the parts, too.
                let new = self.desk.is_new();
                if (new || self.team.proposal.is_some())
                    && self.desk.send(Command::ListSessions).is_ok()
                {
                    self.looks_around = new;
                }
            }
            Update::Found(ask, found) => {
                // Only the answer to the user's own yes opens anything.
                if let Found::Offered(port, offered) = &found
                    && self.offering.take_if(|asked| asked == port).is_some()
                    && let Ok(address) = offered
                {
                    self.to_open = Some(address.clone());
                }
                let next = mcp_follow(&found);
                self.found(&ask, found);
                if let Some(next) = next {
                    self.look_for(next);
                }
                // The workspace is another one now.
                if matches!(ask, Asked::Review(Review::Discard(_) | Review::Undo(_))) {
                    self.look_for(Asked::Changes);
                }
            }
            // `servers` has them.
            Update::Servers(_) => {}
            Update::Browser(browser) => {
                self.browser = *browser;
                self.show_servers();
            }
            // A terminal watches no page, so nothing is picked in one.
            Update::Picture(_) | Update::Copied(_) | Update::Taken(_) => {}
            Update::Event(event) => {
                // The run may have changed what is on the page, and so may what PieCrust did
                // after it and tells of.
                if matches!(event, Event::RunSettled | Event::Announced(_)) {
                    self.look();
                }
                // What an open page may show, beside the conversation.
                let shown_over = matches!(
                    event,
                    Event::Reported(_) | Event::UserMessage(_) | Event::Costs(_)
                );
                let grew = Chat::grows_text(&event);
                let was_busy = self.is_busy();
                let tells_of_jobs = matches!(&event, Event::Reported(Report::Note { key, .. }) if key == jobs::NOTE);
                let jobs_before = tells_of_jobs.then(|| Inside::read(&self.session));
                let back = self.session.queue().returned_by(&event);
                let came_back = plugins::came_back(&event);
                let before = self.watch.before(&self.session, &event);
                let had_untaken = !self.session.untaken().is_empty();
                let settled = matches!(event, Event::RunSettled);
                let proposes = settled || matches!(event, Event::ToolFinished { .. });
                // Only the session process carries out effects.
                step(&mut self.session, event);
                if proposes {
                    self.team.reads(&self.session);
                    self.team.turns += u64::from(settled);
                    // A start may mean something else now, and a part may be another way.
                    let open =
                        matches!(&self.over, Some((own, _)) if own.names == parts::ENTRY.names);
                    if settled && open && self.page == Page::Over {
                        self.desk.send(Command::ListSessions).ok();
                    }
                    self.team_changed();
                }
                if let Some(notice) = self.watch.after(before, &self.session) {
                    self.tell_outside(notice);
                }
                for message in &back {
                    self.chat.returned(message);
                }
                if !back.is_empty() {
                    self.tell(Told::Hint(came_back));
                    self.changed = true;
                }
                if !had_untaken {
                    self.take_untaken();
                }
                match (was_busy, self.is_busy()) {
                    (false, true) => self.busy_since = Some(self.now),
                    // What was said is about the work that is over now.
                    (true, false) => (self.busy_since, self.note) = (None, None),
                    _ => {}
                }
                // After the above, which takes back what was said about work that is over.
                if let Some(Ok(before)) = jobs_before
                    && Inside::read(&self.session).is_ok_and(|now| now.ended_since(&before))
                {
                    self.say(jobs::ENDED);
                }
                self.chat.session_changed(grew);
                // Another UI has ended it.
                let about_it = !matches!(self.ask.question, Question::Delete { .. });
                if self.page == Page::Ask && about_it && self.has_ended() {
                    self.page = Page::Chat;
                }
                self.changed |= self.page == Page::Chat || shown_over && self.page == Page::Over;
            }
            // Nobody wrote it, so it does not go into the input.
            Update::Returned(prompt) if jobs::stops(&prompt) => {
                self.say(jobs::NOT_STOPPED);
            }
            Update::Returned(prompt) => {
                self.chat.refused(&prompt);
                self.tell(Told::Hint(
                    "세션이 받지 않은 글을 입력란에 돌려놓았습니다. 확인하고 다시 보내세요",
                ));
            }
            Update::Sessions(entries) => self.listed(entries),
            Update::PartOpened(id, opened) => {
                match opened {
                    Ok(()) => self.team.errors.remove(&id),
                    Err(why) => self.team.errors.insert(id, why),
                };
                self.desk.send(Command::ListSessions).ok();
                self.team_changed();
            }
            Update::Kept(kept, answer) => self.kept(kept, answer),
            Update::Diagnosis(checks) => {
                if let Some(over) = self.over() {
                    over.diagnosed(checks);
                    self.changed = true;
                }
            }
            Update::Approval(event) => {
                // What was approved may have changed what is on the page, and a host command
                // starts with the approval.
                if matches!(event, Decision::Approved(_) | Decision::Ended { .. }) {
                    self.look();
                }
                if self.approval.take(event) {
                    // It says yes also when a question is gone.
                    if self.approval.waits() {
                        self.tell_outside(Notice::Approval);
                    }
                    // Whoever writes goes on writing, and opens it with Tab.
                    let writes = self.page == Page::Chat
                        && (self.chat.has_draft() || self.chat.is_picking());
                    if !writes && self.page != Page::Ask {
                        self.approval.show();
                    }
                }
                self.changed = true;
            }
            Update::OtherBuild => {
                self.show(Text::default(), Session::default());
                self.ask(Question::Restart);
            }
            Update::Problem(problem) => {
                self.sessions.failed();
                self.tell(Told::Problem(problem));
            }
        }
        if servers {
            self.show_servers();
        }
        self.send_wanted();
        self.read_aloud();
    }

    fn show(&mut self, workspace: Text, session: Session) {
        self.workspace = workspace;
        let before = std::mem::replace(&mut self.session, session);
        self.team.starting = false;
        // What was written about another session stays behind.
        if self.kept_for.as_deref() != self.desk.id() {
            let lead = self.desk.id().unwrap_or_default().to_owned();
            (self.team, self.parts_due) = (Team::default(), None);
            self.team.lead = lead;
            self.kept_for = self.desk.id().map(str::to_owned);
            self.kept = None;
            // What the page of branches has read is of the session before.
            let its = [branch::ENTRY.names, parts::ENTRY.names, pull::ENTRY.names];
            self.over
                .take_if(|(own, over)| over.stays() || its.contains(&own.names));
            if self.page == Page::Over && self.over.is_none() {
                self.page = Page::Chat;
            }
            // Its answer does not come over the link of another session.
            if let Some(pending) = self.pending.take() {
                self.say(pending.unanswered());
            }
            self.put_away.clear();
        }
        self.busy_since = None;
        self.looks_around = false;
        self.watch = Watch::default();
        self.forget_offer();
        self.browser = Browser::default();
        self.show_servers();
        // What it knew came over the link before.
        self.beside = Beside::default();
        self.told.take_if(|told| !matches!(told, Told::Left(_)));
        self.approval.forget();
        self.chat.attached();
        if let Some((_, over)) = &mut self.over {
            over.anew();
        }
        self.chat.reset_reading(&self.session);
        self.team.reads(&self.session);
        self.team_changed();
        if let Some((id, prompt, files)) = self.brings.take()
            && self.desk.id() == Some(&id)
        {
            if self.chat.has_draft() {
                self.tell(Told::Hint(
                    "쓰던 글이 있어 메시지를 입력란에 넣지 않았습니다. 메시지는 앞 세션에 있습니다",
                ));
            } else {
                self.chat.returned(&prompt.written);
                if prompt.had_files {
                    self.tell(Told::Hint(
                        "그때 첨부한 파일은 함께 오지 않습니다. 필요하면 다시 첨부하세요",
                    ));
                } else if !files {
                    // Else the session says what became of the files.
                    self.tell(Told::Hint("앞의 대화로 새 세션을 열었습니다"));
                }
            }
        }
        // One that this screen has seen already has been in the input.
        if self.session.untaken() != before.untaken() {
            self.take_untaken();
        }
        if let Some((id, words)) = self.looks_for.take()
            && self.desk.id() == Some(&id)
        {
            self.chat.find(&words);
        }
        if matches!(self.page, Page::Sessions | Page::Ask) {
            self.page = Page::Chat;
        }
        self.look();
        self.changed = true;
    }

    /// The words that the harness never took go back into the input, or only stand in the
    /// conversation if something else is there.
    fn take_untaken(&mut self) {
        if self.session.untaken().is_empty() || self.chat.has_draft() {
            return;
        }
        let (words, hint) = taken_back(self.session.untaken());
        for words in words {
            self.chat.returned(words);
        }
        self.tell(Told::Hint(hint));
        self.changed = true;
    }

    /// What came of a request about a session that is kept.
    fn kept(&mut self, kept: Kept, answer: KeptAnswer) {
        self.note = None;
        self.changed = true;
        match (kept, answer) {
            (Kept::Search(typed), KeptAnswer::Hits { hits, unread }) => {
                self.sessions.found(&typed, hits, unread);
            }
            (_, KeptAnswer::Renamed) => {
                self.list();
            }
            (kept, KeptAnswer::Deleted(lines)) => {
                // Before the lines: what is asked for takes away what was told.
                self.list();
                if let Kept::Delete { id, .. } = kept
                    && let Some(sent) = self.desk.deleted(id.as_str())
                {
                    self.sent(sent);
                }
                if !lines.is_empty() {
                    let lines: Vec<&str> = lines.iter().map(Text::as_str).collect();
                    self.tell(Told::Left(Text::new(&lines.join("\n"))));
                }
                self.say("세션을 지웠습니다");
            }
            (Kept::Weigh(id) | Kept::Delete { id, .. }, KeptAnswer::Weighed(weighed)) => {
                self.weighed(id, weighed);
            }
            (_, KeptAnswer::Refused(why)) => {
                self.sessions.failed();
                self.tell(Told::Problem(why));
            }
            (_, KeptAnswer::Exported(file)) => {
                let said = format!("저장했습니다. {SECRETS}: {}", file.as_str());
                self.tell(Told::Saved(Text::new(&said)));
            }
            (_, KeptAnswer::Imported(id)) => {
                if self.page == Page::Sessions {
                    let sent = self.desk.open(Open::Existing(id.to_string()));
                    self.sent(sent);
                } else {
                    // The user has gone on to something else.
                    self.say("가져온 세션은 세션 목록에 있습니다");
                }
            }
            // No answer to what was asked.
            (_, KeptAnswer::Weighed(_) | KeptAnswer::Hits { .. }) => {}
        }
    }

    /// Asks whether to delete it. More may have come since the user was asked the last time.
    fn weighed(&mut self, id: SessionId, weighed: Weighed) {
        if self.page != Page::Sessions {
            // The user has gone on to something else.
            return self.say("세션을 지우지 않았습니다");
        }
        if let Some(title) = self.sessions.title(&id) {
            self.ask(Question::Delete { id, title, weighed });
        }
    }

    fn listed(&mut self, entries: Vec<SessionEntry>) {
        if std::mem::take(&mut self.looks_around)
            && self.desk.has_neighbour(&entries, &self.workspace)
        {
            self.tell(Told::Hint(
                "이 폴더에서 다른 세션도 실행 중입니다. 서로의 변경을 덮어쓸 수 있습니다. /세션으로 볼 수 있습니다",
            ));
        }
        self.list_parts(&entries);
        if let Some(over) = self.over() {
            over.listed(&entries);
        }
        self.sessions
            .arrived(entries, SystemTime::now(), self.desk.id());
        self.changed |= self.page == Page::Sessions;
    }

    /// Takes the parts of a list, and tells of an approval that one of this session waits for now.
    fn list_parts(&mut self, entries: &[SessionEntry]) {
        let before = std::mem::take(&mut self.team.entries);
        let parts = entries.iter().filter(|entry| entry.part.is_some());
        self.team.entries = parts.cloned().collect();
        let waited = |id: &SessionId| {
            let entry = before.iter().find(|entry| entry.id == *id);
            entry.map_or(0, |entry| entry.approvals)
        };
        let news = piecrust_client::parts::running(&self.team.entries, &self.team.lead)
            .any(|entry| entry.approvals > waited(&entry.id));
        if news {
            self.tell_outside(Notice::Approval);
        }
        self.parts_due = self.team.runs().then(|| {
            let next = self.now + piecrust_client::parts::AGAIN;
            self.parts_due.unwrap_or(next)
        });
        self.team_changed();
    }

    fn tell(&mut self, told: Told) {
        self.told = Some(told);
        self.changed = true;
    }

    fn ask(&mut self, question: Question) {
        self.ask = Ask::new(question);
        self.page = Page::Ask;
        self.changed = true;
    }

    pub(crate) fn input(&mut self, input: Input) {
        match input {
            Input::Key(key) if keys::pressed(&key) => self.key(&key),
            Input::Paste(pasted) if self.page == Page::Chat => {
                self.approval.put_down();
                let reply = self.chat.paste(&pasted);
                self.obey(reply);
            }
            Input::Paste(pasted) if self.page == Page::Sessions => {
                let reply = self.sessions.paste(&pasted);
                self.obey(reply);
            }
            Input::Paste(pasted) if self.page == Page::Over => {
                // Not into a shell that a card covers.
                let asked = self.approval.is_open();
                if let Some(over) = self.over().filter(|over| !(asked && over.takes_all())) {
                    let reply = over.paste(&pasted);
                    self.obey(reply);
                }
            }
            Input::Resize(..) => self.changed = true,
            Input::FocusGained => (self.focused, self.notice) = (Some(true), None),
            Input::FocusLost => self.focused = Some(false),
            Input::Key(_) | Input::Paste(_) | Input::Mouse(_) => {}
        }
        if let Some(ask) = self.chat.asks() {
            self.look_for(ask);
        }
        self.send_wanted();
    }

    /// The next input came then or later. It may have waited for this loop, and more of them with it.
    pub(crate) fn input_at(&mut self, at: Instant, input: Input) {
        self.pressed = Some(at);
        self.input(input);
    }

    fn key(&mut self, key: &KeyEvent) {
        let at = self.pressed.take().unwrap_or(self.now);
        self.named = at;
        let [since, until] =
            [at, at.max(self.now)].map(|time| time.saturating_duration_since(self.began));
        let paused = self.pause.press((key.code, key.modifiers), since, until);
        self.changed |= self.note.take().is_some();
        let leaving = std::mem::take(&mut self.leaving);
        let busy = self.is_busy();
        // It takes every key but the two that mean the same everywhere.
        let asked = self.approval.is_open();
        let mut at_a_shell = false;
        if let Some(over) = self.over().filter(|over| over.takes_all()) {
            if !asked {
                let reply = over.key(key);
                return self.obey(reply);
            }
            at_a_shell = true;
        }
        // Reading stops first, and the run goes on. A card gets its key all the same.
        if (keys::ESCAPE.is(key) || keys::INTERRUPT.is(key)) && self.chat.hush() {
            self.changed = true;
            if !asked {
                return;
            }
        }
        // Whoever types at a shell has not read the card yet, and a no or a stop counts at once.
        if at_a_shell && let Err(why) = self.approval.is_meant(key, paused, at) {
            if let Some(why) = why {
                self.say(why);
            }
            return;
        }
        if asked && !keys::INTERRUPT.is(key) && !keys::REPAINT.is(key) && !self.asked(key, at) {
            return;
        }
        if keys::INTERRUPT.is(key) {
            // A recording goes first, and the run goes on.
            if self.page == Page::Chat && !asked && self.chat.dictation_key(key, busy) {
                self.changed = true;
            } else if busy {
                self.stop();
            } else if self.page == Page::Chat && !asked && self.chat.close_find() {
                self.changed = true;
            } else if self.page == Page::Chat && self.chat.has_draft() && !asked {
                self.chat.clear_draft();
                self.changed = true;
            } else if leaving {
                self.done = true;
            } else {
                self.leaving = true;
                self.say("Ctrl+C를 한 번 더 누르면 나갑니다");
            }
            return;
        }
        if keys::REPAINT.is(key) {
            (self.repaint, self.changed) = (true, true);
            if self.page == Page::Sessions {
                self.list();
            }
            return;
        }
        // With a draft it deletes, as in a shell.
        if keys::LEAVE.is(key) && !(self.page == Page::Chat && self.chat.has_draft()) {
            // Without a question it could lose what was typed.
            if self.chat.has_draft() && !leaving {
                self.leaving = true;
                self.say("쓰던 글이 사라집니다. 한 번 더 누르면 나갑니다");
            } else {
                self.done = true;
            }
            return;
        }
        if self.page == Page::Chat && !asked && self.chat.dictation_key(key, busy) {
            self.changed = true;
            return;
        }
        if self.page == Page::Chat && !self.chat.is_picking() {
            if keys::ESCAPE.is(key) {
                // What is on top goes first, then vim leaves insert mode. Only then the run stops.
                if !self.chat.close_menu(&self.session)
                    && !self.chat.vim_key(VimKey::Esc, &self.session)
                    && (busy || self.told.take().is_none())
                {
                    self.stop();
                }
                self.changed = true;
                return;
            }
            if keys::ENTER.is(key) && !self.chat.has_command() {
                match self.link() {
                    State::Lost => {
                        let sent = self.desk.open_again();
                        self.sent(sent);
                        self.changed = true;
                        return;
                    }
                    State::OtherBuild if !self.desk.is_opening() => {
                        self.ask(Question::Restart);
                        return;
                    }
                    _ => {}
                }
            }
        }
        // A key that types something is a command only where nothing is being written.
        let writes = self.chat.is_writing() && keys::typed(key).is_some();
        if self.page == Page::Chat
            && !writes
            && let Some(entry) = menu::by_key(key)
        {
            return self.run(entry, "");
        }
        if let Some(consent) = self.consent() {
            consent.pressed(at);
        }
        let reply = match self.page {
            Page::Chat if keys::SHOW_APPROVAL.is(key) && self.approval.waits() => {
                self.approval.show();
                Reply::Redraw
            }
            Page::Chat
                if (keys::ENTER.is(key) || keys::STEER.is(key)) && self.chat.log.holds(since) =>
            {
                Reply::Say(LOG_UNREAD)
            }
            Page::Chat => self.chat.key(key, &self.session),
            Page::Sessions => self.sessions.key(key),
            Page::Over => self.over_key(key, at),
            Page::Ask => return self.answer(key),
        };
        self.obey(reply);
    }

    fn over_key(&mut self, key: &KeyEvent, at: Instant) -> Reply {
        let Some((entry, over)) = &mut self.over else {
            return Reply::Leave;
        };
        let own = keys::of(entry.names[1], entry.key);
        let closes = keys::ESCAPE.is(key) || own.is_some_and(|own| own.is(key));
        over.pressed(at);
        match over.key(key) {
            Reply::Nothing if closes => Reply::Leave,
            reply => reply,
        }
    }

    /// A key on the page of an approval. Returns whether it is for the page below.
    fn asked(&mut self, key: &KeyEvent, at: Instant) -> bool {
        match self.approval.key(key, at) {
            Did::Nothing => {}
            Did::Redraw => self.changed = true,
            Did::Say(note) => self.say(note),
            Did::Answer(command) => {
                self.approve(command);
            }
            Did::RefuseAndStop(command) => {
                if self.approve(command) && self.is_busy() {
                    self.stop();
                }
            }
            Did::PutDown => {
                self.approval.put_down();
                self.changed = true;
            }
            Did::Typed if self.page == Page::Chat => {
                self.approval.put_down();
                self.changed = true;
                return true;
            }
            Did::Typed => {}
        }
        false
    }

    fn approve(&mut self, answer: Command) -> bool {
        let sent = self.send(answer);
        if sent {
            self.approval.sent();
            self.changed = true;
        }
        sent
    }

    fn answer(&mut self, key: &KeyEvent) {
        let answer = self.ask.key(key);
        match (answer, self.ask.question.clone()) {
            (Answer::Nothing, _) => return,
            (Answer::Say(note), _) => return self.say(note),
            (Answer::Redraw, _) => {}
            (Answer::No, Question::End) => self.page = Page::Chat,
            (Answer::No, Question::Delete { .. }) => self.page = Page::Sessions,
            (Answer::Yes, Question::Delete { id, weighed, .. }) => {
                self.page = Page::Sessions;
                let told = weighed;
                self.obey(Reply::Send(Command::Kept(Kept::Delete { id, told })));
            }
            (Answer::No, Question::Restart) => {
                self.page = Page::Chat;
                self.go(Place::Sessions);
            }
            (Answer::Yes, Question::End) => {
                self.page = Page::Chat;
                self.send(Command::End);
            }
            (Answer::Yes, Question::Restart) => {
                self.page = Page::Chat;
                self.send(Command::Restart);
            }
        }
        self.changed = true;
    }

    /// Esc and Ctrl+C. An abort while the session is idle would end what earlier runs left
    /// running, so then a sentence comes in its place.
    fn stop(&mut self) {
        let sent = self.desk.stop(&self.session);
        if sent.is_err() && self.link() == State::Attached && self.session.turn() == Turn::Idle {
            self.say("멈출 작업이 없습니다. 띄워 둔 서버까지 끝내려면 /종료를 쓰세요");
        } else {
            self.sent(sent);
        }
    }

    fn list(&mut self) -> bool {
        let sent = self.desk.list();
        self.sessions.requested();
        self.looks_around = false;
        self.sent(sent)
    }

    /// The loop is there, and wakes when a file is read.
    pub(crate) fn wakes(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.chat.reader.wakes(wake);
    }

    /// Text of the workspace becomes its path in the input. Anything else waits above it. The file
    /// is only handed over here, and comes in [`read_done`](Self::read_done).
    fn attach(&mut self, path: &str) {
        self.changed = true;
        if path == "-" {
            self.chat.reader.cancel_all();
            self.chat.tray.clear();
            return self.chat.clear_draft();
        }
        let path = match (path.strip_prefix("~/"), std::env::home_dir()) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => PathBuf::from(path),
        };
        let words = self.chat.written().to_owned();
        let named = self.since_began(self.named);
        self.chat.reader.read(&path, words, &self.folder, named);
        self.chat.clear_draft();
        self.read_done();
    }

    /// Takes in what has been read.
    fn read_done(&mut self) {
        for done in self.chat.reader.take() {
            self.changed = true;
            let why = match done.picked {
                Ok(Picked::Mention(file)) => {
                    self.chat.mention(&file);
                    continue;
                }
                Ok(Picked::File(file)) => match self.chat.tray.add_named(file, done.named) {
                    Ok(()) => continue,
                    Err(why) => why,
                },
                Err(why) => why,
            };
            // The command stands in the input again, so that the path can be corrected. Not over
            // what was written meanwhile: then the message names the path.
            let why = if self.chat.has_draft() {
                let path = attached_path(&done.words).unwrap_or_default();
                format!("{path}: {why}")
            } else {
                self.chat.returned(&done.words);
                why
            };
            self.tell(Told::Problem(Text::new(&why)));
        }
    }

    fn since_began(&self, at: Instant) -> Duration {
        at.saturating_duration_since(self.began)
    }

    /// Whether a file that was named has not come yet.
    #[cfg(test)]
    pub(crate) fn waits_for_reads(&self) -> bool {
        !self.chat.reader.waiting().is_empty()
    }

    #[cfg(test)]
    pub(crate) fn reads_with(&mut self, read: piecrust_client::attach::ReadFile) {
        self.chat.reader.reads_with(read);
    }

    fn run(&mut self, entry: &'static Entry, words: &str) {
        match entry.does {
            Does::Go(place) => self.go(place),
            Does::Send(command) => self.obey(Reply::Send(command())),
            Does::Write(words) => self.obey(Reply::Write(words)),
            Does::Open(overlay) => self.lay_over(entry, overlay),
            Does::Begin(overlay) => self.lay_over(entry, || overlay(words)),
        }
    }

    fn lay_over(&mut self, entry: &'static Entry, overlay: impl FnOnce() -> Box<dyn Overlay>) {
        if let Some(last) = self.over.take_if(|(_, over)| over.stays()) {
            self.kept = Some(last);
        }
        let kept = self.kept.take_if(|(own, _)| own.names == entry.names);
        let mut over = kept.map_or_else(overlay, |(_, over)| over);
        over.servers(&self.servers);
        over.browser(&self.browser);
        over.beside(&self.beside);
        self.over = Some((entry, over));
        self.page = Page::Over;
        let now = self.now;
        if let Some((_, over)) = &mut self.over {
            over.given(&self.put_away);
            over.team(&self.team);
        }
        // A page that was kept has been away.
        if let Some(consent) = self.consent() {
            consent.gone();
        }
        let lists = self.over().is_some_and(|over| {
            over.tick(now);
            over.lists()
        });
        // Nobody to ask: the page shows what it has without the names.
        if lists {
            self.desk.send(Command::ListSessions).ok();
        }
        self.look();
        self.configure(None);
        if self.over().is_some_and(|over| over.diagnoses()) {
            self.diagnose();
        }
        self.changed = true;
    }

    fn go(&mut self, place: Place) {
        self.page = match place {
            Place::Sessions => self.list_page(),
            Place::Export => {
                let Some(id) = self.desk.id().map(str::to_owned) else {
                    return self.say("내보낼 대화가 없습니다");
                };
                let page = self.list_page();
                self.sessions.export(&id);
                page
            }
            Place::Import => {
                let Some(folder) = self.desk.folder() else {
                    return self.say("프로젝트 폴더에서 연 세션이 있어야 가져올 수 있습니다");
                };
                let page = self.list_page();
                self.sessions.import(folder.as_str().to_owned());
                page
            }
            Place::New => {
                let sent = self.desk.open_new();
                self.sent(sent);
                return;
            }
            Place::Apart => {
                let sent = self.desk.open_apart();
                self.sent(sent);
                return;
            }
            Place::Merge => return self.copy_merge(),
            Place::Doctor => return self.run(&doctor::ENTRY, ""),
            Place::Cost => return self.run(&cost::ENTRY, ""),
            Place::Find => {
                self.chat.find("");
                Page::Chat
            }
            Place::Plan => {
                let plans = !self.session.plans();
                let sent = self.desk.order(&self.session, Order::Plan(plans));
                if self.sent(sent) {
                    self.say(if plans {
                        "계획 모드를 켰습니다. 에이전트는 읽고 계획만 합니다"
                    } else {
                        "계획 모드를 껐습니다"
                    });
                }
                self.page = Page::Chat;
                self.changed = true;
                return;
            }
            Place::Dictate => {
                self.chat.dictate();
                Page::Chat
            }
            Place::Talk => {
                self.chat.converse(&self.session);
                Page::Chat
            }
            Place::End if self.has_ended() => return self.say("이미 끝난 세션입니다"),
            Place::End if self.link() == State::Attached => return self.ask(Question::End),
            Place::End => return self.say("연결된 세션이 없습니다"),
        };
        self.changed = true;
    }

    fn copy_merge(&mut self) {
        if self.desk.branch().is_none() {
            return self.say("이 세션은 전용 폴더를 쓰지 않습니다");
        }
        let Some(command) = self.desk.merge_command() else {
            return self.say("PieCrust가 만든 브랜치 이름이 아니어서 복사하지 않았습니다");
        };
        self.obey(Reply::Copy(command));
    }

    fn list_page(&mut self) -> Page {
        self.sessions.closed();
        if !self.list() {
            self.sessions.failed();
        }
        Page::Sessions
    }

    fn obey(&mut self, reply: Reply) {
        match reply {
            Reply::Nothing => {}
            Reply::Redraw => self.changed = true,
            Reply::Send(Command::Open(Open::Existing(id)))
                if self.link() == State::Attached
                    && self.desk.id() == Some(&id)
                    && !self.has_ended() =>
            {
                self.page = Page::Chat;
                if let Some(words) = self.sessions.words() {
                    self.chat.find(&words);
                }
                self.changed = true;
            }
            Reply::Send(Command::Open(open)) => {
                self.looks_for = match &open {
                    Open::Existing(id) => Some(id.clone()).zip(self.sessions.words()),
                    Open::New(_) | Open::Apart(_) | Open::Last(_) => None,
                };
                let sent = self.desk.open(open);
                self.sent(sent);
            }
            Reply::Send(Command::Ask(ask)) => {
                if let Asked::Offer(port) = ask {
                    self.offering = Some(port);
                }
                // Before it is sent: if nobody hears it, the answer comes at once.
                if matches!(ask, Asked::StartParts(_)) {
                    (self.team.starting, self.team.trouble) = (true, None);
                    self.team_changed();
                }
                self.look_for(ask);
                self.changed = true;
            }
            Reply::Send(Command::Kept(kept)) => {
                // Each of them takes a moment, some seconds at most.
                let says = match &kept {
                    Kept::Weigh(_) => Some("지우면 무엇이 사라지는지 확인하는 중입니다"),
                    Kept::Delete { .. } => Some("세션을 지우는 중입니다"),
                    Kept::Export { .. } => Some("대화를 저장하는 중입니다"),
                    Kept::Import { .. } => Some("대화를 가져오는 중입니다"),
                    // The page says it.
                    Kept::Search(_) | Kept::Rename { .. } => None,
                };
                if !self.send(Command::Kept(kept)) {
                    self.sessions.failed();
                } else if let Some(says) = says {
                    self.say(says);
                }
                self.changed = true;
            }
            Reply::Send(Command::Order(order)) => {
                let sent = self.desk.order(&self.session, order);
                self.sent(sent);
            }
            Reply::Send(command) => {
                let submits = matches!(
                    command,
                    Command::Submit(_)
                        | Command::Steer(_)
                        | Command::Attach { .. }
                        | Command::Reply { .. }
                );
                // A command for the sandbox leaves the files for the next message.
                let shell = matches!(command, Command::Shell(_));
                if self.send(command) {
                    if submits {
                        self.chat.sent();
                        self.changed = true;
                    } else if shell {
                        self.chat.clear_draft();
                        self.changed = true;
                    }
                }
            }
            Reply::Go(place) => self.go(place),
            Reply::Run(entry) => {
                self.chat.clear_draft();
                self.run(entry, "");
            }
            Reply::Begin(entry, words) => {
                self.chat.clear_draft();
                self.run(entry, &words);
            }
            Reply::Copy(text) => {
                self.copied = Some(text);
                // The terminal does not answer, so this cannot promise more.
                self.say("터미널에 복사를 요청했습니다");
            }
            Reply::Say(note) => self.say(note),
            Reply::Pull(repository, branch) => {
                self.over = Some((&pull::ENTRY, pull::open(repository, branch)));
                self.page = Page::Over;
                let now = self.now;
                if let Some(over) = self.over() {
                    over.tick(now);
                }
                self.changed = true;
            }
            Reply::PutAway(text) => {
                self.put_away.insert(text);
                self.changed = true;
            }
            Reply::Attach(path) => self.attach(&path),
            Reply::Open(address) => {
                self.to_open = Some(address);
                self.changed = true;
            }
            Reply::Mention(file) => {
                self.page = Page::Chat;
                self.chat.mention(&file);
                self.changed = true;
            }
            Reply::Write(prompt) => {
                self.chat.returned(prompt);
                self.page = Page::Chat;
                self.changed = true;
            }
            Reply::Proceed(prompt) => {
                self.obey(Reply::Send(Command::Order(Order::Plan(false))));
                if self.send(Command::Submit(prompt.to_owned())) {
                    self.page = Page::Chat;
                }
                self.changed = true;
            }
            Reply::Edit(prompt) => {
                self.page = Page::Chat;
                self.chat.returned(&prompt);
                let sent = self.desk.order(&self.session, Order::Plan(false));
                if self.sent(sent) {
                    self.say("계획 모드를 껐습니다. 계획을 고친 뒤 Enter로 보내세요");
                }
                self.changed = true;
            }
            Reply::Compose(message) => {
                self.chat.returned(&message);
                self.page = Page::Chat;
                self.changed = true;
            }
            Reply::Quote(words) => match self.chat.quote(&words) {
                Ok(()) => self.say("대화에 넣었습니다"),
                Err(why) => self.say(why),
            },
            Reply::Switch(order) => {
                self.obey(Reply::Send(Command::Order(order)));
                self.obey(Reply::Leave);
            }
            Reply::Leave => {
                self.page = Page::Chat;
                self.changed = true;
            }
            Reply::Stop => self.stop(),
            Reply::Branch(prompt, files) => {
                let with_files = files.is_some();
                let asked = branching::branch(prompt.before, files);
                self.request(Pending {
                    ask: Asked::Branch(asked),
                    prompt: Some(prompt),
                    files: with_files,
                });
            }
            Reply::TakeBack(run, files) => {
                self.request(Pending {
                    ask: Asked::TakeBack { run, files },
                    prompt: None,
                    files: true,
                });
            }
            Reply::Change(change) => {
                let problem = self.change(change);
                self.configure(problem);
            }
            Reply::Diagnose => {
                self.diagnose();
                self.changed = true;
            }
            // Not as `Send`, which empties the input after a prompt.
            Reply::StopJob(id) => {
                self.send(Command::Submit(jobs::stop(id)));
            }
            Reply::StopExplorer(id) => {
                self.send(Command::Submit(jobs::stop_explorer(id)));
            }
        }
    }

    /// A second press while the first is on its way sends nothing.
    fn request(&mut self, pending: Pending) {
        if self.pending.is_none() {
            let ask = pending.ask.clone();
            self.pending = Some(pending);
            self.look_for(ask);
        }
        self.changed = true;
    }

    fn say(&mut self, note: &'static str) {
        self.note = Some(note);
        self.changed = true;
    }

    fn send(&mut self, command: Command) -> bool {
        let sent = self.desk.send(command);
        self.sent(sent)
    }

    /// Returns whether the command is on its way. If not, the screen says why.
    fn sent(&mut self, sent: Result<(), &'static str>) -> bool {
        match sent {
            // What was said is about something before this.
            Ok(()) => self.changed |= self.told.take().is_some(),
            Err(why) => self.say(why),
        }
        // The header says what is under way.
        self.changed |= self.desk.is_opening();
        self.approval.leave(self.desk.is_opening());
        sent.is_ok()
    }

    /// Colours came for code that may be on the screen.
    pub(crate) fn coloured(&mut self) {
        self.changed |= piecrust_colour::here().take();
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame) {
        self.changed = false;
        if self.approval.is_open() {
            self.approval
                .draw(frame, self.workspace.as_str(), self.note);
            self.paint_theme(frame.buffer_mut());
            return;
        }
        let area = frame.area();
        // A low screen is for the conversation, unless the header has something to say.
        let header = self.page != Page::Chat
            || self.link() != State::Attached
            || self.desk.is_opening()
            || area.height >= theme::HEADER_FROM;
        let header = area.height.min(header.into());
        let mut body = Rect {
            y: area.y + header,
            height: area.height.saturating_sub(header + 1),
            ..area
        };
        // What is said last is never cut: it goes on above, and the page gives the rows.
        let noted = self.noted(area.width);
        let more = u16::try_from(noted.len().saturating_sub(1)).unwrap_or(u16::MAX);
        let more = more.min(body.height / 2);
        body.height -= more;
        let below = body.bottom();
        if self.approval.waits() && body.height > 0 {
            body.height -= 1;
            let band = Rect {
                y: body.bottom(),
                height: 1,
                ..body
            };
            let in_chat = self.page == Page::Chat;
            self.approval.draw_band(frame.buffer_mut(), band, in_chat);
        }
        body.height -= self.draw_told(frame.buffer_mut(), body);
        let seconds = self.seconds();
        let workspace = self.workspace.as_str().split('\n').next();
        let workspace = workspace.unwrap_or_default();
        let status = self.status_words();
        match self.page {
            Page::Chat => {
                let place = format!(
                    "{workspace}에서 할 일을 적어 보내세요. 에이전트의 명령은 샌드박스 안에서 돕니다."
                );
                let (title, below, input) = self.words(&place);
                let about = About {
                    title,
                    below,
                    input,
                    seconds,
                    status: &status,
                    proposed: self.team.proposal.is_some(),
                };
                self.chat.draw(frame, body, &self.session, &about);
            }
            Page::Sessions => {
                let folder = self.desk.folder();
                let folder = folder.as_ref().map(Text::as_str);
                let open = self.desk.id().map(|id| (id, self.is_busy()));
                self.sessions.draw(frame, body, folder, open);
            }
            Page::Over => {
                if let Some((_, over)) = &mut self.over {
                    over.draw(frame, body, &self.session);
                }
            }
            Page::Ask => self.ask.draw(frame, body),
        }
        let buffer = frame.buffer_mut();
        if header > 0 {
            self.draw_header(buffer, row(area, 0), workspace);
        }
        if area.height > header {
            let foot = Rect {
                y: below,
                height: more + 1,
                ..area
            };
            self.draw_footer(buffer, foot, &noted);
        }
        self.paint_theme(buffer);
        // A page may have learned its size.
        self.send_wanted();
    }

    /// The last thing on a frame. `NO_COLOR` counts for more than a theme.
    fn paint_theme(&self, buffer: &mut Buffer) {
        if self.colour {
            theme::of(buffer, self.settings.theme);
        } else {
            theme::without_colour(buffer);
        }
    }

    /// The title and the words of an empty page, and those of the empty input.
    fn words<'a>(&self, new: &'a str) -> (&'a str, &'a str, Option<&'a str>) {
        match self.link() {
            State::Opening => (
                "세션을 여는 중입니다",
                OPENING,
                Some("세션이 열리면 보낼 수 있습니다"),
            ),
            State::Choosing => (
                "열린 세션이 없습니다",
                "/세션으로 고르거나 /새로로 새 세션을 시작하세요.",
                Some("먼저 세션을 고르세요"),
            ),
            State::Attached => ("새 세션입니다", new, None),
            State::OtherBuild => (
                "다른 빌드의 PieCrust가 돌리는 세션입니다",
                "여기에는 보여 줄 수 없습니다.",
                Some("Enter를 누르면 다시 시작할지 묻습니다"),
            ),
            State::Lost if self.desk.id().is_some() => (
                "연결이 끊겼습니다",
                "",
                Some("연결이 끊겼습니다. Enter로 다시 연결하세요"),
            ),
            State::Lost => (
                "세션을 열지 못했습니다",
                "Enter로 다시 시도하세요. /진단은 까닭을 찾고, /세션은 다른 세션을 고릅니다.",
                Some("Enter로 다시 시도하세요"),
            ),
        }
    }

    /// At the bottom, below the page. Returns its height.
    fn draw_told(&self, buffer: &mut Buffer, page: Rect) -> u16 {
        let (text, style) = match &self.told {
            Some(Told::Problem(text) | Told::Left(text)) => (text.as_str(), theme::BAD),
            Some(Told::Saved(text)) => (text.as_str(), theme::BUSY),
            Some(Told::Hint(text)) => (*text, theme::BUSY),
            None => return 0,
        };
        let mut rows = Vec::new();
        let columns = page.width.saturating_sub(theme::INDENT);
        wrap(text, 0, columns.into(), |start, end| {
            rows.push(text.get(start..end).unwrap_or_default());
        });
        let most = usize::from(page.height / 2);
        let cut = rows.len() > most;
        rows.truncate(most);
        let height = u16::try_from(rows.len()).unwrap_or_default();
        let area = Rect {
            y: page.bottom() - height,
            height,
            ..page
        };
        for (at, words) in rows.iter().enumerate() {
            let place = row(area, at);
            paint(buffer, place, "!", style);
            let end = paint(buffer, indent(place, theme::INDENT), words, theme::PLAIN);
            if cut && at + 1 == rows.len() {
                let last = page.right().saturating_sub(1).min(end) - place.x;
                paint(buffer, indent(place, last), theme::ELLIPSIS, theme::PLAIN);
            }
        }
        height
    }

    fn draw_header(&self, buffer: &mut Buffer, area: Rect, workspace: &str) {
        let (title, about, side) = match self.page {
            Page::Chat => {
                let inside = self.link() == State::Attached && !self.has_ended();
                let side = if inside { "샌드박스 안" } else { "" };
                ("PieCrust", workspace.to_owned(), side.to_owned())
            }
            Page::Sessions => ("세션 고르기", String::new(), self.sessions.position()),
            Page::Over => self
                .over
                .as_ref()
                .map_or_else(Default::default, |(_, over)| {
                    let source = over.source().map_or("", Source::label);
                    (over.title(), over.about(), source.to_owned())
                }),
            Page::Ask => ("PieCrust가 묻습니다", String::new(), String::new()),
        };
        let (side, style) = match self.link() {
            State::Lost => ("연결 끊김".to_owned(), theme::BAD),
            _ if self.desk.is_opening() => ("여는 중".to_owned(), theme::BUSY),
            State::OtherBuild if self.page == Page::Chat => ("다른 빌드".to_owned(), theme::BAD),
            _ => (side, theme::QUIET),
        };
        let x = paint(buffer, area, title, theme::STRONG);
        let right = u16::try_from(width(&side)).unwrap_or(u16::MAX);
        let right = area.width.saturating_sub(right);
        paint(buffer, indent(area, right), &side, style);
        let between = Rect {
            width: right.saturating_sub(1),
            ..area
        };
        let place = indent(between, x - area.x + theme::HINT_GAP);
        if self.page != Page::Chat {
            paint_clipped(buffer, place, &about, theme::QUIET);
        } else if let Some(branch) = self.desk.branch() {
            // The branch stays, and the path before it is shortened.
            let after = format!(" · {}", branch.as_str());
            let left = usize::from(place.width).saturating_sub(width(&after));
            if left == 0 {
                paint_clipped(buffer, place, branch.as_str(), theme::QUIET);
            } else {
                let width = u16::try_from(left).unwrap_or(u16::MAX);
                let x = paint_path(buffer, Rect { width, ..place }, &about, theme::QUIET);
                paint(buffer, indent(place, x - place.x), &after, theme::QUIET);
            }
        } else {
            paint_path(buffer, place, &about, theme::QUIET);
        }
    }

    /// What was said last, in rows beside the label of a voice conversation.
    fn noted(&self, columns: u16) -> Vec<&'static str> {
        let mut rows = Vec::new();
        if let Some(note) = self.note {
            let beside = if self.chat.is_conversing() {
                width(TALKS) + 2
            } else {
                0
            };
            let columns = usize::from(columns).saturating_sub(beside);
            wrap(note, 0, columns, |start, end| {
                rows.push(note.get(start..end).unwrap_or_default());
            });
        }
        rows
    }

    fn draw_footer(&self, buffer: &mut Buffer, mut area: Rect, noted: &[&str]) {
        // On every page for as long as it is on.
        if self.chat.is_conversing() {
            let left = paint_right(buffer, area, TALKS);
            area.width = left.width.saturating_sub(1);
        }
        if !noted.is_empty() {
            for (at, words) in noted.iter().enumerate() {
                paint(buffer, row(area, at), words, theme::BUSY);
            }
            return;
        }
        let hints = match self.page {
            Page::Chat if self.link() == State::Lost && !self.chat.is_picking() => vec![
                keys::ENTER.to("다시 연결"),
                keys::SESSIONS,
                keys::PICK,
                keys::PAGE_UP,
            ],
            Page::Chat => {
                let mut hints = self.chat.hints(&self.session);
                if self.told.is_some() && !self.is_busy() && !self.chat.is_picking() {
                    hints.insert(0, keys::ESCAPE.to("알림 닫기"));
                }
                hints
            }
            Page::Sessions => self.sessions.hints(),
            Page::Over => {
                let over = self.over.as_ref();
                let mut hints = over.map_or_else(Vec::new, |(_, over)| over.hints());
                // Unless the page has a use for Esc just now.
                let takes_all = over.is_some_and(|(_, over)| over.takes_all());
                if !takes_all && !hints.iter().any(|hint| hint.codes == keys::ESCAPE.codes) {
                    hints.push(keys::ESCAPE.to("돌아가기"));
                }
                // The way back always shows: where not all fit, others go, from the end.
                let columns = |hint: &keys::Key| {
                    let hint = hint.now();
                    width(hint.label) + 1 + width(hint.meaning) + usize::from(theme::HINT_GAP)
                };
                let room = usize::from(area.width + theme::HINT_GAP);
                while hints.iter().map(columns).sum::<usize>() > room {
                    let other = |hint: &keys::Key| hint.label != keys::ESCAPE.label;
                    let Some(last) = hints.iter().rposition(other) else {
                        break;
                    };
                    hints.remove(last);
                }
                hints
            }
            Page::Ask => self.ask.hints(),
        };
        paint_hints(buffer, area, &hints);
    }
}
