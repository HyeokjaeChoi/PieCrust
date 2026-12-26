use super::{Panel, Side};
use crate::app::App;
use crate::pages::todo;
pub(super) use crate::pages::todo::Page;
use crate::shared::Port;
use crate::shared::kit::{LIST_CHECKS, col};

pub(super) const PANEL: Panel = Panel {
    id: "todo",
    side: Side::Right,
    often: false,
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
        let session = app.chat.session();
        let page = todo::view(
            &app.beside.todo,
            session,
            app.chat.attached,
            k,
            PORT,
            covers,
        );
        col().key("todo").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.todo,
    get_mut: |app| &mut app.beside.todo,
    ask: App::ask,
};
