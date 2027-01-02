use super::{Panel, Side};
use crate::app::App;
use crate::pages::files;
pub(super) use crate::pages::files::Page;
use crate::shared::Port;
use crate::shared::kit::{FOLDERS, col};

pub(super) const PANEL: Panel = Panel {
    id: "files",
    side: Side::Right,
    often: true,
    name: files::NAME,
    icon: &FOLDERS,
    key: ("F", true),
    width: (240.0, 360.0, 1600.0),
    sign: None,
    read: |app| {
        for ask in app.beside.files.asks() {
            app.look(ask);
        }
    },
    focus: |_, tx| files::focus(tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = files::view(app, k, PORT, place.width, covers);
        col().key("files").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.files,
    get_mut: |app| &mut app.beside.files,
    ask: App::ask,
};
