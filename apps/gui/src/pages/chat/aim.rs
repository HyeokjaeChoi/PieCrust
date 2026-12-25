//! One quiet line above the composer: whether the session only plans and what is to do.

use piecrust_core::Session;

use crate::shared::kit::theme::{self, S1, S4};
use crate::shared::kit::{El, Kit, label, row};

pub(super) fn line(session: &Session, k: &Kit) -> Option<El> {
    let aim = session.aim()?;
    Some(
        row()
            .key("aim")
            .w_full()
            .px(S4)
            .pb(S1)
            .child(label(aim, theme::NOTE, k.fg.muted)),
    )
}
