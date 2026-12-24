use piecrust_client::approval::{Answer, What};
use piecrust_client::{Field, Line, Part, Yes};

use super::Approval;
use crate::shared::kit::theme::{self, S1, S2, S3, S4, S5};
use crate::shared::kit::{
    Dialog, El, Kit, LiveRegion, SHIELD, ScrollSpec, StateColors, Tx, WARNING, answer, boxed,
    button, col, el, mark, paragraph, row, tag,
};
use crate::shared::{Port, Request};

/// The question scrolls with this name, whichever it is.
const QUESTION: &str = "question";

pub(crate) fn scroll(approval: &Approval, pages: i32, tx: &mut Tx) {
    tx.scroll_page(approval.key(QUESTION), pages);
}

impl Approval {
    /// Another question is another element, so that it begins at its top, with the keyboard on
    /// its own "거부".
    fn key(&self, name: &str) -> String {
        let id = self.asking.question().map(|question| &question.id);
        id.map_or_else(String::new, |id| {
            format!("{name} {} {}", id.process, id.number)
        })
    }
}

/// How far an action reaches. The words say it too.
fn colors<'k>(what: &What, k: &'k Kit) -> &'k StateColors {
    match what {
        What::Push { .. } | What::McpCall { .. } => &k.c.warning,
        What::Host { .. } => &k.c.info,
        What::Command { .. } => &k.c.danger,
    }
}

/// The row that stays while the card is put down.
pub(crate) fn band<S: 'static>(
    approval: &Approval,
    k: &Kit,
    port: Port<S, Approval>,
) -> Option<El> {
    let card = approval.asking.card("").filter(|_| !approval.open)?;
    let state = colors(&approval.asking.question()?.what, k);
    let words = format!("PieCrust 승인 대기 · {} · {}", card.kind, card.until);
    Some(
        row()
            .key("approval waits")
            .w_full()
            .px(S4)
            .py(S2)
            .gap(S3)
            .center_y()
            .fill(state.bg)
            .child(mark(&SHIELD, state.fg))
            .child(
                paragraph(words, theme::UI_STRONG, k.c.text_base)
                    .live_region(LiveRegion::Assertive)
                    .grow(1.0),
            )
            .child(
                button("승인 보기", k)
                    .on_press(move |state: &mut S, _: &mut Tx| (port.get_mut)(state).show())
                    .build(k),
            ),
    )
}

/// `size` is that of the window.
pub(crate) fn view<S: 'static>(
    approval: &Approval,
    workspace: &str,
    (width, height): (f32, f32),
    k: &Kit,
    port: Port<S, Approval>,
    layers: &mut Vec<El>,
) {
    let (Some(card), Some(asked)) = (approval.asking.card(workspace), approval.asking.question())
    else {
        return;
    };
    if !approval.open {
        return;
    }
    let state = colors(&asked.what, k);
    let title = format!("PieCrust 승인 · {}", card.kind);
    let ask = |request: fn() -> Request| {
        move |state: &mut S, tx: &mut Tx| (port.ask)(state, request(), tx)
    };
    let words = |words: &str| paragraph(words, theme::BODY, k.c.text_base).w_full();
    let list = |lines: &[String]| {
        col()
            .w_full()
            .gap(S2)
            .children(lines.iter().map(|l| words(l)))
    };
    let stands_out = |lines: &[String]| {
        let line = |line: &String| {
            row()
                .w_full()
                .gap(S2)
                .child(mark(&WARNING, state.fg).mt(S1))
                .child(words(line))
        };
        (!lines.is_empty())
            .then(|| boxed(k, col().gap(S2).children(lines.iter().map(line))).fill(state.bg))
    };
    let narrow = width < theme::APPROVAL + 2.0 * theme::APPROVAL_MARGIN;
    let fields = col()
        .gap(S2)
        .children(card.fields.iter().map(|one| field(one, narrow, k)));

    let head = row()
        .w_full()
        .pl(S5)
        .pr(S3)
        .py(S2)
        .gap(S2)
        .center_y()
        .fill(state.bg)
        .corners([k.radius.xl, k.radius.xl, 0.0, 0.0])
        .child(mark(&SHIELD, state.fg))
        .child(paragraph(&title, theme::UI_STRONG, k.c.text_base).grow(1.0))
        .child(
            button("내리기", k)
                .help("답하지 않고 내려 둡니다. Esc")
                .on_press(ask(|| Request::PutDown))
                .build(k),
        );
    let question = col()
        .key(approval.key(QUESTION))
        .role("group")
        .label("승인할 내용")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .on_scroll_tail_gap(1.0, move |state: &mut S, more| {
            (port.get_mut)(state).end = !more;
        })
        .child(
            col()
                .w_full()
                .px(S5)
                .py(S4)
                .gap(S4)
                .child(
                    col()
                        .w_full()
                        .gap(S1)
                        .child(
                            paragraph(&card.asks, theme::APPROVAL_TITLE, k.c.text_base)
                                .w_full()
                                .role("heading"),
                        )
                        .child(paragraph(
                            format!("{}.", card.until),
                            theme::UI,
                            k.c.text_muted,
                        )),
                )
                .children(stands_out(&card.first))
                .child(boxed(k, fields).fill(k.alpha(k.c.text_base, theme::BUTTON_INK)))
                .children(stands_out(&card.warnings))
                .child(list(&card.last)),
        );

    let yes = approval.yes();
    let small = height < theme::APPROVAL_LEAST;
    let note = approval.note.unwrap_or(match yes {
        _ if small => "창을 키우면 승인할 수 있습니다",
        Yes::Unread => "끝까지 읽으면 승인할 수 있습니다",
        Yes::Blocked => "지금은 거부만 할 수 있습니다",
        Yes::Answered => "답을 보냈습니다",
        Yes::TooEarly | Yes::Counts => "Enter로는 승인되지 않습니다",
    });
    let stop = answer("거부하고 작업 중단", k).on_press(ask(|| Request::RefuseAndStop));
    let refuse = answer("거부", k).on_press(ask(|| Request::Answer(Answer::Deny)));
    let approve = answer(card.yes, k)
        .aria_disabled(small || yes != Yes::Counts)
        .on_press(ask(|| Request::Answer(Answer::Approve)));
    let answers = col()
        .key(approval.key("answers"))
        .w_full()
        .px(S5)
        .pt(S3)
        .pb(S5)
        .gap(S3)
        .border_sides([theme::HAIR, 0.0, 0.0, 0.0], k.c.border_weak)
        .child(paragraph(note, theme::UI, k.c.text_muted))
        .child(
            row()
                .w_full()
                .child(stop.build(k))
                .child(el().grow(1.0))
                .child(refuse.build(k).min_w(theme::ANSWER).autofocus())
                .child(approve.build(k).min_w(theme::ANSWER).ml(S2)),
        );
    Dialog::alert("approval", title)
        .open(true)
        .fit()
        .header(false)
        .body_padded(false)
        .body_scrollable(false)
        .width(theme::APPROVAL)
        .layer_margin(theme::APPROVAL_MARGIN)
        .on_close_tx(ask(|| Request::PutDown))
        .child(head)
        .child(question)
        .child(answers)
        .build(k, layers);
}

/// In a narrow window the name stands above, so that a value has the same room for its columns.
fn field(field: &Field, narrow: bool, k: &Kit) -> El {
    if narrow { col() } else { row().gap(S3) }
        .role("group")
        .label(field.name.clone())
        .w_full()
        .child(
            paragraph(field.name.clone(), theme::UI, k.c.text_muted)
                .w(theme::FIELD)
                .pt(theme::HAIR),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .children(field.lines.iter().map(|one| line(one, k))),
        )
}

/// Nothing of a value is cut. What is not of the value stands on another ground.
fn line(line: &Line, k: &Kit) -> El {
    let parts = line.parts.iter().map(|part| match part {
        Part::Value(text) => paragraph(text.as_str(), theme::APPROVAL_VALUE, k.c.text_base),
        // The space in front of a line needs no ground.
        Part::Ours(text) if text.trim().is_empty() => {
            tag(text.as_str(), theme::APPROVAL_VALUE, k.c.text_muted)
        }
        Part::Ours(text) => tag(text.as_str(), theme::APPROVAL_VALUE, k.c.text_muted)
            .radius(k.radius.xs)
            .fill(k.c.pressed),
    });
    let note = (!line.note.is_empty())
        .then(|| paragraph(format!("({})", line.note), theme::SMALL, k.c.text_muted));
    col()
        .w_full()
        .child(row().w_full().children(parts))
        .children(note)
}
