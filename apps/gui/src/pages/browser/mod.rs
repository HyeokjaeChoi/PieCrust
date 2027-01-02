//! The browser of the panel: the tabs of the browser that the session process has, the page of
//! the one that is shown, and the servers in the sandbox with the way of one of them into the
//! user's own browser. All that a page wrote is drawn as text that cannot disguise itself.

mod chrome;
mod screen;

use std::time::Duration;

use piecrust_client::browser::{Browser, Engine, Go, Picture, Tab, ToBrowser, Watched};
use piecrust_client::memory::HOLD;
use piecrust_client::{Ask, Found, MAX_SERVERS, Server, Servers, Standing};
use piecrust_core::{FilePath, Source, Text};

use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    Align, EXTERNAL, El, KeyEvent, Kit, Tx, WARNING, Waker, col, el, icon_button, live, meanwhile,
    paragraph, path, primary, quiet, row, secondary, tag,
};
use crate::shared::panel::{self, Top, about, item, panel, said};
use crate::shared::sight::Sight;
use crate::shared::{Port, Request};

pub(crate) use screen::{copied, ime};

pub(crate) const NAME: &str = "브라우저";
/// The key of the page, which takes the keyboard.
const BODY: &str = "browser page";
/// The key of the list of the servers.
const SERVERS: &str = "servers";
/// The key of the button that looks for Chrome again.
const AGAIN: &str = "browser again";

#[derive(Default)]
pub(crate) struct Page {
    /// The port that the user said yes to in this window, until the answer comes.
    pub(crate) asked: Option<u16>,
    /// Which server the last try was for, and why it failed.
    pub(crate) why: Option<(u16, Text)>,
    /// The port that the user's own browser goes to, and what the address had behind it.
    behind: Option<(u16, String)>,
    /// The file that the user asked to see, until this window watches: the session process obeys
    /// only the window that does.
    wanted: Option<FilePath>,
    /// What the user opened last, which is tried again where there was no Chrome.
    last: Option<ToBrowser>,
    /// The browser as the session process last told of it.
    browser: Browser,
    chrome: chrome::State,
    screen: screen::Screen,
    /// The shown tab that was last brought into sight among the others.
    revealed: Option<u32>,
    /// What the window says itself, where the session process says its notices.
    pub(crate) said: Option<Text>,
    /// How long the page's question has been in sight, and whether its yes counted at the last
    /// turn.
    standing: Standing,
    pub(crate) sight: Sight,
    counts: bool,
}

impl Page {
    /// Returns the address if the user asked for it here: an answer of its own opens nothing.
    pub(crate) fn arrived(&mut self, found: Found) -> Option<(u16, String)> {
        match found {
            Found::Offered(port, offered) => {
                let asked = self.asked.take_if(|asked| *asked == port).is_some();
                match offered {
                    Ok(address) => return asked.then(|| (port, self.whole(port, &address))),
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

    /// The address that the user's own browser opens for the offered server on this port.
    pub(crate) fn whole(&mut self, port: u16, address: &str) -> String {
        match self.behind.take_if(|(to, _)| *to == port) {
            Some((_, behind)) => format!("{}{behind}", address.trim_end_matches('/')),
            None => address.to_owned(),
        }
    }

    /// The user pressed the button of this file.
    pub(crate) fn view_file(&mut self, file: FilePath) {
        self.wanted = Some(file);
        // The tab that comes for it is to be seen, also where it is the one that was shown.
        self.chrome.show_tab();
    }

    /// Another session opens: the press was for the one that is left.
    pub(crate) fn unasked(&mut self) {
        self.wanted = None;
    }

    /// Forgets all that a session has told, and keeps what is this window's own.
    pub(crate) fn forgotten(self) -> Self {
        Self {
            screen: self.screen.forgotten(),
            ..Self::default()
        }
    }

    /// Nothing is offered any more, and what is still on its way opens nothing.
    pub(crate) fn unoffered(&mut self) {
        self.asked = None;
        self.why = None;
        self.behind = None;
    }

    /// Wakes the window when a picture has been read.
    pub(crate) fn wakes(&mut self, waker: Waker) {
        self.screen.wakes(waker);
    }

    pub(crate) fn take(&mut self, browser: Browser) {
        // Another question, or the same one of another tab.
        if self.browser.asks != browser.asks || self.browser.shown != browser.shown {
            self.away();
        }
        if self.browser.shown != browser.shown {
            self.screen.forgets_copy();
        }
        self.chrome.follow(&self.browser, &browser);
        if browser.watched == Watched::Elsewhere {
            self.screen.unwatched();
        }
        self.browser = browser;
    }

    pub(crate) fn pictured(&mut self, picture: Picture) {
        self.screen.arrived(picture);
    }

    /// The link is gone: nothing that was said over it holds.
    pub(crate) fn unwatched(&mut self) {
        self.wanted = None;
        self.screen.unwatched();
    }

    /// The page's question is not in sight.
    fn away(&mut self) {
        self.standing.gone();
        self.sight.lose();
    }

    /// Runs with every turn of the window. The yes of a page's question counts as every other yes
    /// does: only after the question has been in sight. `seen` is whether nothing stands over it,
    /// and `sight` finds this page again. Returns whether its button is another way now.
    pub(crate) fn tick<S: 'static>(
        &mut self,
        now: f64,
        seen: bool,
        sight: impl Fn(&mut S) -> &mut Sight + 'static,
        tx: &mut Tx,
    ) -> bool {
        let at = Duration::try_from_secs_f64(now).unwrap_or_default();
        if self.standing.stood_still(at, HOLD) {
            self.sight.lose();
        }
        if seen && self.browser.asks.is_some() && !self.chrome.fresh() {
            if self.sight.turn(now, tx, move |state| Some(sight(state))) {
                self.standing.on_screen(at);
            }
            if let Some(opens) = self.standing.opens_at(HOLD).filter(|opens| *opens > at) {
                tx.wake_at(opens.as_secs_f64());
            }
        } else {
            self.away();
        }
        let counts = self.standing.is_meant(at, HOLD);
        std::mem::replace(&mut self.counts, counts) != counts
    }

    /// Runs before each frame and after each event. Returns what the browser is to hear.
    pub(crate) fn follow(
        &mut self,
        seen: bool,
        covered: bool,
        now: f64,
        tx: &mut Tx,
    ) -> (Vec<ToBrowser>, bool) {
        // More tabs than fit scroll: one that comes to be shown is brought into sight.
        let shown = self.browser.shown.filter(|_| seen);
        if std::mem::replace(&mut self.revealed, shown) != shown
            && let Some(id) = shown
        {
            tx.scroll_into_view(chrome::tab_key(id));
        }
        let sight = screen::Sight {
            seen,
            covered,
            elsewhere: self.browser.watched == Watched::Elsewhere,
            shown: self.browser.shown,
        };
        let (mut say, changed) = self.screen.follow(sight, now, tx);
        // A press waits for nothing that the user does not see.
        if !seen || covered {
            self.wanted = None;
        }
        // Behind the `Watch` that may have just been said.
        if self.screen.watches() && self.browser.watched == Watched::Here {
            let view = self.wanted.take().map(ToBrowser::View);
            self.last = view.clone().or(self.last.take());
            say.extend(view);
        }
        (say, changed)
    }

    /// The picture that the panel draws now, as it came. Without one there is no page to take
    /// anything from.
    fn on_screen(&self) -> Option<&[u8]> {
        let tab = self.shown_tab()?;
        let here = self.browser.watched != Watched::Elsewhere;
        let runs = !matches!(self.browser.engine, Engine::Starting | Engine::Failed(_));
        self.screen.drawn_jpeg(tab.id).filter(|_| here && runs)
    }

    /// What makes the session process look for Chrome again: it does before it opens anything. It
    /// does not where the server that is asked for does not run.
    fn again(&self, servers: &Servers) -> Option<ToBrowser> {
        let runs = |port| {
            let mut list = servers.list().iter();
            list.any(|server| server.running && server.port == port)
        };
        let last = self.last.as_ref().filter(|last| match last {
            ToBrowser::Open { address, .. } => {
                let whole = match address.contains("://") {
                    true => address.clone(),
                    false => format!("http://{address}"),
                };
                server_of(&whole).is_none_or(|(port, _)| runs(port))
            }
            _ => true,
        });
        let first = || servers.list().iter().find(|server| server.running);
        last.cloned()
            .or_else(|| first().map(|server| at(server.port)))
    }

    /// The tab whose page the panel is about: none while the user asked for a new one.
    fn shown_tab(&self) -> Option<&Tab> {
        if self.chrome.fresh() {
            return None;
        }
        let shown = self.browser.shown?;
        self.browser.tabs.iter().find(|tab| tab.id == shown)
    }
}

/// What a chord with ⌘ (Ctrl off macOS) does while the keyboard is in the panel. The app's own
/// shortcuts have had their turn. Returns whether it was for the panel.
pub(crate) fn chord<S: 'static>(
    state: &mut S,
    port: Port<S, Page>,
    letter: char,
    key: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    let tell = |state: &mut S, message, tx: &mut Tx| {
        (port.ask)(state, Request::Browser(message), tx);
    };
    let on_page = (port.get)(state).screen.is_focused();
    match letter {
        'l' => chrome::write(&mut (port.get_mut)(state).chrome, tx),
        'r' => tell(state, ToBrowser::Go(Go::Reload), tx),
        '[' => tell(state, ToBrowser::Go(Go::Back), tx),
        ']' => tell(state, ToBrowser::Go(Go::Forward), tx),
        // The system's: quit, close, hide, minimize.
        'q' | 'w' | 'h' | 'm' => return false,
        _ if on_page => screen::chord(state, port, letter, key, tx),
        _ => return false,
    }
    true
}

/// The page of a server, in a tab of its own.
fn at(port: u16) -> ToBrowser {
    ToBrowser::Open {
        address: format!("localhost:{port}/"),
        new_tab: true,
    }
}

/// Opens what the user wrote or chose.
fn open<S: 'static>(state: &mut S, port: Port<S, Page>, what: ToBrowser, tx: &mut Tx) {
    (port.get_mut)(state).last = Some(what.clone());
    (port.ask)(state, Request::Browser(what), tx);
}

/// To the page if one is shown, to the way out if there is no Chrome, and else to the first button
/// of a server, if one has a button.
pub(crate) fn focus(servers: &Servers, page: &Page, tx: &mut Tx) {
    if matches!(page.place(false), Place::Page) {
        return panel::focus(Some(BODY), tx);
    }
    if matches!(page.place(false), Place::Failed(_)) && page.again(servers).is_some() {
        return panel::focus(Some(AGAIN), tx);
    }
    let mut list = servers.list().iter();
    let any = list.any(|server| server.running || server.address.is_some());
    panel::focus(any.then_some(SERVERS), tx);
}

/// What stands below the bar.
enum Place<'a> {
    /// An approval card is open.
    Covered,
    /// Another window watches.
    Elsewhere,
    Starting,
    /// Why, above the servers.
    Failed(&'a Text),
    /// The servers: no tab is shown.
    Servers,
    Page,
}

impl Page {
    fn place(&self, card: bool) -> Place<'_> {
        match &self.browser.engine {
            _ if card => Place::Covered,
            _ if self.browser.watched == Watched::Elsewhere => Place::Elsewhere,
            Engine::Starting => Place::Starting,
            Engine::Failed(why) => Place::Failed(why),
            _ if self.shown_tab().is_none() => Place::Servers,
            _ => Place::Page,
        }
    }
}

/// The address at one of the names that mean the machine itself, without that name. In the
/// browser of the session process that is the sandbox.
fn own_name(address: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = address.split_once("://")?;
    let rest = ["localhost", "127.0.0.1", "[::1]"]
        .iter()
        .find_map(|host| rest.strip_prefix(host))?;
    (rest.is_empty() || rest.starts_with([':', '/', '?', '#'])).then_some((scheme, rest))
}

/// The port of the server of the sandbox that an address is of, and what stands behind it.
fn server_of(address: &str) -> Option<(u16, &str)> {
    let (scheme, rest) = own_name(address)?;
    if scheme != "http" {
        return None;
    }
    match rest.strip_prefix(':') {
        Some(rest) => {
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            let (port, behind) = rest.split_at(end);
            Some((port.parse().ok()?, behind))
        }
        None => Some((80, rest)),
    }
}

/// `card` says that an approval card is open, beside which no page is drawn.
pub(crate) fn view<S: 'static>(
    servers: &Servers,
    page: &Page,
    k: &Kit,
    port: Port<S, Page>,
    covers: Option<f32>,
    card: bool,
) -> El {
    let shown = page.shown_tab();
    let what = page.place(card);
    // An engine that failed shows the servers instead of it.
    let web = shown.is_some_and(|tab| tab.web) && !matches!(page.browser.engine, Engine::Failed(_));
    let top = Top {
        name: NAME,
        summary: None,
        // That a server runs is the word of code in the sandbox, and so is what its pages show.
        // Nothing of a tab of the web is from there, and its status line says what it is.
        source: (!web).then_some(Source::Inside),
        covers,
    };
    // At the row of its server, and up here while that row is not in sight: then no scrolling
    // takes it out of sight.
    let listed = matches!(what, Place::Servers | Place::Failed(_));
    let why = page.why.as_ref();
    let why = why.filter(|why| !listed || servers.list().iter().all(|server| server.port != why.0));
    let why = why.map(|why| {
        let words = warned(why, k);
        col().key("browser why").w_full().px(S4).mt(S1).child(words)
    });
    let tabs = (!page.browser.tabs.is_empty()).then(|| chrome::tabs(page, k, port));
    let status = shown.map(|tab| chrome::status(page, tab, k, port));
    let list = shown.and_then(|_| chrome::list(page, k, port));
    // What comes and goes above has keys: the keyboard stays where it is.
    panel(top, k, port.ask, None)
        .children(why)
        .children(tabs.map(|tabs| tabs.key("browser tabs row")))
        .child(chrome::bar(page, k, port).key("browser bar").mt(S2))
        .children(status.map(|status| status.key("browser status")))
        .children(list.map(|list| list.key("browser list")))
        .children(chrome::notice(page, k, port).map(|notice| notice.key("browser notice")))
        .children(chrome::elsewhere(page, k, port).map(|open| open.key("browser elsewhere")))
        .children(chrome::question(page, k, port).map(|asks| asks.key("browser question")))
        .child(place(servers, page, k, port, what))
}

fn warned((port, why): &(u16, Text), k: &Kit) -> El {
    let words = format!("localhost:{port}: {}", why.as_str());
    said(&WARNING, k.fg.warning, words, k)
}

/// Where the page is, or what there is instead of it. Its size is that of the page.
fn place<S: 'static>(
    servers: &Servers,
    page: &Page,
    k: &Kit,
    port: Port<S, Page>,
    what: Place<'_>,
) -> El {
    let content = match what {
        // One plain colour: nothing that a page draws stands beside what is to be decided.
        Place::Covered => el().w_full().h_full().fill(k.bg.neutral_weak.rest),
        Place::Elsewhere => {
            let here = primary("여기서 보기", k)
                .on_press(move |state: &mut S, tx: &mut Tx| {
                    if let Some(watch) = (port.get_mut)(state).screen.watch_here() {
                        (port.ask)(state, Request::Browser(watch), tx);
                    }
                })
                .build(k);
            centred([panel::named("다른 창에서 보고 있습니다", k), here])
        }
        Place::Starting => {
            let words = tag("브라우저를 띄우고 있습니다", theme::ABOUT, k.fg.muted);
            let words = row().gap(S2).center_y().child(live(k)).child(words);
            meanwhile(centred([words]))
        }
        Place::Failed(why) => {
            let why = chrome::cut(why.as_str(), chrome::WORDS);
            let (title, rest) = match why.split_once(". ") {
                Some((title, rest)) => (title, Some(rest)),
                None => (why, None),
            };
            let middle = |words: El| words.align(Align::Center);
            let again = page.again(servers).map(|again| {
                primary("다시 찾기", k)
                    .on_press(move |state: &mut S, tx: &mut Tx| {
                        open(state, port, again.clone(), tx);
                    })
                    .build(k)
                    .key(AGAIN)
                    .mt(S2)
            });
            let words = [
                Some(panel::named(title, k)),
                rest.map(|rest| about(rest, k)),
            ];
            let words = words.into_iter().flatten().map(middle).chain(again);
            let content = col().child(centred(words).grow(1.0).py(theme::SECTION));
            let listed = !servers.list().is_empty();
            let list = listed.then(|| listed_servers(servers, page, k, port, false));
            panel::body(k, "브라우저가 없는 까닭", content.children(list))
        }
        Place::Servers => servers_list(servers, page, k, port),
        Place::Page => {
            // Above the line is ours, and below it the page's with the ring around it.
            let edge = el().h(S1).fill(k.bg.basement.rest);
            let edge = edge.border_sides([theme::HAIR, 0.0, 0.0, 0.0], k.stroke.muted);
            return framed(edge, screen::view(page, k, port), port);
        }
    };
    sized(content, port)
}

/// What there is to say in the place of a page, in the middle of it.
fn centred(content: impl IntoIterator<Item = El>) -> El {
    col()
        .w_full()
        .h_full()
        .px(S4)
        .center()
        .gap(S2)
        .children(content)
}

fn sized<S: 'static>(content: El, port: Port<S, Page>) -> El {
    // Here, as high as the edge of a page, so that the place never changes its size with it.
    framed(el().h(S1), content, port)
}

fn framed<S: 'static>(above: El, content: El, port: Port<S, Page>) -> El {
    let place = col()
        .key("browser place")
        .w_full()
        .grow(1.0)
        .min_h(theme::PAGE_LEAST)
        .on_layout_tx(move |state: &mut S, [_, _, width, height], _| {
            (port.get_mut)(state).screen.sized(width, height);
        })
        .child(content);
    col()
        .key("browser around")
        .w_full()
        .grow(1.0)
        .min_h(S1 + theme::PAGE_LEAST)
        .child(above.w_full().a11y_hidden())
        .child(place)
}

fn servers_list<S: 'static>(servers: &Servers, page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let note = |words: &str| about(words, k);
    let list = servers.list();
    if list.is_empty() {
        let none = panel::named("샌드박스 안에서 실행 중인 서버가 없습니다", k);
        let does = note(
            "에이전트에게 개발 서버를 켜 달라고 하거나 위에 localhost의 서버나 웹 주소를 적으세요.",
        );
        let words = [does].into_iter().chain(servers.hint().map(note));
        let words = words.map(|words| words.align(Align::Center));
        return centred([none].into_iter().chain(words));
    }
    let content = listed_servers(servers, page, k, port, true);
    panel::body(k, "실행 중인 서버", content)
}

/// `opens` says that there is a browser to open one in.
fn listed_servers<S: 'static>(
    servers: &Servers,
    page: &Page,
    k: &Kit,
    port: Port<S, Page>,
    opens: bool,
) -> El {
    let note = |words: &str| about(words, k);
    let list = servers.list();
    let of = |port: u16| page.why.as_ref().filter(|why| why.0 == port);
    let full = list.len() >= MAX_SERVERS;
    let full = full.then(|| note(&format!("{MAX_SERVERS}개까지만 보입니다")));
    col()
        .w_full()
        .px(S4)
        .py(S4)
        .gap(S4)
        .child(
            col()
                .key(SERVERS)
                .w_full()
                .gap(S2)
                .children(list.iter().map(|server| {
                    let why = of(server.port).map(|why| warned(why, k));
                    one(server, k, port, opens).children(why)
                })),
        )
        .children(servers.hint().map(note))
        .children(full)
}

fn one<S: 'static>(server: &Server, k: &Kit, port: Port<S, Page>, opens: bool) -> El {
    let number = server.port;
    let name = format!("localhost:{number}");
    let state = if server.running {
        "실행 중"
    } else {
        "멈춤"
    };
    let address = server.address.as_deref().map(|address| {
        let address = Text::new(address);
        paragraph(address.as_str(), theme::SMALL.mono(), k.fg.subtle)
    });
    let here = (server.running && opens).then(|| {
        secondary("열기", k)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                open(state, port, at(number), tx);
            })
            .build(k)
            // Each server has one: its name says which.
            .label(format!("{name} 열기"))
    });
    let outside = server.running.then(|| {
        icon_button(k, &EXTERNAL, "내 브라우저에서 열기")
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                (port.get_mut)(state).behind = None;
                (port.ask)(state, Request::Browse(number), tx);
            })
            .build(k)
    });
    let withdraw = server.address.is_some().then(|| {
        let withdraw = quiet("공유 중지", k)
            .flush()
            .on_press(move |state: &mut S, tx: &mut Tx| {
                (port.ask)(state, Request::Look(Ask::Withdraw(number)), tx);
            });
        row().w_full().child(withdraw.build(k))
    });
    let ink = if server.running {
        k.fg.neutral
    } else {
        k.fg.muted
    };
    let title = row()
        .gap(S2)
        .center_y()
        .child(path(&name, theme::CODE, ink))
        .child(tag(state, theme::SMALL, k.fg.subtle));
    let head = item(None, title, address, here.into_iter().chain(outside));
    col()
        .key(name.clone())
        .role("group")
        .label(name)
        .w_full()
        .child(head)
        .children(withdraw)
}
