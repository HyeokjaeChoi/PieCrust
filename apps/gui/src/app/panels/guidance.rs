//! The panel of what the model is told beside the conversation: the instruction files, and on its
//! second tab the notes that the user keeps.

use piecrust_client::memory::{DELETED_SESSION, Remember};
use piecrust_client::{Ask, SessionId};

use super::{Panel, Side};
use crate::app::App;
use crate::pages::guidance;
pub(super) use crate::pages::guidance::Page;
use crate::pages::memory;
use crate::shared::kit::{BOOK, Tx, col};
use crate::shared::sight::Sight;
use crate::shared::{Port, Request};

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
        if app.beside.memory.shown {
            app.look(Ask::Memory(Remember::List));
        }
    },
    focus: guidance::focus,
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let port: Port<App, memory::Page> = Port {
            get: |app| &app.beside.memory,
            get_mut: |app| &mut app.beside.memory,
            ask: App::ask,
        };
        let shown = app.beside.memory.shown;
        let notes = shown.then(|| {
            let title = |id: &SessionId| {
                let title = app.sessions.title(id.as_str());
                let title = title.map(|title| match title {
                    "" => "제목 없는 세션",
                    title => title,
                });
                let listed = app.sessions.listed();
                listed.then(|| title.unwrap_or(DELETED_SESSION).to_owned())
            };
            memory::view(&app.beside.memory, app.chat.session(), title, k, port)
        });
        let tabs = memory::tabs(shown, k, port);
        let guidance = &app.beside.guidance;
        let laid = |app: &mut App, rect| app.beside.memory.body_at(rect);
        let page = guidance::view(guidance, k, App::ask, covers, tabs, notes, laid);
        col()
            .key("instructions")
            .min_h(0.0)
            .w(place.width)
            .child(page)
    },
};

impl App {
    /// Opens the panel on the notes. With `toggles`, it closes if they are in sight already.
    pub(in crate::app) fn memory(&mut self, toggles: bool, tx: &mut Tx) {
        let shows = self.layout.shows(&PANEL);
        if toggles && shows && self.beside.memory.shown {
            self.toggle(&PANEL, tx);
            return;
        }
        self.beside.memory.shown = true;
        if shows {
            (PANEL.read)(self);
            (PANEL.focus)(tx);
        } else {
            self.toggle(&PANEL, tx);
        }
        self.ask(Request::List, tx);
    }

    /// `PgUp` and `PgDn` page the notes while the keyboard is in them, not the conversation.
    /// Returns whether it was.
    pub(in crate::app) fn page_notes(&self, pages: i32, tx: &mut Tx) -> bool {
        let within = self.beside.memory.shown && tx.focus_within(guidance::BODY);
        if within {
            tx.scroll_page(guidance::BODY, pages);
        }
        within
    }

    /// Runs with every turn of the window: the buttons of the notes wait after the list moved.
    pub(super) fn tick_memory(&mut self, now: f64, tx: &mut Tx) -> bool {
        fn sight(app: &mut App) -> &mut Sight {
            &mut app.beside.memory.sight
        }
        let built = self.layout.shows(&PANEL) && self.beside.memory.shown;
        let over = self.approval.is_open() || self.dialog.is_some();
        let covered = over || self.layout.hides_right();
        let session = self.chat.session();
        let memory = &mut self.beside.memory;
        memory.tick(now, built, covered, session, sight, tx)
    }
}
