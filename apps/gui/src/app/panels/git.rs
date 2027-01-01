use piecrust_client::Ask;

use super::{Panel, Side};
use crate::app::App;
pub(super) use crate::pages::git::Page;
use crate::pages::{git, pull};
use crate::shared::Port;
use crate::shared::kit::{BRANCH, Tx, col};
use crate::shared::sight::Sight;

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
        let session = app.chat.session();
        let page = match app.beside.pull.as_ref().filter(|page| page.shown) {
            Some(page) => {
                let laid = |app: &mut App, rect| {
                    if let Some(page) = &mut app.beside.pull {
                        page.laid(rect);
                    }
                };
                pull::view(page, session, k, PULL, covers, laid)
            }
            None => {
                let written = piecrust_client::pull::written(session).is_some();
                git::view(&app.beside.git, written, k, PORT, covers)
            }
        };
        col().key("git").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.git,
    get_mut: |app| &mut app.beside.git,
    ask: App::ask,
};

/// Only while there is a page: the panel draws it only then, and its buttons are gone with it.
const PULL: Port<App, pull::Page> = Port {
    get: |app| app.beside.pull.as_ref().unwrap_or(&app.beside.no_pull),
    get_mut: |app| app.beside.pull.as_mut().unwrap_or(&mut app.beside.no_pull),
    ask: App::ask,
};

impl App {
    /// Runs with every turn of the window: the page of a pull request reads its CI again only
    /// while it can be seen, and its button waits until all was seen.
    pub(super) fn tick_pull(&mut self, now: f64, tx: &mut Tx) -> bool {
        fn sight(app: &mut App) -> Option<&mut Sight> {
            app.beside.pull.as_mut().map(|page| &mut page.sight)
        }
        let over = self.approval.is_open() || self.dialog.is_some() || self.menu.is_open();
        let covered = over || self.panel_covered();
        let shows = self.layout.shows(&PANEL) && !covered && tx.window_visible();
        let Some(page) = &mut self.beside.pull else {
            return false;
        };
        let (again, ask) = page.tick(now, shows && page.shown, sight, tx);
        if let Some(ask) = ask {
            self.look(Ask::Pull(ask));
        }
        again
    }
}
