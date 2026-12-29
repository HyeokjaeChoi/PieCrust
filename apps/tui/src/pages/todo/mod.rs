//! Plan mode, the plan that the model proposes, and its list of what is to do.

use crossterm::event::KeyEvent;
use piecrust_client::{Command, Yes};
use piecrust_core::status::{Order, Step};
use piecrust_core::{Session, Source};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::consent::Consent;
use crate::shared::keys::{self, Key};
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Place, Reply, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["할 일", "todo"],
    key: None,
    about: "계획 모드, 제안한 계획, 에이전트의 할 일",
    does: Does::Open(|| Box::<Page>::default()),
};

pub(crate) const PLAN: Entry = Entry {
    names: ["계획", "plan"],
    key: None,
    about: "계획 모드 켜고 끄기",
    does: Does::Go(Place::Plan),
};

/// What goes to the model when the user takes the plan as it is.
const ACCEPT: &str = "제안한 계획대로 진행해 주세요.";

#[derive(Default)]
struct Page {
    /// As they were last drawn, for the keys.
    plans: bool,
    proposal: Option<String>,
    steps: usize,
    scroll: Scroll,
    /// To the proposal, which comes and changes by itself.
    consent: Consent,
}

fn lines(session: &Session) -> Vec<(String, Style)> {
    let title = |words: &str| (words.to_owned(), theme::STRONG);
    let quiet = |words: &str| (words.to_owned(), theme::QUIET);
    let blank = || (String::new(), theme::PLAIN);
    let mode = if session.plans() { "켜짐" } else { "꺼짐" };
    let mut lines = vec![
        title(&format!("계획 모드: {mode}")),
        quiet(
            "켜 두면 에이전트는 읽고 계획만 합니다. push, 새 호스트, 호스트 명령은 PieCrust가 막고, \
             파일을 바꾸지 않는 것은 에이전트 안의 확장이 지키는 것이라 보장이 아닙니다.",
        ),
        blank(),
    ];
    if let Some(proposal) = session.proposal() {
        lines.push(title("에이전트가 제안한 계획"));
        lines.extend(
            proposal
                .as_str()
                .lines()
                .map(|line| (line.to_owned(), theme::PLAIN)),
        );
        lines.push(blank());
    }
    lines.push(title("에이전트의 할 일"));
    let steps = session.status().todo();
    if steps.is_empty() {
        lines.push(quiet("아직 적은 것이 없습니다"));
    }
    for (step, words) in steps {
        let (mark, style) = match step {
            Step::Done => ("완료", theme::QUIET),
            Step::Doing => ("지금", theme::STRONG),
            Step::Open => ("남음", theme::PLAIN),
        };
        lines.push((format!("{mark}  {words}"), style));
    }
    lines
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "할 일"
    }

    fn consent(&mut self) -> Option<&mut Consent> {
        Some(&mut self.consent)
    }

    fn source(&self) -> Option<Source> {
        (self.proposal.is_some() || self.steps > 0).then_some(Source::Inside)
    }

    fn hints(&self) -> Vec<Key> {
        let mut hints = Vec::new();
        if self.proposal.is_some() {
            let ours = [
                keys::ENTER.to("계획 받고 진행"),
                keys::MENTION.to("고치기"),
                keys::BACKSPACE.to("계획 버리기"),
            ];
            hints.extend(ours.map(|key| key.once(self.consent.counts())));
        }
        hints.push(keys::TOGGLE.to(if self.plans {
            "계획 모드 끄기"
        } else {
            "계획 모드 켜기"
        }));
        hints.extend(self.scroll.hint());
        hints
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if keys::TOGGLE.is(key) {
            return Reply::Send(Command::Order(Order::Plan(!self.plans)));
        }
        if let Some(proposal) = &self.proposal {
            let ours = [keys::ENTER, keys::MENTION, keys::BACKSPACE];
            let is_ours = ours.iter().any(|ours| ours.is(key));
            if is_ours && self.consent.given() != Yes::Counts {
                return Reply::Nothing;
            }
            if keys::ENTER.is(key) {
                return Reply::Proceed(ACCEPT);
            }
            if keys::MENTION.is(key) {
                return Reply::Edit(format!("아래 계획대로 진행해 주세요.\n\n{proposal}"));
            }
            if keys::BACKSPACE.is(key) {
                return Reply::Send(Command::Order(Order::RefusePlan));
            }
        }
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        self.plans = session.plans();
        let proposal = session.proposal().map(|plan| plan.as_str().to_owned());
        if proposal != self.proposal {
            self.proposal = proposal;
            self.consent.gone();
        }
        self.consent.drawn(true);
        self.steps = session.status().todo().len();
        let area = indent(area, theme::INDENT);
        let lines = lines(session);
        let mut rows = Vec::new();
        for (line, style) in &lines {
            wrap(line, 0, area.width.into(), |start, end| {
                rows.push((line.get(start..end).unwrap_or_default(), *style));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        for (at, (line, style)) in self.scroll.shown(&rows) {
            paint(frame.buffer_mut(), row(area, at + 1), line, *style);
        }
    }
}
