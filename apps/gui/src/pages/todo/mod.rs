//! Plan mode, the plan that the model proposes, and its list of what is to do.

use piecrust_client::Command;
use piecrust_core::status::{Order, Step};
use piecrust_core::{Session, Source};

use crate::shared::kit::theme::{self, S2, S4};
use crate::shared::kit::{
    El, Kit, STEP_DONE, STEP_NOW, STEP_OPEN, Tx, button, col, copies_words, el, listed, paragraph,
    primary, prose, row, tag, turning, waits_for_another,
};
use crate::shared::panel::{self, Top, details, panel, source_mark};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "할 일";
/// What goes to the model when the user takes the plan as it is.
const ACCEPT: &str = "제안한 계획대로 진행해 주세요.";

const MODE: &str = "계획 모드";

#[derive(Default)]
pub(crate) struct Page {
    /// The explanations are open.
    details: bool,
}

/// To the switch of the plan mode.
pub(crate) fn focus(tx: &mut Tx) {
    panel::focus(Some(MODE), tx);
}

/// `attached` is another number with another session.
pub(crate) fn view<S: 'static>(
    page: &Page,
    session: &Session,
    attached: u32,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let ask = port.ask;
    let top = Top {
        name: NAME,
        summary: None,
        // Each section says it itself.
        source: None,
        covers,
    };
    let proposal = proposal(session, k, ask);
    // The steps come from where the plan above them does.
    let mark = proposal.is_none().then(|| source_mark(Source::Inside, k));
    let content = [Some(mode(session, k, ask)), proposal];
    let flip = move |state: &mut S| {
        let page = (port.get_mut)(state);
        page.details = !page.details;
    };
    let why = paragraph(
        "push, 새 host, 호스트 명령은 PieCrust가 막습니다. 파일을 바꾸지 않는 것은 에이전트 안의 \
         확장이 지키는 것이라 보장이 아닙니다.",
        theme::NOTE,
        k.fg.muted,
    );
    let content = col()
        .px(S4)
        .py(S4)
        .gap(theme::SECTION)
        .children(content.into_iter().flatten())
        // The rows of another session take the place of these, and do not move among them.
        .child(waits_for_another(steps(session, mark, k)).key(format!("steps of {attached}")))
        .child(details(page.details, k, flip, [why]));
    panel(top, k, ask, None).child(panel::body(k, "할 일의 내용", content))
}

fn section(title: &'static str, mark: Option<El>, k: &Kit) -> El {
    let heading = tag(title, theme::UI_STRONG, k.fg.neutral)
        .role("heading")
        .level(2);
    let head = row().w_full().gap(S2).center_y();
    col()
        .key(title)
        .role("group")
        .label(title)
        .w_full()
        .gap(S2)
        .child(head.child(heading).child(row().grow(1.0)).children(mark))
}

/// A button that sends this.
fn does<S: 'static>(
    words: &str,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
    request: impl Fn() -> Request + 'static,
) -> El {
    button(words, k)
        .on_press(move |state: &mut S, tx: &mut Tx| ask(state, request(), tx))
        .build(k)
}

fn mode<S: 'static>(session: &Session, k: &Kit, ask: fn(&mut S, Request, &mut Tx)) -> El {
    let plans = session.plans();
    let words = if plans {
        "계획 모드 끄기"
    } else {
        "계획 모드 켜기"
    };
    let now = if plans {
        "켜짐. 에이전트에게 읽고 계획만 하게 합니다."
    } else {
        "꺼짐"
    };
    section(MODE, None, k)
        .child(paragraph(now, theme::NOTE, k.fg.neutral))
        .child(row().child(does(words, k, ask, move || {
            Request::Send(Command::Order(Order::Plan(!plans)))
        })))
}

fn proposal<S: 'static>(
    session: &Session,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
) -> Option<El> {
    let plan = session.proposal()?.as_str().to_owned();
    let edited = format!("아래 계획대로 진행해 주세요.\n\n{plan}");
    let buttons = row()
        .w_full()
        .gap(S2)
        .flex_wrap()
        .child(
            primary("계획 받고 진행", k)
                .on_press(move |state: &mut S, tx: &mut Tx| {
                    ask(state, Request::Proceed(ACCEPT), tx);
                })
                .build(k),
        )
        .child(does("고치기", k, ask, move || {
            Request::Edit(edited.clone())
        }))
        .child(does("계획 버리기", k, ask, || {
            Request::Send(Command::Order(Order::RefusePlan))
        }));
    let mark = source_mark(Source::Inside, k);
    let proposal = section("에이전트가 제안한 계획", Some(mark), k)
        .child(markdown(&plan, k, ask))
        .child(buttons);
    // It is gone at once, as the steps below it move up over its place.
    Some(waits_for_another(proposal))
}

/// The model writes its plan as it writes an answer.
fn markdown<S: 'static>(plan: &str, k: &Kit, ask: fn(&mut S, Request, &mut Tx)) -> El {
    let link = move |state: &mut S, address: &str, tx: &mut Tx| {
        ask(state, Request::OpenLink(address.into()), tx);
    };
    let words = prose::<S>(k, "plan", plan, false, Vec::new(), "", link);
    copies_words(col())
        .w_full()
        .selection_group(true)
        .child(words)
}

fn steps(session: &Session, mark: Option<El>, k: &Kit) -> El {
    let steps = session.status().todo();
    let none = steps.is_empty();
    let none = none.then(|| paragraph("아직 적은 것이 없습니다", theme::NOTE, k.fg.muted));
    // The first step comes where this was.
    let none = none.map(waits_for_another);
    let line = |(at, (step, words)): (usize, (Step, &str))| {
        let (state, color, sign, ink) = match step {
            Step::Done => ("완료", k.fg.muted, &STEP_DONE, k.fg.subtle),
            Step::Doing => ("지금", k.fg.neutral, &STEP_NOW, k.fg.accent),
            Step::Open => ("남음", k.fg.neutral, &STEP_OPEN, k.fg.subtle),
        };
        // At the first line of the words.
        let sign = el()
            .size(theme::ICON, theme::ICON)
            .mt((theme::NOTE.line_height - theme::ICON) / 2.0)
            .a11y_hidden()
            .child(turning(sign, ink));
        let line = row()
            .key(format!("step {at}"))
            .role("listitem")
            .label(format!("{state}, {words}"))
            .w_full()
            .gap(S2)
            .items_start()
            .child(sign)
            .child(paragraph(words, theme::NOTE, color).grow(1.0));
        listed(line)
    };
    section("에이전트의 할 일", mark, k)
        .children(none)
        .children(steps.into_iter().enumerate().map(line))
}
