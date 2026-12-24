//! Plan mode, the plan that the model proposes, and its list of what is to do.

use piecrust_client::Command;
use piecrust_core::status::{Order, Step};
use piecrust_core::{Session, Source};

use crate::shared::Request;
use crate::shared::kit::theme::{self, S2, S4};
use crate::shared::kit::{
    El, Kit, STEP_DONE, STEP_NOW, STEP_OPEN, ScrollSpec, Tx, button, col, copies_words, el, listed,
    paragraph, prose, row, tag, turning, waits_for_another,
};
use crate::shared::panel::{Top, panel};

pub(crate) const NAME: &str = "할 일";
const BODY: &str = "todo";
/// What goes to the model when the user takes the plan as it is.
const ACCEPT: &str = "제안한 계획대로 진행해 주세요.";

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus(BODY, tx.focus_visible());
}

/// `attached` is another number with another session.
pub(crate) fn view<S: 'static>(
    session: &Session,
    attached: u32,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
    covers: Option<f32>,
) -> El {
    let top = Top {
        name: NAME,
        summary: String::new(),
        // Each section says it itself.
        source: None,
        covers,
    };
    let content = [Some(mode(session, k, ask)), proposal(session, k, ask)];
    let body = col()
        .key(BODY)
        .role("group")
        .label("할 일의 내용")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(S4)
        .py(S4)
        .gap(theme::SECTION)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .children(content.into_iter().flatten())
        // The rows of another session take the place of these, and do not move among them.
        .child(waits_for_another(steps(session, k)).key(format!("steps of {attached}")));
    panel(top, k, ask, None).child(body)
}

fn section(title: &'static str, k: &Kit) -> El {
    col()
        .key(title)
        .role("group")
        .label(title)
        .w_full()
        .gap(S2)
        .child(
            tag(title, theme::UI_STRONG, k.c.text_base)
                .role("heading")
                .level(2),
        )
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
        "켜짐. 에이전트는 읽고 계획만 합니다."
    } else {
        "꺼짐"
    };
    section("계획 모드", k)
        .child(paragraph(now, theme::NOTE, k.c.text_base))
        .child(row().child(does(words, k, ask, move || {
            Request::Send(Command::Order(Order::Plan(!plans)))
        })))
        .child(paragraph(
            "push, 새 host, 호스트 명령은 PieCrust가 막습니다. 파일을 바꾸지 않는 것은 에이전트 안의 \
             확장이 지키는 것이라 보장이 아닙니다.",
            theme::SMALL_NOTE,
            k.c.text_muted,
        ))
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
        .child(does("계획 받고 진행", k, ask, || {
            Request::Proceed(ACCEPT)
        }))
        .child(does("고치기", k, ask, move || {
            Request::Edit(edited.clone())
        }))
        .child(does("계획 버리기", k, ask, || {
            Request::Send(Command::Order(Order::RefusePlan))
        }));
    let proposal = section("에이전트가 제안한 계획", k)
        .child(paragraph(
            Source::Inside.words(),
            theme::SMALL_NOTE,
            k.c.text_muted,
        ))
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

fn steps(session: &Session, k: &Kit) -> El {
    let steps = session.status().todo();
    let none = steps.is_empty();
    let none = none.then(|| paragraph("아직 적은 것이 없습니다", theme::NOTE, k.c.text_muted));
    // The first step comes where this was.
    let none = none.map(waits_for_another);
    let line = |(at, (step, words)): (usize, (Step, &str))| {
        let (state, color, sign, ink) = match step {
            Step::Done => ("완료", k.c.text_muted, &STEP_DONE, k.c.icon_muted),
            Step::Doing => ("지금", k.c.text_base, &STEP_NOW, k.c.text_accent),
            Step::Open => ("남음", k.c.text_base, &STEP_OPEN, k.c.icon_muted),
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
    section("에이전트의 할 일", k)
        .child(paragraph(
            Source::Inside.words(),
            theme::SMALL_NOTE,
            k.c.text_muted,
        ))
        .children(none)
        .children(steps.into_iter().enumerate().map(line))
}
