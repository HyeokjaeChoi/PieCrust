use std::rc::Rc;

use piecrust_client::browser::ToBrowser;
use piecrust_client::files::{Files, Kind, Mark};
use piecrust_client::{Opened, Row, RowEntry};
use piecrust_core::Sourced;

use super::model::Page;
use crate::shared::kit::theme::{self, S1, S2, S3, S4};
use crate::shared::kit::{
    ARROW_LEFT, AT_SIGN, El, GLOBE, GrowthSpec, Key, KeyEvent, Kit, ScrollSpec, TextInput, Tx,
    chevron, col, dot, el, field, glyphs, icon_button, label, mark, paragraph, path, row, side_row,
    tag,
};
use crate::shared::panel::{self, Top, about, panel};
use crate::shared::{Port, Request};

pub(crate) const NAME: &str = "파일";
const SEARCH: &str = "파일 이름 찾기";
const BOTH: &str = "tree and file";
/// The way from a file to the tree, where that is not beside it.
const BACK: &str = "file back";

/// Gives the keyboard to the first control of the tree, or of the file that is in its place.
pub(crate) fn focus(tx: &mut Tx) {
    panel::focus(Some(BOTH), tx);
}

/// `state` holds the page and `width` is what it has: enough for the tree and a file, or for one
/// of them. With `covers` it hides the conversation.
pub(crate) fn view<S: 'static>(
    state: &S,
    k: &Rc<Kit>,
    port: Port<S, Page>,
    width: f32,
    covers: Option<f32>,
) -> El {
    let page = (port.get)(state);
    let top = Top {
        name: NAME,
        summary: None,
        source: page.tree.is_read().then_some(Files::SOURCE),
        covers,
    };
    let panel = panel(top, k, port.ask, None);
    let both = width >= theme::TREE + theme::DIFF;
    let file = page.tree.file();
    let shown = file.map(|file| content(page, file, both, k, port));
    let tree = (both || shown.is_none()).then(|| {
        let tree = tree(page, k, port);
        if shown.is_some() {
            tree.w(theme::TREE)
        } else {
            tree.w_full()
        }
    });
    panel.child(
        row()
            .key(BOTH)
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .children(tree)
            .children(shown),
    )
}

fn tree<S: 'static>(page: &Page, k: &Rc<Kit>, port: Port<S, Page>) -> El {
    let get_mut = port.get_mut;
    let search = TextInput::new(&page.typed)
        .label(SEARCH)
        .placeholder(SEARCH)
        .on_edit(move |state: &mut S| &mut get_mut(state).typed)
        .on_submit(move |state: &mut S, tx: &mut Tx| {
            get_mut(state).search();
            let mut rows = (port.get)(state).tree.rows().iter();
            let first = rows.find_map(|row| row.entry.clone());
            let typed = !(port.get)(state).tree.typed().trim().is_empty();
            if let Some(first) = first.filter(|_| typed) {
                press(state, &first, port, tx);
            }
        })
        .on_key_preview(move |state: &mut S, key: &KeyEvent, _: &mut Tx| {
            let page = get_mut(state);
            // While a letter is being composed, the key does not come here.
            let clears = key.key == Key::Escape && !page.typed.text.is_empty();
            if clears {
                page.typed.replace_text("");
            }
            clears
        });
    let search = field(search, k);
    let of_row = k.clone();
    let rows = col()
        .w_full()
        .px(S2)
        .focus_group()
        .growth(GrowthSpec::default())
        .virtual_rows::<S>(
            page.tree.rows().len(),
            theme::SIDE_ROW,
            move |state, at| {
                let rows = (port.get)(state).tree.rows();
                let entry = rows.get(at).and_then(|row| row.entry.as_ref());
                entry.map_or_else(
                    || format!("note {at}").into(),
                    |entry| format!("/{}", entry.path.as_str()).into(),
                )
            },
            move |state, at| {
                let page = (port.get)(state);
                let line = page.tree.rows().get(at);
                line.map_or_else(el, |line| of_tree(page, line, &of_row, port))
            },
        )
        .virtual_rows_version(page.version);
    let note = page.tree.note();
    let note = note.map(|note| about(note, k));
    col()
        .key("tree")
        .role("navigation")
        .label("파일 목록")
        .h_full()
        .min_h(0.0)
        .child(
            col()
                .w_full()
                .px(S4)
                .py(S2)
                .gap(S2)
                .child(search)
                .children(note),
        )
        .child(
            col()
                .key("rows")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(theme::FADE)
                .child(rows),
        )
}

fn press<S: 'static>(state: &mut S, entry: &RowEntry, port: Port<S, Page>, tx: &mut Tx) {
    if let Some(ask) = (port.get_mut)(state).press(entry) {
        (port.ask)(state, Request::Look(ask), tx);
    }
    // Where the file takes the place of the tree, the rows are gone and the keyboard with them.
    if entry.kind != Kind::Folder {
        tx.focus_when_shown(BACK, tx.focus_visible());
    }
}

fn of_tree<S: 'static>(page: &Page, line: &Row, k: &Kit, port: Port<S, Page>) -> El {
    let inset = (line.depth as f32 * S4).min(theme::TREE_INSET);
    let words = line.words.as_str();
    let Some(entry) = line.entry.clone() else {
        // Where the names beside it begin.
        let names = S2 + inset + 2.0 * (theme::ICON + S2);
        let note = col().w_full().py(S1).pl(names).pr(S2);
        return note.child(about(words, k));
    };
    let says = entry.about();
    let is_open = page.tree.file().is_some_and(|file| file.path == entry.path);
    let mut name = words.to_owned();
    for part in [says, is_open.then_some("지금 보는 파일")]
        .into_iter()
        .flatten()
    {
        name = format!("{name}, {part}");
    }
    let ink = match entry.mark {
        Some(Mark::Ignored) => k.fg.subtle,
        _ => k.fg.neutral,
    };
    let found = !page.tree.typed().trim().is_empty();
    let words = if found {
        path(words, theme::UI, ink)
    } else {
        label(words, theme::UI, ink)
    };
    let folds = entry.kind == Kind::Folder;
    let chevron = if folds {
        Some(chevron(k, entry.open))
    } else {
        // The names of files and folders start at one edge.
        (!found).then(|| el().w(theme::ICON))
    };
    let sign = match entry.kind {
        Kind::Folder if entry.open => &glyphs::FOLDER_OPEN,
        Kind::Folder => &glyphs::FOLDER,
        _ => &glyphs::FILE,
    };
    let content = row()
        .children(chevron)
        .child(mark(sign, k.fg.subtle))
        .child(words.grow(1.0))
        .children(says.and_then(|says| at_end(entry.mark, says, k)));
    let ground = if is_open {
        k.bg.neutral_weak
    } else {
        k.bg.default
    };
    let line = side_row(k, ground, name, theme::FILES, content).pl(S2 + inset);
    let line = if folds {
        line.expanded(entry.open)
    } else {
        line
    };
    let line = if is_open {
        line.fill(ground.rest)
    } else {
        line
    };
    line.on_press(move |state: &mut S, tx: &mut Tx| press(state, &entry, port, tx))
}

/// What git says of a row, as one letter or a dot. `says` has it in words.
fn at_end(mark: Option<Mark>, says: &'static str, k: &Kit) -> Option<El> {
    let sign = match mark {
        Some(Mark::Added) => tag("A", theme::SMALL, k.fg.positive),
        Some(Mark::Modified) => tag("M", theme::SMALL, k.fg.muted),
        Some(Mark::Within) => dot(k.fg.subtle),
        // The ink of the name says it.
        Some(Mark::Ignored) => return None,
        None => return Some(tag(says, theme::SMALL, k.fg.subtle)),
    };
    // All of them stand in one column.
    let sign = row().w(theme::ICON).center().child(sign);
    Some(sign.help(says).a11y_hidden())
}

/// An open file, with the way back to the tree if that is not beside it.
fn content<S: 'static>(
    page: &Page,
    file: &Opened,
    both: bool,
    k: &Rc<Kit>,
    port: Port<S, Page>,
) -> El {
    let shown = file.path.shown();
    let back = (!both).then(|| {
        icon_button(k, &ARROW_LEFT, "파일 목록으로")
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                (port.get_mut)(state).close();
                focus(tx);
            })
            .build(k)
            .key(BACK)
    });
    let view = file.shows_in_browser().then(|| {
        let path = file.path.clone();
        icon_button(k, &GLOBE, "브라우저로 보기")
            .help("브라우저로 보기. 페이지라면 이 워크스페이스의 파일을 읽을 수 있습니다")
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                let view = ToBrowser::View(path.clone());
                (port.ask)(state, Request::Browser(view), tx);
            })
            .build(k)
    });
    let mark = page.tree.mark(&file.path);
    let words = file.path.mention();
    let head = row()
        .w_full()
        .h(theme::BAR)
        .pl(if both { S4 } else { S2 })
        .pr(S2)
        .gap(S2)
        .center_y()
        .children(back)
        .child(
            path(shown.as_str(), theme::CODE, k.fg.neutral)
                .role("heading")
                .level(2)
                .grow(1.0),
        )
        .children(mark.map(|mark| tag(mark.words(), theme::SMALL, k.fg.subtle)))
        .children(view)
        .child(
            icon_button(k, &AT_SIGN, "대화에 넣기")
                .press_on_return(true)
                .on_press(move |state: &mut S, tx: &mut Tx| {
                    (port.ask)(state, Request::Mention(words.clone()), tx);
                })
                .build(k),
        );
    let note = file
        .note()
        .map(|note| col().w_full().px(S4).pb(S2).child(about(note, k)));
    col()
        .key("file")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .child(head)
        .children(note)
        .children((file.count() > 0).then(|| lines(page, file, k, port)))
}

/// The lines with their numbers. Only those in sight are built.
fn lines<S: 'static>(page: &Page, file: &Opened, k: &Rc<Kit>, port: Port<S, Page>) -> El {
    let digits = file.count().to_string().len();
    let kit = k.clone();
    let rows = col()
        .w_full()
        .selection_group(true)
        // As in the conversation: a caret for who has no mouse, and no ring.
        .caret_browsing(true)
        .no_focus_ring()
        .label("파일의 줄")
        .growth(GrowthSpec::default())
        .virtual_rows::<S>(
            file.count(),
            theme::CODE.line_height,
            |_, at| at.to_string().into(),
            move |state, at| {
                let file = (port.get)(state).tree.file();
                let line = file.map_or("", |file| file.line(at));
                let number = format!("{:>digits$}", at + 1);
                row()
                    .w_full()
                    .gap(S3)
                    .items_start()
                    .child(tag(number, theme::CODE, kit.fg.subtle).a11y_hidden())
                    .child(paragraph(line, theme::CODE, kit.fg.neutral).grow(1.0))
            },
        )
        .virtual_rows_version(page.version);
    let content = col().px(S4).pb(S4).child(rows);
    // Another file starts at its top.
    col()
        .key(format!("lines of {}", file.path.as_str()))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(panel::body(k, "파일 내용", content))
}
