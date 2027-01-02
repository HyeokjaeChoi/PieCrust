//! The goal of the user: a new one, how the one there is stands, and what is done with it.
//!
//! Only Enter of the user sets a goal: on the number of runs, or on "이어 가기". What the agent
//! says of it stands behind a line.

use crossterm::event::KeyEvent;
use piecrust_client::Command;
use piecrust_core::cost::Cost;
use piecrust_core::goal::{Goal, MOST_RUNS, Over, USUAL_RUNS};
use piecrust_core::status::Order;
use piecrust_core::{Session, Source};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;

use crate::shared::draft::Draft;
use crate::shared::keys::Key;
use crate::shared::menu::{Does, Entry, Overlay};
use crate::shared::scroll::Scroll;
use crate::shared::text::{indent, paint, row, wrap};
use crate::shared::{Reply, keys, theme};

pub(crate) const ENTRY: Entry = Entry {
    names: ["목표", "goal"],
    key: None,
    about: "이룰 때까지 에이전트가 스스로 이어 가기",
    does: Does::Begin(|words| {
        Box::new(Page {
            words: words.to_owned(),
            ..Page::default()
        })
    }),
};

/// Before the goal as it is typed.
const TEXT: &str = "목표: ";
const WRONG_RUNS: &str = "실행 횟수는 1에서 100까지의 수로 적으세요";
const EMPTY: &str = "목표를 적으세요";
const LONG: &str = "목표는 4 KiB까지입니다";
const ABOUT: &str = "에이전트가 정한 횟수까지 실행을 스스로 이어 갑니다. 승인은 지금처럼 하나씩 \
묻고, 작업을 중단하면 목표도 끝납니다.";
const NO_LIMIT: &str = "비용 한도가 없습니다. 자리를 비운다면 /비용에서 한도도 정하세요";
const PLANS: &str = "계획 모드에서는 목표를 정할 수 없습니다. /계획으로 끈 뒤에 다시 하세요";
const END_FIRST: &str = "새 목표는 지금 목표를 끝낸 뒤에 정할 수 있습니다";
/// As `Session::aim` says it.
const WAITS: &str = "다른 요청이 남은 금액을 잡고 있어 끝나기를 기다립니다";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    End,
    Again,
    New,
    PutAway,
}

impl Choice {
    /// Its name, and what is said below it.
    fn words(self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::End => (
                "목표 끝내기",
                Some("도는 실행은 마칩니다. 바로 멈추려면 대화에서 Esc"),
            ),
            Self::Again => ("이어 가기", Some("실행을 처음부터 다시 셉니다")),
            Self::New => ("새 목표 정하기", None),
            Self::PutAway => ("치우기", None),
        }
    }
}

/// What is being written.
enum Field {
    Text(Draft),
    /// The goal, and the number of runs that it may have.
    Runs(String, Draft),
}

impl Field {
    fn runs(goal: String) -> Self {
        let mut runs = Draft::default();
        runs.insert(&USUAL_RUNS.to_string());
        Self::Runs(goal, runs)
    }

    /// The second step if there are words already, else the first one.
    fn of(words: String) -> Self {
        if words.is_empty() {
            Self::Text(Draft::default())
        } else {
            Self::runs(words)
        }
    }

    fn draft(&mut self) -> &mut Draft {
        match self {
            Self::Text(draft) | Self::Runs(_, draft) => draft,
        }
    }

    fn goal(self) -> String {
        match self {
            Self::Text(draft) => draft.text().to_owned(),
            Self::Runs(goal, _) => goal,
        }
    }
}

/// Why this cannot be a goal.
fn unfit(goal: &str) -> Option<&'static str> {
    let why = if goal.trim().is_empty() { EMPTY } else { LONG };
    (!Goal::fits(goal)).then_some(why)
}

/// What the page says of the limit of the costs.
fn limit(cost: &Cost) -> Option<String> {
    match cost.limit {
        None => Some(NO_LIMIT.to_owned()),
        Some(_) => {
            let kept = ["한도", "남은 금액"];
            let facts = cost.facts().into_iter();
            let facts = facts.filter(|(name, _)| kept.contains(name));
            let facts: Vec<String> = facts
                .map(|(name, value)| format!("{name} {value}"))
                .collect();
            (!facts.is_empty()).then(|| facts.join(", "))
        }
    }
}

/// What the mark can be at.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Field,
    Choice(Choice),
}

/// One paragraph.
struct Line {
    words: String,
    style: Style,
    /// Steps from the left.
    steps: u16,
    /// Behind a line, as what was written elsewhere.
    quoted: bool,
    of: Option<Spot>,
}

fn line(words: impl Into<String>, style: Style) -> Line {
    Line {
        words: words.into(),
        style,
        steps: 1,
        quoted: false,
        of: None,
    }
}

fn blank() -> Line {
    line("", theme::PLAIN)
}

fn quoted(words: &str) -> Line {
    Line {
        quoted: true,
        ..line(words, theme::PLAIN)
    }
}

#[derive(Default)]
struct Page {
    /// The words behind the command, while no field has them.
    words: String,
    field: Option<Field>,
    /// The goal that there is, with the most runs of it, as last drawn.
    last: Option<(String, u32)>,
    /// What can be chosen, as last drawn.
    choices: Vec<Choice>,
    picked: Option<Choice>,
    scroll: Scroll,
    /// The row of the mark and the screen that the scroll last went to.
    followed: Option<(usize, Rect)>,
    /// The mark was on the screen when last drawn.
    on_screen: bool,
    drawn: bool,
}

impl Page {
    /// Which field and which choices there are now.
    fn settle(&mut self, session: &Session) {
        let goal = session.goal();
        let fresh = !std::mem::replace(&mut self.drawn, true);
        self.last = goal.map(|goal| (goal.text().as_str().to_owned(), goal.most()));
        // None can be set now. The words stay for later.
        if session.plans() || goal.is_some_and(Goal::goes) {
            if let Some(field) = self.field.take() {
                self.words = field.goal();
            }
        } else if self.field.is_none() && (goal.is_none() || fresh && !self.words.is_empty()) {
            self.field = Some(Field::of(std::mem::take(&mut self.words)));
        }
        self.choices = match goal.filter(|_| self.field.is_none()) {
            None => Vec::new(),
            Some(goal) if goal.goes() => vec![Choice::End],
            Some(_) if session.plans() => vec![Choice::PutAway],
            Some(_) => vec![Choice::Again, Choice::New, Choice::PutAway],
        };
        if fresh {
            self.picked = self.choices.first().copied().or(Some(Choice::New));
        } else if !self.choices.is_empty() {
            // Enter must not do another thing than the one that was picked.
            self.picked.take_if(|picked| !self.choices.contains(picked));
        }
    }

    fn lines(&self, session: &Session) -> Vec<Line> {
        let mut lines = Vec::new();
        if let Some(field) = &self.field {
            if let Field::Runs(goal, _) = field {
                lines.extend([
                    line("목표", theme::STRONG),
                    line(goal, theme::PLAIN),
                    blank(),
                ]);
            }
            lines.push(Line {
                of: Some(Spot::Field),
                ..blank()
            });
            lines.extend([blank(), line(ABOUT, theme::QUIET)]);
            lines.extend(limit(session.cost()).map(|words| line(words, theme::QUIET)));
            return lines;
        }
        let goal = session.goal();
        if let Some(goal) = goal {
            let style = if goal.goes() {
                theme::BUSY
            } else {
                theme::STRONG
            };
            lines.push(line(goal.state(), style));
        }
        if session.waits_for_money() {
            lines.push(line(WAITS, theme::BUSY));
        }
        if session.plans() {
            lines.push(line(PLANS, theme::BUSY));
        } else if !self.words.is_empty() && goal.is_some_and(Goal::goes) {
            lines.push(line(END_FIRST, theme::BUSY));
        }
        if !self.choices.is_empty() {
            lines.push(blank());
        }
        for choice in &self.choices {
            let of = Some(Spot::Choice(*choice));
            let (name, about) = choice.words();
            lines.push(Line {
                of,
                ..line(name, theme::PLAIN)
            });
            lines.extend(about.map(|about| Line {
                of,
                steps: 2,
                ..line(about, theme::QUIET)
            }));
        }
        if !self.words.is_empty() {
            lines.extend([blank(), line("적은 말", theme::STRONG), quoted(&self.words)]);
        }
        let Some(goal) = goal else {
            return lines;
        };
        let text = line(goal.text().as_str(), theme::PLAIN);
        lines.extend([blank(), line("목표", theme::STRONG), text]);
        if let Some(claim) = goal.claim().filter(|claim| !claim.why.as_str().is_empty()) {
            // The state says it already of one that ended the goal as reached.
            let label = match goal.over() {
                Some(Over::Claimed) if claim.reached => "에이전트의 말",
                _ => "에이전트의 말. 확인한 것은 아닙니다",
            };
            lines.extend([blank(), line(label, theme::STRONG)]);
            lines.push(quoted(claim.why.as_str()));
        }
        if let Some(why) = goal.failed() {
            let label = "마지막 답의 오류. 샌드박스 안에서 온 말입니다";
            lines.extend([blank(), line(label, theme::STRONG), quoted(why.as_str())]);
        }
        lines
    }

    /// Has the mark on the screen.
    fn follow(&mut self, rows: &[(&Line, &str)], area: Rect) {
        let spot = match (&self.field, self.picked) {
            (Some(_), _) => Spot::Field,
            (None, Some(picked)) => Spot::Choice(picked),
            (None, None) => return,
        };
        let is = |(line, _): &(&Line, &str)| line.of == Some(spot);
        let (Some(head), Some(tail)) = (rows.iter().position(is), rows.iter().rposition(is)) else {
            return;
        };
        if self.followed.replace((head, area)) == Some((head, area)) {
            return;
        }
        self.scroll.show(tail);
        // The first choice comes with how the goal stands.
        if self.field.is_none() && self.choices.first() == self.picked.as_ref() {
            self.scroll.show(0);
        }
        self.scroll.show(head);
    }

    /// Another step, from its top.
    fn turn_to(&mut self, field: Option<Field>) -> Reply {
        self.field = field;
        self.scroll = Scroll::default();
        self.followed = None;
        Reply::Redraw
    }

    fn field_key(&mut self, key: &KeyEvent) -> Reply {
        let Some(field) = &mut self.field else {
            return Reply::Nothing;
        };
        if keys::ENTER.is(key) {
            // Not one that was scrolled away: the next frame brings it back.
            if !self.on_screen {
                self.followed = None;
                return Reply::Redraw;
            }
            return match field {
                Field::Text(draft) => {
                    let goal = draft.text().trim().to_owned();
                    match unfit(&goal) {
                        Some(why) => Reply::Say(why),
                        None => self.turn_to(Some(Field::runs(goal))),
                    }
                }
                Field::Runs(goal, runs) => {
                    let runs = runs.text().trim().parse::<u32>().ok();
                    let Some(runs) = runs.filter(|runs| (1..=MOST_RUNS).contains(runs)) else {
                        return Reply::Say(WRONG_RUNS);
                    };
                    if let Some(why) = unfit(goal) {
                        return Reply::Say(why);
                    }
                    let text = goal.clone();
                    Reply::Switch(Order::Goal { text, runs })
                }
            };
        }
        if keys::ESCAPE.is(key) {
            return match field {
                Field::Runs(goal, _) => {
                    let mut draft = Draft::default();
                    draft.insert_line(goal);
                    self.turn_to(Some(Field::Text(draft)))
                }
                // Back to how the goal stands, or else out of the page.
                Field::Text(_) if self.last.is_some() => self.turn_to(None),
                Field::Text(_) => Reply::Nothing,
            };
        }
        if field.draft().line_key(key) {
            self.followed = None;
            Reply::Redraw
        } else {
            self.scroll.key(key)
        }
    }

    fn choose(&mut self) -> Reply {
        let Some(picked) = self.picked.filter(|picked| self.choices.contains(picked)) else {
            return Reply::Nothing;
        };
        if !self.on_screen {
            self.followed = None;
            return Reply::Redraw;
        }
        match picked {
            Choice::New => {
                let words = std::mem::take(&mut self.words);
                self.turn_to(Some(Field::of(words)))
            }
            Choice::Again => match &self.last {
                Some((text, runs)) => Reply::Switch(Order::Goal {
                    text: text.clone(),
                    runs: *runs,
                }),
                None => Reply::Nothing,
            },
            // The words behind the command stay on the page, for the new goal.
            Choice::End if !self.words.is_empty() => Reply::Send(Command::Order(Order::EndGoal)),
            Choice::End | Choice::PutAway => Reply::Switch(Order::EndGoal),
        }
    }
}

impl Overlay for Page {
    fn title(&self) -> &'static str {
        "목표"
    }

    /// The goal is the user's, and each section of what comes from inside says it.
    fn source(&self) -> Option<Source> {
        None
    }

    fn hints(&self) -> Vec<Key> {
        let mut hints = match &self.field {
            Some(Field::Text(_)) => {
                let back = if self.last.is_some() {
                    "취소"
                } else {
                    "닫기"
                };
                vec![keys::ENTER.to("다음"), keys::ESCAPE.to(back)]
            }
            Some(Field::Runs(..)) => vec![keys::ENTER.to("시작"), keys::ESCAPE.to("이전")],
            None if self.choices.is_empty() => Vec::new(),
            None => {
                return vec![
                    keys::ENTER.to("고르기"),
                    keys::UP.to("위로"),
                    keys::DOWN.to("아래로"),
                ];
            }
        };
        hints.extend(self.scroll.hint());
        hints
    }

    fn paste(&mut self, pasted: &str) -> Reply {
        let Some(field) = &mut self.field else {
            return Reply::Nothing;
        };
        field.draft().insert_line(pasted);
        self.followed = None;
        Reply::Redraw
    }

    fn key(&mut self, key: &KeyEvent) -> Reply {
        if self.field.is_some() {
            return self.field_key(key);
        }
        if keys::ENTER.is(key) {
            return self.choose();
        }
        let up = keys::UP.is(key);
        if up || keys::DOWN.is(key) {
            let at = self
                .choices
                .iter()
                .position(|choice| Some(*choice) == self.picked);
            let next = match at {
                None => Some(0),
                Some(at) if up => at.checked_sub(1),
                Some(at) => Some(at + 1),
            };
            if let Some(next) = next.and_then(|next| self.choices.get(next)) {
                (self.picked, self.followed) = (Some(*next), None);
                return Reply::Redraw;
            }
        }
        // Above the first choice and below the last one there is text, too.
        self.scroll.key(key)
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, session: &Session) {
        self.settle(session);
        let lines = self.lines(session);
        let mut rows = Vec::new();
        for line in &lines {
            let before = (line.steps + u16::from(line.quoted)) * theme::INDENT;
            let width = area.width.saturating_sub(before);
            wrap(&line.words, 0, width.into(), |start, end| {
                rows.push((line, line.words.get(start..end).unwrap_or_default()));
            });
        }
        // The first row stays empty, as in the other lists.
        self.scroll
            .fit(rows.len(), usize::from(area.height).saturating_sub(1));
        self.follow(&rows, area);
        self.on_screen = false;
        for (at, (line, words)) in self.scroll.shown(&rows) {
            let mut place = row(area, at + 1);
            let marked = match line.of {
                Some(Spot::Field) => true,
                Some(Spot::Choice(choice)) => line.steps == 1 && self.picked == Some(choice),
                None => false,
            };
            if marked {
                paint(frame.buffer_mut(), place, theme::PICKED, theme::ACCENT);
                self.on_screen = true;
            }
            place = indent(place, line.steps * theme::INDENT);
            if line.quoted {
                paint(frame.buffer_mut(), place, theme::QUOTE, theme::QUIET);
                place = indent(place, theme::INDENT);
            }
            if line.of == Some(Spot::Field)
                && let Some(field) = &self.field
            {
                let (label, draft) = match field {
                    Field::Text(draft) => (TEXT.to_owned(), draft),
                    Field::Runs(_, draft) => (format!("실행 횟수(1~{MOST_RUNS}): "), draft),
                };
                let end = paint(frame.buffer_mut(), place, &label, theme::PLAIN);
                draft.draw_line(frame, indent(place, end - place.x), "");
                continue;
            }
            paint(frame.buffer_mut(), place, words, line.style);
        }
    }
}
