//! Every key binding, with the words that explain it. A page shows a hint from the same value
//! that it compares keys with, so the two cannot drift apart.
//!
//! No binding is a bare letter: with a Korean input source the terminal sends `ㅂ` for `q`. `?`,
//! `[` and `]` are the same in both, and each letter, `x` on the page of jobs and `s` and `a` on
//! the page of memory, is bound with what the Korean one sends in its place. Raw mode turns off the terminal's own meaning of Ctrl+S.
//!
//! Ctrl+Y, Ctrl+N and Ctrl+X answer an approval and must not agree to anything elsewhere.

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

const NONE: KeyModifiers = KeyModifiers::NONE;
const CTRL: KeyModifiers = KeyModifiers::CONTROL;
const ALT: KeyModifiers = KeyModifiers::ALT;
const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

pub(crate) struct Key {
    pub(crate) label: &'static str,
    pub(crate) meaning: &'static str,
    pub(crate) codes: &'static [(KeyCode, KeyModifiers)],
}

impl Key {
    pub(crate) fn is(&self, key: &KeyEvent) -> bool {
        self.codes.contains(&(key.code, key.modifiers))
    }

    /// The same key where it means something else.
    pub(crate) const fn to(&self, meaning: &'static str) -> Self {
        Self {
            label: self.label,
            meaning,
            codes: self.codes,
        }
    }
}

const fn key(
    label: &'static str,
    meaning: &'static str,
    codes: &'static [(KeyCode, KeyModifiers)],
) -> Key {
    Key {
        label,
        meaning,
        codes,
    }
}

pub(crate) const ENTER: Key = key("Enter", "보내기", &[(KeyCode::Enter, NONE)]);
/// Only while a run goes on: what is written reaches the agent before its next step.
pub(crate) const STEER: Key = key("Tab", "지금 방향 바꾸기", &[(KeyCode::Tab, NONE)]);
/// Most terminals send plain Enter for Shift+Enter. Ctrl+J works in all of them.
pub(crate) const NEWLINE: Key = key(
    "Ctrl+J",
    "줄바꿈",
    &[
        (KeyCode::Char('j'), CTRL),
        (KeyCode::Enter, SHIFT),
        (KeyCode::Enter, ALT),
    ],
);
pub(crate) const ESCAPE: Key = key("Esc", "중단", &[(KeyCode::Esc, NONE)]);
/// Stops, then empties the input, then leaves.
pub(crate) const INTERRUPT: Key = key("Ctrl+C", "나가기", &[(KeyCode::Char('c'), CTRL)]);
pub(crate) const LEAVE: Key = key("Ctrl+D", "나가기", &[(KeyCode::Char('d'), CTRL)]);
pub(crate) const SESSIONS: Key = key("Ctrl+S", "세션", &[(KeyCode::Char('s'), CTRL)]);
pub(crate) const DIFF: Key = key("Ctrl+T", "바뀐 내용", &[(KeyCode::Char('t'), CTRL)]);
pub(crate) const ENVIRONMENT: Key = key("Ctrl+G", "실행 환경", &[(KeyCode::Char('g'), CTRL)]);
pub(crate) const FILES: Key = key("Ctrl+F", "파일", &[(KeyCode::Char('f'), CTRL)]);
pub(crate) const MENTION: Key = key("Tab", "대화에 넣기", &[(KeyCode::Tab, NONE)]);
pub(crate) const GIT: Key = key("Ctrl+R", "브랜치", &[(KeyCode::Char('r'), CTRL)]);
/// Only right after dictated words have come.
pub(crate) const UNDO_DICTATION: Key =
    key("Ctrl+Z", "받아쓴 글 빼기", &[(KeyCode::Char('z'), CTRL)]);
pub(crate) const HELP: Key = key(
    "?",
    "도움말",
    &[(KeyCode::Char('?'), NONE), (KeyCode::Char('?'), SHIFT)],
);
pub(crate) const SLASH: Key = key("/", "명령", &[(KeyCode::Char('/'), NONE)]);
pub(crate) const REPAINT: Key = key("Ctrl+L", "다시 그리기", &[(KeyCode::Char('l'), CTRL)]);
pub(crate) const OLDER: Key = key("Ctrl+P", "이전 입력", &[(KeyCode::Char('p'), CTRL)]);
pub(crate) const NEWER: Key = key("Ctrl+N", "다음 입력", &[(KeyCode::Char('n'), CTRL)]);
/// Only on the page of an approval.
pub(crate) const APPROVE: Key = key("Ctrl+Y", "승인", &[(KeyCode::Char('y'), CTRL)]);
pub(crate) const REFUSE: Key = key("Ctrl+N", "거부", &[(KeyCode::Char('n'), CTRL)]);
pub(crate) const REFUSE_AND_STOP: Key = key(
    "Ctrl+X",
    "거부하고 작업 중단",
    &[(KeyCode::Char('x'), CTRL)],
);
pub(crate) const SHOW_APPROVAL: Key = key("Tab", "승인 보기", &[(KeyCode::Tab, NONE)]);
pub(crate) const PICK: Key = key("Ctrl+O", "기록 펼치기·복사", &[(KeyCode::Char('o'), CTRL)]);
/// Bound with Alt as well, for terminals that keep the plain key for themselves.
pub(crate) const PAGE_UP: Key = key(
    "PgUp",
    "위로",
    &[(KeyCode::PageUp, NONE), (KeyCode::Up, ALT)],
);
pub(crate) const PAGE_DOWN: Key = key(
    "PgDn",
    "아래로",
    &[(KeyCode::PageDown, NONE), (KeyCode::Down, ALT)],
);
pub(crate) const TOP: Key = key("Ctrl+Home", "맨 위", &[(KeyCode::Home, CTRL)]);
pub(crate) const BOTTOM: Key = key("Ctrl+End", "맨 아래", &[(KeyCode::End, CTRL)]);
pub(crate) const UP: Key = key("↑", "위", &[(KeyCode::Up, NONE)]);
pub(crate) const DOWN: Key = key("↓", "아래", &[(KeyCode::Down, NONE)]);
pub(crate) const LEFT: Key = key("←", "왼쪽", &[(KeyCode::Left, NONE)]);
pub(crate) const RIGHT: Key = key("→", "오른쪽", &[(KeyCode::Right, NONE)]);
pub(crate) const HOME: Key = key(
    "Home",
    "처음",
    &[(KeyCode::Home, NONE), (KeyCode::Char('a'), CTRL)],
);
pub(crate) const END: Key = key(
    "End",
    "끝",
    &[(KeyCode::End, NONE), (KeyCode::Char('e'), CTRL)],
);
pub(crate) const TOGGLE: Key = key("Space", "펼치기", &[(KeyCode::Char(' '), NONE)]);
pub(crate) const NEXT_FILE: Key = key("Tab", "다음 파일", &[(KeyCode::Tab, NONE)]);
pub(crate) const PREVIOUS_FILE: Key = key(
    "Shift+Tab",
    "이전 파일",
    &[(KeyCode::BackTab, SHIFT), (KeyCode::BackTab, NONE)],
);
pub(crate) const NEXT_HUNK: Key = key("]", "다음 묶음", &[(KeyCode::Char(']'), NONE)]);
pub(crate) const PREVIOUS_HUNK: Key = key("[", "이전 묶음", &[(KeyCode::Char('['), NONE)]);

/// On a job that runs. With a Korean input source the same key types `ㅌ`.
pub(crate) const STOP_JOB: Key = key(
    "x",
    "멈추기",
    &[(KeyCode::Char('x'), NONE), (KeyCode::Char('ㅌ'), NONE)],
);

pub(crate) const BACKSPACE: Key = key(
    "Backspace",
    "지우기",
    &[
        (KeyCode::Backspace, NONE),
        (KeyCode::Backspace, SHIFT),
        (KeyCode::Char('h'), CTRL),
    ],
);
/// Ctrl+D leaves when there is nothing to delete.
pub(crate) const DELETE: Key = key(
    "Delete",
    "뒤 글자 지우기",
    &[(KeyCode::Delete, NONE), (KeyCode::Char('d'), CTRL)],
);
pub(crate) const DELETE_WORD: Key = key(
    "Ctrl+W",
    "단어 지우기",
    &[(KeyCode::Char('w'), CTRL), (KeyCode::Backspace, ALT)],
);
pub(crate) const DELETE_LINE: Key = key("Ctrl+U", "앞쪽 지우기", &[(KeyCode::Char('u'), CTRL)]);
pub(crate) const DELETE_REST: Key = key("Ctrl+K", "뒤쪽 지우기", &[(KeyCode::Char('k'), CTRL)]);
/// macOS terminals send Alt+B and Alt+F for Option with an arrow.
pub(crate) const WORD_LEFT: Key = key(
    "Alt+←",
    "앞 단어",
    &[
        (KeyCode::Left, ALT),
        (KeyCode::Left, CTRL),
        (KeyCode::Char('b'), ALT),
    ],
);
pub(crate) const WORD_RIGHT: Key = key(
    "Alt+→",
    "뒤 단어",
    &[
        (KeyCode::Right, ALT),
        (KeyCode::Right, CTRL),
        (KeyCode::Char('f'), ALT),
    ],
);

/// While something of the conversation is picked, where no letter is typed.
pub(crate) const FIND: Key = key("/", "찾기", &[(KeyCode::Char('/'), NONE)]);
/// On the picked session.
pub(crate) const ACTIONS: Key = key("Tab", "이름·내보내기·삭제", &[(KeyCode::Tab, NONE)]);

// In the diff.
pub(crate) const SELECT_UP: Key = key("Shift+↑", "여러 줄", &[(KeyCode::Up, SHIFT)]);
pub(crate) const SELECT_DOWN: Key = key("Shift+↓", "여러 줄", &[(KeyCode::Down, SHIFT)]);
/// A Mac keyboard calls Backspace delete.
pub(crate) const DISCARD: Key = key(
    "Delete",
    "버리기",
    &[(KeyCode::Backspace, NONE), (KeyCode::Delete, NONE)],
);
/// On the page of memory, and only for what is picked there.
pub(crate) const KEEP_NOTE: Key = key(
    "s",
    "저장",
    &[(KeyCode::Char('s'), NONE), (KeyCode::Char('ㄴ'), NONE)],
);
pub(crate) const FORGET_SESSION: Key = key(
    "a",
    "이 세션 것 모두 지우기",
    &[(KeyCode::Char('a'), NONE), (KeyCode::Char('ㅁ'), NONE)],
);
pub(crate) const UNDO: Key = key("Ctrl+Z", "내용 되돌리기", &[(KeyCode::Char('z'), CTRL)]);

/// The character that a key types, if it types one.
pub(crate) fn typed(key: &KeyEvent) -> Option<char> {
    match key.code {
        KeyCode::Char(c) if key.modifiers.difference(SHIFT).is_empty() => Some(c),
        _ => None,
    }
}

/// Terminals with the kitty protocol, and Windows, also report the release of a key.
pub(crate) fn pressed(key: &KeyEvent) -> bool {
    key.kind != KeyEventKind::Release
}
