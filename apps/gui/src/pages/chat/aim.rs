//! The quiet lines above the composer: a proposal of parts, and in one line the goal, whether the
//! session only plans and what is to do.

use piecrust_client::parts;
use piecrust_core::Session;

use super::model::Chat;
use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{El, Kit, Tx, inline, paragraph, pressable, row};
use crate::shared::{Port, Request};

pub(super) fn proposed<S: 'static>(session: &Session, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    parts::proposal(session)?;
    let words = parts::PROPOSED.to_owned();
    let open = move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::Open("parts"), tx);
    let button = inline(k, k.bg.default, words.clone(), words).on_press(open);
    let line = row().key("proposed").w_full().px(S4).pb(S1);
    // Its words begin on the edge of the text, and its ground reaches out.
    Some(line.child(button.ml(-S2)))
}

/// What waits for the user comes alone. Else it is how far the goal and the steps are, without the
/// words of either, which the panels have: nothing here is cut. That words leave the sandbox is
/// said in any case. With a goal it opens the panel of the goal. `beside` is whether that is open:
/// it says why the goal is over.
pub(super) fn line<S: 'static>(
    session: &Session,
    beside: bool,
    k: &Kit,
    port: Port<S, Chat>,
) -> Option<El> {
    let aim = session.aim()?;
    let goal = session.goal().map(|goal| match beside && !goal.goes() {
        true => format!("목표 · 멈춤 {}/{}", goal.runs(), goal.most()),
        false => format!("목표 · {}", goal.state()),
    });
    let todo = session.status().todo_count();
    let plan = session.proposal().is_some();
    let (goal, todo) = if plan { (None, None) } else { (goal, todo) };
    // A plan that waits says the mode too.
    let ways = session.ways().into_iter().map(|way| match plan {
        true => way.trim_start_matches("계획 모드 · ").to_owned(),
        false => way,
    });
    let words: Vec<String> = goal.into_iter().chain(ways).chain(todo).collect();
    let words = paragraph(words.join(" · "), theme::NOTE, k.fg.muted).selectable(false);
    let line = row().key("aim").w_full().px(S4).pb(S1).child(words);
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
