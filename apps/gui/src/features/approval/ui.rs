use piecrust_client::approval::Answer;
use piecrust_client::{Field, Line, Part, Yes};

use super::Approval;
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    Dialog, El, Kit, LiveRegion, ScrollSpec, Tx, boxed, button, col, el, paragraph, row, tag,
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

/// The row that stays while the card is put down.
pub(crate) fn band<S: 'static>(
    approval: &Approval,
    k: &Kit,
    port: Port<S, Approval>,
) -> Option<El> {
    let card = approval.asking.card("").filter(|_| !approval.open)?;
    let words = format!("PieCrust 승인 대기 · {} · {}", card.kind, card.until);
    Some(
        row()
            .key("approval waits")
            .w_full()
            .px(S4)
            .py(S2)
            .gap(S3)
            .center_y()
            .fill(k.c.pressed)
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

pub(crate) fn view<S: 'static>(
    approval: &Approval,
    workspace: &str,
    k: &Kit,
    port: Port<S, Approval>,
    layers: &mut Vec<El>,
) {
    let Some(card) = approval.asking.card(workspace).filter(|_| approval.open) else {
        return;
    };
    let words = |words: &str| paragraph(words, theme::BODY, k.c.text_base).w_full();
    let strong = |words: &str| paragraph(words, theme::TITLE, k.c.text_base).w_full();
    let list = |lines: &[String]| {
        col()
            .w_full()
            .gap(S2)
            .children(lines.iter().map(|l| words(l)))
    };
    let some = |lines: &[String]| (!lines.is_empty()).then(|| boxed(k, list(lines)));
    let question = col()
        .key(approval.key(QUESTION))
        .role("group")
        .label(QUESTION_NAME)
        .w_full()
        .shrink()
        .min_h(0.0)
        .gap(S4)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .on_scroll_tail_gap(1.0, move |state: &mut S, more| {
            (port.get_mut)(state).end = !more;
        })
        .child(strong(&card.asks).role("heading"))
        .child(words(&format!("{}.", card.until)))
        .children(some(&card.first))
        .child(
            col()
                .w_full()
                .gap(S2)
                .children(card.fields.iter().map(|one| field(one, k))),
        )
        .children(some(&card.warnings))
        .child(list(&card.last));

    let yes = approval.yes();
    let state = approval.note.unwrap_or(match yes {
        Yes::Unread => "끝까지 읽으면 승인할 수 있습니다",
        Yes::Blocked => "지금은 거부만 할 수 있습니다",
        Yes::Answered => "답을 보냈습니다",
        Yes::TooEarly | Yes::Counts => "Enter로는 승인되지 않습니다",
    });
    let ask = |request: fn() -> Request| {
        move |state: &mut S, tx: &mut Tx| (port.ask)(state, request(), tx)
    };
    let stop = button("거부하고 작업 중단", k).on_press(ask(|| Request::RefuseAndStop));
    let refuse = button("거부", k).on_press(ask(|| Request::Answer(Answer::Deny)));
    let approve = button(card.yes, k)
        .aria_disabled(yes != Yes::Counts)
        .on_press(ask(|| Request::Answer(Answer::Approve)));
    let answers = col()
        .key(approval.key("answers"))
        .w_full()
        .gap(S3)
        .child(paragraph(state, theme::UI, k.c.text_muted))
        .child(
            row()
                .w_full()
                .gap(S2)
                .child(stop.build(k))
                .child(el().grow(1.0))
                .child(refuse.build(k).autofocus())
                .child(approve.build(k)),
        );
    Dialog::alert("approval", format!("PieCrust 승인 · {}", card.kind))
        .open(true)
        .fit()
        .body_padded(true)
        .width(theme::APPROVAL)
        .close_label("답하지 않고 내려 두기")
        .on_close_tx(ask(|| Request::PutDown))
        .child(question)
        .footer(answers)
        .build(k, layers);
}

const QUESTION_NAME: &str = "승인할 내용";

fn field(field: &Field, k: &Kit) -> El {
    row()
        .role("group")
        .label(field.name.clone())
        .w_full()
        .gap(S3)
        .child(paragraph(field.name.clone(), theme::UI, k.c.text_muted).w(theme::KEYS))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .children(field.lines.iter().map(|one| line(one, k))),
        )
}

/// Nothing of a value is cut. What is not of the value is faint, and stands apart.
fn line(line: &Line, k: &Kit) -> El {
    let parts = line.parts.iter().map(|part| match part {
        Part::Value(text) => paragraph(text.as_str(), theme::CODE, k.c.text_base),
        Part::Ours(text) => tag(text.as_str(), theme::CODE, k.c.text_faint),
    });
    let note = (!line.note.is_empty())
        .then(|| paragraph(format!("({})", line.note), theme::SMALL, k.c.text_muted));
    col()
        .w_full()
        .child(row().w_full().gap(S1).children(parts))
        .children(note)
}
