use std::rc::Rc;

use super::model::{Line, Sessions};
use crate::shared::kit::theme::{self, S1, S2, S3};
use crate::shared::kit::{El, GrowthSpec, Kit, ScrollSpec, Tx, col, el, label, row};
use crate::shared::link::{Command, SessionEntry};
use crate::shared::{Port, Request};

const LIST: &str = "sessions";

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus_next_in(LIST, true);
}

pub(crate) fn view<S: 'static>(sessions: &Sessions, k: &Rc<Kit>, port: Port<S, Sessions>) -> El {
    let page = col()
        .key(LIST)
        .role("navigation")
        .label("세션 목록")
        .w_full()
        .grow(1.0)
        .min_h(0.0);
    let note = match &sessions.entries {
        None => Some("세션 목록을 불러오는 중입니다"),
        Some(entries) if entries.is_empty() => Some("저장된 세션이 없습니다"),
        Some(_) => None,
    };
    if let Some(note) = note {
        return page
            .px(S3)
            .py(S2)
            .child(label(note, theme::SMALL, k.c.text_muted));
    }
    let of_row = k.clone();
    let rows = col()
        .w_full()
        .px(S2)
        .focus_group()
        .growth(GrowthSpec::default())
        .virtual_rows::<S>(
            sessions.lines.len(),
            theme::LIST_ROW,
            move |state, at| {
                let sessions = (port.get)(state);
                match sessions.lines.get(at) {
                    Some(Line::Workspace(first)) => format!("workspace {first}").into(),
                    Some(Line::Entry(at)) => {
                        let id = sessions.entry(*at).map_or("", |entry| entry.id.as_str());
                        format!("session {id}").into()
                    }
                    None => "".into(),
                }
            },
            move |state, at| {
                let (k, sessions) = (&*of_row, (port.get)(state));
                match sessions.lines.get(at) {
                    Some(Line::Workspace(first)) => sessions
                        .entry(*first)
                        .map_or_else(el, |entry| workspace(k, entry)),
                    Some(Line::Entry(at)) => sessions.entry(*at).map_or_else(el, |entry| {
                        self::entry(k, entry, &sessions.age(entry), port)
                    }),
                    None => el(),
                }
            },
        )
        .virtual_rows_version(sessions.version);
    page.scroll(ScrollSpec::default()).child(rows)
}

fn workspace(k: &Kit, entry: &SessionEntry) -> El {
    row().w_full().px(S2).pt(S3).pb(S1).child(
        label(
            entry.workspace.as_str(),
            theme::SMALL_STRONG,
            k.c.text_muted,
        )
        .role("heading")
        .level(2),
    )
}

fn entry<S: 'static>(k: &Kit, entry: &SessionEntry, age: &str, port: Port<S, Sessions>) -> El {
    let prompt = entry.first_prompt.as_str();
    let prompt = prompt.lines().find(|line| !line.trim().is_empty());
    let prompt = prompt.unwrap_or("(빈 대화)");
    let (state, color, does) = if entry.running {
        ("실행 중", k.c.info.fg, "붙기")
    } else {
        ("끝남", k.c.text_muted, "다시 열기")
    };
    let id = entry.id.clone();
    col()
        .role("button")
        .label(format!("{prompt}, {state}, {age}, {does}"))
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(theme::LIST_ROW)
        .px(S2)
        .justify_center()
        .items_start()
        .radius(k.radius.md)
        .hover(k.c.hover)
        .child(label(prompt, theme::UI, k.c.text_base))
        // The count of waiting approvals goes to the end of this line (M3).
        .child(
            row()
                .w_full()
                .gap(S1)
                .children(entry.running.then(|| running(k)))
                .child(label(state, theme::SMALL, color))
                .child(label(format!("· {age}"), theme::SMALL, k.c.text_muted)),
        )
        .on_press(move |state: &mut S, tx: &mut Tx| {
            (port.ask)(state, Request::Send(Command::OpenSession(id.clone())), tx);
        })
}

fn running(k: &Kit) -> El {
    row().center().h(theme::SMALL.line_height).child(
        el().size(theme::DOT, theme::DOT)
            .radius(theme::DOT / 2.0)
            .fill(k.c.info.icon),
    )
}
