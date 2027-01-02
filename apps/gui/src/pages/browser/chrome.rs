//! What stands above the page: the tabs, the bar with the address, the line about where the page
//! is, and what the page or the session process says. What a page wrote is drawn as text, cut
//! short, in places that scroll: it pushes nothing out of sight.

use piecrust_client::browser::{Browser, Go, Tab, ToBrowser, Watched};
use piecrust_client::memory::HOLD;
use piecrust_core::{Source, Text};

use super::{Page, own_name, server_of};
use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    BACK, BOT, CAMERA, CROSSHAIR, EXTERNAL, El, FORWARD, InputMode, Key, Kit, LiveRegion, RELOAD,
    STOP, TextEdit, TextInput, Tx, WARNING, boxed, col, disclosure, dot, el, faint_button, field,
    glyphs, icon_button, inline, label, mark, paragraph, pressable, primary, quiet, row, scrolling,
    scrolling_marked, secondary, tag, told,
};
use crate::shared::panel::{acts, quoted, said, source_mark};
use crate::shared::sight::pressed_at;
use crate::shared::{Port, Request};

const ADDRESS: &str = "browser address";
const ANSWER: &str = "browser answer";
const PICKS: &str = "넣을 요소를 누르세요 · Esc로 그만두기";

/// Characters of a title or an address in a place of one line.
const LINE: usize = 200;
/// Characters of what is written beside the picture.
pub(super) const WORDS: usize = 4096;
/// Characters of an address in its field.
const LONG: usize = 8192;
/// Entries of a list.
const ENTRIES: usize = 100;

/// What the window keeps of what stands above the page.
#[derive(Default)]
pub(super) struct State {
    address: TextEdit,
    /// The address of the shown tab as the field last heard of it.
    followed: String,
    /// Enter was pressed on what is in the field: the next address of the tab takes its place.
    sent: bool,
    /// The user pressed `+`, and no tab has come since.
    fresh: bool,
    unfolded: Option<List>,
    answer: TextEdit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Blocked,
    Errors,
}

impl State {
    pub(super) fn fresh(&self) -> bool {
        self.fresh
    }

    /// A new tab that was asked for is given up.
    pub(super) fn show_tab(&mut self) {
        self.fresh = false;
    }

    /// Takes what is new of the browser.
    pub(super) fn follow(&mut self, old: &Browser, new: &Browser) {
        let switched = old.shown != new.shown;
        if switched {
            self.fresh = false;
            self.unfolded = None;
        }
        if old.asks != new.asks {
            let field = new.asks.as_ref().and_then(|asks| asks.field.as_ref());
            self.answer = TextEdit::new(field.map_or("", |field| cut(field.as_str(), WORDS)));
        }
        let address = address_of(new, self.fresh);
        // The field follows the tab until the user writes into it.
        let untouched = self.address.text == self.followed || self.sent;
        if switched || address != self.followed {
            if switched || untouched {
                set(&mut self.address, &address);
            }
            self.followed = address;
            self.sent = false;
        }
    }
}

/// At most `most` characters of what a page wrote.
pub(super) fn cut(text: &str, most: usize) -> &str {
    let end = text.char_indices().nth(most);
    end.map_or(text, |(end, _)| text.split_at(end).0)
}

/// The same for a place of one line.
fn line(text: &Text) -> String {
    cut(text.as_str(), LINE).replace('\n', " ")
}

fn address_of(browser: &Browser, fresh: bool) -> String {
    let tab = browser
        .tabs
        .iter()
        .find(|tab| Some(tab.id) == browser.shown);
    match tab {
        // A long line came in pieces: an address has none of its own.
        Some(tab) if !fresh => cut(tab.address.as_str(), LONG).replace('\n', ""),
        _ => String::new(),
    }
}

fn set(field: &mut TextEdit, words: &str) {
    field.clear();
    field.insert(words);
}

/// Puts the keyboard into the address, with all of it selected.
pub(super) fn write(state: &mut State, tx: &mut Tx) {
    let end = state.address.text.len();
    state.address.set_selection(0, end);
    tx.focus(ADDRESS, true);
}

pub(super) fn tabs<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let shown = page.shown_tab().map(|tab| tab.id);
    let strip = row()
        .key("browser tabs")
        .role("tablist")
        .label("탭")
        .grow(1.0)
        .min_w(0.0)
        .gap(S2)
        .scroll_x()
        .scroll_edge_fade(theme::FADE)
        .children(
            page.browser
                .tabs
                .iter()
                .map(|tab| one(tab, shown == Some(tab.id), k, port)),
        );
    let plus = icon_button(k, &glyphs::PLUS, "새 탭")
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            let chrome = &mut (port.get_mut)(state).chrome;
            chrome.fresh = true;
            chrome.unfolded = None;
            chrome.followed.clear();
            set(&mut chrome.address, "");
            write(chrome, tx);
        })
        .build(k);
    row()
        .key("browser tabs row")
        .grow(1.0)
        .min_w(0.0)
        .gap(S1)
        .center_y()
        .child(strip)
        .child(plus)
}

/// The key of a tab and its cross.
pub(super) fn tab_key(id: u32) -> String {
    format!("browser tab {id} and its cross")
}

fn one<S: 'static>(tab: &Tab, selected: bool, k: &Kit, port: Port<S, Page>) -> El {
    let id = tab.id;
    let title = if tab.title.as_str().is_empty() {
        &tab.address
    } else {
        &tab.title
    };
    let name = line(title);
    let agent = tab
        .of_agent
        .then(|| told(&BOT, k.fg.muted, "에이전트의 탭"));
    // It stands still: the name says that the page loads.
    let loading = tab.loading.then(|| dot(k.fg.subtle));
    let said = match tab.loading {
        true => format!("{name}, 불러오는 중"),
        false => name.clone(),
    };
    // The tab that is shown is the one with a line under it.
    let (ink, under) = if selected {
        let under = el().pin(Some(0.0), None, Some(0.0), Some(0.0));
        let under = under.h(theme::QUOTE).fill(k.fg.neutral).a11y_hidden();
        (k.fg.neutral, Some(under))
    } else {
        (k.fg.muted, None)
    };
    let head = row()
        .key(format!("browser tab {id}"))
        .role("tab")
        .label(said)
        .a11y_selected(selected)
        .focusable(true)
        .press_on_return()
        .h(theme::BUTTON)
        .max_w(theme::TAB)
        .pl(S2)
        .gap(S1)
        .center_y()
        .radius(k.radius.md)
        .children(agent)
        .children(loading)
        .child(label(name.clone(), theme::SMALL, ink))
        .on_press(move |state: &mut S, tx: &mut Tx| {
            (port.get_mut)(state).chrome.fresh = false;
            (port.ask)(state, Request::Browser(ToBrowser::Show(id)), tx);
        });
    let close = faint_button(k, &glyphs::CLOSE, &format!("{name} 탭 닫기"))
        .help("탭 닫기")
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Browser(ToBrowser::Close(id)), tx);
        })
        .build(k);
    // Keyed, so that closing one tab moves the keyboard to no other.
    row()
        .key(tab_key(id))
        .center_y()
        .hover_group()
        .child(pressable(k, k.bg.default, head))
        .child(if selected { close } else { acts(close) })
        .children(under)
}

pub(super) fn bar<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let tab = page.shown_tab();
    let go = move |to: Go| {
        move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Browser(ToBrowser::Go(to)), tx);
        }
    };
    let back = icon_button(k, &BACK, "뒤로")
        .disabled(!tab.is_some_and(|tab| tab.back))
        .press_on_return(true)
        .on_press(go(Go::Back))
        .build(k);
    let forward = icon_button(k, &FORWARD, "앞으로")
        .disabled(!tab.is_some_and(|tab| tab.forward))
        .press_on_return(true)
        .on_press(go(Go::Forward))
        .build(k);
    let again = if tab.is_some_and(|tab| tab.loading) {
        icon_button(k, &STOP, "중지").on_press(go(Go::Stop))
    } else {
        icon_button(k, &RELOAD, "새로 고침")
            .disabled(tab.is_none())
            .on_press(go(Go::Reload))
    };
    let again = again.press_on_return(true).build(k);
    // The user's own browser does not know the name of a file of the workspace.
    let address = tab.filter(|tab| !tab.shows_a_file());
    let address = address.map(|tab| tab.address.as_str().replace('\n', ""));
    // Not there without an address: the list of the servers has one of the same name for each.
    let outside = address
        .filter(|address| !address.is_empty())
        .map(|address| {
            icon_button(k, &EXTERNAL, "내 브라우저에서 열기")
                .press_on_return(true)
                .on_press(move |state: &mut S, tx: &mut Tx| {
                    let address = address.clone();
                    let request = match server_of(&address) {
                        Some((number, behind)) => {
                            let behind =
                                behind.starts_with('/').then(|| (number, behind.to_owned()));
                            (port.get_mut)(state).behind = behind;
                            Request::Browse(number)
                        }
                        None => Request::OpenLink(address),
                    };
                    (port.ask)(state, request, tx);
                })
                .build(k)
                .key("browser outside")
        });
    let [shot, pick] = take_from(page, k, port);
    let takes = row()
        .key("browser takes")
        .gap(S1)
        .children(shot)
        .children(pick)
        .children(outside);
    // In a narrow panel what takes from the page goes below, so that the address can be read.
    row()
        .w_full()
        .px(S2)
        .gap(S1)
        .center_y()
        .flex_wrap()
        .justify_end()
        .child(back)
        .child(forward)
        .child(again)
        .child(address_field(page, k, port).grow(1.0).min_w(theme::ADDRESS))
        .child(takes)
}

/// The buttons that take something of the page into the message, only while a page is there.
fn take_from<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> [Option<El>; 2] {
    if page.on_screen().is_none() {
        return [None, None];
    }
    let shot = icon_button(k, &CAMERA, "화면을 대화에 넣기")
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            // What is on the screen at the press: nothing is asked for.
            let jpeg = (port.get)(state).on_screen().map(<[u8]>::to_vec);
            if let Some(jpeg) = jpeg {
                let picture = Some(("화면.jpg", jpeg));
                let words = None;
                (port.ask)(state, Request::TakeIn { words, picture }, tx);
            }
        })
        .build(k)
        .key("browser shot");
    let picks = page.browser.picks;
    let pick = icon_button(k, &CROSSHAIR, "요소 고르기")
        .press_on_return(true)
        .pressed(picks)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            let on = !(port.get)(state).browser.picks;
            (port.ask)(state, Request::Browser(ToBrowser::Pick(on)), tx);
            // Where the press takes an element, and where Esc ends it.
            if on {
                tx.focus(super::BODY, true);
            }
        });
    let pick = if picks {
        let ground = k.bg.neutral_weak.rest;
        pick.skin_with(move |skin| skin.fill(ground))
    } else {
        pick
    };
    [Some(shot), Some(pick.build(k).key("browser pick"))]
}

fn address_field<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let input = TextInput::new(&page.chrome.address)
        .label("주소")
        .placeholder("주소")
        .input_mode(InputMode::Url)
        .on_edit(move |state: &mut S| &mut (port.get_mut)(state).chrome.address)
        .on_change(move |state: &mut S, _| (port.get_mut)(state).chrome.sent = false)
        .on_submit(move |state: &mut S, tx| {
            let page = (port.get_mut)(state);
            let address = page.chrome.address.text.trim().to_owned();
            if address.is_empty() {
                return;
            }
            let new_tab = page.shown_tab().is_none();
            page.chrome.sent = true;
            let open = ToBrowser::Open { address, new_tab };
            super::open(state, port, open, tx);
        })
        .on_key_preview(move |state: &mut S, key, _| {
            let page = (port.get_mut)(state);
            if key.key != Key::Escape || page.chrome.address.is_composing() {
                return false;
            }
            let chrome = &mut page.chrome;
            let given = address_of(&page.browser, chrome.fresh);
            if chrome.address.text == given {
                // Nothing to give back. A new tab that was asked for is given up.
                if !chrome.fresh {
                    return false;
                }
                chrome.fresh = false;
            }
            chrome.followed = address_of(&page.browser, chrome.fresh);
            chrome.sent = false;
            set(&mut chrome.address, &chrome.followed);
            true
        });
    field(input, k).key(ADDRESS)
}

/// The one line that says whose tab it is and where its page is, and what went wrong in it.
/// `from` is where all of its page comes from, which nothing takes out of sight.
pub(super) fn status<S: 'static>(
    page: &Page,
    tab: &Tab,
    from: Option<Source>,
    k: &Kit,
    port: Port<S, Page>,
) -> El {
    let words = if tab.web {
        "웹 · 에이전트는 이 탭을 보지 못합니다".to_owned()
    } else {
        let place = match own_name(tab.address.as_str()) {
            _ if tab.shows_a_file() => "워크스페이스의 파일",
            Some(_) => "샌드박스 안의 서버",
            None => "바깥 페이지",
        };
        let agent = if tab.of_agent {
            " · 에이전트가 보는 탭"
        } else {
            ""
        };
        format!("프로젝트 · {place}{agent}")
    };
    let toggle = |list: List, sign: El, words: String| {
        let open = page.chrome.unfolded == Some(list);
        let head = tag(words.clone(), theme::SMALL, k.fg.muted);
        let head = row().gap(S1).center_y().child(sign).child(head);
        disclosure(k, words, open, head).on_press(move |state: &mut S, _: &mut Tx| {
            let chrome = &mut (port.get_mut)(state).chrome;
            chrome.unfolded = (chrome.unfolded != Some(list)).then_some(list);
        })
    };
    let blocked = page.browser.blocked.len();
    let blocked = (blocked > 0).then(|| {
        let sign = mark(&glyphs::LOCK, k.fg.warning);
        toggle(List::Blocked, sign, format!("막은 곳 {blocked}"))
    });
    let errors = page.browser.errors.len();
    let errors = (errors > 0).then(|| {
        let sign = mark(&glyphs::CIRCLE_X, k.fg.critical);
        toggle(List::Errors, sign, format!("오류 {errors}"))
    });
    let line = row()
        .w_full()
        .px(S4)
        .gaps(0.0, S4)
        .min_h(theme::TOOL_ROW)
        .center_y()
        .flex_wrap()
        .child(tag(words, theme::SMALL, k.fg.muted))
        .children(blocked)
        .children(errors);
    // Beside the line, so that nothing takes its place.
    let from = from.map(|from| source_mark(from, k).h(theme::TOOL_ROW).shrink_by(0.0));
    let around = |line: El| {
        let line = line.grow(1.0).shrink().min_w(0.0);
        row().w_full().pr(S4).child(line).children(from)
    };
    if !page.browser.picks || page.on_screen().is_none() {
        return around(line);
    }
    // In its place and of its size: the page does not move under the pointer.
    let picks = row()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .px(S4)
        .center_y()
        .fill(k.bg.default.rest)
        .role("status")
        .live_region(LiveRegion::Polite)
        .child(tag(PICKS, theme::SMALL, k.fg.neutral));
    around(col().child(line.inert()).child(picks))
}

/// The list that is unfolded below the line.
pub(super) fn list<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> Option<El> {
    match page.chrome.unfolded? {
        List::Blocked if !page.browser.blocked.is_empty() => {
            let hosts = page.browser.blocked.iter().take(ENTRIES);
            let rows = hosts.map(|host| blocked(host, k, port));
            Some(clear(scrolls(k, "막은 곳", theme::PAGE_LIST, rows)))
        }
        List::Errors if !page.browser.errors.is_empty() => Some(errors(page, k, port)),
        _ => None,
    }
}

/// What went wrong in the page, and the way of it into the message.
fn errors<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> El {
    let errors = page.browser.errors.iter().take(ENTRIES);
    let errors = errors.map(|error| cut(error.as_str(), WORDS));
    let words = errors.collect::<Vec<_>>().join("\n");
    let words = paragraph(words, theme::CODE, k.fg.neutral);
    let words = scrolls(k, "오류", theme::PAGE_LIST, [boxed(k, col().child(words))]);
    let into = secondary("대화에 넣기", k)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            if let Some(words) = (port.get)(state).browser.quoted_errors() {
                let words = Some(words);
                let picture = None;
                (port.ask)(state, Request::TakeIn { words, picture }, tx);
            }
        })
        .build(k);
    col()
        .key("browser errors")
        .w_full()
        .min_h(0.0)
        .shrink()
        .pb(S2)
        .gap(S2)
        .child(words)
        .child(row().w_full().px(S4).child(into))
}

fn blocked<S: 'static>(host: &Text, k: &Kit, port: Port<S, Page>) -> El {
    let asked = host.as_str().to_owned();
    let name = line(host);
    let ask = inline(
        k,
        k.bg.default,
        format!("{name} 허용 묻기"),
        "허용 묻기".to_owned(),
    )
    .on_press(move |state: &mut S, tx: &mut Tx| {
        let ask = ToBrowser::AskHost(asked.clone());
        (port.ask)(state, Request::Browser(ask), tx);
    });
    row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(label(name, theme::CODE, k.fg.neutral).grow(1.0))
        .child(ask)
}

/// Clear of what stands below it, as far as it is of what stands above.
fn clear(content: El) -> El {
    let around = col().w_full().min_h(0.0).shrink();
    around.pb(S2).child(content)
}

/// What scrolls when there is more of it than its room.
fn scrolls(k: &Kit, name: &'static str, most: f32, content: impl IntoIterator<Item = El>) -> El {
    scrolling(k, lines(name, most, content))
}

fn lines(name: &'static str, most: f32, content: impl IntoIterator<Item = El>) -> El {
    col()
        .key(name)
        .role("group")
        .label(name)
        .w_full()
        .px(S4)
        .gap(S1)
        .max_h(most)
        .min_h(0.0)
        .shrink()
        .children(content)
}

pub(super) fn notice<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> Option<El> {
    let notices = [page.said.as_ref(), page.browser.notice.as_ref()];
    let lines = notices.into_iter().flatten().map(|notice| {
        let words = cut(notice.as_str(), WORDS);
        said(&WARNING, k.fg.warning, words, k)
    });
    let lines: Vec<El> = lines.collect();
    if lines.is_empty() {
        return None;
    }
    let lines = scrolls(k, "브라우저의 알림", theme::PAGE_SAYS, lines);
    // Any order of the user ends what was said of the last one, and this one changes nothing else.
    // Only the window that watches is heard.
    let heard = page.browser.watched == Watched::Here || page.browser.notice.is_none();
    let close = heard.then(|| {
        icon_button(k, &glyphs::CLOSE, "알림 닫기")
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                let page = (port.get_mut)(state);
                page.said = None;
                let same = ToBrowser::Pick(page.browser.picks);
                (port.ask)(state, Request::Browser(same), tx);
            })
            .build(k)
    });
    // In the line of the first words, and no reason for more height.
    let over = (theme::UI.line_height - theme::BUTTON) / 2.0;
    let close = close.map(|close| close.mt(over).mb(over));
    let lines = lines.grow(1.0).min_w(0.0);
    let line = row().w_full().min_h(0.0).pr(S2).items_start();
    Some(clear(line.child(lines).children(close)))
}

/// Where the page or the user wanted to go and a tab of this kind does not. The agent's page may
/// have made the address and put data into it: all of it is there to be read before the press.
pub(super) fn elsewhere<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> Option<El> {
    let whole = page.browser.elsewhere.as_ref()?.as_str().to_owned();
    // Lines of its own could push the rest out of sight: a line break is drawn as its picture.
    let words = paragraph(whole.replace('\n', "␊"), theme::CODE, k.fg.neutral);
    let words = boxed(k, col().child(words));
    // With a bar from the start: the data is at the end of a long one.
    let words = scrolling_marked(k, lines("웹 탭에서 열 주소", theme::PAGE_SAYS, [words]));
    // No call to do what the policy has stopped.
    let open = secondary("웹 탭에서 열기", k)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            let open = ToBrowser::Open {
                address: whole.clone(),
                new_tab: true,
            };
            (port.ask)(state, Request::Browser(open), tx);
        })
        .build(k);
    Some(
        col()
            .w_full()
            .min_h(0.0)
            .shrink()
            .pb(S2)
            .gap(S2)
            .child(words)
            .child(row().w_full().px(S4).child(open)),
    )
}

/// Above it is ours, and below it the page's.
pub(super) fn edge(k: &Kit) -> El {
    let edge = el().w_full().h(S1).fill(k.bg.basement.rest);
    let edge = edge.border_sides([theme::HAIR, 0.0, 0.0, 0.0], k.stroke.muted);
    edge.a11y_hidden()
}

/// The question of a page. It hangs from our bar over the top of the page, as wide as both and with
/// the edge of the page at its end: the page stays as it is, and can draw nothing above that edge.
/// It is no approval and does not look like one, and it takes the keyboard from nothing.
pub(super) fn question<S: 'static>(page: &Page, k: &Kit, port: Port<S, Page>) -> Option<El> {
    let asks = page.browser.asks.as_ref()?;
    let whose = match asks.choice {
        true => "이 페이지가 묻습니다",
        false => "이 페이지의 메시지",
    };
    let words = cut(asks.text.as_str(), WORDS);
    let words = quoted(k, paragraph(words, theme::UI, k.fg.neutral));
    let words = scrolls(k, whose, theme::PAGE_SAYS, [words]);
    let whose = tag(whose, theme::SMALL, k.fg.subtle).px(S4);
    let (question, has_field) = (asks.number, asks.field.is_some());
    // A no counts at once, as for an approval.
    let reply = move |yes: bool| {
        move |state: &mut S, tx: &mut Tx| {
            let page = (port.get)(state);
            if yes && !page.standing.is_meant(pressed_at(tx), HOLD) {
                return;
            }
            let chrome = &page.chrome;
            let answer = has_field.then(|| chrome.answer.text.clone());
            let answer = yes.then(|| answer.unwrap_or_default());
            let reply = ToBrowser::Reply(question, answer);
            (port.ask)(state, Request::Browser(reply), tx);
        }
    };
    let input = has_field.then(|| {
        let send = reply(true);
        let input = TextInput::new(&page.chrome.answer)
            .label("페이지에 답하기")
            .on_edit(move |state: &mut S| &mut (port.get_mut)(state).chrome.answer)
            .on_submit(send);
        col().w_full().px(S4).child(field(input, k).key(ANSWER))
    });
    let yes = primary("확인", k).on_press(reply(true)).build(k);
    let yes = yes.aria_disabled(!page.counts);
    let no = asks
        .choice
        .then(|| quiet("취소", k).on_press(reply(false)).build(k));
    let buttons = row().w_full().px(S4).gap(S2).child(yes).children(no);
    Some(
        col()
            .w_full()
            .absolute(0.0, 0.0)
            .max_h_full()
            .fill(k.bg.default.rest)
            .pt(S1)
            .gap(S2)
            .child(whose)
            .child(words)
            .children(input)
            .child(buttons)
            .child(edge(k).mt(S1)),
    )
}
