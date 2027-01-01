use piecrust_client::aside::AsideAsk;
use piecrust_client::{Ask, Found, beside};

use super::{Panel, Side};
use crate::app::App;
use crate::pages::aside;
pub(super) use crate::pages::aside::Page;
use crate::shared::Port;
use crate::shared::kit::{ASIDE, Tx, col};

pub(super) const PANEL: Panel = Panel {
    id: "btw",
    side: Side::Right,
    often: false,
    name: aside::NAME,
    icon: &ASIDE,
    key: ("Y", true),
    width: (240.0, 320.0, 640.0),
    sign: None,
    read: |app| {
        app.look(Ask::Aside(AsideAsk::Look));
    },
    focus: |_, tx| aside::focus(tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = aside::view(&app.beside.aside, k, PORT, covers);
        col().key("btw").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.aside,
    get_mut: |app| &mut app.beside.aside,
    ask: App::ask,
};

impl App {
    /// `/btw words`, sent with Enter: that press is the user's own.
    pub(in crate::app) fn ask_aside(&mut self, words: &str, tx: &mut Tx) {
        self.chat.taken();
        self.open(PANEL.id, tx);
        if let Some(request) = self.beside.aside.put(words) {
            self.ask(request, tx);
        }
        aside::write(tx);
    }

    /// An answer about the side questions.
    pub(in crate::app) fn aside_arrived(&mut self, ask: &Ask, found: &Found) {
        let (next, answered) = self.beside.aside.arrived(ask, found);
        if let Some(next) = next {
            self.look(next);
        }
        if answered && !self.layout.shows(&PANEL) {
            self.chat.report(beside::ANSWERED);
        }
    }
}
