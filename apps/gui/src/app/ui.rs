use std::rc::Rc;

use super::{App, Dialog};
use crate::pages::{chat, diff, sessions};
use crate::shared::kit::theme::{self, S2, S3, S4};
use crate::shared::kit::{
    Button, ButtonVariant, Cx, Dialog as Card, El, Kit, SIDEBAR, Tx, col, el, icon_button, kit,
    label, paragraph, row, tag,
};

#[cfg(target_os = "macos")]
const KEYS: [&str; 3] = ["⌘B", "⇧⌘D", "⌘/"];
#[cfg(not(target_os = "macos"))]
const KEYS: [&str; 3] = ["Ctrl+B", "Ctrl+Shift+D", "Ctrl+/"];

pub(super) fn view(app: &App, cx: &mut Cx<App>) -> El {
    let k = &kit(cx);
    cx.foreground(k.c.text_base);
    cx.focus_ring(theme::RING, theme::RING, k.c.border_focus);
    let (width, _) = cx.window_size();
    let narrow = width < theme::TWO_COLUMNS;
    app.width.set(width);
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
    // The first column keeps clear of the window's own buttons.
    let first = if sidebar { theme::S3 } else { inset };

    let mut columns = Vec::new();
    if sidebar || (narrow && app.layout.list) {
        let list = list(app, k, inset);
        columns.push(if sidebar {
            list.w(theme::SIDEBAR)
        } else {
            list.w_full()
        });
    }
    if narrow && app.layout.list {
        // It is the only page.
    } else {
        if both || !diff {
            columns.push(conversation(app, k, first, !sidebar).grow(1.0).min_w(0.0));
        }
        if diff {
            let width = if both {
                (rest * theme::DIFF_SHARE).floor()
            } else {
                rest
            };
            columns.push(changes(app, k, width, (!both).then_some(first)));
        }
    }
    let mut layers = Vec::new();
    match &app.dialog {
        Some(Dialog::Link(address)) => ask_about(address, k, &mut layers),
        Some(Dialog::Shortcuts) => shortcuts(k, &mut layers),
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
        .shortcut(KEYS[0])
        .expanded(if narrow {
            app.layout.list
        } else {
            app.layout.sidebar
        })
        .press_on_return(true)
        .on_press(App::show_sessions)
        .build(k)
}

fn list(app: &App, k: &Rc<Kit>, inset: f32) -> El {
    let title = tag("세션", theme::UI_STRONG, k.c.text_base);
    let help = quiet("도움말")
        .variant(ButtonVariant::Ghost)
        .shortcut(KEYS[2])
        .on_press(|app: &mut App| app.dialog = Some(Dialog::Shortcuts));
    col()
        .key("sidebar")
        .h_full()
        .min_h(0.0)
        .child(
            bar(inset)
                .child(sidebar_button(app, k))
                .child(title.role("heading").level(1)),
        )
        .child(sessions::view(&app.sessions, k, App::sessions_port()))
        .child(row().w_full().px(S2).py(S2).child(help.build(k)))
}

fn conversation(app: &App, k: &Rc<Kit>, inset: f32, button: bool) -> El {
    let title = app.chat.title().unwrap_or("새 대화");
    let title = label(title, theme::UI_STRONG, k.c.text_base)
        .role("heading")
        .level(1);
    let workspace = label(app.chat.workspace(), theme::SMALL, k.c.text_muted);
    let shown = app.layout.diff;
    let diff = Button::new("바뀐 내용")
        .variant(ButtonVariant::Ghost)
        .shortcut(KEYS[1])
        .pressed(shown)
        .press_on_return(true)
        .on_press(move |app: &mut App, tx: &mut Tx| app.show_diff(!shown, tx));
    col()
        .key("conversation")
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_base)
        .child(
            bar(inset)
                .children(button.then(|| sidebar_button(app, k)))
                .child(title)
                .child(workspace.grow(1.0))
                .child(diff.build(k)),
        )
        .child(chat::view(&app.chat, k, App::chat_port()).grow(1.0))
}

fn changes(app: &App, k: &Rc<Kit>, width: f32, covers: Option<f32>) -> El {
    col()
        .key("changes")
        .h_full()
        .min_h(0.0)
        .w(width)
        .child(diff::view(app, k, App::diff_port(), width, covers))
}

fn quiet(name: &str) -> Button {
    Button::new(name).press_on_return(true)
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
        .child(quiet("취소").on_press(close).build(k).autofocus())
        .child(
            quiet("브라우저에서 열기")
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
        .radius(k.radius.lg)
        .fill(k.c.bg_base);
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

fn shortcuts(k: &Kit, layers: &mut Vec<El>) {
    let rows = [
        ("Enter", "보내기"),
        ("Shift+Enter", "줄바꿈"),
        ("Esc", "작업 중단"),
        ("Page Up, Page Down", "대화 넘기기"),
        (KEYS[0], "세션 목록"),
        (KEYS[1], "바뀐 내용"),
        (KEYS[2], "도움말"),
    ];
    let rows = rows.map(|(keys, does)| {
        row()
            .w_full()
            .gap(S3)
            .child(tag(keys, theme::UI, k.c.text_muted).w(theme::KEYS))
            .child(label(does, theme::UI, k.c.text_base))
    });
    Card::new("shortcuts", "도움말")
        .open(true)
        .fit()
        .body_padded(true)
        .width(theme::DIALOG)
        .close_label("닫기")
        .on_close_tx(close)
        .child(col().w_full().gap(S2).children(rows))
        .build(k, layers);
}
