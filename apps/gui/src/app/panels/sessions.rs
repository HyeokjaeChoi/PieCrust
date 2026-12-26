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
    focus: |_, tx| sessions::focus(tx),
    view: ui::list,
};
