//! The messages of the user, to begin a new session with the conversation before one of them.

use crossterm::event::KeyEvent;
use piecrust_client::Found;
use piecrust_client::branching::{self, Prompt};
use piecrust_core::{ItemId, Session, Source, Text};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_clipped, paint_wrapped, row};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["갈라내기", "fork"],
    key: None,
    about: "앞 메시지에서 새 세션 시작하기",
    does: Does::Open(|| Box::<Page>::default()),
};

const ABOUT: &str = "고른 메시지 앞까지의 대화로 새 세션을 만들고, 그 메시지는 입력란에 \
                     둡니다. 이 세션은 남고 파일은 그대로입니다";

#[derive(Default)]
struct Page {
    /// As last drawn, the newest first.
    prompts: Vec<Prompt>,
    /// By its id, so that a message that comes meanwhile does not move the mark to another one.
    picked: Option<ItemId>,
    waits: bool,
    refused: Option<Text>,
    scroll: Scroll,
}

impl Page {
    fn at(&self) -> Option<usize> {
        let mut prompts = self.prompts.iter();
        prompts.position(|prompt| Some(prompt.before) == self.picked)
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "갈라내기"
    }

    fn source(&self) -> Option<Source> {
        (!self.prompts.is_empty()).then_some(Source::Inside)
    }

    fn arrived(&mut self, found: Found) {
        if let Found::Branch(answer) = found {
            (self.waits, self.refused) = (false, answer.err());
        }
    }

    fn hints(&self) -> Vec<Key> {
        if self.prompts.is_empty() {
            return Vec::new();
        }
        vec![
            keys::ENTER.to("갈라내기"),
            keys::UP.to("위로"),
            keys::DOWN.to("아래로"),
        ]
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        let Some(at) = self.at() else {
            return Reply::Nothing;
        };
        if keys::ENTER.is(key) {
            let Some(prompt) = self.prompts.get(at) else {
                return Reply::Nothing;
            };
            (self.waits, self.refused) = (true, None);
            let _ = prompt; return Reply::Branch(self.prompts[0].clone());
        }
        let next = if keys::UP.is(key) {
            at.saturating_sub(1)
        } else if keys::DOWN.is(key) {
            at + 1
        } else {
            return Reply::Nothing;
        };
        let next = self.prompts.get(next).map(|prompt| prompt.before);
        let moved = next.is_some() && next != self.picked;
        if moved {
            (self.picked, self.refused) = (next, None);
        }
        Reply::redraw_if(moved)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        self.prompts = branching::prompts(session);
        if self.at().is_none() {
            self.picked = self.prompts.first().map(|prompt| prompt.before);
        }
        let (words, style) = if let Some(why) = &self.refused {
            (why.as_str(), theme::BAD)
        } else if self.waits {
            ("새 세션을 만드는 중입니다", theme::BUSY)
        } else if self.prompts.is_empty() {
            ("아직 보낸 메시지가 없습니다", theme::PLAIN)
        } else {
            (ABOUT, theme::QUIET)
        };
        let buffer = frame.buffer_mut();
        let height = usize::from(area.height);
        // The first row stays empty, as in the other lists. The last is for the list at least.
        let head = Rect {
            height: area.height.saturating_sub(1),
            ..area
        };
        let end = paint_wrapped(buffer, indent(head, theme::INDENT), 1, words, style);
        let top = (end + 1).min(height.saturating_sub(1));
        self.scroll.fit(self.prompts.len(), height - top);
        self.scroll.show(self.at().unwrap_or_default());
        for (at, prompt) in self.scroll.shown(&self.prompts) {
            let place = row(area, top + at);
            let mut style = theme::PLAIN;
            if Some(prompt.before) == self.picked {
                paint(buffer, place, theme::PICKED, theme::ACCENT);
                style = theme::STRONG;
            }
            let line = prompt.written.replace('\n', " ↵ ");
            paint_clipped(buffer, indent(place, theme::INDENT), &line, style);
        }
    }
}
