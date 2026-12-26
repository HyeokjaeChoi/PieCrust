//! The servers that run in the sandbox, and the way of one of them into the user's own browser.

use piecrust_client::{Ask, Found, MAX_SERVERS, Server, Servers};
use piecrust_core::{Source, Text};

use crate::shared::kit::theme::{self, S1, S2, S4, S5};
use crate::shared::kit::{El, Kit, Tx, boxed, button, col, paragraph, row, tag};
use crate::shared::panel::{self, Top, panel};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "브라우저";

#[derive(Default)]
pub(crate) struct Page {
    /// The port that the user said yes to in this window, until the answer comes.
    pub(crate) asked: Option<u16>,
    /// Which server the last try was for, and why it failed.
    pub(crate) why: Option<(u16, Text)>,
}

impl Page {
    /// Returns the address if the user asked for it here: an answer of its own opens nothing.
    pub(crate) fn arrived(&mut self, found: Found) -> Option<(u16, String)> {
        match found {
            Found::Offered(port, offered) => {
                let asked = self.asked.take_if(|asked| *asked == port).is_some();
                match offered {
                    Ok(address) => return asked.then_some((port, address)),
                    Err(why) => self.why = Some((port, why)),
                }
            }
            Found::Withdrawn(port, withdrawn) => {
                self.why = withdrawn.err().map(|why| (port, why));
            }
            _ => {}
        }
        None
    }
}

const SERVERS: &str = "servers";

/// To the first button of a server, if one has a button.
pub(crate) fn focus(servers: &Servers, tx: &mut Tx) {
    let mut list = servers.list().iter();
    let any = list.any(|server| server.running || server.address.is_some());
    panel::focus(any.then_some(SERVERS), tx);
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
    let list = servers.list();
    // At the row of its server, and above the list if that server has gone from it.
    let warned = |(port, why): &(u16, Text)| {
        let words = format!("localhost:{port}: {}", why.as_str());
        paragraph(words, theme::NOTE, k.fg.warning)
    };
    let of = |port: u16| page.why.as_ref().filter(|why| why.0 == port);
    let gone = page.why.as_ref();
    let gone = gone.filter(|why| list.iter().all(|server| server.port != why.0));
    let why = gone.map(|why| col().w_full().px(S4).mt(S1).child(warned(why)));
    let none = list.is_empty().then(|| {
        note(
            "샌드박스 안에서 실행 중인 서버가 없습니다. 에이전트에게 개발 서버를 켜 달라고 하세요.",
        )
    });
    let full = list.len() >= MAX_SERVERS;
    let full = full.then(|| note(&format!("{MAX_SERVERS}개까지만 보입니다")));
    let content = col()
        .px(S4)
        .py(S4)
        .gap(S5)
        .children(none)
        .child(
            col()
                .key(SERVERS)
                .w_full()
                .gap(S5)
                .children(list.iter().map(|server| {
                    let why = of(server.port).map(warned);
                    one(server, k, port).children(why)
                })),
        )
        .children(servers.hint().map(note))
        .children(full);
    panel(top, k, port.ask, None)
        .children(why)
        .child(panel::body(k, "실행 중인 서버", content))
}

fn one<S: 'static>(server: &Server, k: &Kit, port: Port<S, Page>) -> El {
    let number = server.port;
    let name = format!("localhost:{number}");
    let state = if server.running {
        "실행 중"
    } else {
        "멈춤"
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
        button("공유 중지", k)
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
