use piecrust_client::Ask;
use piecrust_client::review::Review;

use super::{Panel, Side};
use crate::app::App;
use crate::pages::diff::{self, Diff};
use crate::shared::Port;
use crate::shared::kit::{FILE_DIFF, Sign, col};

pub(super) const PANEL: Panel = Panel {
    id: "changes",
    side: Side::Right,
    often: true,
    name: diff::NAME,
    icon: &FILE_DIFF,
    key: ("D", true),
    width: (440.0, 640.0, 1600.0),
    sign: Some(|app| {
        let files = app.beside.changes.files();
        (files > 0).then(|| Sign {
            count: Some(files),
            urgent: false,
            words: format!("파일 {files}개"),
        })
    }),
    // What is known stays on the page until the answer comes.
    read: |app| {
        if app.look(Ask::Changes) {
            app.beside.changes.asked();
            // The icon needs only the count of files.
            if app.layout.shows(&PANEL) {
                app.look(Ask::Review(Review::Discarded));
            }
        }
    },
    focus: |app, tx| diff::focus(&app.beside.changes, tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = diff::view(app, k, PORT, place.width, covers);
        col().key("changes").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Diff> = Port {
    get: |app| &app.beside.changes,
    get_mut: |app| &mut app.beside.changes,
    ask: App::ask,
};
