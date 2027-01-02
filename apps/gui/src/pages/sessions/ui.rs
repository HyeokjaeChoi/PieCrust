use std::rc::Rc;

use piecrust_client::{Command, Kept, NOT_LISTED, Open, SessionEntry, SessionId};
use piecrust_core::Text;
use piecrust_core::find::Words;

use super::model::{Line, Sessions};
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    El, FocusGroupAxis, GrowthSpec, InputMode, Key, Kit, LiveRegion, MORE, MenuItem, PointerPress,
    ScrollSpec, TextInput, Tx, col, context_menu, edged, el, icon_button, label, paragraph, path,
    row, search_field, secondary, side_row, tag,
};
use crate::shared::{Port, Request};

const LIST: &str = "sessions";
const FIELD: &str = "words for all sessions";
/// Characters before the words in the line that was found. More would push them out of the column.
const BEFORE: usize = 10;

pub(crate) fn focus(tx: &mut Tx) {
    tx.focus_next_in(LIST, tx.by_keys());
}

/// Back to the session that something was asked about.
pub(crate) fn focus_on(id: &SessionId, tx: &mut Tx) {
    tx.focus(row_key(id), true);
}

fn row_key(id: &SessionId) -> String {
    format!("row of {}", id.as_str())
}

fn menu_key(id: &SessionId) -> String {
    format!("menu of {}", id.as_str())
}

/// The field for the words, and what came of the last request, above the list.
fn search<S: 'static>(sessions: &Sessions, k: &Kit, port: Port<S, Sessions>) -> El {
    let get_mut = port.get_mut;
    let clear = move |state: &mut S| {
        let sessions = get_mut(state);
        sessions.field.clear();
        sessions.typed();
    };
    let mut input = TextInput::new(&sessions.field)
        .label("모든 세션에서 찾기")
        .placeholder("모든 세션에서 찾기")
        .input_mode(InputMode::Search)
        .leading_icon(k.glyph.search)
        .on_edit(move |state: &mut S| &mut get_mut(state).field)
        .on_change(move |state: &mut S, _| get_mut(state).typed())
        .on_submit(move |state: &mut S, tx| {
            let sessions = get_mut(state);
            match sessions.search() {
                Some(command) => (port.ask)(state, Request::Send(command), tx),
                // It is all there.
                None => focus(tx),
            }
        })
        .on_key_preview(move |state: &mut S, key, tx| {
            let sessions = (port.get)(state);
            if sessions.field.is_composing() {
                return false;
            }
            match key.key {
                Key::Escape if !sessions.field.text.is_empty() => clear(state),
                Key::Escape => {
                    (port.ask)(state, Request::Leave, tx);
                    tx.instant();
                }
                Key::Down => focus(tx),
                _ => return false,
            }
            true
        });
    if !sessions.field.text.is_empty() {
        input = input
            .clear_button()
            .clear_button_label("모두 보기")
            .on_action(move |state: &mut S, tx| {
                clear(state);
                tx.focus(FIELD, false);
            });
    }
    let note = sessions.note.as_ref().map(Text::as_str);
    let note = note.map(|note| {
        paragraph(note, theme::NOTE, k.fg.muted)
            .key("note")
            .px(S2)
            .pt(S2)
    });
    col()
        .w_full()
        .px(S2)
        .pt(S1)
        .child(search_field(input, k, FIELD))
        .child(
            col()
                .role("status")
                .live_region(LiveRegion::Polite)
                .w_full()
                .children(note),
        )
}

/// What can be done with one session, at the place where the user asked for it. It is a layer of
/// the window.
pub(crate) fn menu<S: 'static>(
    sessions: &Sessions,
    k: &Kit,
    port: Port<S, Sessions>,
    layers: &mut Vec<El>,
) {
    let asks = |name: &str, request: fn(SessionId) -> Request| {
        let id = sessions.menu.as_ref().map(|(id, _)| id.clone());
        MenuItem::new(name).on_select_tx(move |state: &mut S, tx: &mut Tx| {
            (port.get_mut)(state).close_menu();
            if let Some(id) = id.clone() {
                (port.ask)(state, request(id), tx);
            }
        })
    };
    let at = sessions.menu.as_ref().map(|(_, at)| *at);
    // It has a place in the window instead of a trigger.
    let _trigger = context_menu("menu of a session", el(), at)
        .label("세션 메뉴")
        .min_width(theme::MENU)
        .on_close(move |state: &mut S| (port.get_mut)(state).close_menu())
        .item(asks("이름 바꾸기…", Request::Name))
        .item(asks("내보내기…", Request::Export))
        .separator()
        .item(
            asks("세션 지우기…", |id| {
                Request::Send(Command::Kept(Kept::Weigh(id)))
            })
            .danger(true),
        )
        .build(k, layers);
}

/// The list and the field above it.
pub(crate) fn view<S: 'static>(
    sessions: &Sessions,
    waited: bool,
    // A session is being opened, and the list comes after it.
    opening: bool,
    // That of a row of the list.
    width: f32,
    k: &Rc<Kit>,
    port: Port<S, Sessions>,
) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // Nothing to look through yet.
        .children(
            sessions
                .entries
                .as_ref()
                .filter(|entries| !entries.is_empty())
                .map(|_| search(sessions, k, port)),
        )
        .child(list(sessions, waited, opening, width, k, port))
}

/// `waited` is whether the start already took longer than anyone overlooks.
fn list<S: 'static>(
    sessions: &Sessions,
    waited: bool,
    opening: bool,
    width: f32,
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
    let note = |words: &str, color| paragraph(words, theme::NOTE, color);
    let note = match &sessions.entries {
        None if sessions.unread => Some(
            col()
                .gap(S3)
                .items_start()
                .child(note(NOT_LISTED, k.fg.muted))
                .child(
                    secondary("다시 읽기", k)
                        .on_press(move |state: &mut S, tx: &mut Tx| {
                            (port.ask)(state, Request::List, tx);
                        })
                        .build(k),
                ),
        ),
        // While it is on its way, a moment shows nothing.
        None if waited && (sessions.waits || opening) => Some(note("불러오는 중", k.fg.muted)),
        None => return page,
        Some(entries) if entries.is_empty() => Some(
            col()
                .gap(S1)
                .child(note("저장된 세션이 없습니다", k.fg.neutral))
                .child(note(
                    "메시지를 보내면 그 대화가 여기에 남습니다.",
                    k.fg.muted,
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
        .focus_group_axis(FocusGroupAxis::Vertical)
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
                    Some(Line::Entry(at)) => entry(k, sessions, *at, width, port),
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
    // Quieter than the sessions under it, which are what the list is for.
    let name = path(sessions.workspace_name(whole), theme::SMALL, k.fg.subtle);
    row()
        .w_full()
        .px(S2)
        .pt(S4)
        .pb(S1)
        .child(name.help(whole).label(whole).role("heading").level(2))
}

fn entry<S: 'static>(
    k: &Kit,
    sessions: &Sessions,
    at: usize,
    width: f32,
    port: Port<S, Sessions>,
) -> El {
    let Some(entry) = sessions.entry(at) else {
        return el();
    };
    let title = Some(entry.title()).filter(|title| !title.is_empty());
    let title = title.unwrap_or_else(|| "(빈 대화)".into());
    let title = title.as_ref();
    let hit = sessions.hit(&entry.id);
    let words = hit.map(|(words, _)| words);
    let line = hit.and_then(|(words, line)| match line {
        // The title says it already.
        Some(line) if line.as_str().trim() == title => None,
        Some(line) => Some(near(words, line.as_str())),
        None => Some("이름에 있습니다".to_owned()),
    });
    let age = sessions.age(entry);
    let open = sessions.open.as_deref() == Some(entry.id.as_str());
    // What its process has said, and never words from inside. Of another session nobody here knows
    // whether a run goes on, only that its process lives.
    let state = match (entry.running, entry.approvals) {
        (false, _) => Some("끝남".to_owned()),
        (true, 0) if !open => Some("열려 있음".to_owned()),
        (true, 0) => sessions.works.then(|| "실행 중".to_owned()),
        (true, waiting) => Some(format!("승인 대기 {waiting}")),
    };
    let mut name = title.to_owned();
    for part in [
        open.then_some("지금 열린 세션"),
        state.as_deref(),
        Some(&age),
        line.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        name = format!("{name}, {part}");
    }
    // What goes on matters more than when.
    let aside = match state.filter(|_| entry.running) {
        // "1일" alone reads as a date.
        None => tag(age, theme::SMALL, k.fg.subtle),
        Some(state) if entry.approvals > 0 => tag(state, theme::SMALL, k.fg.warning),
        Some(state) if open => tag(state, theme::SMALL, k.fg.accent),
        Some(state) => tag(state, theme::SMALL, k.fg.subtle),
    };
    let ink = if open || entry.running {
        k.fg.neutral
    } else {
        k.fg.muted
    };
    let found = |text: El| match words {
        Some(words) => text.highlight_texts(|text| {
            let found = words.find(text);
            found
                .map(|range| k.find_highlight(range, false))
                .collect::<Vec<_>>()
        }),
        None => text,
    };
    let has_menu = sessions
        .menu
        .as_ref()
        .is_some_and(|(id, _)| *id == entry.id);
    // The menu takes the place of the time while the pointer is here.
    let (rest, hovered) = if has_menu { (0.0, 0.0) } else { (1.0, 0.0) };
    let first = row()
        .w_full()
        .gap(S2)
        .center_y()
        .child(found(label(title, theme::UI, ink)).grow(1.0))
        .child(aside.group_opacity(rest, hovered));
    let second = line.map(|line| found(label(line, theme::SMALL, k.fg.muted)));
    let height = if second.is_some() {
        theme::FOUND_ROW
    } else {
        theme::SIDE_ROW
    };
    let (id, of_menu, of_key) = (entry.id.clone(), entry.id.clone(), entry.id.clone());
    // The chosen one lets the page through.
    let ground = if open { k.bg.default } else { k.bg.basement };
    let words = row().child(col().grow(1.0).min_w(0.0).child(first).children(second));
    let line = side_row(k, ground, name, width, words);
    let line = if open { edged(k, line) } else { line };
    let line = line
        .key(row_key(&entry.id))
        .h(height)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            let open = Open::Existing(id.as_str().to_owned());
            (port.ask)(state, Request::Send(Command::Open(open)), tx);
        })
        .on_secondary_press(move |state: &mut S, at, _| {
            (port.get_mut)(state).menu = Some((of_menu.clone(), at));
        })
        // The button of the menu takes no part in the arrows and has no stop of its own.
        .on_key(move |_: &mut S, key, tx| {
            let opens = key.key == Key::Right;
            if opens {
                open_menu(port, &of_key, tx);
            }
            opens
        });
    let line = match (open, has_menu) {
        (true, _) => line.fill(ground.rest),
        (false, true) => line.fill(ground.hover),
        (false, false) => line,
    };
    let id = entry.id.clone();
    let (rest, hovered) = if has_menu { (1.0, 1.0) } else { (0.0, 1.0) };
    let more = icon_button(k, &MORE, "이름 바꾸기, 내보내기, 지우기")
        .label(format!("{title} 메뉴"))
        .on_press(move |_: &mut S, tx: &mut Tx| open_menu(port, &id, tx))
        .build(k)
        .key(menu_key(&entry.id))
        .focusable(false)
        .pin(None, Some(0.0), Some(0.0), None)
        .group_opacity(rest, hovered);
    // The line paints its own hover, which would make it the group of what stands in it: one
    // group with the row, so that the button and what makes room for it change together.
    let group = row_key(&entry.id);
    let line = line.hover_group_shared(group.clone());
    row()
        .w_full()
        .hover_group_shared(group)
        .child(line)
        .child(more)
}

/// Below its button.
fn open_menu<S: 'static>(port: Port<S, Sessions>, id: &SessionId, tx: &mut Tx) {
    let id = id.clone();
    tx.read_layout(menu_key(&id), move |state: &mut S, place, _| {
        if let Some([x, y, _, height]) = place {
            let y = y + height;
            (port.get_mut)(state).menu = Some((id, PointerPress { x, y }));
        }
    });
}

/// The line from shortly before the words on, so that they are in sight.
fn near(words: &Words, line: &str) -> String {
    let start = words.find(line).next().map_or(0, |found| found.start);
    let before = line.get(..start).unwrap_or("");
    let cut = before.char_indices().rev().nth(BEFORE).map(|(at, _)| at);
    match cut.and_then(|at| line.get(at..)) {
        Some(rest) => format!("…{rest}"),
        None => line.to_owned(),
    }
}
