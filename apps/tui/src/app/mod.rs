//! Which page is open, where a key goes, and what the session process hears.

mod help;
mod terminal;

use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::{Duration, Instant, SystemTime};

use crossterm::event::{Event as Input, KeyEvent};
use piecrust_core::{Session, Text, Turn, step};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::app::help::Help;
use crate::pages::chat::Chat;
use crate::pages::diff::Diff;
use crate::pages::sessions::Sessions;
use crate::shared::link::{Command, Update};
use crate::shared::text::{indent, paint, paint_clipped, paint_hints, row, width};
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
}

pub(crate) struct App {
    page: Page,
    chat: Chat,
    sessions: Sessions,
    diff: Diff,
    help: Help,
    workspace: Text,
    session: Session,
    connection: Connection,
    commands: SyncSender<Command>,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Connection {
    Starting,
    Up,
    Lost,
}

impl App {
    pub(crate) fn new(commands: SyncSender<Command>, colour: bool) -> Self {
        Self {
            page: Page::Chat,
            chat: Chat::default(),
            sessions: Sessions::default(),
            diff: Diff::default(),
            help: Help::default(),
            workspace: Text::default(),
            session: Session::default(),
            connection: Connection::Starting,
            commands,
            note: None,
            leaving: false,
            now: Instant::now(),
            busy_since: None,
            colour,
            repaint: false,
            changed: true,
            copied: None,
            done: false,
        }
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

    /// When the screen changes by itself: with each second of work, and otherwise never.
    pub(crate) fn next_second(&self) -> Option<Instant> {
        let since = self.busy_since.filter(|_| self.page == Page::Chat)?;
        Some(since + Duration::from_secs(self.seconds()? + 1))
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        let before = self.seconds();
        self.now = now;
        self.changed |= self.page == Page::Chat && self.seconds() != before;
    }

    fn is_busy(&self) -> bool {
        matches!(self.session.turn(), Turn::Waiting | Turn::Running)
    }

    pub(crate) fn connection_lost(&mut self) {
        self.connection = Connection::Lost;
        self.busy_since = None;
        self.changed = true;
    }

    pub(crate) fn update(&mut self, update: Update) {
        match update {
            Update::Attached { workspace, session } => {
                self.workspace = workspace;
                self.session = *session;
                self.connection = Connection::Up;
                self.busy_since = None;
                self.chat.attached();
                if self.page == Page::Sessions {
                    self.page = Page::Chat;
                }
                self.changed = true;
            }
            Update::Event(event) => {
                let grew = Chat::grows_text(&event);
                let was_busy = self.is_busy();
                // Only the session process carries out effects.
                step(&mut self.session, event);
                match (was_busy, self.is_busy()) {
                    (false, true) => self.busy_since = Some(self.now),
                    (_, false) => self.busy_since = None,
                    (true, true) => {}
                }
                self.chat.session_changed(grew);
                self.changed |= self.page == Page::Chat;
            }
            Update::Sessions(entries) => {
                self.sessions.arrived(entries, SystemTime::now());
                self.changed |= self.page == Page::Sessions;
            }
            Update::Diff(text) => {
                self.diff.arrived(text);
                self.changed |= self.page == Page::Diff;
            }
        }
    }

    pub(crate) fn input(&mut self, input: Input) {
        match input {
            Input::Key(key) if keys::pressed(&key) => self.key(&key),
            Input::Paste(pasted) if self.page == Page::Chat => {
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
        // M3: while an approval is open it takes every key here, before anything else.
        let busy = self.is_busy();
        if keys::INTERRUPT.is(key) {
            if busy {
                self.send(Command::Abort);
            } else if self.page == Page::Chat && self.chat.has_draft() {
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
        let reply = match self.page {
            Page::Chat if keys::ESCAPE.is(key) && busy && !self.chat.is_picking() => {
                Reply::Send(Command::Abort)
            }
            Page::Chat if keys::SESSIONS.is(key) => Reply::Open(Place::Sessions),
            Page::Chat if keys::DIFF.is(key) => Reply::Open(Place::Diff),
            Page::Chat => self.chat.key(key, &self.session),
            Page::Sessions => self.sessions.key(key),
            Page::Diff => self.diff.key(key),
            Page::Help => self.help.key(key),
        };
        self.obey(reply);
    }

    fn open(&mut self, place: Place) {
        let page = match place {
            Place::Sessions if self.send(Command::ListSessions) => Page::Sessions,
            Place::Diff if self.send(Command::ShowDiff) => {
                self.diff.requested();
                Page::Diff
            }
            Place::Help => {
                self.help = Help::default();
                Page::Help
            }
            Place::Sessions | Place::Diff => return,
        };
        self.page = page;
        self.changed = true;
    }

    fn obey(&mut self, reply: Reply) {
        match reply {
            Reply::Nothing => {}
            Reply::Redraw => self.changed = true,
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

    /// Never waits. Returns whether the command is on its way.
    fn send(&mut self, command: Command) -> bool {
        let sent = match self.connection {
            Connection::Starting => {
                self.say("아직 세션에 연결하는 중입니다");
                return false;
            }
            Connection::Up | Connection::Lost => self.commands.try_send(command),
        };
        match sent {
            Ok(()) => return true,
            Err(TrySendError::Full(_)) => {
                self.say("세션 프로세스가 응답하지 않습니다. 다시 시도하세요");
            }
            Err(TrySendError::Disconnected(_)) => {
                self.say("세션 프로세스와 연결이 끊겼습니다");
            }
        }
        false
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame) {
        self.changed = false;
        let area = frame.area();
        // A low screen is for the conversation, unless the header has something to say.
        let header = self.page != Page::Chat
            || self.connection != Connection::Up
            || area.height >= theme::HEADER_FROM;
        let header = area.height.min(header.into());
        let body = Rect {
            y: area.y + header,
            height: area.height.saturating_sub(header + 1),
            ..area
        };
        let seconds = self.seconds();
        let workspace = self.workspace.as_str().split('\n').next();
        let workspace = workspace.unwrap_or_default();
        match self.page {
            Page::Chat => self
                .chat
                .draw(frame, body, &self.session, workspace, seconds),
            Page::Sessions => self.sessions.draw(frame, body),
            Page::Diff => self.diff.draw(frame, body),
            Page::Help => self.help.draw(frame, body),
        }
        // M3: an approval takes the whole screen here instead, header and hints included.
        let buffer = frame.buffer_mut();
        if header > 0 {
            self.draw_header(buffer, row(area, 0), workspace);
        }
        if area.height > header {
            self.draw_footer(buffer, row(area, usize::from(area.height) - 1));
        }
        if !self.colour {
            theme::without_colour(buffer);
        }
    }

    fn draw_header(&self, buffer: &mut Buffer, area: Rect, workspace: &str) {
        let (title, about, side) = match self.page {
            Page::Chat => ("PieCrust", workspace.to_owned(), String::new()),
            Page::Sessions => ("세션 고르기", String::new(), self.sessions.position()),
            // What the agent wrote is nothing to base an approval on.
            Page::Diff => (
                "바뀐 내용",
                self.diff.about(),
                "샌드박스 안에서 온 내용".to_owned(),
            ),
            Page::Help => ("도움말", String::new(), String::new()),
        };
        let (side, style) = match self.connection {
            Connection::Starting => ("연결하는 중".to_owned(), theme::BUSY),
            Connection::Up => (side, theme::QUIET),
            Connection::Lost => ("연결 끊김".to_owned(), theme::BAD),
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
        paint_clipped(buffer, place, &about, theme::QUIET);
    }

    fn draw_footer(&self, buffer: &mut Buffer, area: Rect) {
        if let Some(note) = self.note {
            paint_clipped(buffer, area, note, theme::BUSY);
            return;
        }
        let hints = match self.page {
            Page::Chat => self.chat.hints(&self.session),
            Page::Sessions => Sessions::hints(),
            Page::Diff => self.diff.hints(),
            Page::Help => self.help.hints(),
        };
        paint_hints(buffer, area, &hints);
    }
}
