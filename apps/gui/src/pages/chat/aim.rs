//! The quiet lines above the composer: a proposal of parts, and in one line the goal, whether the
//! session only plans and what is to do.

use piecrust_client::parts;
use piecrust_core::Session;

use super::model::Chat;
use crate::shared::kit::theme::{self, S1, S4};
use crate::shared::kit::{El, Kit, Tx, inline, label, paragraph, pressable, row};
use crate::shared::{Port, Request};

pub(super) fn proposed<S: 'static>(session: &Session, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    parts::proposal(session)?;
    let words = parts::PROPOSED.to_owned();
    let open = move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::Open("parts"), tx);
    let button = inline(k, k.bg.default, words.clone(), words).on_press(open);
    let line = row().key("proposed").w_full().px(S4).pb(S1);
    Some(line.child(button))
}

/// With a goal it opens the panel of the goal. `beside` is whether that is open: it has the words
/// of the goal and why it is over, and here stays how far it is.
pub(super) fn line<S: 'static>(
    session: &Session,
    beside: bool,
    k: &Kit,
    port: Port<S, Chat>,
) -> Option<El> {
    let aim = session.aim()?;
    let goal = session.goal();
    let named = goal.map(|goal| match beside {
        true => "목표".to_owned(),
        false => goal.named(),
    });
    // What the agent wrote gives way. Why a goal is over, and that words leave the sandbox, is
    // never cut.
    let gives = |words| label(words, theme::NOTE, k.fg.muted).shrink_by(theme::FIRST);
    let whole: Vec<String> = goal
        .map(|goal| match beside && !goal.goes() {
            true => format!("멈춤 {}/{}", goal.runs(), goal.most()),
            false => goal.state(),
        })
        .into_iter()
        .chain(session.ways())
        .collect();
    let after = |words: String, first: bool| match first {
        true => words,
        false => format!("\u{a0}· {words}"),
    };
    let (alone, nothing) = (named.is_none(), whole.is_empty());
    let whole = (!nothing).then(|| {
        let words = after(whole.join(" · "), alone);
        paragraph(words, theme::NOTE, k.fg.muted).selectable(false)
    });
    let todo = session.status().todo_line();
    let todo = todo.map(|words| gives(after(words, alone && nothing)));
    let line = row()
        .key("aim")
        .w_full()
        .px(S4)
        .pb(S1)
        .children(named.map(gives))
        .children(whole)
        .children(todo);
    if session.goal().is_none() {
        return Some(line);
    }
    let open = move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::Open("goal"), tx);
    let line = line
        .role("button")
        .label(aim)
        .focusable(true)
        .press_on_return()
        .radius(k.radius.md)
        .on_press(open);
    Some(pressable(k, k.bg.default, line))
}
