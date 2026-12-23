use std::rc::Rc;

use piecrust_client::{Command, Open, SessionEntry};

use super::model::{Line, Sessions, first_line};
use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    El, GrowthSpec, Kit, ScrollSpec, Tx, col, el, label, paragraph, path, row, tag,
};
use crate::shared::{Port, Request};

const LIST: &str = "sessions";

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus_next_in(LIST, true);
}

/// `waited` is whether the start already took longer than anyone overlooks.
pub(crate) fn view<S: 'static>(
    sessions: &Sessions,
    waited: bool,
    k: &Rc<Kit>,
    port: Port<S, Sessions>,
) -> El {
    let page = col()
        .key(LIST)
        .role("navigation")
        .label("세션 목록")
        .w_full()
        .grow(1.0)
        .min_h(0.0);
    let note = |words: &str, color| paragraph(words, theme::SMALL, color);
    let note = match &sessions.entries {
        None if waited && sessions.waits => {
            Some(note("세션 목록을 불러오는 중입니다", k.c.text_muted))
        }
        None if waited => Some(note(
            "세션 목록이 아직 없습니다. 다시 읽기를 눌러 보세요.",
            k.c.text_muted,
        )),
        None => return page,
        Some(entries) if entries.is_empty() => Some(
            col()
                .gap(S1)
                .child(note("저장된 세션이 없습니다", k.c.text_base))
                .child(note(
                    "메시지를 보내면 그 대화가 여기에 남습니다.",
                    k.c.text_muted,
                )),
        ),
        Some(_) => None,
    };
    if let Some(note) = note {
        return page.px(S4).py(S2).child(note);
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
                let id = |at: usize| sessions.entry(at).map_or("", |entry| entry.id.as_str());
                match sessions.lines.get(at) {
                    Some(Line::Workspace(first)) => format!("workspace {}", id(*first)).into(),
                    Some(Line::Entry(at) | Line::Single(at)) => {
                        format!("session {}", id(*at)).into()
                    }
                    None => "".into(),
                }
            },
            move |state, at| {
                let (k, sessions) = (&*of_row, (port.get)(state));
                // A session of its own does not belong to the workspace above it.
                let apart = at > 0 && matches!(sessions.lines.get(at - 1), Some(Line::Entry(_)));
                match sessions.lines.get(at) {
                    Some(Line::Workspace(first)) => sessions
                        .entry(*first)
                        .map_or_else(el, |entry| workspace(k, entry)),
                    Some(Line::Entry(at)) => entry(k, sessions, *at, false, port),
                    Some(Line::Single(at)) if apart => col()
                        .w_full()
                        .pt(S4)
                        .child(entry(k, sessions, *at, true, port)),
                    Some(Line::Single(at)) => entry(k, sessions, *at, true, port),
                    None => el(),
                }
            },
        )
        .virtual_rows_version(sessions.version);
    page.scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .child(rows)
}

fn workspace(k: &Kit, entry: &SessionEntry) -> El {
    row().w_full().px(S2).pt(S4).pb(S1).child(
        path(
            entry.workspace.as_str(),
            theme::SMALL_STRONG,
            k.c.text_muted,
        )
        .role("heading")
        .level(2),
    )
}

fn entry<S: 'static>(
    k: &Kit,
    sessions: &Sessions,
    at: usize,
    names_workspace: bool,
    port: Port<S, Sessions>,
) -> El {
    let Some(entry) = sessions.entry(at) else {
        return el();
    };
    let prompt = first_line(entry).unwrap_or("(빈 대화)");
    let age = sessions.age(entry);
    let open = sessions.open.as_deref() == Some(entry.id.as_str());
    let workspace = entry.workspace.as_str();
    let folder = names_workspace.then(|| workspace.rsplit(['/', '\\']).next().unwrap_or(workspace));
    let state = match entry.approvals {
        0 => "실행 중".to_owned(),
        waiting => format!("승인 대기 {waiting}"),
    };
    let mut name = prompt.to_owned();
    for part in [
        names_workspace.then_some(workspace),
        open.then_some("지금 열린 세션"),
        Some(if entry.running { &*state } else { "끝남" }),
        Some(&age),
    ]
    .into_iter()
    .flatten()
    {
        name = format!("{name}, {part}");
    }
    let small = |words: &str| label(words, theme::SMALL, k.c.text_muted);
    let id = entry.id.as_str().to_owned();
    let row = col()
        .role("button")
        .label(name)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(theme::LIST_ROW)
        .px(S2)
        .justify_center()
        .items_start()
        .radius(k.radius.md)
        .hover(k.c.hover)
        .child(if open {
            label(prompt, theme::UI_STRONG, k.c.text_base)
        } else {
            label(prompt, theme::UI, k.c.text_base)
        })
        .child(
            row()
                .w_full()
                .gap(S1)
                .children(folder.map(|folder| small(folder).help(workspace)))
                .children(folder.map(|_| tag("·", theme::SMALL, k.c.text_muted)))
                .children(entry.running.then(|| running(k)))
                .children(
                    entry
                        .running
                        .then(|| tag(format!("{state} ·"), theme::SMALL, k.c.info.fg)),
                )
                .child(tag(age, theme::SMALL, k.c.text_muted)),
        )
        .on_press(move |state: &mut S, tx: &mut Tx| {
            (port.ask)(
                state,
                Request::Send(Command::Open(Open::Existing(id.clone()))),
                tx,
            );
        });
    if open {
        row.fill(k.alpha(k.c.text_base, theme::OPEN))
    } else {
        row
    }
}

fn running(k: &Kit) -> El {
    row().center().h(theme::SMALL.line_height).child(
        el().size(theme::DOT, theme::DOT)
            .radius(theme::DOT / 2.0)
            .fill(k.c.info.icon),
    )
}
