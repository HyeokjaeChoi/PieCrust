use piecrust_core::goal::Goal;

use super::{Panel, Side};
use crate::app::App;
use crate::pages::goal;
pub(super) use crate::pages::goal::Page;
use crate::shared::Port;
use crate::shared::kit::{TARGET, Tx, col};

pub(super) const PANEL: Panel = Panel {
    id: "goal",
    side: Side::Right,
    often: false,
    name: goal::NAME,
    icon: &TARGET,
    key: ("O", true),
    width: (240.0, 320.0, 640.0),
    sign: None,
    // All of it comes with the session.
    read: |_| {},
    focus: |app, tx| goal::focus(&app.beside.goal, app.chat.session(), tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = goal::view(&app.beside.goal, app.chat.session(), k, PORT, covers);
        col().key("goal").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.goal,
    get_mut: |app| &mut app.beside.goal,
    ask: App::ask,
};

impl App {
    /// The keyboard goes to the form, if there is one.
    pub(in crate::app) fn write_goal(&self, tx: &mut Tx) {
        goal::write(&self.beside.goal, self.chat.session(), tx);
    }

    /// `/goal words`. They fill the form and start nothing.
    pub(in crate::app) fn goal_words(&mut self, words: &str, tx: &mut Tx) {
        let session = self.chat.session();
        let there = session.goal().is_some();
        let why = if session.plans() {
            Some(goal::PLANNING)
        } else {
            let goes = session.goal().is_some_and(Goal::goes);
            goes.then_some(goal::GOES)
        };
        // Without a form for them they stay where they were written.
        match why {
            Some(why) => self.chat.say(why),
            None => {
                self.chat.taken();
                self.beside.goal.fill(words, there);
            }
        }
        self.open(PANEL.id, tx);
        self.write_goal(tx);
    }
}
