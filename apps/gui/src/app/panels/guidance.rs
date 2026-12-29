//! The panel of what the model is told beside the conversation: the instruction files, on its
//! second tab the notes that the user keeps, and on its third their hooks.

use piecrust_client::memory::{DELETED_SESSION, Remember};
use piecrust_client::plugins::Manage;
use piecrust_client::{Ask, SessionId};

use super::{Panel, Side};
use crate::app::App;
pub(super) use crate::pages::guidance::Page;
use crate::pages::guidance::{self, Tab};
use crate::pages::{memory, plugins};
use crate::shared::kit::{BOOK, Tx, col};
use crate::shared::sight::Sight;
use crate::shared::{Port, Request};

pub(super) const PANEL: Panel = Panel {
    id: "instructions",
    side: Side::Right,
    often: false,
    name: guidance::NAME,
    icon: &BOOK,
    key: ("I", true),
    width: (240.0, 360.0, 800.0),
    sign: None,
    read: |app| {
        app.look(Ask::Instructions);
        if let Some(ask) = asks(app.beside.guidance.tab) {
            app.look(ask);
        }
    },
    focus: |_, tx| guidance::focus(tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let port: Port<App, memory::Page> = Port {
            get: |app| &app.beside.memory,
            get_mut: |app| &mut app.beside.memory,
            ask: App::ask,
        };
        let guidance = &app.beside.guidance;
        let other = match guidance.tab {
            Tab::Instructions => None,
            Tab::Notes => {
                let title = |id: &SessionId| {
                    let title = app.sessions.title(id.as_str());
                    let title = title.as_deref().map(|title| match title {
                        "" => "제목 없는 세션",
                        title => title,
                    });
                    let listed = app.sessions.listed();
                    listed.then(|| title.unwrap_or(DELETED_SESSION).to_owned())
                };
                let session = app.chat.session();
                Some(memory::view(&app.beside.memory, session, title, k, port))
            }
            Tab::Hooks => {
                let port: Port<App, plugins::Page> = Port {
                    get: |app| &app.beside.plugins,
                    get_mut: |app| &mut app.beside.plugins,
                    ask: App::ask,
                };
                let session = app.chat.session();
                Some(plugins::view(&app.beside.plugins, session, k, port))
            }
        };
        let problem = match guidance.tab {
            Tab::Hooks => plugins::problem(&app.beside.plugins, k),
            Tab::Instructions | Tab::Notes => None,
        };
        let tabs = col()
            .w_full()
            .child(guidance::tabs(guidance.tab, k, pick))
            .children(problem);
        let laid = |app: &mut App, rect| {
            app.guidance_body = rect;
            app.beside.memory.body_at(rect);
        };
        let calls = guidance::Calls {
            ask: App::ask,
            flip: |app: &mut App| app.beside.guidance.flip(),
            laid,
        };
        let page = guidance::view(guidance, k, covers, tabs, other, calls);
        col()
            .key("instructions")
            .min_h(0.0)
            .w(place.width)
            .child(page)
    },
};

/// What a tab asks for when it comes into sight, besides the instructions of the panel.
fn asks(tab: Tab) -> Option<Ask> {
    match tab {
        Tab::Instructions => None,
        Tab::Notes => Some(Ask::Memory(Remember::List)),
        Tab::Hooks => Some(Ask::Plugins(Manage::List)),
    }
}

fn pick(app: &mut App, tab: Tab, tx: &mut Tx) {
    app.beside.guidance.tab = tab;
    if let Some(ask) = asks(tab) {
        app.ask(Request::Look(ask), tx);
    }
    // A kept note names its session.
    if tab == Tab::Notes {
        app.ask(Request::List, tx);
    }
}

impl App {
    /// Opens the panel on the notes. With `toggles`, it closes if they are in sight already.
    pub(in crate::app) fn memory(&mut self, toggles: bool, tx: &mut Tx) {
        let shows = self.layout.shows(&PANEL);
        if toggles && shows && self.beside.guidance.tab == Tab::Notes {
            self.toggle(&PANEL, tx);
            return;
        }
        self.beside.guidance.tab = Tab::Notes;
        if shows {
            (PANEL.read)(self);
            (PANEL.focus)(self, tx);
        } else {
            self.toggle(&PANEL, tx);
        }
        self.ask(Request::List, tx);
    }

    /// Runs with every turn of the window: the buttons of the notes wait after the list moved.
    pub(super) fn tick_memory(&mut self, now: f64, tx: &mut Tx) -> bool {
        fn sight(app: &mut App) -> &mut Sight {
            &mut app.beside.memory.sight
        }
        let built = self.layout.shows(&PANEL) && self.beside.guidance.tab == Tab::Notes;
        let over = self.approval.is_open() || self.dialog.is_some();
        let covered = over || self.panel_covered();
        let session = self.chat.session();
        let memory = &mut self.beside.memory;
        memory.tick(now, built, covered, session, sight, tx)
    }

    /// Runs with every turn of the window: the yes to a plugin waits for its end to be in sight.
    pub(super) fn tick_plugins(&mut self, now: f64, tx: &mut Tx) -> bool {
        let built = self.layout.shows(&PANEL) && self.beside.guidance.tab == Tab::Hooks;
        let over = self.approval.is_open() || self.dialog.is_some() || self.menu.is_open();
        let covered = over || self.panel_covered();
        let body = self.guidance_body;
        self.beside.plugins.tick(now, built, covered, body, tx)
    }
}
