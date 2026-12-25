//! The servers that run in the sandbox, and the way of one of them into the user's own browser.

use piecrust_client::{Ask, Found, MAX_SERVERS, Server, Servers};
use piecrust_core::{Source, Text};

use crate::shared::kit::theme::{self, S1, S2, S4, S5};
use crate::shared::kit::{El, Kit, ScrollSpec, Tx, boxed, button, col, paragraph, row, tag};
use crate::shared::panel::{Top, panel};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "브라우저";
const BODY: &str = "browser body";

#[derive(Default)]
pub(crate) struct Page {
    /// The port that the user said yes to in this window, until the answer comes.
    pub(crate) asked: Option<u16>,
    /// Why the last try failed.
    pub(crate) why: Option<Text>,
}

impl Page {
    /// Returns the address if the user asked for it here: an answer of its own opens nothing.
    pub(crate) fn arrived(&mut self, found: Found) -> Option<String> {
        match found {
            Found::Offered(port, offered) => {
                let asked = self.asked.take_if(|asked| *asked == port).is_some();
                match offered {
                    Ok(address) => return asked.then_some(address),
                    Err(why) => self.why = Some(why),
                }
            }
            Found::Withdrawn(_, withdrawn) => self.why = withdrawn.err(),
            _ => {}
        }
        None
    }
}

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus(BODY, tx.by_keys());
}

pub(crate) fn view<S: 'static>(
    servers: &Servers,
    page: &Page,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
) -> El {
    let top = Top {
        name: NAME,
        summary: None,
        // That a server runs is the word of code in the sandbox.
        source: Some(Source::Inside),
        covers,
    };
    let note = |words: &str| paragraph(words, theme::NOTE, k.fg.muted);
    let why = page.why.as_ref();
    // Above the list: no scrolling takes it out of sight.
    let why = why.map(|why| {
        let words = paragraph(why.as_str(), theme::NOTE, k.fg.warning);
        col().w_full().px(S4).mt(S1).child(words)
    });
    let list = servers.list();
    let none = list.is_empty().then(|| {
        note("샌드박스 안에서 도는 서버가 없습니다. 에이전트에게 개발 서버를 켜 달라고 하세요.")
    });
    let full = list.len() >= MAX_SERVERS;
    let full = full.then(|| note(&format!("{MAX_SERVERS}개까지만 보입니다")));
    let body = col()
        .key(BODY)
        .role("group")
        .label("도는 서버")
        .focusable(true)
        .no_focus_ring()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(S4)
        .py(S4)
        .gap(S5)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .children(none)
        .children(list.iter().map(|server| one(server, k, port)))
        .children(servers.hint().map(note))
        .children(full);
    // Around the body itself, its scroll and edge fade would cut the ring.
    let framed = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // Clear of the words about the source.
        .mt(S1)
        // As round as the sheet that clips it.
        .radius(k.radius.lg)
        .focus_ring_for(BODY, theme::RING, -theme::RING, k.fg.accent)
        .child(body);
    panel(top, k, port.ask, None).children(why).child(framed)
}

fn one<S: 'static>(server: &Server, k: &Kit, port: Port<S, Page>) -> El {
    let number = server.port;
    let name = format!("localhost:{number}");
    let state = if server.running {
        "돌고 있습니다"
    } else {
        "멈췄습니다"
    };
    let head = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(tag(name.clone(), theme::UI_STRONG, k.fg.neutral))
        .child(tag(state, theme::SMALL, k.fg.muted));
    let address = server.address.as_deref().map(|address| {
        let address = Text::new(address);
        let words = paragraph(address.as_str(), theme::CODE, k.fg.neutral);
        boxed(k, col().child(words))
    });
    let open = server.running.then(|| {
        button("내 브라우저에서 열기", k)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                (port.ask)(state, Request::Browse(number), tx);
            })
            .build(k)
    });
    let withdraw = server.address.is_some().then(|| {
        button("그만 내주기", k)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                (port.ask)(state, Request::Look(Ask::Withdraw(number)), tx);
            })
            .build(k)
    });
    let buttons = row()
        .w_full()
        .flex_wrap()
        .gap(S2)
        .mt(S1)
        .children(open)
        .children(withdraw);
    col()
        .key(name.clone())
        .role("group")
        .label(name)
        .w_full()
        .gap(S1)
        .child(head)
        .children(address)
        .child(buttons)
}
