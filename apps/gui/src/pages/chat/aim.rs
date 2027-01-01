//! One quiet line above the composer: a proposal of parts, and whether the session only plans and
//! what is to do.

use piecrust_client::parts;
use piecrust_core::Session;

use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{El, Kit, Tx, label, quiet, row};
use crate::shared::{Port, Request};

pub(super) fn line<S: 'static, P: 'static>(
    session: &Session,
    k: &Kit,
    port: Port<S, P>,
) -> Option<El> {
    let proposed = parts::proposal(session).map(|_| {
        let words = parts::PROPOSED.to_owned();
        let ask = port.ask;
        quiet(k, k.bg.default, words.clone(), words).on_press(move |state: &mut S, tx: &mut Tx| {
            ask(state, Request::Open("parts"), tx);
        })
    });
    let aim = session.aim().map(|aim| label(aim, theme::NOTE, k.fg.muted));
    (proposed.is_some() || aim.is_some()).then(|| {
        row()
            .key("aim")
            .w_full()
            .px(S4)
            .pb(S1)
            .gap(S2)
            .center_y()
            .children(proposed)
            .children(aim)
    })
}
