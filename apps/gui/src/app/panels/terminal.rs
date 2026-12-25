use super::{Panel, Side};
use crate::app::App;
use crate::pages::terminal;
pub(super) use crate::pages::terminal::Page;
use crate::shared::Port;
use crate::shared::kit::{Ime, TERMINAL, col};

pub(super) const PANEL: Panel = Panel {
    id: "terminal",
    side: Side::Bottom,
    name: terminal::NAME,
    icon: &TERMINAL,
    key: ("T", true),
    width: (160.0, 300.0, 1200.0),
    sign: None,
    // It asks once it knows how much of it fits, with a turn of the window.
    read: |_| {},
    focus: terminal::focus,
    view: |app, k, place| {
        let page = terminal::view(&app.beside.terminal, k, PORT, covered);
        let column = col().key("terminal").grow(1.0).min_h(0.0);
        column.w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.terminal,
    get_mut: |app| &mut app.beside.terminal,
    ask: App::ask,
};

/// A card or a dialog lies over the window.
fn covered(app: &App) -> bool {
    app.approval.is_open() || app.dialog.is_some()
}

/// Sends what the terminal asks for, and tells it whether it is in sight.
pub(super) fn tick(app: &mut App) {
    let in_sight = app.layout.shows(&PANEL);
    for ask in app.beside.terminal.asks(in_sight) {
        app.look(ask);
    }
}

/// What the input method composes, unless it is not for the shell.
pub(super) fn ime(app: &mut App, event: &Ime) -> bool {
    !covered(app) && app.beside.terminal.ime(event)
}

/// What is pasted while no field has the keyboard.
pub(super) fn paste(app: &mut App, pasted: &str) {
    if !covered(app) {
        app.beside.terminal.paste(pasted);
    }
}
