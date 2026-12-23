//! What the keys do.

use crossterm::event::KeyEvent;
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::shared::keys::Key;
use crate::shared::text::{indent, paint, paint_clipped, row};
use crate::shared::{Reply, keys, theme};

/// The labels that a line explains, and the words.
const LINES: &[(&[&Key], &str)] = &[
    (&[&keys::ENTER], "보내기. 작업 중이면 끝난 뒤에 이어집니다"),
    (
        &[&keys::NEWLINE],
        "줄바꿈. 터미널에 따라 Shift+Enter도 됩니다",
    ),
    (
        &[&keys::ESCAPE],
        "작업 중단, 쉴 때는 그대로. 다른 화면에서는 돌아가기",
    ),
    (
        &[&keys::INTERRUPT],
        "작업 중단, 쓰던 글 지우기, 두 번 누르면 나가기",
    ),
    (&[&keys::LEAVE], "쓰던 글이 없을 때 나가기"),
    (&[], ""),
    (&[&keys::DIFF], "바뀐 내용 보기. /변경"),
    (&[&keys::SESSIONS], "다른 세션 고르기, 새 세션. /세션 /새로"),
    (
        &[&keys::SHOW_APPROVAL],
        "기다리는 승인 보기. 답하는 키는 그 화면에 있습니다",
    ),
    (&[&keys::PICK], "지난 기록을 골라 펼치거나 복사하기"),
    (
        &[&keys::PAGE_UP, &keys::PAGE_DOWN],
        "한 화면씩 넘기기. Alt+↑ Alt+↓도 됩니다",
    ),
    (
        &[&keys::UP, &keys::DOWN],
        "한 줄씩 넘기기. 마우스 휠도 됩니다",
    ),
    (&[&keys::TOP, &keys::BOTTOM], "맨 위, 맨 아래"),
    (&[&keys::OLDER, &keys::NEWER], "이전 입력, 다음 입력"),
    (
        &[&keys::DELETE_WORD, &keys::DELETE_LINE, &keys::DELETE_REST],
        "단어, 줄의 앞쪽, 줄의 뒤쪽 지우기",
    ),
    (&[&keys::REPAINT], "화면 다시 그리기"),
    (&[], ""),
    (
        &[],
        "작업 중에 나가면 작업은 끝까지 돕니다. 쉴 때 나가면 띄운 서버도 끝납니다.",
    ),
    (
        &[],
        "에이전트의 명령은 샌드박스 안에서 돌고, 정책이 허용한 곳만 쓰고 접속합니다.",
    ),
    (
        &[],
        "마우스로 글을 끌어 고르고 복사하는 것은 터미널에서 그대로 됩니다.",
    ),
    (&[], "tmux에서 mouse를 켰다면 휠 대신 PgUp을 쓰세요."),
];
/// Columns for the labels.
const LABELS: u16 = 24;

#[derive(Default)]
pub(super) struct Help {
    top: usize,
    height: usize,
}

impl Help {
    pub(super) fn hints(&self) -> Vec<Key> {
        let mut hints = vec![keys::ESCAPE.to("돌아가기")];
        if self.top + self.height < LINES.len() {
            hints.push(keys::DOWN.to("아래로"));
        }
        hints
    }

    pub(super) fn key(&mut self, key: &KeyEvent) -> Reply {
        let top = if keys::UP.is(key) || keys::PAGE_UP.is(key) {
            self.top.saturating_sub(1)
        } else if keys::DOWN.is(key) || keys::PAGE_DOWN.is(key) {
            (self.top + 1).min(LINES.len().saturating_sub(self.height))
        } else if keys::ESCAPE.is(key) || keys::HELP.is(key) {
            return Reply::Leave;
        } else {
            return Reply::Nothing;
        };
        let moved = top != self.top;
        self.top = top;
        Reply::redraw_if(moved)
    }

    pub(super) fn draw(&mut self, frame: &mut Frame, area: Rect) {
        let buffer = frame.buffer_mut();
        let area = indent(area, theme::INDENT);
        // The first row stays empty, as in the list of sessions.
        self.height = usize::from(area.height).saturating_sub(1);
        for (at, (bound, words)) in LINES.iter().skip(self.top).take(self.height).enumerate() {
            let place = row(area, at + 1);
            let mut x = place.x;
            for key in *bound {
                let rest = indent(place, x - place.x);
                x = paint(buffer, rest, key.label, theme::ACCENT) + 1;
            }
            let words_from = if bound.is_empty() { 0 } else { LABELS };
            paint_clipped(buffer, indent(place, words_from), words, theme::PLAIN);
        }
    }
}
