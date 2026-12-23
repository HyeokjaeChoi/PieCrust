//! The list of sessions to pick from.

use std::time::{Duration, SystemTime};

use crossterm::event::KeyEvent;
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::shared::keys::Key;
use crate::shared::link::{Command, SessionEntry};
use crate::shared::text::{indent, paint, paint_clipped, row};
use crate::shared::{Reply, keys, theme};

/// Rows of one entry: what was asked, and where, when and whether it runs.
const ENTRY_ROWS: usize = 3;

#[derive(Default)]
pub(crate) struct Sessions {
    /// Nothing until the list arrives.
    entries: Option<Vec<SessionEntry>>,
    picked: usize,
    /// When the list arrived. Ages count from here, so that a still screen stays true.
    arrived: Option<SystemTime>,
    /// Entries that the screen holds.
    fit: usize,
}

impl Sessions {
    pub(crate) fn arrived(&mut self, entries: Vec<SessionEntry>, now: SystemTime) {
        let picked = self.entry().map(|entry| entry.id.clone());
        let same = entries
            .iter()
            .position(|entry| Some(&entry.id) == picked.as_ref());
        self.picked = same.unwrap_or(0);
        self.entries = Some(entries);
        self.arrived = Some(now);
    }

    fn entry(&self) -> Option<&SessionEntry> {
        self.entries.as_ref()?.get(self.picked)
    }

    pub(crate) fn hints() -> Vec<Key> {
        vec![
            keys::ENTER.to("이어서 하기"),
            keys::UP.to("이전"),
            keys::DOWN.to("다음"),
            keys::ESCAPE.to("돌아가기"),
        ]
    }

    /// Where the mark is in the list.
    pub(crate) fn position(&self) -> String {
        match self.entries.as_ref().map_or(0, Vec::len) {
            0 => String::new(),
            count => format!("{count}개 중 {}번째", self.picked + 1),
        }
    }

    pub(crate) fn key(&mut self, key: &KeyEvent) -> Reply {
        let last = self.entries.as_ref().map_or(0, Vec::len).saturating_sub(1);
        let picked = if keys::UP.is(key) {
            self.picked.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            (self.picked + 1).min(last)
        } else if keys::PAGE_UP.is(key) {
            self.picked.saturating_sub(self.fit)
        } else if keys::PAGE_DOWN.is(key) {
            (self.picked + self.fit).min(last)
        } else if keys::ENTER.is(key) {
            return self.entry().map_or(Reply::Nothing, |entry| {
                Reply::Send(Command::OpenSession(entry.id.clone()))
            });
        } else if keys::ESCAPE.is(key) || keys::SESSIONS.is(key) {
            return Reply::Leave;
        } else {
            return Reply::Nothing;
        };
        let moved = picked != self.picked;
        self.picked = picked;
        Reply::redraw_if(moved)
    }

    pub(crate) fn draw(&mut self, frame: &mut Frame, area: Rect) {
        self.fit = (usize::from(area.height) / ENTRY_ROWS).max(1);
        let fit = self.fit;
        let buffer = frame.buffer_mut();
        let entries = self.entries.as_deref().unwrap_or_default();
        if entries.is_empty() {
            let note = if self.entries.is_some() {
                "저장된 세션이 없습니다"
            } else {
                "세션 목록을 불러오는 중입니다"
            };
            paint_clipped(
                buffer,
                indent(row(area, 1), theme::INDENT),
                note,
                theme::QUIET,
            );
            return;
        }
        // Whole screens of entries, so that the list stands still while the mark moves.
        let first = self.picked / fit * fit;
        for (at, entry) in entries.iter().enumerate().skip(first).take(fit) {
            let top = (at - first) * ENTRY_ROWS + 1;
            let picked = at == self.picked;
            if picked {
                for line in top..top + ENTRY_ROWS - 1 {
                    paint(buffer, row(area, line), theme::PICKED, theme::ACCENT);
                }
            }
            let style = if picked { theme::STRONG } else { theme::PLAIN };
            let prompt = entry.first_prompt.as_str();
            let prompt = prompt.split('\n').find(|line| !line.trim().is_empty());
            let prompt = prompt.unwrap_or("(빈 대화)");
            paint_clipped(buffer, indent(row(area, top), theme::INDENT), prompt, style);

            let below = indent(row(area, top + 1), theme::INDENT);
            let (state, style) = if entry.running {
                ("실행 중", theme::GOOD)
            } else {
                ("끝남", theme::QUIET)
            };
            let mut x = paint(buffer, below, state, style);
            let age = self.arrived.unwrap_or(entry.last_used);
            let age = age_text(age.duration_since(entry.last_used).unwrap_or_default());
            for part in [&age, entry.workspace.as_str()] {
                x = paint(buffer, indent(below, x - below.x), " · ", theme::QUIET);
                x = paint_clipped(buffer, indent(below, x - below.x), part, theme::QUIET);
            }
        }
    }
}

fn age_text(age: Duration) -> String {
    let minutes = age.as_secs() / 60;
    match minutes {
        0 => "방금".into(),
        1..60 => format!("{minutes}분 전"),
        60..1440 => format!("{}시간 전", minutes / 60),
        _ => format!("{}일 전", minutes / 1440),
    }
}
