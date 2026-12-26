use piecrust_client::Ask;

use super::{Panel, Side};
use crate::app::App;
use crate::pages::environment;
pub(super) use crate::pages::environment::Page;
use crate::shared::Port;
use crate::shared::kit::{BOX, col};

pub(super) const PANEL: Panel = Panel {
    id: "environment",
    side: Side::Right,
    often: false,
    name: environment::NAME,
    icon: &BOX,
    key: ("G", true),
    width: (240.0, 320.0, 640.0),
    sign: None,
    read: |app| {
        app.look(Ask::Environment);
    },
    focus: |_, tx| environment::focus(tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let chosen = app.chat.session().status().model.as_ref();
        let chosen = chosen.map(|model| &model.id);
        let page = environment::view(&app.beside.environment, chosen, k, PORT, covers);
        col()
            .key("environment")
            .min_h(0.0)
            .w(place.width)
            .child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.environment,
    get_mut: |app| &mut app.beside.environment,
    ask: App::ask,
};
