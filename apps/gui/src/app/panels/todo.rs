use super::{Panel, Side};
use crate::app::App;
use crate::pages::todo;
use crate::shared::kit::{LIST_CHECKS, col};

pub(super) const PANEL: Panel = Panel {
    id: "todo",
    side: Side::Right,
    name: todo::NAME,
    icon: &LIST_CHECKS,
    key: ("L", true),
    width: (240.0, 320.0, 640.0),
    sign: None,
    // All of it comes with the session.
    read: |_| {},
    focus: |_, tx| todo::focus(tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = todo::view(app.chat.session(), app.chat.attached, k, App::ask, covers);
        col().key("todo").min_h(0.0).w(place.width).child(page)
    },
};
