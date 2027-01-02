//! The panel of the parts of a team (ADR 0025), and what the app does for them while it is closed.

use piecrust_client::parts::{AGAIN, proposal, running};
use piecrust_client::{Ask, Command, State};

use super::{Panel, Side};
use crate::app::App;
use crate::pages::parts;
pub(super) use crate::pages::parts::Page;
use crate::shared::kit::{FORK, Tx, col};
use crate::shared::sight::Sight;
use crate::shared::{Port, panel};

pub(super) const PANEL: Panel = Panel {
    id: "parts",
    side: Side::Right,
    often: false,
    name: parts::NAME,
    icon: &FORK,
    key: ("P", true),
    width: (240.0, 360.0, 800.0),
    sign: None,
    read: App::read_parts,
    focus: |_, tx| panel::focus(None, tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let session = app.chat.session();
        let entries = app.sessions.entries();
        let lead = app.desk.id().unwrap_or_default();
        let page = &app.beside.parts;
        let page = parts::view(page, session, entries, lead, k, PORT, covers);
        col().key("parts").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.parts,
    get_mut: |app| &mut app.beside.parts,
    ask: App::ask,
};

impl App {
    /// Asks what a start means now, and for the list that has the parts.
    pub(in crate::app) fn read_parts(&mut self) {
        if let Some(proposal) = proposal(self.chat.session()) {
            self.beside.parts.asks(&proposal);
            self.look(Ask::Parts(proposal));
        }
        // A link that is gone has no list, and the page says it otherwise.
        self.desk.send(Command::ListSessions).ok();
    }

    /// Runs with every turn of the window: the list is read while a part runs, and the button
    /// waits until the texts were on the screen.
    pub(super) fn tick_parts(&mut self, now: f64, tx: &mut Tx) -> bool {
        fn sight(app: &mut App) -> Option<&mut Sight> {
            Some(&mut app.beside.parts.sight)
        }
        let lead = self.desk.id().unwrap_or_default();
        let runs = self.desk.state() == State::Attached
            && running(self.sessions.entries(), lead).next().is_some();
        if runs {
            let again = AGAIN.as_secs_f64();
            let mut due = *self.parts_due.get_or_insert(now + again);
            if now >= due {
                self.desk.send(Command::ListSessions).ok();
                due = now + again;
                self.parts_due = Some(due);
            }
            tx.wake_at(due);
        } else {
            self.parts_due = None;
        }
        let built = self.layout.shows(&PANEL);
        let over = self.approval.is_open() || self.dialog.is_some() || self.menu.is_open();
        let covered = over || self.panel_covered();
        let session = self.chat.session();
        let page = &mut self.beside.parts;
        let copied = page.copied.tick(now);
        page.tick(now, built, covered, session, sight, tx) || copied
    }
}
