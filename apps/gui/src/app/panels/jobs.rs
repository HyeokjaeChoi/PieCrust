use piecrust_client::Ask;
use piecrust_client::jobs::{Inside, State};
use piecrust_core::Turn;

use super::{Panel, Side};
use crate::app::App;
use crate::pages::jobs;
pub(super) use crate::pages::jobs::Page;
use crate::shared::Port;
use crate::shared::kit::{Sign, TERMINAL, col};

pub(super) const PANEL: Panel = Panel {
    id: "jobs",
    side: Side::Right,
    name: jobs::NAME,
    icon: &TERMINAL,
    key: ("J", true),
    width: (240.0, 320.0, 640.0),
    sign: Some(sign),
    read: |app| {
        app.look(Ask::Commands);
    },
    focus: jobs::focus,
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = jobs::view(&app.beside.jobs, inside(app), k, PORT, covers);
        col().key("jobs").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.jobs,
    get_mut: |app| &mut app.beside.jobs,
    ask: App::ask,
};

/// The jobs inside as the session says now. With the harness all of them have ended, whatever its
/// last note says.
fn inside(app: &App) -> Result<Inside, &'static str> {
    let session = app.chat.session();
    let mut inside = Inside::read(session.status())?;
    if session.turn() == Turn::Ended {
        for (_, job) in inside.0.iter_mut().filter(|(_, job)| job.runs()) {
            (job.state, job.since) = (State::Stopped, None);
        }
    }
    Ok(inside)
}

fn running(app: &App) -> usize {
    inside(app).map_or(0, |inside| inside.running()) + app.beside.jobs.running()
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
