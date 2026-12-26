use piecrust_client::Ask;

use super::{Panel, Side};
use crate::app::App;
use crate::pages::git;
pub(super) use crate::pages::git::Page;
use crate::shared::Port;
use crate::shared::kit::{BRANCH, col};

pub(super) const PANEL: Panel = Panel {
    id: "git",
    side: Side::Right,
    often: true,
    name: git::NAME,
    icon: &BRANCH,
    key: ("B", true),
    width: (240.0, 360.0, 640.0),
    sign: None,
    read: |app| {
        app.look(Ask::Git);
    },
    focus: |app, tx| git::focus(&app.beside.git, tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = git::view(&app.beside.git, k, PORT, covers);
        col().key("git").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.git,
    get_mut: |app| &mut app.beside.git,
    ask: App::ask,
};
