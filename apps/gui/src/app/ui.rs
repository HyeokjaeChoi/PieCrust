use std::rc::Rc;

use piecrust_client::{MAX_NAME, OFFER_WARNING, what_goes};

use super::choices::{self, words};
use super::panels::{self, Panel, Place, Side};
use super::{App, Dialog, Question};
use crate::features::approval;
use crate::pages::{chat, sessions, settings};
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    Color, Cx, Dialog as Card, El, HelpSide, Kit, MORE, Menu, MenuItem, Placement, ScrollSpec,
    TextEdit, TextInput, Tx, WRITE, button, card, choosing_button, col, danger, dialog_pops, dot,
    el, field, grip, icon_button, keycaps, kit, label, mark, panel, paragraph, primary, row,
    side_row, signed, waits_for_another,
};
use crate::shared::{Change, Request};

pub(super) fn view(app: &App, cx: &mut Cx<App>) -> El {
    let k = &kit(cx, app.choices.dark());
    cx.foreground(k.fg.neutral);
    cx.focus_ring(theme::RING, theme::RING, k.fg.accent);
    cx.help_look(theme::help_look(k));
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
                let place = Place {
                    width: place.width - gap(k),
                    ..place
                };
                sheet(k, (over.view)(app, k, place), false)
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
        columns.push(rail(app, k));
    }
    match &app.dialog {
        Some(Dialog::Link(address)) => ask_about(address, k, &mut layers),
        Some(Dialog::Offer(port, _)) => offer(*port, k, &mut layers),
        Some(Dialog::Shortcuts) => shortcuts(app, k, &mut layers),
        Some(Dialog::Ask(question)) => ask(app, question, k, &mut layers),
        Some(Dialog::Name(_, name)) => name_it(name, k, &mut layers),
        Some(Dialog::Settings) => settings_card(app, k, &mut layers),
        Some(Dialog::Doctor) => diagnosis_card(app, k, &mut layers),
        None => {}
    }
    if app.dialog.is_some() {
        dialog_pops(&mut layers);
    }
    sessions::menu(&app.sessions, k, App::sessions_port(), &mut layers);
    approval::view(
        &app.approval,
        app.chat.workspace(),
        cx.window_size(),
        k,
        App::approval_port(),
        &mut layers,
    );
    let band = approval::band(&app.approval, k, App::approval_port());
    // The ground of the window, which is a frame around the work in one look.
    let window = if k.crust { k.bg.basement } else { k.bg.default };
    // On every page for as long as it is on.
    let talk = app.chat.is_conversing().then(|| talking(app, k));
    el().w_full()
        .h_full()
        .fill(window.rest)
        .on_window_focus(|app: &mut App, active, _: &mut Tx| app.window_is_in_front(active))
        .on_paste(|app: &mut App, pasted, _: &mut Tx| panels::paste(app, pasted))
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
        .children(layers)
}

/// Says that the conversation by voice is on, and turns it off.
fn talking(app: &App, k: &Kit) -> El {
    let words = if app.chat.is_reading() {
        "음성 대화 · 읽는 중, Esc로 멈춥니다"
    } else {
        "음성 대화"
    };
    let off = button("음성 대화 끄기", k).on_press(|app: &mut App, tx: &mut Tx| {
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

/// What a sheet loses of the width of its column to the frame.
fn gap(k: &Kit) -> f32 {
    if k.crust { S2 } else { 0.0 }
}

/// What lies on the ground of the window: a sheet with the frame around it, where the look has
/// one.
fn sheet(k: &Kit, content: El, below: bool) -> El {
    if !k.crust {
        return content;
    }
    // The content is the sheet itself: a column in between would leave it no definite height.
    let sheet = content
        .grow(1.0)
        .min_h(0.0)
        .radius(k.radius.lg)
        .clip_rounded(k.radius.lg);
    let around = if below {
        col().w_full().grow(1.0).min_h(0.0).pb(S2)
    } else {
        col().h_full().pl(S2).py(S2)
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
        // The page and the column of the sessions have grounds of their own, and so has a sheet on
        // the frame. Two pages need a line.
        let line = if side != Side::Left && !k.crust {
            theme::HAIR
        } else {
            0.0
        };
        let around = if side == Side::Left { 0.0 } else { gap(k) };
        let place = Place {
            width: if below { across } else { size - line - around },
            inset,
            covers: false,
        };
        let view = (shown.view)(app, k, place);
        let view = match side {
            Side::Left => view.w(place.width),
            Side::Right => sheet(k, view.w(place.width), false),
            Side::Bottom => sheet(k, view, true),
        };
        let rule = el().fill(k.stroke.muted);
        let (content, rule, what) = if below {
            (col().w_full(), rule.w_full().h(line), "높이")
        } else {
            (row().h_full(), rule.w(line).h_full(), "너비")
        };
        let name = format!("{} {what}", shown.name);
        let range = layout.range(shown);
        let content = content.child(rule).child(view).child(grip(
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
    let (key, ground) = match side {
        Side::Left => ("left", k.bg.basement.rest),
        Side::Right => ("right", k.around().rest),
        Side::Bottom => ("bottom", k.around().rest),
    };
    panel(key, size, side, ground, content)
}

/// The icon of a panel: the only way to it beside its shortcut, and the way back.
fn opener(app: &App, k: &Kit, shown: &'static Panel, behind: Color) -> El {
    let sign = shown.sign.and_then(|sign| sign(app));
    let name = match &sign {
        Some(sign) => format!("{}, {}", shown.name, sign.words),
        None => shown.name.to_owned(),
    };
    let open = app.layout.shows(shown);
    let group = match shown.side {
        Side::Left => "chosen at the left",
        Side::Right => "chosen at the right",
        Side::Bottom => "chosen at the bottom",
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
    // Its count lies on the tile of the chosen one, or else on what is behind the icon.
    let ground = if open { k.bg.default.rest } else { behind };
    signed(k, shown.id, button, sign.as_ref(), ground).key(format!("icon of {}", shown.id))
}

/// The icons of the left side lie beside the buttons of the window, where a column of them would
/// have to begin.
fn openers(app: &App, k: &Kit, behind: Color) -> impl Iterator<Item = El> {
    let panels = app.layout.on(Side::Left);
    panels.map(move |panel| opener(app, k, panel, behind))
}

/// The icons of the right side. They stay where they are, whatever opens and closes beside them.
fn rail(app: &App, k: &Kit) -> El {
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
        // What stays at its foot, whatever the window has no height for, goes after this column.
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
                .children(
                    app.layout
                        .on(Side::Right)
                        .map(|panel| opener(app, k, panel, k.bg.basement.rest)),
                ),
        )
        // The icon of what lies at the bottom is down there, apart from the others.
        .items_center()
        .pb((theme::BAR - theme::BUTTON) / 2.0)
        .children(
            app.layout
                .on(Side::Bottom)
                .map(|panel| opener(app, k, panel, k.bg.basement.rest)),
        )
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
        .child(bar(place.inset).children(openers(app, k, k.bg.basement.rest)))
        .child(row().w_full().px(S2).child(new))
        .child(sessions::view(
            &app.sessions,
            app.waited,
            width,
            k,
            App::sessions_port(),
        ))
}

fn conversation(app: &App, k: &Rc<Kit>, inset: f32, alone: bool, layers: &mut Vec<El>) -> El {
    // In one look the bar says which session this is also beside the list, and where it works.
    let narrow_row = app.layout.row() < theme::ROOMY;
    let heading = |words: String| {
        label(words, theme::UI_STRONG, k.fg.neutral)
            .role("heading")
            .level(1)
            .key("title")
    };
    let session = || title(app).unwrap_or("새 대화").to_owned();
    // Until the user names a session, its name is only what was asked first, which stands right
    // below. The bar says the folder then, and the heading is still that of the session.
    let named = app.desk.id().is_some_and(|id| app.sessions.named(id));
    let unnamed = (k.form && !named).then(|| chat::folder_of(&app.chat));
    let (title, folder) = match unnamed.flatten() {
        Some((name, whole)) => (Some(heading(name).label(session()).help(whole)), Some(el())),
        None => {
            let folder = k.form.then(|| chat::headed(&app.chat, narrow_row, k));
            let folder = folder.flatten();
            // Or else the list beside it says which session this is.
            let title = (alone || folder.is_some()).then(|| heading(session()));
            (title, folder)
        }
    };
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
    // What the icons of the bar lie on.
    let lies = if chat::sheet(&app.chat, k) && !app.layout.narrow() {
        k.bg.default.rest
    } else {
        k.around().rest
    };
    let placed = folder.is_some();
    let head = bar(inset)
        .children(alone.then(|| openers(app, k, lies)).into_iter().flatten())
        .children(alone.then(|| new.build(k)));
    let head = match folder {
        Some(folder) => {
            // Where nothing stands before it, it starts where the words of an answer do.
            let column = theme::MEASURE + 2.0 * S4;
            let edge = S2 + S4 + ((app.layout.page() - 2.0 * S2 - column) / 2.0).max(0.0);
            let before = if alone { S1 } else { edge - inset };
            // The title has its room first, and the folder what is left.
            head.child(
                row()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(S2)
                    .center_y()
                    .children(title.map(|title| title.shrink().min_w(0.0).pl(before)))
                    .child(folder.w(0.0).grow(1.0)),
            )
        }
        None => head
            .children(title.map(|title| title.pl(S1)))
            .child(el().grow(1.0)),
    };
    let head = head
        // A title or an icon that comes with the sidebar is there at once, as the page is.
        .instant_changes()
        // A column of icons beside it has its own space.
        .pr(if app.layout.narrow() { S2 } else { 0.0 })
        .child(more(app, k, layers))
        .children(last.map(|last| opener(app, k, last, lies)))
        .children(below.map(|panel| opener(app, k, panel, lies)));
    let around = chat::Around {
        head,
        narrow: app.layout.narrow(),
        row: app.layout.row(),
        placed,
    };
    let view = chat::view(&app.chat, app.waited, around, k, App::chat_port(), layers);
    col()
        .key("conversation")
        .w_full()
        .min_h(0.0)
        .child(view.grow(1.0))
}

/// The name that the list has for it, or what was asked first.
fn title(app: &App) -> Option<&str> {
    let named = app.desk.id().and_then(|id| app.sessions.title(id));
    named.filter(|name| !name.is_empty()).or(app.chat.title())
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

fn close(app: &mut App, tx: &mut Tx) {
    app.close_dialog(tx);
}

/// The model chose the address and its words, so the whole address is shown before it is opened.
#[expect(clippy::disallowed_methods, reason = "this is the dialog that asks")]
fn ask_about(address: &str, k: &Kit, layers: &mut Vec<El>) {
    let target = address.to_owned();
    let buttons = row()
        .w_full()
        .gap(S2)
        .child(el().grow(1.0))
        .child(button("취소", k).on_press(close).build(k).autofocus())
        .child(
            primary("브라우저에서 열기", k)
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    close(app, tx);
                    if tx.open_url(&target).is_err() {
                        app.chat.say("이 주소는 열 수 없습니다");
                    }
                })
                .build(k),
        );
    let whole = paragraph(address, theme::CODE, k.fg.neutral)
        .key("address")
        .w_full()
        .px(S3)
        .py(S2)
        .radius(k.radius.md)
        .fill(k.bg.neutral_weak.rest);
    Card::alert("link", "이 주소를 열까요?")
        .open(true)
        .fit()
        .body_scrollable(true)
        .body_padded(true)
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close)
        .child(
            col()
                .w_full()
                .gap(S4)
                .child(paragraph(
                    "모델이 쓴 링크입니다. 주소를 확인하세요.",
                    theme::BODY,
                    k.fg.neutral,
                ))
                .child(whole)
                .child(buttons),
        )
        .build(k, layers);
}

/// Code in the sandbox wrote the page, and reaches it once it is open. So the user is told first,
/// and Enter agrees to nothing.
fn offer(port: u16, k: &Kit, layers: &mut Vec<El>) {
    let buttons = row()
        .w_full()
        .gap(S2)
        .child(el().grow(1.0))
        .child(button("취소", k).on_press(close).build(k).autofocus())
        .child(button("열기", k).on_press(App::offer).build(k));
    let server = format!("샌드박스 안의 서버 localhost:{port}");
    Card::alert("offer", "내 브라우저에서 열까요?")
        .open(true)
        .fit()
        .body_padded(true)
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close)
        .child(
            col()
                .w_full()
                .gap(S4)
                .child(
                    col()
                        .w_full()
                        .gap(S1)
                        .child(paragraph(server, theme::BODY_STRONG, k.fg.neutral))
                        .child(paragraph(OFFER_WARNING, theme::BODY, k.fg.neutral)),
                )
                .child(buttons),
        )
        .build(k, layers);
}

/// A question about the session. The answer that changes nothing has the keyboard, so that Enter
/// agrees to nothing. The approvals of the agent are not asked here.
fn ask(app: &App, question: &Question, k: &Kit, layers: &mut Vec<El>) {
    let (title, about, no, yes) = match question {
        Question::Delete(_, weighed) => (
            "이 세션을 지울까요?",
            &*what_goes(*weighed),
            "그대로 두기",
            "지우기",
        ),
        Question::End => (
            "이 세션을 끝낼까요?",
            "도는 작업과 에이전트가 띄운 서버가 바로 끝납니다. 대화는 남아서 목록에서 이어서 할 수 \
             있습니다.",
            "계속 두기",
            "끝내기",
        ),
        Question::Restart => (
            "세션을 다시 시작할까요?",
            "다른 빌드의 PieCrust가 이 세션을 돌리고 있어서 이 창에는 보여 줄 수 없습니다. 다시 \
             시작하면 도는 작업과 에이전트가 띄운 서버가 끝나고, 대화는 이어집니다.",
            "그대로 두기",
            "끝내고 다시 시작",
        ),
    };
    // Which one, in the words of the list.
    let which = match question {
        Question::Delete(id, _) => app.sessions.title(id.as_str()),
        Question::End | Question::Restart => None,
    };
    let which = which.map(|title| label(title, theme::BODY_STRONG, k.fg.neutral));
    let answered = question.clone();
    let buttons = row()
        .w_full()
        .gap(S2)
        .child(el().grow(1.0))
        .child(button(no, k).on_press(close).build(k).autofocus())
        .child(
            danger(yes, k)
                .on_press(move |app: &mut App, tx: &mut Tx| app.answer(answered.clone(), tx))
                .build(k),
        );
    Card::alert("ask", title)
        .open(true)
        .fit()
        .body_scrollable(true)
        .body_padded(true)
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close)
        .child(
            col()
                .w_full()
                .gap(S4)
                .child(
                    col()
                        .w_full()
                        .gap(S1)
                        .children(which)
                        // A paragraph for each line of the words.
                        .child(
                            col().w_full().gap(S2).children(
                                about
                                    .split('\n')
                                    .map(|line| paragraph(line, theme::BODY, k.fg.neutral)),
                            ),
                        ),
                )
                .child(buttons),
        )
        .build(k, layers);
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
    let buttons = row()
        .w_full()
        .gap(S2)
        .child(el().grow(1.0))
        .child(button("그대로 두기", k).on_press(close).build(k))
        .child(primary("이름 저장", k).on_press(App::rename).build(k));
    Card::new("name", "세션 이름 바꾸기")
        .open(true)
        .fit()
        .body_scrollable(true)
        .body_padded(true)
        .width(theme::DIALOG)
        .close_button(false)
        .on_close_tx(close)
        .child(
            col()
                .w_full()
                .gap(S4)
                .child(
                    col()
                        .w_full()
                        .gap(S2)
                        .child(field(input, k))
                        .child(paragraph(
                            "비워 두면 첫 메시지가 이름이 됩니다.",
                            theme::NOTE,
                            k.fg.muted,
                        )),
                )
                .child(buttons),
        )
        .build(k, layers);
}

fn shortcuts(app: &App, k: &Kit, layers: &mut Vec<El>) {
    let fixed: [(&[&str], &str); 7] = [
        (&["Enter"], "보내기"),
        (&["Shift", "Enter"], "줄바꿈"),
        (&["/"], "맨 앞에 쓰면 명령 고르기"),
        (&["Esc"], "작업 중단, 돌아가기. 쉴 때는 그대로"),
        (&["Page Up"], "대화를 위로"),
        (&["Page Down"], "대화를 아래로"),
        (&["→"], "목록에서 세션 이름 바꾸기, 지우기"),
    ];
    let fixed = fixed.map(|(caps, does)| {
        let caps = caps.iter().map(|cap| (*cap).to_owned());
        (caps.collect::<Vec<String>>(), does)
    });
    let mut rows = fixed.to_vec();
    let panels = [Side::Left, Side::Right, Side::Bottom].into_iter();
    let panels = panels.flat_map(|side| app.layout.on(side));
    let own = [
        ("new", "새 세션"),
        ("find", "대화에서 찾기"),
        (
            "dictate",
            "받아쓰기 켜기, 끝내기. Enter도 끝내고 Esc는 버립니다",
        ),
    ];
    let own = own
        .into_iter()
        .chain(panels.map(|panel| (panel.id, panel.name)));
    // Memory is the second tab of a panel, so it has no icon to be listed by.
    let own = own.chain([("memory", "기억"), ("settings", "설정"), ("help", "도움말")]);
    // What has no shortcut is not listed.
    rows.extend(
        own.filter_map(|(id, does)| Some((choices::caps(app.choices.shortcut(id)?), does))),
    );
    let rows = rows.into_iter().map(|(caps, does)| {
        let caps: Vec<&str> = caps.iter().map(String::as_str).collect();
        row()
            .w_full()
            .gap(S3)
            .center_y()
            .child(row().w(theme::KEYS).child(keycaps(&caps, k)))
            .child(paragraph(does, theme::UI, k.fg.neutral))
    });
    Card::new("shortcuts", "도움말과 단축키")
        .open(true)
        .fit()
        .body_scrollable(true)
        .body_padded(true)
        .width(theme::DIALOG)
        .close_label("닫기")
        .on_close_tx(close)
        .child(
            col().w_full().gap(S2).children(rows).child(
                paragraph(
                    "작업 중에 창을 닫으면 작업은 끝까지 돕니다. 쉴 때 닫으면 에이전트가 띄운 \
                     서버도 끝납니다.",
                    theme::NOTE,
                    k.fg.muted,
                )
                .pt(S2),
            ),
        )
        .build(k, layers);
}

fn settings_card(app: &App, k: &Rc<Kit>, layers: &mut Vec<El>) {
    let shown = app.choices.shown();
    let wide = app.layout.window.get() >= theme::SETTINGS + 2.0 * theme::S5;
    Card::new("settings", "설정")
        .open(true)
        .fit()
        .body_scrollable(true)
        .body_padded(true)
        .width(theme::SETTINGS)
        .close_label("닫기")
        // Esc ends the wait for a key before it closes the card.
        .on_close_tx(|app: &mut App, tx: &mut Tx| match app.choices.takes_key {
            Some(_) => app.change(Change::Capture(None), tx),
            None => app.close_dialog(tx),
        })
        .child(settings::view(&shown, wide, k, App::ask))
        .build(k, layers);
}

fn diagnosis_card(app: &App, k: &Rc<Kit>, layers: &mut Vec<El>) {
    Card::new("doctor", "진단")
        .open(true)
        .fit()
        .body_scrollable(true)
        .body_padded(true)
        .width(theme::DIALOG)
        .close_label("닫기")
        .on_close_tx(close)
        .child(settings::diagnosis(
            app.choices.checks.as_deref(),
            k,
            App::ask,
        ))
        .build(k, layers);
}
