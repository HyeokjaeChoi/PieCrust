use super::{Panel, Side};
use crate::app::App;
use crate::pages::cost;
pub(super) use crate::pages::cost::Page;
use crate::shared::Port;
use crate::shared::kit::{COINS, Sign, col};

pub(super) const PANEL: Panel = Panel {
    id: "cost",
    side: Side::Right,
    often: false,
    name: cost::NAME,
    icon: &COINS,
    key: ("E", true),
    width: (240.0, 320.0, 640.0),
    sign: Some(sign),
    // All of it comes with the session.
    read: |_| {},
    focus: |_, tx| cost::focus(tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let counted = app.chat.session().cost();
        let page = cost::view(&app.beside.cost, counted, k, PORT, covers);
        col().key("cost").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.cost,
    get_mut: |app| &mut app.beside.cost,
    ask: App::ask,
};

fn sign(app: &App) -> Option<Sign> {
    app.chat.session().cost().problem().map(|_| Sign {
        count: None,
        urgent: true,
        words: "확인 필요".into(),
    })
}
