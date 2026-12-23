//! Which page is open, where a key goes, and what the session process hears.

mod approval;
mod ask;
mod help;
mod terminal;

use std::time::{Duration, Instant, SystemTime};

use crossterm::event::{Event as Input, KeyEvent};
use piecrust_client::{Changes, Command, Desk, Open, SessionEntry, State, Update};
use piecrust_core::{Event, Session, Text, Turn, step};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::app::approval::{Approval, Did};
use crate::app::ask::{Answer, Ask, Question};
use crate::app::help::Help;
use crate::pages::chat::{About, Chat};
use crate::pages::diff::Diff;
use crate::pages::sessions::Sessions;
use crate::shared::text::{
    indent, paint, paint_clipped, paint_hints, paint_path, row, width, wrap,
};
use crate::shared::{Place, Reply, keys, theme};

pub use terminal::run;
#[cfg(test)]
pub(crate) use terminal::{Message, drive};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Chat,
    Sessions,
    Diff,
    Help,
    Ask,
}

/// What stays on the screen until the user closes it or goes on.
enum Told {
    /// Something failed.
    Problem(Text),
    Hint(&'static str),
}

pub(crate) struct App {
    page: Page,
    chat: Chat,
    sessions: Sessions,
    diff: Diff,
    help: Help,
    ask: Ask,
    /// Over the page, whichever it is.
    approval: Approval,
    workspace: Text,
    session: Session,
    desk: Desk,
    told: Option<Told>,
    /// The list was asked for to see whether another session runs in this folder.
    looks_around: bool,
    /// Said in place of the hints until the next key.
    note: Option<&'static str>,
    /// Ctrl+C was the last key and there was nothing to stop or to empty.
    leaving: bool,
    /// The time of the last message, and when the work that goes on began. Nothing if it began
    /// before this UI came.
    now: Instant,
    busy_since: Option<Instant>,
    /// `NO_COLOR` is not set.
    colour: bool,
    /// The next frame sends every cell, for a terminal that something else wrote to.
    repaint: bool,
    /// The screen no longer shows what is here.
    changed: bool,
    /// For the clipboard, with the next frame.
    copied: Option<String>,
    done: bool,
}

impl App {
    pub(crate) fn new(desk: Desk, colour: bool) -> Self {
        let mut app = Self {
            page: Page::Chat,
            chat: Chat::default(),
            sessions: Sessions::default(),
            diff: Diff::default(),
            help: Help::default(),
            ask: Ask::new(Question::End),
            approval: Approval::new(Instant::now()),
            workspace: Text::default(),
            session: Session::default(),
            desk,
            told: None,
            looks_around: false,
            note: None,
            leaving: false,
            now: Instant::now(),
            busy_since: None,
            colour,
            repaint: false,
            changed: true,
            copied: None,
            done: false,
        };
        if app.link() == State::Choosing {
            app.open(Place::Sessions);
        }
        app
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

    fn read_changes(&mut self) {
        if let Err(why) = self.desk.send(Command::Changes) {
            self.changes_arrived(Err(Text::new(why)));
        }
    }

    pub(crate) fn changes_arrived(&mut self, found: Result<Changes, Text>) {
        self.diff.arrived(found);
        self.changed |= self.page == Page::Diff;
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
    }

    /// Whether the terminal has to be told that an approval waits now, or none.
    pub(crate) fn take_news(&mut self) -> Option<bool> {
        self.approval.take_news()
    }

    /// When the screen changes by itself: with each second of work, and when an approval can be
    /// given.
    pub(crate) fn next_change(&self) -> Option<Instant> {
        if self.approval.is_open() {
            return self.approval.next_change();
        }
        let since = self.busy_since.filter(|_| self.page == Page::Chat)?;
        Some(since + Duration::from_secs(self.seconds()? + 1))
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        let before = self.seconds();
        self.now = now;
        self.changed |= self.page == Page::Chat && self.seconds() != before;
        self.changed |= self.approval.tick(now);
    }

    /// Whether there is work that a key can stop.
    fn is_busy(&self) -> bool {
        self.link() == State::Attached
            && matches!(self.session.turn(), Turn::Waiting | Turn::Running)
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
        match update {
            Update::Attached {
                workspace, session, ..
            } => {
                self.show(workspace, *session);
                // A list that the user is waiting for says it as well.
                if self.desk.is_new() && self.desk.send(Command::ListSessions).is_ok() {
                    self.looks_around = true;
                }
            }
            Update::Changes(found) => self.changes_arrived(found),
            Update::Event(event) => {
                // The run may have changed what is on the page.
                if event == Event::RunSettled && self.page == Page::Diff {
                    self.read_changes();
                }
                let grew = Chat::grows_text(&event);
                let was_busy = self.is_busy();
                // Only the session process carries out effects.
                step(&mut self.session, event);
                match (was_busy, self.is_busy()) {
                    (false, true) => self.busy_since = Some(self.now),
                    // What was said is about the work that is over now.
                    (true, false) => (self.busy_since, self.note) = (None, None),
                    _ => {}
                }
                self.chat.session_changed(grew);
                // Another UI has ended it.
                if self.page == Page::Ask && self.has_ended() {
                    self.page = Page::Chat;
                }
                self.changed |= self.page == Page::Chat;
            }
            Update::Returned(prompt) => {
                self.chat.returned(&prompt);
                self.tell(Told::Hint(
                    "세션이 받지 않은 글을 입력란에 돌려놓았습니다. 확인하고 다시 보내세요",
                ));
            }
            Update::Sessions(entries) => self.listed(entries),
            Update::Approval(event) => {
                if self.approval.take(event) {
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
    }

    fn show(&mut self, workspace: Text, session: Session) {
        self.workspace = workspace;
        self.session = session;
        self.busy_since = None;
        self.looks_around = false;
        self.told = None;
        self.approval.forget();
        self.chat.attached();
        if matches!(self.page, Page::Sessions | Page::Ask) {
            self.page = Page::Chat;
        }
        self.changed = true;
    }

    fn listed(&mut self, entries: Vec<SessionEntry>) {
        if std::mem::take(&mut self.looks_around)
            && self.desk.has_neighbour(&entries, &self.workspace)
        {
            self.tell(Told::Hint(
                "이 폴더에서 다른 세션도 돌고 있습니다. 서로의 변경을 덮어쓸 수 있습니다. Ctrl+S로 볼 수 있습니다",
            ));
        }
        self.sessions
            .arrived(entries, SystemTime::now(), self.desk.id());
        self.changed |= self.page == Page::Sessions;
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
            Input::Resize(..) => self.changed = true,
            Input::Key(_)
            | Input::Paste(_)
            | Input::Mouse(_)
            | Input::FocusGained
            | Input::FocusLost => {}
        }
    }

    fn key(&mut self, key: &KeyEvent) {
        self.changed |= self.note.take().is_some();
        let leaving = std::mem::take(&mut self.leaving);
        let busy = self.is_busy();
        // It takes every key but the two that mean the same everywhere.
        let asked = self.approval.is_open();
        if asked && !keys::INTERRUPT.is(key) && !keys::REPAINT.is(key) && !self.asked(key) {
            return;
        }
        if keys::INTERRUPT.is(key) {
            if busy {
                self.stop();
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
        if self.page == Page::Chat && !self.chat.is_picking() {
            if keys::ESCAPE.is(key) {
                if busy || self.told.take().is_none() {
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
        let reply = match self.page {
            Page::Chat if keys::SESSIONS.is(key) => Reply::Open(Place::Sessions),
            Page::Chat if keys::DIFF.is(key) => Reply::Open(Place::Diff),
            Page::Chat if keys::SHOW_APPROVAL.is(key) && self.approval.waits() => {
                self.approval.show();
                Reply::Redraw
            }
            Page::Chat => self.chat.key(key, &self.session),
            Page::Sessions => self.sessions.key(key),
            Page::Diff => self.diff.key(key),
            Page::Help => self.help.key(key),
            Page::Ask => return self.answer(key),
        };
        self.obey(reply);
    }

    /// A key on the page of an approval. Returns whether it is for the page below.
    fn asked(&mut self, key: &KeyEvent) -> bool {
        match self.approval.key(key) {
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
        match (self.ask.key(key), self.ask.question) {
            (Answer::Nothing, _) => return,
            (Answer::Redraw, _) => {}
            (Answer::No, Question::End) => self.page = Page::Chat,
            (Answer::No, Question::Restart) => {
                self.page = Page::Chat;
                self.open(Place::Sessions);
            }
            (Answer::Yes, question) => {
                self.page = Page::Chat;
                let command = match question {
                    Question::End => Command::End,
                    Question::Restart => Command::Restart,
                };
                self.send(command);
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

    fn open(&mut self, place: Place) {
        self.page = match place {
            Place::Sessions => {
                self.sessions.closed();
                if !self.list() {
                    self.sessions.failed();
                }
                Page::Sessions
            }
            Place::Diff => {
                self.diff.opened();
                self.read_changes();
                Page::Diff
            }
            Place::Help => {
                self.help = Help::default();
                Page::Help
            }
            Place::New => {
                let sent = self.desk.open_new();
                self.sent(sent);
                return;
            }
            Place::End if self.has_ended() => return self.say("이미 끝난 세션입니다"),
            Place::End if self.link() == State::Attached => return self.ask(Question::End),
            Place::End => return self.say("연결된 세션이 없습니다"),
        };
        self.changed = true;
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
                self.changed = true;
            }
            Reply::Send(Command::Open(open)) => {
                let sent = self.desk.open(open);
                self.sent(sent);
            }
            Reply::Send(command) => {
                let submits = matches!(command, Command::Submit(_));
                if self.send(command) && submits {
                    self.chat.sent();
                    self.changed = true;
                }
            }
            Reply::Open(place) => self.open(place),
            Reply::Copy(text) => {
                self.copied = Some(text);
                // The terminal does not answer, so this cannot promise more.
                self.say("터미널에 복사를 요청했습니다");
            }
            Reply::Say(note) => self.say(note),
            Reply::Leave => {
                self.page = Page::Chat;
                self.changed = true;
            }
        }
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
        // An answer to the session that is left would go nowhere. It asks again when it is back.
        if self.desk.is_opening() {
            self.approval.forget();
        }
        sent.is_ok()
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame) {
        self.changed = false;
        if self.approval.is_open() {
            self.approval
                .draw(frame, self.workspace.as_str(), self.note);
            if !self.colour {
                theme::without_colour(frame.buffer_mut());
            }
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
                };
                self.chat.draw(frame, body, &self.session, &about);
            }
            Page::Sessions => {
                let folder = self.desk.folder();
                let folder = folder.as_ref().map(Text::as_str);
                self.sessions.draw(frame, body, folder, self.desk.id());
            }
            Page::Diff => self.diff.draw(frame, body),
            Page::Help => self.help.draw(frame, body),
            Page::Ask => self.ask.draw(frame, body),
        }
        let buffer = frame.buffer_mut();
        if header > 0 {
            self.draw_header(buffer, row(area, 0), workspace);
        }
        if area.height > header {
            self.draw_footer(buffer, row(area, usize::from(below - area.y)));
        }
        if !self.colour {
            theme::without_colour(buffer);
        }
    }

    /// The title and the words of an empty page, and those of the empty input.
    fn words<'a>(&self, new: &'a str) -> (&'a str, &'a str, Option<&'a str>) {
        match self.link() {
            State::Opening => (
                "세션을 여는 중입니다",
                "macOS가 키체인 접근을 물을 수 있습니다.",
                Some("세션이 열리면 보낼 수 있습니다"),
            ),
            State::Choosing => (
                "열린 세션이 없습니다",
                "Ctrl+S로 세션을 고르거나 /새로로 새 세션을 시작하세요.",
                Some("먼저 세션을 고르세요"),
            ),
            State::Attached => ("새 대화입니다", new, None),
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
                "Enter로 다시 시도하거나 Ctrl+S로 다른 세션을 고르세요.",
                Some("Enter로 다시 시도하세요"),
            ),
        }
    }

    /// At the bottom, below the page. Returns its height.
    fn draw_told(&self, buffer: &mut Buffer, page: Rect) -> u16 {
        let (text, style) = match &self.told {
            Some(Told::Problem(text)) => (text.as_str(), theme::BAD),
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
            // What the agent wrote is nothing to base an approval on.
            Page::Diff => {
                let about = self.diff.about();
                let from = if about.is_empty() {
                    ""
                } else {
                    "샌드박스 안에서 온 내용"
                };
                ("바뀐 내용", about, from.to_owned())
            }
            Page::Help => ("도움말", String::new(), String::new()),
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
        if self.page == Page::Chat {
            paint_path(buffer, place, &about, theme::QUIET);
        } else {
            paint_clipped(buffer, place, &about, theme::QUIET);
        }
    }

    fn draw_footer(&self, buffer: &mut Buffer, area: Rect) {
        if let Some(note) = self.note {
            paint_clipped(buffer, area, note, theme::BUSY);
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
            Page::Diff => self.diff.hints(),
            Page::Help => self.help.hints(),
            Page::Ask => Ask::hints(),
        };
        paint_hints(buffer, area, &hints);
    }
}
