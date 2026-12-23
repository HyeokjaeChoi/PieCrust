//! Which page is open, where a key goes, and what the session process hears.

mod terminal;

use std::sync::mpsc::{SyncSender, TrySendError};
use std::time::SystemTime;

use crossterm::event::{Event as Input, KeyEvent};
use piecrust_core::{Session, Text, Turn, step};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::pages::chat::Chat;
use crate::pages::diff::Diff;
use crate::pages::sessions::Sessions;
use crate::shared::link::{Command, Update};
use crate::shared::text::{indent, paint, paint_clipped, paint_hints, row, width};
use crate::shared::{Reply, keys, theme};

pub use terminal::run;
#[cfg(test)]
pub(crate) use terminal::{Message, drive};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Chat,
    Sessions,
    Diff,
}

pub(crate) struct App {
    page: Page,
    chat: Chat,
    sessions: Sessions,
    diff: Diff,
    workspace: Text,
    session: Session,
    connection: Connection,
    commands: SyncSender<Command>,
    /// Said in place of the hints until the next key.
    note: Option<&'static str>,
    /// Ctrl+C was the last key and there was nothing to stop or to empty.
    leaving: bool,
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
    pub(crate) fn new(commands: SyncSender<Command>) -> Self {
        Self {
            page: Page::Chat,
            chat: Chat::default(),
            sessions: Sessions::default(),
            diff: Diff::default(),
            workspace: Text::default(),
            session: Session::default(),
            connection: Connection::Starting,
            commands,
            note: None,
            leaving: false,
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

    pub(crate) fn connection_lost(&mut self) {
        self.connection = Connection::Lost;
        self.changed = true;
    }

    pub(crate) fn update(&mut self, update: Update) {
        match update {
            Update::Attached { workspace, session } => {
                self.workspace = workspace;
                self.session = *session;
                self.connection = Connection::Up;
                self.chat.attached();
                if self.page == Page::Sessions {
                    self.page = Page::Chat;
                }
                self.changed = true;
            }
            Update::Event(event) => {
                let grew = Chat::grows_text(&event);
                // Only the session process carries out effects.
                step(&mut self.session, event);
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
        let busy = matches!(self.session.turn(), Turn::Waiting | Turn::Running);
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
        if keys::LEAVE.is(key) {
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
            Page::Chat if keys::SESSIONS.is(key) => {
                self.open(Page::Sessions, Command::ListSessions);
                return;
            }
            Page::Chat if keys::DIFF.is(key) => {
                self.diff.requested();
                self.open(Page::Diff, Command::ShowDiff);
                return;
            }
            Page::Chat => self.chat.key(key, &self.session),
            Page::Sessions => self.sessions.key(key),
            Page::Diff => self.diff.key(key),
        };
        self.obey(reply);
    }

    fn open(&mut self, page: Page, request: Command) {
        if self.send(request) {
            self.page = page;
            self.changed = true;
        }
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
        let last = usize::from(area.height).saturating_sub(1);
        let body = Rect {
            y: area.y + area.height.min(1),
            height: area.height.saturating_sub(2),
            ..area
        };
        match self.page {
            Page::Chat => self.chat.draw(frame, body, &self.session),
            Page::Sessions => self.sessions.draw(frame, body),
            Page::Diff => self.diff.draw(frame, body),
        }
        // M3: the approval goes over the page here.
        let buffer = frame.buffer_mut();
        let title = match self.page {
            Page::Chat => "PieCrust",
            Page::Sessions => "세션 고르기",
            Page::Diff => "바뀐 내용",
        };
        let header = row(area, 0);
        let x = paint(buffer, header, title, theme::STRONG);
        let connection = match self.connection {
            Connection::Starting => "연결하는 중",
            Connection::Up => "",
            Connection::Lost => "연결 끊김",
        };
        let right = u16::try_from(width(connection)).unwrap_or(u16::MAX);
        let right = area.width.saturating_sub(right);
        paint(buffer, indent(header, right), connection, theme::BAD);
        let between = Rect {
            width: right.saturating_sub(1),
            ..header
        };
        let workspace = self.workspace.as_str();
        paint_clipped(
            buffer,
            indent(between, x - header.x + theme::HINT_GAP),
            workspace.split('\n').next().unwrap_or_default(),
            theme::QUIET,
        );
        if last == 0 {
            return;
        }
        let footer = row(area, last);
        if let Some(note) = self.note {
            paint_clipped(buffer, footer, note, theme::BUSY);
        } else {
            let hints = match self.page {
                Page::Chat => self.chat.hints(&self.session),
                Page::Sessions => Sessions::hints(),
                Page::Diff => Diff::hints(),
            };
            paint_hints(buffer, footer, &hints);
        }
    }
}
