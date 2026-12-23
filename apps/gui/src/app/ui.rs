use std::rc::Rc;

use piecrust_client::State;
use piecrust_core::Turn;

use super::{App, Dialog, Question};
use crate::pages::{chat, diff, sessions};
use crate::shared::Request;
use crate::shared::kit::theme::{self, GAP, S1, S2, S3, S4};
use crate::shared::kit::{
    Anim, Button, ButtonVariant, Cx, Dialog as Card, El, Kit, SIDEBAR, Tx, button, col, el,
    icon_button, keycaps, kit, label, panel, paragraph, path, row, sheet, switched_on, tag,
    waits_for_another,
};

#[cfg(target_os = "macos")]
const KEYS: [&[&str]; 4] = [&["⌘", "B"], &["⇧", "⌘", "D"], &["⌘", "/"], &["⌘", "N"]];
#[cfg(not(target_os = "macos"))]
const KEYS: [&[&str]; 4] = [
    &["Ctrl", "B"],
    &["Ctrl", "Shift", "D"],
    &["Ctrl", "/"],
    &["Ctrl", "N"],
];

/// A shortcut in one word, as the system writes it.
fn keys(caps: &[&str]) -> String {
    caps.join(if cfg!(target_os = "macos") { "" } else { "+" })
}

pub(super) fn view(app: &App, cx: &mut Cx<App>) -> El {
    let k = &kit(cx);
    cx.foreground(k.c.text_base);
    cx.focus_ring(theme::RING, theme::RING, k.c.border_focus);
    let (width, _) = cx.window_size();
    let narrow = width < theme::TWO_COLUMNS;
    app.width.set(width);
    cx.titlebar_height(theme::BAR + 2.0 * GAP);
    // macOS draws the buttons of the window over the bar.
    let inset = cx.titlebar_inset().max(theme::S1) + S2;

    let sidebar = !narrow && app.layout.sidebar;
    let diff = app.layout.diff && !(narrow && app.layout.list);
    let both = diff && width >= theme::THREE_COLUMNS;
    let rest = if sidebar {
        width - theme::SIDEBAR
    } else {
        width
    };
    // The only page in the window fills it. Otherwise each lies on the ground as a sheet.
    let alone = !sidebar && !both;
    // The first column keeps clear of the window's own buttons.
    let first = match (sidebar, alone) {
        (true, _) => S4,
        (_, true) => inset,
        _ => inset - GAP,
    };
    let gap = if alone { 0.0 } else { GAP };
    let left = if sidebar { 0.0 } else { gap };
    let page = rest - left - gap;
    // The same sheet whatever lies beside it and on it, so that only its edges move.
    let page_on_ground = |page: El| {
        sheet(k, gap, page)
            .key("page")
            .pl(left)
            .pr(gap)
            .grow(1.0)
            .min_w(0.0)
            // It wraps once, not on every frame of a panel beside it.
            .hold_landing_width()
    };

    let mut columns = Vec::new();
    if !narrow {
        let list = sidebar.then(|| list(app, k, inset));
        columns.push(panel("sessions", theme::SIDEBAR, list));
    }
    if narrow && app.layout.list {
        columns.push(waits_for_another(list(app, k, inset).w_full()));
    } else if diff && !both {
        columns.push(page_on_ground(waits_for_another(changes(
            app,
            k,
            page,
            Some(first),
        ))));
    } else {
        let conversation = conversation(app, k, first, !sidebar);
        columns.push(page_on_ground(waits_for_another(conversation)));
        let width = (rest * theme::DIFF_SHARE).floor();
        let changes = both.then(|| {
            let page = sheet(k, gap, changes(app, k, width - GAP, None));
            page.pr(GAP)
        });
        columns.push(panel("diff", width, changes));
    }
    let mut layers = Vec::new();
    match &app.dialog {
        Some(Dialog::Link(address)) => ask_about(address, k, &mut layers),
        Some(Dialog::Shortcuts) => shortcuts(k, &mut layers),
        Some(Dialog::Ask(question)) => ask(*question, k, &mut layers),
        None => {}
    }
    // M3: `features::approval` goes on top of all of this.
    el().w_full()
        .h_full()
        .fill(k.c.bg_deep)
        .child(row().w_full().h_full().children(columns))
        .children(layers)
}

fn bar(inset: f32) -> El {
    row()
        .w_full()
        .h(theme::BAR)
        .pl(inset)
        .pr(S3)
        .gap(S2)
        .center_y()
        .window_drag()
}

fn sidebar_button(app: &App, k: &Kit) -> El {
    let narrow = app.width.get() < theme::TWO_COLUMNS;
    icon_button(&SIDEBAR, "세션 목록")
        .shortcut(keys(KEYS[0]))
        .press_on_return(true)
        .on_press(App::show_sessions)
        .build(k)
        // The list itself shows that it is open. The button needs no ground of its own.
        .expanded(if narrow {
            app.layout.list
        } else {
            app.layout.sidebar
        })
}

fn list(app: &App, k: &Rc<Kit>, inset: f32) -> El {
    let title = tag("세션", theme::UI_STRONG, k.c.text_base);
    let help = Button::new("도움말")
        .variant(ButtonVariant::Ghost)
        .press_on_return(true)
        .shortcut(keys(KEYS[2]))
        .on_press(|app: &mut App| app.dialog = Some(Dialog::Shortcuts));
    let ghost = |words: &str, request: fn() -> Request| {
        Button::new(words)
            .variant(ButtonVariant::Ghost)
            .press_on_return(true)
            .on_press(move |app: &mut App, tx: &mut Tx| app.ask(request(), tx))
    };
    let new = ghost("새 세션", || Request::New).shortcut(keys(KEYS[3]));
    let again = ghost("다시 읽기", || Request::List);
    col()
        .key("sidebar")
        .h_full()
        .min_h(0.0)
        .pt(GAP)
        .child(
            bar(inset)
                .child(sidebar_button(app, k))
                .child(title.role("heading").level(1))
                .child(el().grow(1.0))
                .child(new.build(k)),
        )
        .child(sessions::view(
            &app.sessions,
            app.waited,
            k,
            App::sessions_port(),
        ))
        .child(
            row()
                .w_full()
                .px(S1)
                .py(S2)
                .child(help.build(k))
                .child(el().grow(1.0))
                .child(again.build(k)),
        )
}

fn conversation(app: &App, k: &Rc<Kit>, inset: f32, alone: bool) -> El {
    let title = app.chat.title().unwrap_or("새 대화");
    let title = label(title, theme::UI_STRONG, k.c.text_base)
        .role("heading")
        .level(1);
    // A narrow bar has room for one of them, and the title tells sessions apart.
    let workspace = if app.width.get() < theme::TWO_COLUMNS {
        el()
    } else {
        path(app.chat.workspace(), theme::SMALL, k.c.text_muted)
            // It would slide along when another session has a longer title.
            .frame_motion(Anim::INSTANT)
    };
    let shown = app.layout.diff;
    let diff = button("바뀐 내용", k)
        .shortcut(keys(KEYS[1]))
        .pressed(shown)
        .on_press(move |app: &mut App, tx: &mut Tx| app.show_diff(!shown, tx))
        .build(k);
    let diff = if shown {
        diff.fill(switched_on(k))
    } else {
        diff
    };
    let lives = app.desk.state() == State::Attached && app.chat.turn() != Turn::Ended;
    let end = lives.then(|| {
        button("세션 종료", k)
            .on_press(|app: &mut App| app.dialog = Some(Dialog::Ask(Question::End)))
            .build(k)
            .key("end")
    });
    col()
        .key("conversation")
        .w_full()
        .min_h(0.0)
        .child(
            bar(inset)
                .children(alone.then(|| sidebar_button(app, k)))
                .child(
                    row()
                        .key("title")
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(S2)
                        .center_y()
                        .child(title)
                        .child(workspace.grow(1.0)),
                )
                .children(end)
                .child(diff.key("show diff")),
        )
        .child(chat::view(&app.chat, app.waited, k, App::chat_port()).grow(1.0))
}

fn changes(app: &App, k: &Rc<Kit>, width: f32, covers: Option<f32>) -> El {
    col().key("changes").min_h(0.0).w(width).child(diff::view(
        app,
        k,
        App::diff_port(),
        width,
        covers,
    ))
}

fn close(app: &mut App, tx: &mut Tx) {
    app.dialog = None;
    chat::focus(tx);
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
            button("브라우저에서 열기", k)
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    close(app, tx);
                    if tx.open_url(&target).is_err() {
                        app.chat.say("이 주소는 열 수 없습니다");
                    }
                })
                .build(k),
        );
    let whole = paragraph(address, theme::CODE, k.c.text_base)
        .key("address")
        .w_full()
        .px(S3)
        .py(S2)
        .radius(k.radius.md)
        .fill(k.c.layer_01);
    Card::alert("link", "이 주소를 열까요?")
        .open(true)
        .fit()
        .body_padded(true)
        .width(theme::DIALOG)
        .close_label("닫기")
        .on_close_tx(close)
        .child(
            col()
                .w_full()
                .gap(S4)
                .child(paragraph(
                    "모델이 쓴 링크입니다. 주소를 확인하세요.",
                    theme::BODY,
                    k.c.text_base,
                ))
                .child(whole)
                .child(buttons),
        )
        .build(k, layers);
}

/// A question about the session. The answer that changes nothing has the keyboard, so that Enter
/// agrees to nothing. The approvals of M3 are not asked here.
fn ask(question: Question, k: &Kit, layers: &mut Vec<El>) {
    let (title, about, no, yes) = match question {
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
    let buttons = row()
        .w_full()
        .gap(S2)
        .child(el().grow(1.0))
        .child(button(no, k).on_press(close).build(k).autofocus())
        .child(
            button(yes, k)
                .variant(ButtonVariant::Danger)
                .on_press(move |app: &mut App, tx: &mut Tx| app.answer(question, tx))
                .build(k),
        );
    Card::alert("ask", title)
        .open(true)
        .fit()
        .body_padded(true)
        .width(theme::DIALOG)
        .close_label("닫기")
        .on_close_tx(close)
        .child(
            col()
                .w_full()
                .gap(S4)
                .child(paragraph(about, theme::BODY, k.c.text_base))
                .child(buttons),
        )
        .build(k, layers);
}

fn shortcuts(k: &Kit, layers: &mut Vec<El>) {
    let rows = [
        (&["Enter"][..], "보내기"),
        (&["Shift", "Enter"], "줄바꿈"),
        (&["Esc"], "작업 중단, 돌아가기. 쉴 때는 그대로"),
        (&["Page Up"], "대화를 위로"),
        (&["Page Down"], "대화를 아래로"),
        (KEYS[3], "새 세션"),
        (KEYS[0], "세션 목록"),
        (KEYS[1], "바뀐 내용"),
        (KEYS[2], "도움말"),
    ];
    let rows = rows.map(|(caps, does)| {
        row()
            .w_full()
            .gap(S3)
            .center_y()
            .child(row().w(theme::KEYS).child(keycaps(caps, k)))
            .child(label(does, theme::UI, k.c.text_base))
    });
    Card::new("shortcuts", "도움말")
        .open(true)
        .fit()
        .body_padded(true)
        .width(theme::DIALOG)
        .close_label("닫기")
        .on_close_tx(close)
        .child(col().w_full().gap(S2).children(rows).child(paragraph(
            "작업 중에 창을 닫으면 작업은 끝까지 돕니다. 쉴 때 닫으면 에이전트가 띄운 서버도 \
                     끝납니다.",
            theme::UI,
            k.c.text_muted,
        )))
        .build(k, layers);
}
