//! What the commands and the keys do.

use crossterm::event::KeyEvent;
use piecrust_core::{Session, Source};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::app::menu::MENU;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_clipped, row};
use crate::shared::{Reply, keys, theme};

pub(super) const ENTRY: Entry = Entry {
    names: ["도움말", "help"],
    key: Some(keys::HELP),
    about: "이 화면",
    does: Does::Open(|| Box::<Help>::default()),
};

/// The keys that a line explains, and the words.
type Line = (&'static [&'static Key], &'static str);

const KEYS: &[Line] = &[
    (&[&keys::ENTER], "보내기. 작업 중이면 끝난 뒤에 이어집니다"),
    (&[&keys::SLASH], "맨 앞에 쓰면 명령 고르기"),
    (&[&keys::PICK], "지난 기록을 골라 펼치거나 복사하기"),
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
    (
        &[&keys::SHOW_APPROVAL],
        "기다리는 승인 보기. 답하는 키는 그 화면에 있습니다",
    ),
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
];
const WORDS: &[&str] = &[
    "작업 중에 나가면 작업은 끝까지 돕니다. 쉴 때 나가면 터미널과 띄운 서버도 끝납니다.",
    "에이전트의 명령은 샌드박스 안에서 돌고, 정책이 허용한 곳만 쓰고 접속합니다.",
    "마우스로 글을 끌어 고르고 복사하는 것은 터미널에서 그대로 됩니다.",
    "tmux에서 mouse를 켰다면 휠 대신 PgUp을 쓰세요.",
];
/// Columns for the labels.
const LABELS: u16 = 24;

/// What a row shows on its left and behind it, or only words. The commands come first: they grow
/// in number, and everything else is known from other terminals.
fn rows() -> Vec<(Vec<&'static str>, String)> {
    let command = |entry: &Entry| {
        let key = keys::of(entry.names[1], entry.key);
        let labels = key.iter().map(|key| key.label).collect();
        (labels, format!("/{}  {}", entry.names[0], entry.about))
    };
    let key = |(bound, words): &Line| {
        let labels = bound.iter().map(|key| key.now().label).collect();
        (labels, (*words).to_owned())
    };
    let blank = || std::iter::once((Vec::new(), String::new()));
    let words = WORDS.iter().map(|words| (Vec::new(), (*words).to_owned()));
    let commands = MENU.iter().map(command);
    let keys = KEYS.iter().map(key);
    commands
        .chain(blank())
        .chain(keys)
        .chain(blank())
        .chain(words)
        .collect()
}

#[derive(Default)]
struct Help(Scroll);

impl Overlay for Help {
    fn title(&self) -> &'static str {
        "도움말"
    }

    fn source(&self) -> Option<Source> {
        None
    }

    fn hints(&self) -> Vec<Key> {
        self.0.hint().into_iter().collect()
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        self.0.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, _session: &Session) {
        let buffer = frame.buffer_mut();
        let area = indent(area, theme::INDENT);
        // The first row stays empty, as in the list of sessions.
        let rows = rows();
        self.0
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        for (at, (labels, words)) in self.0.shown(&rows) {
            let place = row(area, at + 1);
            let mut x = place.x;
            for label in labels {
                let rest = indent(place, x - place.x);
                x = paint(buffer, rest, label, theme::ACCENT) + 1;
            }
            let free = labels.is_empty() && !words.starts_with('/');
            let words_from = if free { 0 } else { LABELS };
            paint_clipped(buffer, indent(place, words_from), words, theme::PLAIN);
        }
    }
}
