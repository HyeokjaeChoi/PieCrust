//! A question about the session. The answer that changes nothing is picked at first, so that a key
//! that was held down agrees to nothing, and the other one counts only for who has had the question
//! in sight. The approvals of the agent are not asked here.

use std::borrow::Cow;

use crossterm::event::KeyEvent;
use piecrust_client::{SessionId, Weighed, Yes, what_goes};
use ratatui::Frame;
use ratatui::layout::Rect;

use crate::shared::consent::Consent;
use crate::shared::keys::Key;
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, paint_clipped, row, wrap};
use crate::shared::{Reply, keys, theme};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Question {
    End,
    /// Of a session that is kept.
    Delete {
        id: SessionId,
        title: String,
        /// How much would be lost that is nowhere else, if that is known.
        weighed: Weighed,
    },
    /// The session runs in a process of another build.
    Restart,
}

pub(super) enum Answer {
    Yes,
    No,
    Say(&'static str),
    /// It moved the mark.
    Redraw,
    Nothing,
}

pub(super) struct Ask {
    pub(super) question: Question,
    yes: bool,
    /// Of the words, where they are longer than the screen.
    scroll: Scroll,
    /// Their end was on a frame.
    read: bool,
    pub(super) consent: Consent,
}

impl Ask {
    pub(super) fn new(question: Question) -> Self {
        Self {
            question,
            yes: false,
            scroll: Scroll::default(),
            read: false,
            consent: Consent::default(),
        }
    }

    pub(super) fn hints(&self) -> Vec<Key> {
        // First, so that a narrow screen still has it.
        let more = self.scroll.hint().map(|_| keys::PAGE_DOWN.to("더 보기"));
        let hints = [
            keys::UP.to("위"),
            keys::DOWN.to("아래"),
            keys::ENTER
                .to("고르기")
                .once(!self.yes || self.consent.counts()),
            keys::ESCAPE.to("그대로 두기"),
        ];
        more.into_iter().chain(hints).collect()
    }

    pub(super) fn key(&mut self, key: &KeyEvent) -> Answer {
        if keys::PAGE_UP.is(key) || keys::PAGE_DOWN.is(key) {
            return match self.scroll.key(key) {
                Reply::Redraw => Answer::Redraw,
                _ => Answer::Nothing,
            };
        }
        let yes = if keys::UP.is(key) {
            false
        } else if keys::DOWN.is(key) {
            true
        } else if keys::ENTER.is(key) {
            return match self.consent.given() {
                _ if !self.yes => Answer::No,
                Yes::Counts => Answer::Yes,
                Yes::Unread => Answer::Say("PgDn으로 끝까지 읽은 뒤에 고르세요"),
                _ => Answer::Nothing,
            };
        } else if keys::ESCAPE.is(key) {
            return Answer::No;
        } else {
            return Answer::Nothing;
        };
        let moved = yes != self.yes;
        self.yes = yes;
        if moved {
            Answer::Redraw
        } else {
            Answer::Nothing
        }
    }

    pub(super) fn draw(&mut self, frame: &mut Frame, area: Rect) {
        let (title, about, no, yes): (_, Cow<str>, _, _) = match &self.question {
            Question::Delete { title, weighed, .. } => (
                Cow::from(format!("이 세션을 지울까요? {title}")),
                what_goes(weighed).into(),
                "그대로 두기",
                "세션 지우기",
            ),
            Question::End => (
                "이 세션을 끝낼까요?".into(),
                "실행 중인 작업과 터미널, 에이전트가 띄운 서버가 바로 끝납니다. 대화는 남아서 목록에서 이어서 할 수 있습니다.".into(),
                "계속 두기",
                "세션 종료",
            ),
            Question::Restart => (
                "다른 빌드의 PieCrust가 이 세션을 돌리고 있습니다".into(),
                "이 화면에는 보여 줄 수 없습니다. 다시 시작하면 실행 중인 작업과 터미널, 에이전트가 띄운 서버가 끝나고, 대화는 이어집니다.".into(),
                "그대로 두기",
                "세션을 끝내고 다시 시작",
            ),
        };
        let inner = indent(area, theme::INDENT);
        let mut rows = Vec::new();
        wrap(&about, 0, inner.width.into(), |start, end| {
            rows.push(about.get(start..end).unwrap_or_default());
        });
        // The answers are on the screen whatever the length of the words.
        let height = usize::from(area.height);
        let fits = rows.len() + 5 <= height;
        let (top, room) = if fits {
            (1, rows.len())
        } else {
            (0, height.saturating_sub(3))
        };
        self.scroll.fit(rows.len(), room);
        self.read |= room > 0 && self.scroll.hint().is_none();
        self.consent.drawn(self.read);
        let buffer = frame.buffer_mut();
        let place = |at| indent(row(area, at), theme::INDENT);
        paint_clipped(buffer, place(top), &title, theme::STRONG);
        for (at, words) in self.scroll.shown(&rows) {
            paint(buffer, place(top + 1 + at), words, theme::PLAIN);
        }
        let mut at = top + room + usize::from(fits);
        for (answer, words) in [(false, no), (true, yes)] {
            at += 1;
            let picked = answer == self.yes;
            if picked {
                paint(buffer, row(area, at), theme::PICKED, theme::ACCENT);
            }
            let style = if picked { theme::STRONG } else { theme::PLAIN };
            paint_clipped(buffer, place(at), words, style);
        }
    }
}
