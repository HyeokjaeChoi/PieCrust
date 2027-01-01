use super::{Panel, Side};
use crate::app::App;
use crate::pages::terminal;
pub(super) use crate::pages::terminal::Page;
use crate::shared::Port;
use crate::shared::kit::theme::{BAR, CELL, S2};
use crate::shared::kit::{Ime, TERMINAL, Tx, col};

pub(super) const PANEL: Panel = Panel {
    id: "terminal",
    side: Side::Bottom,
    often: true,
    name: terminal::NAME,
    icon: &TERMINAL,
    key: ("T", true),
    // At least its bar, which may take two rows, and three rows of the shell.
    width: (2.0 * BAR + 3.0 * CELL.1 + 2.0 * S2, 300.0, 1200.0),
    sign: None,
    // It asks once it knows how much of it fits, with a turn of the window.
    read: |_| {},
    focus: |_, tx| terminal::focus(tx),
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

/// Sends what the terminal asks for, and tells it whether it is in sight. Returns whether the
/// sheet went because the conversation needs its room. One that has just opened goes before it is
/// drawn.
pub(super) fn tick(app: &mut App, tx: &mut Tx) -> bool {
    app.layout.taken.set(app.taken());
    let goes = app.layout.shows(&PANEL) && !app.layout.fits(&PANEL);
    if goes {
        app.slide(&PANEL, false, tx);
        app.chat.say(if app.beside.terminal.focused {
            // The input sends what is typed to the model.
            tx.blur();
            app.strays = true;
            "터미널을 둘 자리가 없어 닫았습니다. 이어서 친 키는 버립니다. 창을 높이세요"
        } else {
            "터미널을 열 자리가 없습니다. 창을 높이세요"
        });
    }
    let in_sight = app.layout.shows(&PANEL);
    if in_sight && !covered(app) && app.beside.terminal.ending {
        app.beside
            .terminal
            .held
            .turn(tx, |app: &mut App| Some(&mut app.beside.terminal.held));
    }
    for ask in app.beside.terminal.asks(in_sight) {
        app.look(ask);
    }
    goes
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
