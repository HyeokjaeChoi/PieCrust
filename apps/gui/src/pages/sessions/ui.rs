use std::rc::Rc;

use piecrust_client::{Command, Open, SessionEntry};

use super::model::{Line, Sessions, first_line};
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    El, GrowthSpec, Kit, ScrollSpec, Tx, button, col, el, label, paragraph, path, row, side_row,
    tag,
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
        None if waited => Some(
            col()
                .gap(S3)
                .items_start()
                .child(note(
                    "세션 목록이 아직 없습니다. 다시 읽기를 눌러 보세요.",
                    k.c.text_muted,
                ))
                .child(
                    button("다시 읽기", k)
                        .on_press(move |state: &mut S, tx: &mut Tx| {
                            (port.ask)(state, Request::List, tx);
                        })
                        .build(k),
                ),
        ),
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
            theme::SIDE_ROW,
            move |state, at| {
                let sessions = (port.get)(state);
                let id = |at: usize| sessions.entry(at).map_or("", |entry| entry.id.as_str());
                match sessions.lines.get(at) {
                    Some(Line::Workspace(first)) => format!("workspace {}", id(*first)).into(),
                    Some(Line::Entry(at)) => format!("session {}", id(*at)).into(),
                    None => "".into(),
                }
            },
            move |state, at| {
                let (k, sessions) = (&*of_row, (port.get)(state));
                match sessions.lines.get(at) {
                    Some(Line::Workspace(first)) => sessions
                        .entry(*first)
                        .map_or_else(el, |entry| workspace(k, sessions, entry)),
                    Some(Line::Entry(at)) => entry(k, sessions, *at, port),
                    None => el(),
                }
            },
        )
        .virtual_rows_version(sessions.version);
    page.scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .child(rows)
}

fn workspace(k: &Kit, sessions: &Sessions, entry: &SessionEntry) -> El {
    let whole = entry.workspace.as_str();
    let name = path(sessions.workspace_name(whole), theme::SMALL, k.c.text_faint);
    row()
        .w_full()
        .px(S2)
        .pt(S4)
        .pb(S1)
        .child(name.help(whole).label(whole).role("heading").level(2))
}

fn entry<S: 'static>(k: &Kit, sessions: &Sessions, at: usize, port: Port<S, Sessions>) -> El {
    let Some(entry) = sessions.entry(at) else {
        return el();
    };
    let prompt = first_line(entry).unwrap_or("(빈 대화)");
    let age = sessions.age(entry);
    let open = sessions.open.as_deref() == Some(entry.id.as_str());
    let state = match (entry.running, entry.approvals) {
        (false, _) => "끝남".to_owned(),
        (true, 0) => "실행 중".to_owned(),
        (true, waiting) => format!("승인 대기 {waiting}"),
    };
    let mut name = prompt.to_owned();
    for part in [open.then_some("지금 열린 세션"), Some(&state), Some(&age)]
        .into_iter()
        .flatten()
    {
        name = format!("{name}, {part}");
    }
    // What goes on matters more than when. Below a list of past times "ago" says nothing.
    let (aside, color) = match (entry.running, entry.approvals) {
        (false, _) => (age.trim_end_matches(" 전"), k.c.text_faint),
        (true, 0) => (&*state, k.c.info.fg),
        (true, _) => (&*state, k.c.warning.fg),
    };
    let id = entry.id.as_str().to_owned();
    let row = side_row(k, name)
        .child(label(prompt, theme::UI, k.c.text_base).grow(1.0))
        .child(tag(aside, theme::SMALL, color))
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
