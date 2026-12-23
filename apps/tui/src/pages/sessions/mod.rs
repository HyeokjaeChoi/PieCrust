//! The list of sessions to pick from, and a new one before them.

use std::time::{Duration, SystemTime};

use crossterm::event::KeyEvent;
use piecrust_client::{Command, Open, SessionEntry};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::shared::keys::Key;
use crate::shared::text::{indent, paint, paint_clipped, paint_path, row};
use crate::shared::{Place, Reply, keys, theme};

/// Rows of one entry: what was asked, and where, when and whether it runs.
const ENTRY_ROWS: usize = 3;

#[derive(Default)]
pub(crate) struct Sessions {
    /// Nothing until the list arrives.
    entries: Option<Vec<SessionEntry>>,
    /// The list was asked for and is not here yet.
    waits: bool,
    /// 0 is the new session, and the entries come after it.
    picked: usize,
    /// When the list arrived. Ages count from here, so that a still screen stays true.
    arrived: Option<SystemTime>,
    /// Entries that the screen holds.
    fit: usize,
}

impl Sessions {
    pub(crate) fn requested(&mut self) {
        self.waits = true;
    }

    /// The mark stays on its session. At first it is on the open one.
    pub(crate) fn arrived(
        &mut self,
        entries: Vec<SessionEntry>,
        now: SystemTime,
        open: Option<&str>,
    ) {
        let place = |id: Option<&str>| {
            entries
                .iter()
                .position(|entry| Some(entry.id.as_str()) == id)
        };
        let new = self.entries.is_some() && self.picked == 0;
        let picked = self.entry().map(|entry| entry.id.as_str());
        let picked = place(picked).or_else(|| place(open));
        self.picked = if new || entries.is_empty() {
            0
        } else {
            picked.unwrap_or(0) + 1
        };
        self.entries = Some(entries);
        self.waits = false;
        self.arrived = Some(now);
    }

    /// Something went wrong. Returns whether it was the list.
    pub(crate) fn failed(&mut self) {
        self.waits = false;
    }

    /// The next list begins at the open session again.
    pub(crate) fn closed(&mut self) {
        self.entries = None;
        self.picked = 0;
    }

    fn entry(&self) -> Option<&SessionEntry> {
        self.entries.as_ref()?.get(self.picked.checked_sub(1)?)
    }

    pub(crate) fn hints(&self) -> Vec<Key> {
        vec![
            keys::ENTER.to(if self.picked == 0 {
                "새로 시작하기"
            } else {
                "이어서 하기"
            }),
            keys::UP.to("이전"),
            keys::DOWN.to("다음"),
            keys::REPAINT.to("다시 읽기"),
            keys::ESCAPE.to("돌아가기"),
        ]
    }

    /// Where the mark is in the list.
    pub(crate) fn position(&self) -> String {
        match (self.entries.as_ref().map_or(0, Vec::len), self.picked) {
            (0, _) => String::new(),
            (count, 0) => format!("{count}개"),
            (count, picked) => format!("{count}개 중 {picked}번째"),
        }
    }

    pub(crate) fn key(&mut self, key: &KeyEvent) -> Reply {
        let last = self.entries.as_ref().map_or(0, Vec::len);
        let picked = if keys::UP.is(key) {
            self.picked.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            (self.picked + 1).min(last)
        } else if keys::PAGE_UP.is(key) {
            self.picked.saturating_sub(self.fit)
        } else if keys::PAGE_DOWN.is(key) {
            (self.picked + self.fit).min(last)
        } else if keys::ENTER.is(key) {
            return match self.entry() {
                Some(entry) => {
                    let id = entry.id.as_str().to_owned();
                    Reply::Send(Command::Open(Open::Existing(id)))
                }
                None => Reply::Open(Place::New),
            };
        } else if keys::ESCAPE.is(key) || keys::SESSIONS.is(key) {
            return Reply::Leave;
        } else {
            return Reply::Nothing;
        };
        let moved = picked != self.picked;
        self.picked = picked;
        Reply::redraw_if(moved)
    }

    /// `folder` is where a new session would start, and `open` the session of this UI.
    pub(crate) fn draw(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        folder: Option<&str>,
        open: Option<&str>,
    ) {
        self.fit = (usize::from(area.height) / ENTRY_ROWS).max(1);
        let fit = self.fit;
        let buffer = frame.buffer_mut();
        let entries = self.entries.as_deref().unwrap_or_default();
        // Whole screens of entries, so that the list stands still while the mark moves.
        let first = self.picked / fit * fit;
        for at in (first..=entries.len()).take(fit) {
            let top = (at - first) * ENTRY_ROWS + 1;
            let place = |line| indent(row(area, top + line), theme::INDENT);
            let picked = at == self.picked;
            if picked {
                for line in top..top + ENTRY_ROWS - 1 {
                    paint(buffer, row(area, line), theme::PICKED, theme::ACCENT);
                }
            }
            let style = if picked { theme::STRONG } else { theme::PLAIN };
            let Some(entry) = at.checked_sub(1).and_then(|at| entries.get(at)) else {
                paint_clipped(buffer, place(0), "+ 새 세션", style);
                let folder = folder.unwrap_or("폴더에서 piecrust를 실행하면 거기서 시작합니다");
                paint_path(buffer, place(1), folder, theme::QUIET);
                continue;
            };
            let prompt = entry.first_prompt.as_str();
            let prompt = prompt.split('\n').find(|line| !line.trim().is_empty());
            paint_clipped(buffer, place(0), prompt.unwrap_or("(빈 대화)"), style);
            let age = age_text(self.arrived, entry.last_used);
            let is_open = Some(entry.id.as_str()) == open;
            draw_state(buffer, place(1), entry, is_open, &age);
        }
        if !entries.is_empty() {
            return;
        }
        let note = match (&self.entries, self.waits) {
            (_, true) => "세션 목록을 불러오는 중입니다",
            (Some(_), false) => "저장된 세션이 없습니다",
            (None, false) => "세션 목록을 읽지 못했습니다. Ctrl+L로 다시 읽으세요",
        };
        let below = indent(row(area, ENTRY_ROWS + 1), theme::INDENT);
        paint_clipped(buffer, below, note, theme::QUIET);
    }
}

fn draw_state(buffer: &mut Buffer, area: Rect, entry: &SessionEntry, open: bool, age: &str) {
    let waiting = format!("승인 대기 {}", entry.approvals);
    let (state, style) = match entry.running {
        true if entry.approvals > 0 => (waiting.as_str(), theme::BUSY),
        true => ("실행 중", theme::GOOD),
        false => ("끝남", theme::QUIET),
    };
    let rest = |x: u16| indent(area, x - area.x);
    let mut x = paint(buffer, area, state, style);
    if open {
        x = paint(buffer, rest(x), " · ", theme::QUIET);
        x = paint(buffer, rest(x), "지금 열린 세션", theme::ACCENT);
    }
    let about = format!(" · {age} · ");
    x = paint(buffer, rest(x), &about, theme::QUIET);
    paint_path(buffer, rest(x), entry.workspace.as_str(), theme::QUIET);
}

/// `last_used` in seconds since 1970.
fn age_text(now: Option<SystemTime>, last_used: u64) -> String {
    let now = now.and_then(|now| now.duration_since(SystemTime::UNIX_EPOCH).ok());
    let age = now.unwrap_or(Duration::ZERO).as_secs();
    let minutes = age.saturating_sub(last_used) / 60;
    match minutes {
        0 => "방금".into(),
        1..60 => format!("{minutes}분 전"),
        60..1440 => format!("{}시간 전", minutes / 60),
        _ => format!("{}일 전", minutes / 1440),
    }
}
