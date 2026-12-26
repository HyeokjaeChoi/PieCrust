use super::{Panel, Side};
use crate::app::App;
use crate::pages::browser;
pub(super) use crate::pages::browser::Page;
use crate::shared::Port;
use crate::shared::kit::{GLOBE, Sign, col};

pub(super) const PANEL: Panel = Panel {
    id: "browser",
    side: Side::Right,
    often: true,
    name: browser::NAME,
    icon: &GLOBE,
    key: ("U", true),
    width: (440.0, 640.0, 1600.0),
    sign: Some(|app| {
        app.servers.any_runs().then(|| Sign {
            count: None,
            urgent: false,
            words: "실행 중인 서버 있음".into(),
        })
    }),
    // The list comes by itself.
    read: |_| {},
    focus: |app, tx| browser::focus(&app.servers, tx),
    view: |app, k, place| {
        let covers = place.covers.then_some(place.inset);
        let page = browser::view(&app.servers, &app.beside.browser, k, PORT, covers);
        col().key("browser").min_h(0.0).w(place.width).child(page)
    },
};

const PORT: Port<App, Page> = Port {
    get: |app| &app.beside.browser,
    get_mut: |app| &mut app.beside.browser,
    ask: App::ask,
};
