use super::{Panel, Side};
use crate::app::{App, ui};
use crate::pages::sessions;
use crate::shared::kit::{SIDEBAR, Sign};

pub(super) const PANEL: Panel = Panel {
    id: "sessions",
    side: Side::Left,
    often: true,
    name: "세션",
    icon: &SIDEBAR,
    key: ("B", false),
    width: (208.0, 272.0, 400.0),
    sign: Some(|app| {
        let waiting = app.sessions.waiting();
        (waiting > 0).then(|| Sign {
            count: Some(waiting),
            urgent: true,
            words: format!("승인 대기 {waiting}"),
        })
    }),
    read: App::list,
    focus: |app, tx| {
        // A page of its own takes the place of the conversation.
        if app.layout.narrow() {
            sessions::focus(tx);
        } else {
            // Its first stop, named: a step to it would leave the conversation elsewhere than
            // where it was read, as the column beside it changes in the same change.
            tx.focus("icon of sessions", tx.by_keys());
        }
    },
    view: ui::list,
};
