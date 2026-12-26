use piecrust_client::Ask;

use super::{Panel, Side};
use crate::app::App;
use crate::pages::jobs;
pub(super) use crate::pages::jobs::Page;
use crate::shared::Port;
use crate::shared::kit::{SQUARE_PLAY, Sign, col};

pub(super) const PANEL: Panel = Panel {
    id: "jobs",
    side: Side::Right,
    often: true,
    name: jobs::NAME,
    icon: &SQUARE_PLAY,
    key: ("J", true),
    width: (240.0, 320.0, 640.0),
    sign: Some(sign),
    read: |app| {
        app.look(Ask::Commands);
    },
    focus: |_, tx| jobs::focus(tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = jobs::view(
            &app.beside.jobs,
            app.chat.session(),
            app.chat.attached,
            k,
            PORT,
            covers,
        );
        col().key("jobs").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.jobs,
    get_mut: |app| &mut app.beside.jobs,
    ask: App::ask,
};

fn running(app: &App) -> usize {
    app.beside.jobs.running(app.chat.session())
}

fn sign(app: &App) -> Option<Sign> {
    let count = running(app);
    (count > 0).then(|| Sign {
        count: Some(count),
        urgent: false,
        words: format!("실행 중 {count}"),
    })
}

/// Whether a run time is in sight that goes on.
pub(super) fn counts(app: &App) -> bool {
    app.layout.shows(&PANEL) && running(app) > 0
}
