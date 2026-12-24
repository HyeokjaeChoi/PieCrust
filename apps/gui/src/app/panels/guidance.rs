use piecrust_client::Ask;

use super::{Panel, Side};
use crate::app::App;
use crate::pages::guidance;
pub(super) use crate::pages::guidance::Page;
use crate::shared::kit::{BOOK, col};

pub(super) const PANEL: Panel = Panel {
    id: "instructions",
    side: Side::Right,
    name: guidance::NAME,
    icon: &BOOK,
    key: ("I", true),
    width: (240.0, 360.0, 800.0),
    sign: None,
    read: |app| {
        app.look(Ask::Instructions);
    },
    focus: guidance::focus,
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = guidance::view(&app.beside.guidance, k, App::ask, covers);
        col()
            .key("instructions")
            .min_h(0.0)
            .w(place.width)
            .child(page)
    },
};
