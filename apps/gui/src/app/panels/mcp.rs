use piecrust_client::Ask;

use super::{Panel, Side};
use crate::app::App;
use crate::pages::mcp;
pub(super) use crate::pages::mcp::Page;
use crate::shared::Port;
use crate::shared::kit::{PLUG, col};

pub(super) const PANEL: Panel = Panel {
    id: "mcp",
    side: Side::Right,
    often: false,
    name: mcp::NAME,
    icon: &PLUG,
    key: ("K", true),
    width: (240.0, 360.0, 640.0),
    sign: None,
    read: |app| {
        app.look(Ask::Mcp);
    },
    focus: |_, tx| mcp::focus(tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let status = app.chat.session().status();
        let page = mcp::view(&app.beside.mcp, status, k, PORT, covers);
        col().key("mcp").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.mcp,
    get_mut: |app| &mut app.beside.mcp,
    ask: App::ask,
};
