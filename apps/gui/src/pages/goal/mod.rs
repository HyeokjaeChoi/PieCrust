//! The goal that the agent goes on for by itself, and the form for a new one. Only a press here
//! begins one: what is pasted, or written behind `/goal`, only fills the field.

use piecrust_client::Command;
use piecrust_core::goal::{Claim, Goal, MAX_GOAL, MOST_RUNS, Over, USUAL_RUNS};
use piecrust_core::status::Order;
use piecrust_core::{Session, Source, Text};

use crate::shared::kit::theme::{self, S1, S2, S3, S4, S5};
use crate::shared::kit::{
    Button, El, Kit, LiveRegion, TextArea, TextEdit, TextInput, Tx, WARNING, col, field,
    lines_field, paragraph, primary, progress, quiet, row, secondary, secondary_danger, tag,
};
use crate::shared::panel::{self, Top, about, field_name, panel, quoted};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "목표";
/// Why there is no form for a new one.
pub(crate) const PLANNING: &str = "계획 모드에서는 목표를 정할 수 없습니다";
pub(crate) const GOES: &str = "지금 목표를 끝낸 뒤에 새 목표를 정하세요";
/// The name of the field of the goal, and its key.
const TEXT: &str = "새 목표";
const RUNS: &str = "실행 횟수";
/// Lines of the goal that are written without scrolling.
const ROWS: (usize, usize) = (3, 12);

pub(crate) struct Page {
    text: TextEdit,
    runs: TextEdit,
    /// The form was asked for while there is a goal.
    anew: bool,
    /// What keeps the form from being sent.
    wrong: Option<Wrong>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wrong {
    Empty,
    Long,
    Runs,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            text: TextEdit::default(),
            runs: TextEdit::new(USUAL_RUNS.to_string()),
            anew: false,
            wrong: None,
        }
    }
}

impl Page {
    /// Words that came with the command. They start nothing.
    pub(crate) fn fill(&mut self, words: &str, anew: bool) {
        self.text = TextEdit::new(words);
        self.anew = anew;
        self.wrong = None;
    }

    /// The order for what is written, or `None` and why below the field.
    fn start(&mut self) -> Option<Order> {
        let text = self.text.text.trim();
        let runs = self.runs.text.trim().parse().ok();
        let runs = runs.filter(|runs| (1..=MOST_RUNS).contains(runs));
        self.wrong = match runs {
            _ if text.is_empty() => Some(Wrong::Empty),
            _ if !Goal::fits(text) => Some(Wrong::Long),
            None => Some(Wrong::Runs),
            Some(_) => None,
        };
        let text = text.to_owned();
        let runs = runs.filter(|_| self.wrong.is_none())?;
        Some(Order::Goal { text, runs })
    }

    fn shows_form(&self, session: &Session) -> bool {
        !session.plans() && (self.anew || session.goal().is_none())
    }
}

/// To the field of the goal, if there is one.
pub(crate) fn focus(page: &Page, session: &Session, tx: &mut Tx) {
    panel::focus(page.shows_form(session).then_some(TEXT), tx);
}

/// The same when its command was written, however it was taken.
pub(crate) fn write(page: &Page, session: &Session, tx: &mut Tx) {
    if page.shows_form(session) {
        tx.focus(TEXT, tx.by_keys());
    }
}

pub(crate) fn view<S: 'static>(
    page: &Page,
    session: &Session,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let words = session.goal().filter(|_| !page.shows_form(session));
    let words = words.is_some_and(|goal| goal.claim().is_some() || goal.failed().is_some());
    let top = Top {
        name: NAME,
        summary: None,
        // What the agent says of it, or the answer that failed.
        source: words.then_some(Source::Inside),
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let content = col().px(S4).py(S4).gap(theme::SECTION);
    let content = match session.goal() {
        _ if page.shows_form(session) => content.children(form(page, session, k, port)),
        Some(goal) => content.children(standing(goal, session.plans(), k, port)),
        None => content.child(note(PLANNING)),
    };
    panel(top, k, port.ask, None).child(panel::body(k, "목표의 내용", content))
}

/// What the button and Enter in the number do.
fn press<S: 'static>(state: &mut S, port: Port<S, Page>, tx: &mut Tx) {
    if let Some(order) = (port.get_mut)(state).start() {
        (port.ask)(state, Request::Send(Command::Order(order)), tx);
    }
}

fn form<S: 'static>(page: &Page, session: &Session, k: &Kit, port: Port<S, Page>) -> [El; 2] {
    let get_mut = port.get_mut;
    let wrong = |words: Option<String>| {
        let words = words.map(|words| paragraph(words, theme::ABOUT, k.fg.critical).pt(S1));
        col()
            .role("status")
            .live_region(LiveRegion::Polite)
            .w_full()
            .children(words)
    };
    let of_text = page.wrong.and_then(|wrong| match wrong {
        Wrong::Empty => Some("목표를 적으세요".to_owned()),
        Wrong::Long => Some(format!("목표는 {}KB까지 쓸 수 있습니다", MAX_GOAL >> 10)),
        Wrong::Runs => None,
    });
    let of_runs = (page.wrong == Some(Wrong::Runs))
        .then(|| format!("{RUNS}는 1에서 {MOST_RUNS}까지의 숫자로 적으세요"));
    let text = TextArea::new(&page.text)
        .label(TEXT)
        .placeholder("예: 테스트를 모두 통과시켜 줘")
        .auto_grow(ROWS.0, ROWS.1)
        .return_inserts_newline(true)
        .on_edit(move |state: &mut S| &mut get_mut(state).text)
        .on_change(move |state: &mut S, _| get_mut(state).wrong = None);
    let runs = TextInput::new(&page.runs)
        .label(RUNS)
        .on_edit(move |state: &mut S| &mut get_mut(state).runs)
        .on_change(move |state: &mut S, _| get_mut(state).wrong = None)
        .on_submit(move |state: &mut S, tx| press(state, port, tx));
    let start =
        primary("목표 시작", k).on_press(move |state: &mut S, tx: &mut Tx| press(state, port, tx));
    let back = session.goal().map(|_| {
        let back = quiet("취소", k).on_press(move |state: &mut S, _: &mut Tx| {
            get_mut(state).anew = false;
        });
        back.build(k)
    });
    let form = col()
        .w_full()
        .child(field_name(TEXT, k))
        .child(lines_field(text, k).key(TEXT))
        .child(wrong(of_text))
        .child(
            row()
                .w_full()
                .pt(S3)
                .gap(S2)
                .center_y()
                .child(tag(RUNS, theme::ABOUT, k.fg.neutral).a11y_hidden())
                .child(field(runs, k).w(theme::NUMBER)),
        )
        .child(wrong(of_runs))
        .child(
            row()
                .w_full()
                .pt(S4)
                .gap(S2)
                .child(start.build(k))
                .children(back),
        );
    let limit = session.cost().limit.is_none();
    let limit = limit.then(|| {
        let words = "비용 한도가 없습니다. 자리를 비운다면 비용 패널에서 한도도 정하세요.";
        panel::said(&WARNING, k.fg.warning, words, k)
    });
    let says = col()
        .w_full()
        .gap(S3)
        .child(about(
            "정한 횟수까지 스스로 이어 갑니다. 승인은 하나씩 묻고, 작업을 중단하면 목표도 끝납니다.",
            k,
        ))
        .children(limit);
    [form, says]
}

/// The goal that there is, what is said of it, and what can be done with it.
fn standing<S: 'static>(goal: &Goal, plans: bool, k: &Kit, port: Port<S, Page>) -> Vec<El> {
    // What goes on shows how far it is, and what is over says why.
    let state = match goal.why_over() {
        None => col()
            .gap(S2)
            .child(paragraph(goal.count(), theme::UI, k.fg.neutral))
            .child(progress(k, goal.runs(), goal.most())),
        Some(why) => col()
            .child(paragraph(why, theme::UI, k.fg.neutral))
            .child(about(goal.count(), k)),
    };
    let words = col()
        .key("goal words")
        .w_full()
        .gap(S3)
        .child(paragraph(
            goal.text().as_str(),
            theme::BODY_STRONG,
            k.fg.neutral,
        ))
        .child(state.w_full().role("status").label(goal.state()));
    let mut content = vec![words];
    content.extend(goal.claim().map(|claim| claimed(claim, goal.over(), k)));
    content.extend(
        goal.failed()
            .map(|why| said("마지막 답이 실패한 까닭", why, k)),
    );

    let ask = port.ask;
    // Each button has a key of its own, so that what takes the place of another does not take the
    // keyboard from it: a press that was meant to end the goal must not begin it anew.
    let order = |button: Button, words: &'static str, order: Order| {
        button
            .on_press(move |state: &mut S, tx: &mut Tx| {
                ask(state, Request::Send(Command::Order(order.clone())), tx);
            })
            .build(k)
            .key(words)
    };
    let row = || row().w_full().gap(S2);
    let buttons = if goal.goes() {
        let end = order(
            secondary_danger("목표 끝내기", k),
            "목표 끝내기",
            Order::EndGoal,
        );
        let below = "끝내도 지금 실행은 마칩니다. 바로 멈추려면 중단을 누르세요.";
        col()
            // So far down that what comes when the goal is over, and begins it anew, is above it: a
            // second click on the same place must not press that.
            .gap(S5)
            .items_start()
            .child(about(below, k))
            .child(end)
    } else if plans {
        let away = secondary("치우기", k);
        let away = order(away, "치우기", Order::EndGoal);
        row()
            .center_y()
            .gap(S4)
            .child(about(PLANNING, k).grow(1.0))
            .child(away)
    } else {
        let again = Order::Goal {
            text: goal.text().as_str().to_owned(),
            runs: goal.most(),
        };
        let go_on = primary("이어 가기", k).on_press(move |state: &mut S, tx: &mut Tx| {
            ask(state, Request::Send(Command::Order(again.clone())), tx);
        });
        let get_mut = port.get_mut;
        let new = secondary("새 목표 정하기", k).on_press(move |state: &mut S, tx: &mut Tx| {
            let page = get_mut(state);
            (page.anew, page.wrong) = (true, None);
            tx.focus(TEXT, tx.by_keys());
        });
        let buttons = row()
            .flex_wrap()
            .child(go_on.build(k).key("이어 가기"))
            .child(new.build(k).key("새 목표 정하기"))
            .child(order(quiet("치우기", k), "치우기", Order::EndGoal));
        let below = about("이어 가면 실행을 처음부터 다시 셉니다.", k);
        col().w_full().gap(S2).child(buttons).child(below)
    };
    content.push(col().key("goal buttons").w_full().child(buttons));
    content
}

/// What the agent says of the goal. Nobody has checked it.
fn claimed(claim: &Claim, over: Option<Over>, k: &Kit) -> El {
    let title = if claim.reached {
        "에이전트가 이루었다고 한 까닭"
    } else {
        "에이전트가 사용자에게 바라는 것"
    };
    // The state above says it of this one already.
    let told = claim.reached && over == Some(Over::Claimed);
    let unchecked = (!told).then(|| about("PieCrust가 확인한 내용은 아닙니다", k));
    said(title, &claim.why, k).children(unchecked)
}

/// Words from inside, under what they are.
fn said(title: &'static str, words: &Text, k: &Kit) -> El {
    let words = words.as_str().trim();
    let words = (!words.is_empty()).then(|| quoted(k, paragraph(words, theme::UI, k.fg.neutral)));
    panel::section(title, None, k).children(words)
}
