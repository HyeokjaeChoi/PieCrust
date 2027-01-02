use std::fmt::Write as _;
use std::rc::Rc;

use piecrust_client::{MAX_NAME, OFFER_WARNING, SignInCard, State, what_goes};
use piecrust_core::cost::Switch;
use piecrust_core::images::{self, Choice};
use piecrust_core::makers::Maker;
use piecrust_core::{keys, quoted};

use super::choices::{self, words};
use super::panels::{self, Panel, Place, Side};
use super::{App, Dialog, Question, branch};
use crate::features::approval;
use crate::pages::{chat, sessions, settings};
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    Button, Cx, Dialog as Card, El, FocusGroupAxis, HelpSide, Kit, MORE, Menu, MenuItem, Placement,
    SQUARES, STEP_NOW, STEP_OPEN, ScrollSpec, Sign, TextEdit, TextInput, Tx, WRITE, card,
    choosing_button, coded, col, copy_button, copyable, danger, dialog_pops, dot, el, field, grip,
    icon_button, keycaps, kit, label, mark, panel, paragraph, primary, quiet, row, scrolling,
    scrolls, side_row, signed, tag, waiting_item, waits_for_another,
};
use crate::shared::panel::section;
use crate::shared::{Change, Request};

pub(super) fn view(app: &App, cx: &mut Cx<App>) -> El {
    let k = &kit(cx, app.choices.dark());
    cx.foreground(k.fg.neutral);
    cx.focus_ring(theme::RING, theme::RING, k.fg.accent);
    cx.help_look(theme::help_look(k));
    // A control that goes takes the keyboard with it: the toolkit would hand it to the next one,
    // which may do something else. A panel gives it to its title.
    cx.no_focus_rescue();
    let (width, height) = cx.window_size();
    let layout = &app.layout;
    layout.window.set(width);
    layout.height.set(height);
    layout.taken.set(app.taken());
    layout.still.set(cx.system_reduced_motion());
    let narrow = layout.narrow();
    cx.titlebar_height(theme::BAR);
    // macOS draws the buttons of the window over the bar.
    let inset = cx.titlebar_inset().max(theme::S1) + S2;

    let beside = if narrow { None } else { layout.left() };
    // The first column keeps clear of the window's own buttons.
    let first = if beside.is_some() { S4 } else { inset };
    // The same page whatever lies beside it and on it, so that only its edges move.
    let page = |content: El| {
        col()
            .key("page")
            .h_full()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .on_focus_within_change(keeps_keyboard("page"))
            .child(waits_for_another(content).grow(1.0))
    };

    let mut layers = Vec::new();
    let mut columns = Vec::new();
    // A narrow window has no room for the icons, and none is needed to go from one page to itself.
    let mut icons = !narrow;
    if let Some(list) = layout.left().filter(|_| narrow) {
        let place = Place {
            width,
            inset,
            covers: true,
        };
        let list = (list.view)(app, k, place).w_full();
        columns.push(waits_for_another(list).fill(k.bg.basement.rest));
    } else {
        let side = layout.width_of(Side::Left);
        if !narrow {
            columns.push(docked(app, k, Side::Left, inset, 0.0));
        }
        let mut above = Vec::new();
        if let Some(over) = layout.right().filter(|_| layout.covers()) {
            icons |= layout.on(Side::Right).count() > 1;
            let place = Place {
                width: width - side - if icons { theme::RAIL } else { 0.0 },
                inset: first,
                covers: true,
            };
            above.push(page(if narrow {
                (over.view)(app, k, place)
            } else {
                sheet(k, (over.view)(app, k, place), Side::Left)
            }));
        } else {
            let alone = beside.is_none();
            above.push(page(conversation(app, k, first, alone, &mut layers)));
            above.push(docked(app, k, Side::Right, S4, 0.0));
        }
        // The sheet at the bottom lies below the conversation and what is beside it.
        let across = width - side - if icons { theme::RAIL } else { 0.0 };
        columns.push(
            col()
                .key("middle")
                .h_full()
                .grow(1.0)
                .min_w(0.0)
                .child(row().w_full().grow(1.0).min_h(0.0).children(above))
                .child(docked(app, k, Side::Bottom, S4, across)),
        );
    }
    if icons {
        columns.push(rail(app, k, &mut layers));
    }
    match &app.dialog {
        Some(Dialog::Link(address, _)) => ask_about(address, k, &mut layers),
        Some(Dialog::Offer(port, _)) => offer(*port, k, &mut layers),
        Some(Dialog::SignIn(card, yes)) => sign_in(card, yes.read, k, &mut layers),
        Some(Dialog::Search(asked, yes)) => ask_to_search(asked, yes.read, k, &mut layers),
        Some(Dialog::Images(choices, picked, yes)) => {
            ask_to_paint(choices, *picked, yes.read, k, &mut layers);
        }
        Some(Dialog::Key(maker)) => key_page(app, maker, k, &mut layers),
        Some(Dialog::Shortcuts) => shortcuts(app, height, k, &mut layers),
        Some(Dialog::Ask(question, _)) => ask(app, question, k, &mut layers),
        Some(Dialog::Name(_, name)) => name_it(name, k, &mut layers),
        Some(Dialog::Branch(place)) => {
            branch::view(place, app.branching.as_ref(), height, k, &mut layers);
        }
        Some(Dialog::Settings) => settings_card(app, k, &mut layers),
        Some(Dialog::Doctor) => diagnosis_card(app, k, &mut layers),
        None => {}
    }
    if app.dialog.is_some() {
        dialog_pops(&mut layers);
    }
    sessions::menu(&app.sessions, k, App::sessions_port(), &mut layers);
    layers.extend((app.rests && app.chat.menus.is_open()).then(resting_pointer));
    approval::view(
        &app.approval,
        app.chat.workspace(),
        cx.window_size(),
        k,
        App::approval_port(),
        &mut layers,
    );
    let band = approval::band(&app.approval, k, App::approval_port());
    // On every page for as long as it is on.
    let talk = app.chat.is_conversing().then(|| talking(app, k));
    let window = el()
        .w_full()
        .h_full()
        // A frame around the work.
        .fill(k.bg.basement.rest)
        // A new size changes what is seen: what follows from it runs after this.
        .on_layout_tx(|_: &mut App, _, _: &mut Tx| {})
        .on_window_focus(|app: &mut App, active, _: &mut Tx| app.window_is_in_front(active))
        .on_paste(|app: &mut App, pasted, _: &mut Tx| panels::paste(app, pasted))
        .on_any_press(|app: &mut App, _, _, _| {
            (app.strays, app.by_keys, app.rests) = (false, false, false);
        })
        .child(
            col()
                .w_full()
                .h_full()
                .child(row().w_full().grow(1.0).min_h(0.0).children(columns))
                .child(
                    col()
                        .key("foot")
                        .w_full()
                        .on_layout_tx(|app: &mut App, [.., height], tx| {
                            app.foot = height;
                            tx.request_poll();
                        })
                        .children(band)
                        .children(talk),
                ),
        )
        .children(layers);
    // With the wish for less motion the toolkit would still fade what comes, goes and changes.
    match cx.system_reduced_motion() {
        true => window.instant_changes().instant_entrances(),
        false => window,
    }
}

/// Says that the conversation by voice is on, and turns it off.
fn talking(app: &App, k: &Kit) -> El {
    let words = if app.chat.is_reading() {
        "음성 대화 · 읽는 중, Esc로 멈춥니다"
    } else {
        "음성 대화"
    };
    let off = quiet("음성 대화 끄기", k).on_press(|app: &mut App, tx: &mut Tx| {
        app.chat.converse();
        chat::focus(tx);
    });
    let line = row()
        .w_full()
        .px(S4)
        .py(S1)
        .gap(S2)
        .center_y()
        .radius(k.radius.xl)
        .child(dot(k.fg.critical))
        .child(label(words, theme::SMALL, k.fg.neutral).grow(1.0))
        .child(off.build(k));
    col()
        .key("talk")
        .w_full()
        .px(S2)
        .pb(S2)
        .child(card(k, line))
}

fn bar(inset: f32) -> El {
    row()
        .w_full()
        .h(theme::BAR)
        .pl(inset)
        .gap(S1)
        .center_y()
        .window_drag()
}

/// What lies on the ground of the window: a sheet with the frame around it, which takes [`S2`] of
/// the width of its column, and at the bottom of its height. At the left it takes the place of the
/// conversation, which begins where the list ends.
fn sheet(k: &Kit, content: El, at: Side) -> El {
    // The content is the sheet itself: a column in between would leave it no definite height.
    let sheet = content
        .grow(1.0)
        .min_h(0.0)
        .radius(k.radius.lg)
        .clip_rounded(k.radius.lg);
    let around = match at {
        Side::Left => col().h_full().py(S2),
        Side::Right => col().h_full().pl(S2).py(S2),
        Side::Bottom => col().w_full().grow(1.0).min_h(0.0).pb(S2),
    };
    around.child(sheet)
}

/// A side of the conversation with the panel that is open there, and the edge that resizes it.
/// `across` is how wide the sheet at the bottom is.
fn docked(app: &App, k: &Rc<Kit>, side: Side, inset: f32, across: f32) -> El {
    let layout = &app.layout;
    let shown = match side {
        Side::Left => layout.left(),
        Side::Right => layout.right(),
        Side::Bottom => layout.bottom(),
    };
    // At the bottom this is a height.
    let size = layout.width_of(side);
    let below = side == Side::Bottom;
    let content = shown.map(|shown| {
        let place = Place {
            width: match side {
                Side::Left => size,
                Side::Right => size - S2,
                Side::Bottom => across,
            },
            inset,
            covers: false,
        };
        let view = (shown.view)(app, k, place);
        let view = match side {
            Side::Left => view.w(place.width),
            Side::Right => sheet(k, view.w(place.width), side),
            // A narrow window has no frame.
            Side::Bottom if layout.narrow() => view.grow(1.0).min_h(0.0),
            Side::Bottom => sheet(k, view, side),
        };
        let (content, what) = if below {
            (col().w_full(), "높이")
        } else {
            (row().h_full(), "너비")
        };
        let name = format!("{} {what}", shown.name);
        let range = layout.range(shown);
        let content = content.child(view).child(grip(
            k,
            name,
            size,
            range,
            side,
            move |app: &mut App, size, done| {
                app.layout.resize(shown, size);
                if done {
                    app.layout.save();
                }
            },
        ));
        (shown.id, content)
    });
    let key = match side {
        Side::Left => "left",
        Side::Right => "right",
        Side::Bottom => "bottom",
    };
    panel(key, size, side, k.bg.basement.rest, content).on_focus_within_change(keeps_keyboard(key))
}

/// For a place where a panel is. A card has rules of its own.
fn keeps_keyboard(place: &'static str) -> impl Fn(&mut App, bool, &mut Tx) {
    move |app, within, tx| {
        // A press beside the controls takes the keyboard away, and that is meant.
        if !within && app.by_keys {
            app.lost = Some(place);
            tx.request_poll();
        }
    }
}

/// Lies over a menu that the keys have, until the pointer moves. rune gives the keyboard to the row
/// that comes to lie under the pointer, and then Enter would take another one than the arrows chose.
/// It holds off only that: a press and the wheel go to what is below.
fn resting_pointer() -> El {
    el().key("resting pointer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .modal_exempt(true)
        .hit()
        .wheel_passes_below()
        .on_pointer_move(|app: &mut App, _| app.rests = false)
}

/// The icon of a panel: the only way to it beside its shortcut, and the way back.
fn opener(app: &App, k: &Kit, shown: &'static Panel) -> El {
    let sign = shown.sign.and_then(|sign| sign(app));
    let name = match &sign {
        Some(sign) => format!("{}, {}", shown.name, sign.words),
        None => shown.name.to_owned(),
    };
    let open = app.layout.shows(shown);
    let group = match shown.side {
        Side::Left => None,
        Side::Right => Some("chosen at the right"),
        Side::Bottom => Some("chosen at the bottom"),
    };
    let button = choosing_button(k, shown.icon, &name, group, open)
        .press_on_return(true)
        .on_press(move |app: &mut App, tx: &mut Tx| app.toggle(shown, tx));
    let button = match app.choices.shortcut(shown.id) {
        Some(chord) => button.shortcut(words(chord)),
        None => button,
    };
    let button = button.build(k);
    // Below, it would hide the next icon of the column.
    let button = match shown.side {
        Side::Left => button,
        Side::Right | Side::Bottom => button.help_side(HelpSide::Left),
    };
    signed(k, button, sign.as_ref()).key(format!("icon of {}", shown.id))
}

/// The icons of the left side lie beside the buttons of the window, where a column of them would
/// have to begin.
fn openers(app: &App, k: &Kit) -> impl Iterator<Item = El> {
    let panels = app.layout.on(Side::Left);
    panels.map(move |panel| opener(app, k, panel))
}

/// The icons of the right side: those that are needed often, the menu of the others, and below
/// it the icon of the other that is open. So nothing moves under the pointer when it comes or goes.
fn rail(app: &App, k: &Kit, layers: &mut Vec<El>) -> El {
    let icon = |panel| opener(app, k, panel);
    // What lies at the bottom is needed often, too.
    let panels = || {
        app.layout
            .panels
            .iter()
            .filter(|panel| panel.side != Side::Left)
    };
    let often = panels().filter(|panel| panel.often).map(icon);
    let menu = more_panels(app, k, layers);
    let open = panels().filter(|panel| !panel.often && app.layout.shows(panel));
    col()
        .key("rail")
        .role("toolbar")
        .label("오른쪽 패널")
        .h_full()
        .w(theme::RAIL)
        // The sheet of a panel passes under it.
        .fill(k.bg.basement.rest)
        .paint_order(2)
        .window_drag()
        .child(
            col()
                .key("panels")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px((theme::RAIL - theme::BUTTON) / 2.0)
                // Room for the ring of the first and of the last, which the edges would cut.
                .py((theme::BAR - theme::BUTTON) / 2.0)
                .gap(S1)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(theme::FADE)
                .children(often)
                .children(menu)
                .children(open.map(icon)),
        )
}

/// The panels that are needed now and then. None if there is no such panel.
fn more_panels(app: &App, k: &Kit, layers: &mut Vec<El>) -> Option<El> {
    const NAME: &str = "패널 더 보기";
    let mut items = Vec::new();
    // What the icons that are not in sight would show.
    let mut name = NAME.to_owned();
    let mut urgent = None;
    for panel in app.layout.on(Side::Right).filter(|panel| !panel.often) {
        let open = app.layout.shows(panel);
        let sign = panel.sign.and_then(|sign| sign(app));
        let item = match &sign {
            None => MenuItem::new(panel.name).icon(panel.icon),
            Some(sign) => MenuItem::new("")
                .a11y_label(panel.name)
                .a11y_description(sign.words.clone())
                .lead(waiting_item(k, panel.icon, panel.name, sign)),
        };
        let mut item = item
            .radio(open)
            .on_select_tx(move |app: &mut App, tx: &mut Tx| app.toggle(panel, tx));
        if let Some(chord) = app.choices.shortcut(panel.id) {
            item = item.shortcut(words(chord));
        }
        if let Some(sign) = sign
            && !open
        {
            let _in_memory = write!(name, ", {}: {}", panel.name, sign.words);
            urgent = Some(urgent.unwrap_or(false) || sign.urgent);
        }
        items.push(item);
    }
    if items.is_empty() {
        return None;
    }
    let button = icon_button(k, &SQUARES, &name)
        .press_on_return(true)
        .build(k)
        .help_side(HelpSide::Left);
    let sign = urgent.map(|urgent| Sign {
        urgent,
        words: String::new(),
    });
    let button = signed(k, button, sign.as_ref());
    let menu = Menu::new("panels")
        .label(NAME)
        .trigger(button)
        .placement(Placement::LeftEnd)
        .min_width(theme::MENU)
        .open_state(&app.more_panels, |app: &mut App| &mut app.more_panels);
    Some(items.into_iter().fold(menu, Menu::item).build(k, layers))
}

fn new_session(app: &mut App, tx: &mut Tx) {
    app.ask(Request::New, tx);
}

pub(super) fn list(app: &App, k: &Rc<Kit>, place: Place) -> El {
    let shortcut = app.choices.shortcut("new").map(words);
    let help = shortcut.map_or("새 세션".into(), |keys| format!("새 세션 {keys}"));
    // That of a row of the column.
    let width = place.width - 2.0 * S2;
    let content =
        row()
            .child(mark(&WRITE, k.fg.muted))
            .child(label("새 세션", theme::LABEL, k.fg.neutral));
    let new = side_row(k, k.bg.basement, "새 세션", width, content)
        .help(help)
        .on_press(new_session);
    col()
        .key("sidebar")
        .h_full()
        .min_h(0.0)
        .child(bar(place.inset).children(openers(app, k)))
        .child(row().w_full().px(S2).child(new))
        .child(sessions::view(
            &app.sessions,
            app.waited,
            app.desk.is_opening(),
            width,
            k,
            App::sessions_port(),
        ))
}

fn conversation(app: &App, k: &Rc<Kit>, inset: f32, alone: bool, layers: &mut Vec<El>) -> El {
    // The bar says which session this is also beside the list, and where it works.
    let narrow_row = app.layout.row() < theme::ROOMY;
    // A session that has only begun has no name yet, and the page itself says where it works.
    let fresh = app.chat.is_fresh() && title(app).is_none();
    let folder = (!fresh).then(|| chat::headed(&app.chat, narrow_row, k));
    let folder = folder.flatten();
    // Or else the list beside it says which session this is.
    let title = (!fresh && (alone || folder.is_some())).then(|| {
        let name = title(app).unwrap_or_else(|| "새 세션".to_owned());
        label(name, theme::PANEL_TITLE, k.fg.neutral)
            .role("heading")
            .level(1)
            .key("title")
    });
    let new = icon_button(k, &WRITE, "새 세션")
        .press_on_return(true)
        .on_press(new_session);
    let new = match app.choices.shortcut("new") {
        Some(chord) => new.shortcut(words(chord)),
        None => new,
    };
    // Elsewhere the icons have a column of their own.
    let last = app.layout.narrow().then(|| app.layout.last());
    // With no such column in sight, the open sheet shows here how to close it.
    let below = app.layout.bottom().filter(|_| app.layout.narrow());
    let placed = folder.is_some();
    // A folder of its own is on a branch. It is shown when the folder is.
    let attached = app.desk.state() == State::Attached;
    let branch = app.desk.branch().filter(|_| attached);
    let head = bar(inset)
        .children(alone.then(|| openers(app, k)).into_iter().flatten())
        .children(alone.then(|| new.build(k)));
    let head = match folder {
        Some(folder) => {
            // Where nothing stands before it, it starts where the words of an answer do.
            let column = theme::MEASURE + 2.0 * S4;
            let edge = S2 + S4 + ((app.layout.page() - 2.0 * S2 - column) / 2.0).max(0.0);
            let before = if alone { S1 } else { edge - inset };
            // The title has its room first, and the folder what is left. A branch and its button
            // stay in sight, so the folder gives way to them.
            let folder = match branch {
                Some(_) => folder.shrink_by(theme::FIRST),
                None => folder.w(0.0).grow(1.0),
            };
            head.child(
                row()
                    .w(0.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(S2)
                    .center_y()
                    .children(title.map(|title| title.shrink().min_w(0.0).pl(before)))
                    .child(folder)
                    .children(branch.map(|name| chat::branch(name, k)))
                    .children(branch.and_then(|_| merge(app, k))),
            )
        }
        None => head
            .children(title.map(|title| title.pl(S1)))
            .child(el().grow(1.0))
            .children(branch.and_then(|_| merge(app, k))),
    };
    let head = head
        // A title or an icon that comes with the sidebar is there at once, as the page is.
        .instant_changes()
        // A column of icons beside it has its own space.
        .pr(if app.layout.narrow() { S2 } else { 0.0 })
        .child(more(app, k, layers))
        .children(last.map(|last| opener(app, k, last)))
        .children(below.map(|panel| opener(app, k, panel)));
    let around = chat::Around {
        head,
        narrow: app.layout.narrow(),
        row: app.layout.row(),
        placed,
        branch: branch.filter(|_| !placed),
        goal: (app.layout.right()).is_some_and(|panel| panel.id == "goal"),
    };
    let view = chat::view(&app.chat, app.waited, around, k, App::chat_port(), layers);
    col()
        .key("conversation")
        .w_full()
        .min_h(0.0)
        .child(view.grow(1.0))
}

/// Copies the command that merges the branch of the session. There is none for a name that a
/// shell would read as more than a name.
fn merge(app: &App, k: &Kit) -> Option<El> {
    let command = app.desk.merge_command()?;
    let copied = app.copied.what() == Some(&*command);
    let button = copy_button(k, "합치기 명령 복사", copied)
        .press_on_return(true)
        .on_press(move |app: &mut App, tx: &mut Tx| app.copied.copy(command.clone(), tx));
    Some(button.build(k).key("merge"))
}

/// The name that the list has for it, or what was asked first.
fn title(app: &App) -> Option<String> {
    let named = app.desk.id().and_then(|id| app.sessions.title(id));
    let named = named.filter(|name| !name.is_empty());
    named.or_else(|| app.chat.title())
}

/// What is needed now and then, and what ends something, out of the way of what is needed often.
fn more(app: &App, k: &Kit, layers: &mut Vec<El>) -> El {
    let item = |name: &str, id: &str| {
        let item = MenuItem::new(name);
        match app.choices.shortcut(id) {
            Some(chord) => item.shortcut(words(chord)),
            None => item,
        }
    };
    let mut menu = Menu::new("more")
        .label("더 보기")
        .trigger(
            icon_button(k, &MORE, "더 보기")
                .press_on_return(true)
                .build(k),
        )
        .placement(Placement::BottomEnd)
        .min_width(theme::MENU)
        .open_state(&app.menu, |app: &mut App| &mut app.menu)
        .item(item("도움말과 단축키", "help").on_select(|app: &mut App| {
            app.dialog = Some(Dialog::Shortcuts);
        }))
        .item(item("대화에서 찾기", "find").on_select_tx(App::find))
        .item(MenuItem::new("세션 목록 새로 고침").on_select(App::list))
        .item(MenuItem::new("대화 내보내기…").on_select_tx(App::export_open))
        .item(MenuItem::new("대화 가져오기…").on_select_tx(App::import))
        // Also without a message: putting files back may be undone there.
        .item(
            MenuItem::new("이전 대화에서 새 세션…")
                .on_select(|app: &mut App| app.ask_to_branch(None)),
        )
        .item(item("설정", "settings").on_select(App::open_settings))
        .item(item("진단", "doctor").on_select(App::diagnose));
    if app.lives() {
        menu = menu.separator().item(
            MenuItem::new("세션 끝내기…")
                .danger(true)
                .on_select(App::ask_to_end),
        );
    }
    menu.build(k, layers)
}

pub(super) fn close(app: &mut App, tx: &mut Tx) {
    app.close_dialog(tx);
}

const DIALOG_BODY: &str = "dialog body";

/// Every dialog: its title, then what is read, which scrolls with a fade and a bar where it is
/// too long, and then its buttons, which are always in sight.
pub(super) fn framed(card: Card, k: &Kit, content: El, buttons: Vec<El>, layers: &mut Vec<El>) {
    framed_to(card, k, content, buttons, (DIALOG_BODY, None), layers);
}

/// [`framed`], with no more than `most` of the content in view at once. Under another `body` key
/// the content is new: it begins at its top, and nobody has seen its end.
fn framed_to(
    card: Card,
    k: &Kit,
    content: El,
    buttons: Vec<El>,
    (body, most): (&str, Option<f32>),
    layers: &mut Vec<El>,
) {
    let body = body.to_owned();
    let mut viewport = col()
        .key(body.clone())
        .w_full()
        .shrink()
        .min_h(0.0)
        .on_scroll_tail_gap_if(1.0, App::dialog_goes_on)
        // As far from the edges as the title above it.
        // A list in it that keeps its own height gives way before all of it scrolls.
        .child(col().w_full().shrink().px(S4).pb(S4).child(content));
    if let Some(most) = most {
        viewport = viewport.max_h(most);
    }
    let card = card
        .open(true)
        .fit()
        .body_padded(false)
        .child(scrolling(k, viewport))
        // Where no control wants them. A key that is being chosen as a shortcut is left alone.
        .on_key(move |app: &mut App, key, tx| {
            app.choices.takes_key.is_none() && scrolls(key, &body, tx)
        });
    match buttons.is_empty() {
        true => card.build(k, layers),
        false => {
            // They wrap in a narrow window, and the ring around one stays clear of the next.
            let buttons = row()
                .w_full()
                .gap(S3)
                .flex_wrap()
                .justify_end()
                .center_y()
                .children(buttons);
            card.footer(buttons).build(k, layers);
        }
    }
}

/// The model, or whoever wrote a commit status, chose the address, so the whole of it is shown
/// before it is opened.
fn ask_about(address: &str, k: &Kit, layers: &mut Vec<El>) {
    let buttons = vec![
        quiet("취소", k).on_press(close).build(k).autofocus(),
        primary("내 브라우저에서 열기", k)
            .on_press(App::open_link)
            .build(k),
    ];
    let whole = paragraph(address, theme::CODE, k.fg.neutral)
        .key("address")
        .w_full()
        .px(S3)
        .py(S2)
        .radius(k.radius.md)
        .fill(k.bg.neutral_weak.rest);
    let card = Card::alert("link", "이 주소를 열까요?")
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close);
    let content = col()
        .w_full()
        .gap(S4)
        .child(paragraph(
            "PieCrust가 만든 링크가 아닙니다. 주소를 확인하세요.",
            theme::NOTE,
            k.fg.neutral,
        ))
        .child(whole);
    framed(card, k, content, buttons, layers);
}

/// Code in the sandbox wrote the page, and reaches it once it is open. So the user is told first,
/// and Enter agrees to nothing.
fn offer(port: u16, k: &Kit, layers: &mut Vec<El>) {
    let buttons = vec![
        quiet("취소", k).on_press(close).build(k).autofocus(),
        primary("열기", k).on_press(App::offer).build(k),
    ];
    let server = format!("샌드박스 안의 서버 localhost:{port}");
    let card = Card::alert("offer", "내 브라우저에서 열까요?")
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close);
    let content = col()
        .w_full()
        .gap(S1)
        .child(paragraph(server, theme::UI_STRONG, k.fg.neutral))
        .child(paragraph(OFFER_WARNING, theme::NOTE, k.fg.neutral));
    framed(card, k, content, buttons, layers);
}

/// The answers of a question whose yes counts only once all of it was in sight, and until then
/// `more`. Where the card is higher than the window, both stay in sight.
fn answers(read: Option<bool>, more: &str, to_yes: Button, k: &Kit) -> Vec<El> {
    let more = (read == Some(false)).then(|| paragraph(more, theme::NOTE, k.fg.muted).w_full());
    // Their keys hold the keyboard at the no when the words before them go.
    let answers = [
        quiet("취소", k)
            .on_press(close)
            .build(k)
            .key("no")
            .autofocus(),
        to_yes.aria_disabled(read != Some(true)).build(k).key("yes"),
    ];
    more.into_iter().chain(answers).collect()
}

fn asking(name: &str, title: &str) -> Card {
    Card::alert(name, title)
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close)
}

/// Where the user signs in at an MCP server, and who gets what of it.
fn sign_in(card: &SignInCard, read: Option<bool>, k: &Kit, layers: &mut Vec<El>) {
    let more = "아래에 내용이 더 있습니다. 끝까지 읽으면 열 수 있습니다";
    let to_yes = primary("브라우저에서 열기", k).on_press(App::open_sign_in);
    let buttons = answers(read, more, to_yes, k);
    let lines = card.lines.iter().map(|(what, says)| {
        col()
            .w_full()
            .child(paragraph(*what, theme::SMALL, k.fg.muted))
            .child(paragraph(says.as_str(), theme::CODE, k.fg.neutral))
    });
    let notes = card.notes.iter();
    let notes = notes.map(|note| paragraph(note.as_str(), theme::NOTE, k.fg.neutral));
    let server = format!("MCP 서버 {}", card.server);
    let content = col()
        .w_full()
        .gap(S4)
        .child(paragraph(server, theme::UI_STRONG, k.fg.neutral))
        .child(col().w_full().gap(S2).children(lines))
        .child(col().w_full().gap(S2).children(notes));
    framed(
        asking("sign-in", SignInCard::QUESTION),
        k,
        content,
        buttons,
        layers,
    );
}

/// The user's only yes to every search of the session, so all that it means stands before it, and
/// Enter does not give it.
/// What turning something on sends out is the first sentence, and it stands apart from the rest.
fn warned(about: &str, k: &Kit) -> El {
    let end = about.find(". ").map_or(about.len(), |at| at + 1);
    let (first, rest) = about.split_at_checked(end).unwrap_or((about, ""));
    col()
        .w_full()
        .gap(S2)
        .child(paragraph(first, theme::NOTE, k.fg.neutral))
        .child(paragraph(rest.trim_start(), theme::NOTE, k.fg.muted))
}

fn ask_to_search(asked: &Switch, read: Option<bool>, k: &Kit, layers: &mut Vec<El>) {
    let more = "아래에 내용이 더 있습니다. 끝까지 읽으면 켤 수 있습니다";
    let to_yes = primary("켜기", k)
        .press_on_return(false)
        .on_press(App::turn_search_on);
    let buttons = answers(read, more, to_yes, k);
    let content = warned(asked.about.as_str(), k);
    let title = format!("{}을 켤까요?", asked.name);
    framed(asking("search", &title), k, content, buttons, layers);
}

/// The key of a company in the question about images.
pub(super) fn painter(at: usize) -> String {
    format!("painter {at}")
}

/// The user's only yes to every image of the session. They choose who makes them, and all that it
/// means with that company stands below, before the yes. Enter does not give it.
fn ask_to_paint(
    choices: &[Choice],
    picked: usize,
    read: Option<bool>,
    k: &Kit,
    layers: &mut Vec<El>,
) {
    let Some(marked) = choices.get(picked) else {
        return;
    };
    let more = "아래에 내용이 더 있습니다. 끝까지 읽으면 켤 수 있습니다";
    let to_yes = primary("켜기", k)
        .press_on_return(false)
        .on_press(App::turn_images_on);
    let buttons = answers(read, more, to_yes, k);
    let companies = choices.iter().enumerate().map(|(at, choice)| {
        let maker = choice.by.maker;
        if choice.has_key {
            let sign = match at == picked {
                true => mark(&STEP_NOW, k.fg.neutral),
                false => mark(&STEP_OPEN, k.stroke.contrast),
            };
            return row()
                .key(painter(at))
                .role("radio")
                .label(maker.name)
                .checked(at == picked)
                .focus_selected(at == picked)
                .focusable(true)
                .press_on_return()
                .w_full()
                .h(theme::SETTING_ROW)
                .gap(S2)
                .center_y()
                .radius(k.radius.md)
                .child(sign)
                .child(tag(maker.name, theme::UI, k.fg.neutral))
                .on_press(move |app: &mut App, tx: &mut Tx| app.mark_painter(at, tx));
        }
        let leads = "API key가 없습니다. 넣는 법 보기";
        row()
            .key(painter(at))
            .role("button")
            .label(format!("{}, {leads}", maker.name))
            .focusable(true)
            .press_on_return()
            .w_full()
            .h(theme::SETTING_ROW)
            .gap(S2)
            .center_y()
            .radius(k.radius.md)
            // Where the marks of the others are.
            .child(el().w(theme::ICON))
            .child(tag(maker.name, theme::UI, k.fg.subtle))
            .child(label(leads, theme::SMALL, k.fg.muted))
            .on_press(move |app: &mut App, tx: &mut Tx| app.ask(Request::Key(maker), tx))
    });
    let companies = col()
        .role("radiogroup")
        .label("그림을 만들 회사")
        .w_full()
        .focus_group()
        .focus_group_axis(FocusGroupAxis::Vertical)
        .children(companies);
    let about = warned(marked.about.as_str(), k);
    let content = col().w_full().gap(S3).child(companies).child(about);
    let title = format!("{}를 켤까요?", images::NAME);
    // Another company, other words: they are read from their top.
    let body = format!("{DIALOG_BODY} {picked}");
    let card = asking("images", &title);
    framed_to(card, k, content, buttons, (&body, None), layers);
}

/// Who gets what is sent with the key of this maker, and how to put it in. There is no field:
/// no key goes through this window.
fn key_page(app: &App, maker: &'static Maker, k: &Kit, layers: &mut Vec<El>) {
    let mut parts = keys::page(maker);
    let put = parts.pop();
    let fact = |(title, words): (&str, String)| {
        let title = row()
            .w(theme::TERM)
            // Level with the first line of the words.
            .h(theme::BODY.line_height)
            .center_y()
            .child(tag(title, theme::SMALL, k.fg.muted));
        row()
            .w_full()
            .gap(S3)
            .items_start()
            .child(title)
            .child(paragraph(words, theme::BODY, k.fg.neutral).grow(1.0))
    };
    let facts = col().w_full().gap(S2).children(parts.into_iter().map(fact));
    let put = put.map(|(title, words)| {
        let command = keys::command(maker);
        // All of the text in its order, with the command in a box where it stands.
        let (before, after) = words.split_once(&command).unwrap_or((words.as_str(), ""));
        let lines = |text: &str| {
            let lines = text.split('\n').filter(|line| !line.is_empty());
            let lines = lines.map(|line| coded(line, theme::BODY, k.fg.neutral));
            lines.collect::<Vec<El>>()
        };
        col()
            .w_full()
            .pt(S4)
            .gap(S2)
            .child(
                tag(title, theme::UI_STRONG, k.fg.neutral)
                    .role("heading")
                    .level(2),
            )
            .children(lines(before))
            .child(copyable(
                k,
                &command,
                &app.choices.steps,
                |app: &mut App| &mut app.choices.steps,
            ))
            .children(lines(after))
    });
    let card = Card::new("key", format!("{}의 API key", maker.name))
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close);
    let content = col().w_full().child(facts).children(put);
    let done = quiet("닫기", k).on_press(close).build(k).autofocus();
    framed(card, k, content, vec![done], layers);
}

/// A question before something ends or goes. The answer that changes nothing has the keyboard, so that Enter
/// agrees to nothing. The approvals of the agent are not asked here.
fn ask(app: &App, question: &Question, k: &Kit, layers: &mut Vec<El>) {
    let removal = match question {
        Question::RemovePlugin(name) => {
            format!("{} 플러그인을 지울까요?", quoted(name.as_str()))
        }
        _ => String::new(),
    };
    let (title, about, no, yes) = match question {
        Question::RemovePlugin(_) => (
            removal.as_str(),
            "온 폴더는 그대로 남습니다",
            "그대로 두기",
            "지우기",
        ),
        Question::Delete(_, weighed) => (
            "이 세션을 지울까요?",
            &*what_goes(weighed),
            "그대로 두기",
            "지우기",
        ),
        Question::End => (
            "이 세션을 끝낼까요?",
            "실행 중인 작업과 터미널, 에이전트가 띄운 서버가 바로 끝납니다. 대화는 남아서 목록에서 \
             이어서 할 수 있습니다.",
            "계속 두기",
            "끝내기",
        ),
        Question::Restart => (
            "세션을 다시 시작할까요?",
            "다른 빌드의 PieCrust가 이 세션을 돌리고 있어서 이 창에는 보여 줄 수 없습니다. 다시 \
             시작하면 실행 중인 작업과 터미널, 에이전트가 띄운 서버가 끝나고, 대화는 이어집니다.",
            "그대로 두기",
            "끝내고 다시 시작",
        ),
    };
    // Which one, in the words of the list.
    let which = match question {
        Question::Delete(id, _) => app.sessions.title(id.as_str()),
        Question::End | Question::Restart | Question::RemovePlugin(_) => None,
    };
    let which = which.map(|title| label(title, theme::UI_STRONG, k.fg.neutral));
    let answered = question.clone();
    let buttons = vec![
        quiet(no, k).on_press(close).build(k).autofocus(),
        danger(yes, k)
            .on_press(move |app: &mut App, tx: &mut Tx| app.answer(answered.clone(), tx))
            .build(k),
    ];
    let card = Card::alert("ask", title)
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close);
    let content = col()
        .w_full()
        .gap(S3)
        .children(which)
        // A paragraph for each line of the words.
        .child(
            col().w_full().gap(S2).children(
                about
                    .split('\n')
                    .map(|line| paragraph(line, theme::NOTE, k.fg.neutral)),
            ),
        );
    framed(card, k, content, buttons, layers);
}

/// Asks for the name of a session.
fn name_it(name: &TextEdit, k: &Kit, layers: &mut Vec<El>) {
    let input = TextInput::new(name)
        .label("세션 이름")
        .placeholder("첫 메시지가 이름이 됩니다")
        .max_len(MAX_NAME)
        .on_edit_opt(|app: &mut App| match &mut app.dialog {
            Some(Dialog::Name(_, name)) => Some(name),
            _ => None,
        })
        .on_submit(App::rename)
        .autofocus();
    let buttons = vec![
        quiet("그대로 두기", k).on_press(close).build(k),
        primary("이름 저장", k).on_press(App::rename).build(k),
    ];
    let card = Card::new("name", "세션 이름 바꾸기")
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close);
    let content = col()
        .w_full()
        .gap(S2)
        .child(field(input, k))
        .child(paragraph(
            "비워 두면 첫 메시지가 이름이 됩니다.",
            theme::NOTE,
            k.fg.muted,
        ));
    framed(card, k, content, buttons, layers);
}

/// The most of the help to show in a window of this height, for lines whose middles are so far from
/// its top: as far as the middle of a line, so that a list with more below does not end as if it
/// were whole. None where all of it, which is `whole` high, fits.
fn help_most(window: f32, middles: &[f32], whole: f32) -> Option<f32> {
    // The margins of the window and the title of the dialog.
    let room = window - 2.0 * S4 - 58.0;
    let most = middles.iter().copied().take_while(|middle| *middle <= room);
    most.last().filter(|_| whole > room)
}

fn shortcuts(app: &App, window: f32, k: &Kit, layers: &mut Vec<El>) {
    let fixed = |caps: &[&str], does| {
        let caps = caps.iter().map(|cap| (*cap).to_owned());
        Some((caps.collect::<Vec<String>>(), does))
    };
    // What has no shortcut is not listed.
    let own = |id: &str, does| Some((choices::caps(app.choices.shortcut(id)?), does));
    let panels = [Side::Left, Side::Right, Side::Bottom].into_iter();
    let panels = panels.flat_map(|side| app.layout.on(side));
    let panels = panels.map(|panel| own(panel.id, panel.name));
    let groups = [
        (
            "대화",
            vec![
                fixed(&["Enter"], "보내기"),
                fixed(&["Shift", "Enter"], "줄바꿈"),
                fixed(&["/"], "맨 앞에 쓰면 명령 고르기"),
                fixed(&["Esc"], "작업 중단, 돌아가기"),
                fixed(&["Page Up"], "대화를 위로"),
                fixed(&["Page Down"], "대화를 아래로"),
                own("find", "대화에서 찾기"),
                own("dictate", "받아쓰기. Enter는 끝내고 Esc는 버립니다"),
            ],
        ),
        (
            "패널",
            // Memory is the second tab of a panel, so it has no icon to be listed by.
            panels.chain([own("memory", "기억")]).collect(),
        ),
        (
            "창",
            vec![
                own("new", "새 세션"),
                fixed(&["→"], "목록에서 세션 이름 바꾸기, 지우기"),
                own("settings", "설정"),
                own("help", "도움말과 단축키"),
            ],
        ),
    ];
    let (mut height, mut middles) = (0.0, Vec::new());
    let mut take = |tall: f32, line: bool| {
        middles.extend(line.then_some(height + tall / 2.0));
        height += tall;
    };
    let mut parts = Vec::new();
    for (title, rows) in groups {
        take(theme::SMALL.line_height + S1, true);
        let rows = rows.into_iter().flatten().map(|(caps, does)| {
            take(theme::HELP_ROW, true);
            let caps: Vec<&str> = caps.iter().map(String::as_str).collect();
            row()
                .w_full()
                .h(theme::HELP_ROW)
                .gap(S3)
                .center_y()
                .child(label(does, theme::UI, k.fg.neutral).grow(1.0))
                .child(keycaps(&caps, k))
        });
        let rows: Vec<El> = rows.collect();
        parts.push(section(title, None, k).child(col().w_full().children(rows)));
        take(theme::SECTION, false);
    }
    let card = Card::new("shortcuts", "도움말과 단축키")
        .width(theme::DIALOG)
        .close_label("닫기")
        .on_close_tx(close);
    let words = "작업 중에 창을 닫으면 작업은 끝까지 돕니다. 쉴 때 닫으면 터미널과 에이전트가 띄운 \
                 서버도 끝납니다.";
    let last = paragraph(words, theme::ABOUT, k.fg.muted);
    let whole = height + 2.0 * theme::ABOUT.line_height + S4;
    let content = col()
        .w_full()
        .gap(theme::SECTION)
        .children(parts)
        .child(last);
    let most = help_most(window, &middles, whole);

    framed_to(card, k, content, Vec::new(), (DIALOG_BODY, most), layers);
}

fn settings_card(app: &App, k: &Rc<Kit>, layers: &mut Vec<El>) {
    let shown = app.choices.shown();
    let card = Card::new("settings", "설정")
        .width(theme::SETTINGS)
        .close_label("닫기")
        // Esc ends the wait for a key before it closes the card.
        .on_close_tx(|app: &mut App, tx: &mut Tx| match app.choices.takes_key {
            Some(_) => app.change(Change::Capture(None), tx),
            None => app.close_dialog(tx),
        })
        .child(
            row()
                .w_full()
                .px(S4)
                .pb(S3)
                .child(settings::pages(shown.keys, k, App::ask)),
        );
    // Both pages are as high, so that the card stays as it is between them.
    let content = settings::view(&shown, k, App::ask).min_h(theme::SETTINGS_TALL - S4);
    let body = format!("{DIALOG_BODY} {}", usize::from(shown.keys));
    let most = Some(theme::SETTINGS_TALL);
    framed_to(card, k, content, Vec::new(), (&body, most), layers);
}

fn diagnosis_card(app: &App, k: &Rc<Kit>, layers: &mut Vec<El>) {
    let card = Card::new("doctor", "진단")
        .width(theme::DIALOG)
        .close_label("닫기")
        .on_close_tx(close);
    let checks = app.choices.checks.as_deref();
    let content = settings::diagnosis(
        checks,
        &app.choices.steps,
        |app: &mut App| &mut app.choices.steps,
        k,
    );
    let again = checks.map(|_| settings::diagnose_again(k, App::ask));
    framed(card, k, content, again.into_iter().collect(), layers);
}
