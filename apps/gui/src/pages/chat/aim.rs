//! The quiet lines above the composer: a proposal of parts, and in one line the goal, whether the
//! session only plans and what is to do.

use piecrust_client::parts;
use piecrust_core::Session;

use super::model::Chat;
use crate::shared::kit::theme::{self, S1, S4};
use crate::shared::kit::{El, Kit, Tx, paragraph, pressable, quiet, row};
use crate::shared::{Port, Request};

pub(super) fn proposed<S: 'static>(session: &Session, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    parts::proposal(session)?;
    let words = parts::PROPOSED.to_owned();
    let open = move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::Open("parts"), tx);
    let button = quiet(k, k.bg.default, words.clone(), words).on_press(open);
    let line = row().key("proposed").w_full().px(S4).pb(S1);
    Some(line.child(button))
}

/// With a goal it opens the panel of the goal.
pub(super) fn line<S: 'static>(session: &Session, k: &Kit, port: Port<S, Chat>) -> Option<El> {
    let aim = session.aim()?;
    let line = row()
        .key("aim")
        .w_full()
        .px(S4)
        .pb(S1)
        // How a goal that is over ended is at the end of the line, so none of it is cut.
        .child(paragraph(aim.as_str(), theme::NOTE, k.fg.muted).selectable(false));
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
