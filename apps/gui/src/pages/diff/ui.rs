use std::rc::Rc;

use piecrust_client::Changes;
use piecrust_core::Sourced;

use super::model::Diff;
use crate::shared::Port;
use crate::shared::kit::glyphs::CLOSE;
use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    COLUMNS, Color, DiffLabel, DiffLook, DiffMode, DiffRowKind, DiffRowMeta, DiffView, El,
    FileStatus, GrowthSpec, HelpSide, Key, KeyEvent, Kit, LineKind, ScrollSpec, Side, TextArea,
    TextStyle, Tx, col, disclosure, el, faint_button, icon_button, interface_words, label,
    lines_field, meanwhile, paragraph, path, primary, quiet, row, side_row, tag, unfolding,
};
use crate::shared::kit::{SEEN, TO_INPUT, TRASH, UNDO, syntax_theme};
use crate::shared::panel::{self, Summary, Top, panel, source_mark};

pub(crate) const NAME: &str = "바뀐 내용";

const LEFT_OUT: &str = "left out";

/// Gives the keyboard to the first control of the page: the buttons of the bar, or else the line
/// about what is left out.
pub(crate) fn focus(diff: &Diff, tx: &mut Tx) {
    // Two columns are offered by the width alone, which is not known here.
    let buttons = !diff.review.discarded.is_empty() || !diff.review.comments.0.is_empty();
    let first = if buttons { panel::BUTTONS } else { LEFT_OUT };
    panel::focus(diff.found.is_some().then_some(first), tx);
}

/// `state` holds the diff. `width` is what the page has. With `covers` it hides the
/// conversation: it needs a way back, and its bar starts that far from the edge.
pub(crate) fn view<S: 'static>(
    state: &S,
    k: &Rc<Kit>,
    port: Port<S, Diff>,
    width: f32,
    covers: Option<f32>,
) -> El {
    let diff = (port.get)(state);
    let changes = diff.found.as_ref().and_then(|found| found.as_ref().ok());
    let cut = changes.and_then(|changes| changes.cut.as_ref());
    let hiding = changes.and_then(Changes::hiding);
    let list = diff.files > theme::FEW_FILES && width >= theme::FILES + theme::DIFF;
    let lines_width = if list { width - theme::FILES } else { width };
    // What is not in a diff is one press away, with the count of what the session hid in sight.
    let words = match changes.and_then(|changes| changes.hidden) {
        Some(count) if count > 0 => format!("안 보이는 것 {count}개"),
        _ => "안 보이는 것".to_owned(),
    };
    let toggle = disclosure(
        k,
        words.clone(),
        diff.left_out,
        label(words, theme::SMALL, k.fg.muted),
    )
    .on_press(move |state: &mut S| {
        let diff = (port.get_mut)(state);
        diff.left_out = !diff.left_out;
    })
    .key(LEFT_OUT);
    let out = diff.left_out.then(|| {
        col()
            .w_full()
            .child(paragraph(Changes::LEFT_OUT, theme::NOTE, k.fg.muted))
            .children(hiding.map(|hiding| paragraph(hiding, theme::NOTE, k.fg.muted)))
    });
    let source = source_mark(Changes::SOURCE, k);
    let page = head(diff, k, port, lines_width, covers).child(
        col()
            .w_full()
            .px(S4)
            .pb(S2)
            .child(
                row()
                    .w_full()
                    .gap(S4)
                    .center_y()
                    .child(source)
                    .child(row().grow(1.0))
                    .child(toggle),
            )
            .child(unfolding(out))
            .children(cut.map(|cut| paragraph(cut.as_str(), theme::NOTE, k.fg.warning))),
    );
    if diff.files == 0 {
        let words = match &diff.found {
            None => "바뀐 내용을 읽는 중입니다",
            Some(Ok(_)) => "바뀐 것이 없습니다",
            Some(Err(why)) => why.as_str(),
        };
        let note = meanwhile(paragraph(words, theme::NOTE, k.fg.muted));
        return page
            .children(notes(diff, k, port))
            .child(col().w_full().grow(1.0).center().px(S4).child(note));
    }
    let (of_head, of_below) = (k.clone(), k.clone());
    let lines = signed(rows(port), k, port, lines_width)
        .on_comment(move |state: &mut S, lines, tx: &mut Tx| {
            if (port.get_mut)(state).write(lines) {
                tx.focus(FIELD, tx.focus_visible());
            }
        })
        .header_actions(move |state, file| of_file((port.get)(state), file, &of_head, port))
        .annotation(move |state, below| annotation((port.get)(state), &below.id, &of_below, port))
        .key("diff")
        .focusable(true)
        .header_height(theme::BAR)
        .labels(|label| korean(&label))
        .look(look(k))
        .syntax_theme(syntax_theme(k))
        // The list marks it.
        .on_visible_file(|_, _| ())
        .build(state, &interface_words(k))
        // A ring around all of it says nothing that the row of its cursor does not.
        .no_focus_ring()
        .label("바뀐 줄");
    page.children(notes(diff, k, port)).child(
        row()
            .key("body")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .children(list.then(|| files(diff, k, port)))
            .child(col().w(lines_width).h_full().min_h(0.0).child(lines)),
    )
}

/// The changed files. One that is pressed goes to the top of the lines.
///
/// ponytail: the list does not follow the lines. The head of the file above them names it.
fn files<S: 'static>(diff: &Diff, k: &Rc<Kit>, port: Port<S, Diff>) -> El {
    let of_row = k.clone();
    let rows = col()
        .w_full()
        .px(S2)
        .focus_group()
        .growth(GrowthSpec::default())
        .virtual_rows::<S>(
            diff.files,
            theme::SIDE_ROW,
            |_, at| format!("file {at}").into(),
            move |state, at| {
                let (k, diff) = (&*of_row, (port.get)(state));
                let Some(file) = diff.state.files().get(at) else {
                    return el();
                };
                let name = file.path();
                let seen = diff.state.visible_file() == at;
                let words = if seen { ", 지금 보는 파일" } else { "" };
                let content = row().child(path(name, theme::SMALL, k.fg.neutral).grow(1.0));
                let ground = if seen {
                    k.bg.neutral_weak
                } else {
                    k.bg.default
                };
                let row = side_row(k, ground, format!("{name}{words}"), theme::FILES, content);
                let row = row.help(name).on_press(move |state: &mut S, tx: &mut Tx| {
                    (port.get_mut)(state).state.scroll_to_file(at, tx);
                });
                if seen { row.fill(ground.rest) } else { row }
            },
        )
        .virtual_rows_version(diff.files);
    col()
        .key("changed files")
        .role("navigation")
        .label("바뀐 파일")
        .w(theme::FILES)
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .child(rows)
}

fn rows<S: 'static>(port: Port<S, Diff>) -> DiffView<S> {
    DiffView::new(
        move |state: &S| &(port.get)(state).state,
        move |state: &mut S| &mut (port.get_mut)(state).state,
    )
}

fn look(k: &Kit) -> DiffLook {
    // rune mixes in the hue of the line and gets to 4.45:1.
    DiffLook::from_kit(k)
        .added_number(k.fg.muted)
        .removed_number(k.fg.muted)
        .gap(k.bg.default.rest)
        .faint(k.fg.subtle)
        // No coloured bar at the side, which would bend round the corner of the sheet. The
        // ground of the numbers shows through, and the tint and the sign say what changed.
        .added_bar(Color::TRANSPARENT)
        .removed_bar(Color::TRANSPARENT)
        .selected(k.bg.neutral_weak.hover, k.bg.neutral_weak.pressed)
        .accent(k.bg.accent_solid.rest, k.fg.on_accent)
        // Named here, as the face that rune takes for its words is another one.
        .code_font(code(k))
}

/// Puts `+` and `−` before the changed lines, which rune only colours, and a head above each
/// hunk.
fn signed<S: 'static>(
    view: DiffView<S>,
    k: &Rc<Kit>,
    port: Port<S, Diff>,
    width: f32,
) -> DiffView<S> {
    let k = k.clone();
    let measure = rows(port).look(look(&k));
    view.decorate_row(move |state, line: DiffRowMeta, drawn| {
        let diff = (port.get)(state);
        match line.kind {
            // The head stands for rune's row of what is left out before a hunk.
            DiffRowKind::Gap(hunk) => {
                return hunk_head(diff, &k, port, line.file, hunk).unwrap_or(drawn);
            }
            DiffRowKind::Line => {}
            _ => return drawn,
        }
        let numbers = measure.annotation_gutter_w(&diff.state, line.file);
        let halves =
            diff.state.mode() == DiffMode::Split && diff.state.single_column(line.file).is_none();
        let right = if halves { (width / 2.0).ceil() } else { 0.0 };
        let sign = |sign: &str, column: f32| {
            tag(sign, theme::CODE, k.fg.neutral)
                .absolute(column + numbers + theme::DIFF_SIGN.0, theme::DIFF_SIGN.1)
                .a11y_hidden()
        };
        let removed = diff.is_changed(line.file, Side::Old, line.old_line);
        let added = diff.is_changed(line.file, Side::New, line.new_line);
        let drawn = drawn
            .children(removed.then(|| sign("−", 0.0)))
            .children(added.then(|| sign("+", right)));
        let head = begins(diff, &line).and_then(|hunk| hunk_head(diff, &k, port, line.file, hunk));
        match head {
            Some(head) => col().w_full().child(head).child(drawn),
            None => drawn,
        }
    })
}

/// The hunk that begins on this row when nothing is left out before it, so that no other row
/// of rune is above it: it starts at the first line, or where the one before ends.
fn begins(diff: &Diff, row: &DiffRowMeta) -> Option<usize> {
    let above = row.index.checked_sub(1);
    let above = above.and_then(|at| diff.state.row_meta(at));
    if above.is_some_and(|above| matches!(above.kind, DiffRowKind::Gap(_))) {
        return None;
    }
    let hunks = &diff.state.files().get(row.file)?.hunks;
    hunks.iter().position(|hunk| {
        hunk.lines.first().is_some_and(|first| {
            first.old.is_some() && first.old == row.old_line
                || first.new.is_some() && first.new == row.new_line
        })
    })
}

fn head<S: 'static>(
    diff: &Diff,
    k: &Kit,
    port: Port<S, Diff>,
    width: f32,
    covers: Option<f32>,
) -> El {
    let split = diff.state.mode() == DiffMode::Split;
    let name = if split {
        "한 열로 보기"
    } else {
        "두 열로 보기"
    };
    let columns = icon_button(k, &COLUMNS, name)
        .press_on_return(true)
        .pressed(split)
        .on_press(move |state: &mut S| (port.get_mut)(state).split(!split));
    let columns = if split {
        let (ground, ink) = (k.bg.neutral_weak.rest, k.fg.accent);
        columns.skin_with(move |skin| skin.fill(ground).icon(ink))
    } else {
        columns
    };
    // Each with what it says in the sentence, and with what it shows.
    let mut said = Vec::new();
    let mut parts = Vec::new();
    let mut add = |sentence: String, shown: String, color| {
        said.push(sentence);
        parts.push((shown, color));
    };
    let quiet = k.fg.subtle;
    if diff.files > 0 {
        let files = format!("파일 {}개", diff.files);
        add(files.clone(), files, quiet);
        let added = format!("추가 {}줄", diff.added);
        add(added, format!("+{}", diff.added), k.fg.positive);
        let removed = format!("삭제 {}줄", diff.removed);
        add(removed, format!("−{}", diff.removed), k.fg.critical);
    }
    let (seen, hunks) = diff.review.seen.count(&diff.review.files);
    if seen > 0 {
        let words = format!("본 묶음 {seen}/{hunks}");
        add(words.clone(), words, quiet);
    }
    if !diff.review.comments.0.is_empty() {
        let words = format!("의견 {}개", diff.review.comments.0.len());
        add(words.clone(), words, quiet);
    }
    // The page says so itself while it has nothing else to say.
    if diff.reading && diff.found.is_some() {
        let words = "다시 읽는 중".to_owned();
        add(words.clone(), words, quiet);
    }
    let summary = Some(Summary {
        said: said.join(" · "),
        parts,
    });
    let two = split || width >= theme::SPLIT_DIFF;
    let undo = diff.review.discarded.first().map(|newest| {
        let words = format!("버린 내용 되돌리기: {}", newest.path.shown().as_str());
        faint_button(k, &UNDO, &words)
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                if let Some(request) = (port.get_mut)(state).undo() {
                    (port.ask)(state, request, tx);
                }
            })
            .build(k)
            .key("undo")
    });
    let comments = diff.review.comments.0.len();
    let compose = (comments > 0).then(|| {
        faint_button(k, &TO_INPUT, &format!("의견 {comments}개를 입력란에 넣기"))
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| {
                let request = (port.get_mut)(state).compose();
                (port.ask)(state, request, tx);
            })
            .build(k)
            .key("compose")
    });
    let top = Top {
        name: NAME,
        summary,
        // On the line below, with what is left out.
        source: None,
        covers,
    };
    let columns = two.then(|| columns.build(k).key("columns"));
    let buttons = undo.into_iter().chain(compose).chain(columns);
    panel(top, k, port.ask, buttons)
}

/// The face of the code: the one that rune takes by itself.
fn code(k: &Kit) -> TextStyle {
    TextStyle {
        size: k.text_size(theme::CODE.size),
        line_height: k.text_size(theme::CODE.line_height),
        ..k.ty.mono
    }
}

/// The key of the field for a comment.
const FIELD: &str = "comment";

/// Why something was not done, and the comments whose lines are gone.
fn notes<S: 'static>(diff: &Diff, k: &Kit, port: Port<S, Diff>) -> Vec<El> {
    let problem = diff.review.problem.as_ref().map(|why| {
        paragraph(why.as_str(), theme::NOTE, k.fg.warning)
            .key("problem")
            .role("alert")
            .w_full()
            .px(S4)
            .pb(S2)
    });
    let gone = diff.review.comments.0.iter().enumerate();
    let gone = gone.filter(|(_, comment)| comment.gone);
    let gone = gone.map(|(number, comment)| {
        let words = format!(
            "의견의 줄이 이제 없습니다: {} · {}",
            comment.place(),
            comment.note
        );
        noted(k, port, number, &words)
    });
    problem.into_iter().chain(gone).collect()
}

/// A comment with the way to remove it.
fn noted<S: 'static>(k: &Kit, port: Port<S, Diff>, number: usize, words: &str) -> El {
    let remove = faint_button(k, &CLOSE, "의견 지우기")
        .press_on_return(true)
        .on_press(move |state: &mut S| (port.get_mut)(state).delete(number));
    row()
        .key(format!("comment {number}"))
        .w_full()
        .px(S4)
        .py(S2)
        .gap(S2)
        .center_y()
        .fill(k.bg.neutral_weak.rest)
        .child(paragraph(words, theme::NOTE, k.fg.neutral).grow(1.0))
        .child(remove.build(k))
}

/// What a file offers at the end of its head.
fn of_file<S: 'static>(diff: &Diff, file: usize, k: &Kit, port: Port<S, Diff>) -> El {
    let Some(changed) = diff.review.files.get(file) else {
        return el();
    };
    let words = format!("{}의 바뀐 것 모두 버리기", changed.name);
    discard_button(k, port, file, None, &words)
}

fn discard_button<S: 'static>(
    k: &Kit,
    port: Port<S, Diff>,
    file: usize,
    hunk: Option<usize>,
    words: &str,
) -> El {
    // Its tooltip stands above the row of a file: below, it would lie on the code. Above a hunk it
    // would lie on the counts of the file, so there it stands beside the button.
    let side = match hunk {
        Some(_) => HelpSide::Left,
        None => HelpSide::Top,
    };
    faint_button(k, &TRASH, words)
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            if let Some(request) = (port.get_mut)(state).discard(file, hunk) {
                (port.ask)(state, request, tx);
            }
        })
        .build(k)
        .help_side(side)
}

/// What is below a line: a comment or the field for one.
fn annotation<S: 'static>(diff: &Diff, id: &str, k: &Rc<Kit>, port: Port<S, Diff>) -> El {
    let mut words = id.split(' ');
    let kind = words.next();
    let number = words.next().and_then(|word| word.parse::<usize>().ok());
    match (kind, number) {
        (Some("c"), Some(at)) => {
            let comment = diff.review.comments.0.get(at);
            comment.map_or_else(el, |comment| noted(k, port, at, &comment.note))
        }
        (Some("w"), _) => writing(diff, k, port),
        _ => el(),
    }
}

/// Which hunk follows, where it is, and what can be done with it.
fn hunk_head<S: 'static>(
    diff: &Diff,
    k: &Kit,
    port: Port<S, Diff>,
    file: usize,
    hunk: usize,
) -> Option<El> {
    let changed = diff.review.files.get(file)?;
    let part = diff.state.files().get(file)?.hunks.get(hunk)?;
    let seen = diff.review.seen.has(changed, hunk);
    let name = if seen {
        "봤음 표시 지우기"
    } else {
        "봤음으로 표시"
    };
    let mark = faint_button(k, &SEEN, name)
        .press_on_return(true)
        .pressed(seen)
        .on_press(move |state: &mut S| (port.get_mut)(state).toggle_seen(file, hunk));
    let mark = if seen {
        let (ground, ink) = (k.bg.positive_weak, k.fg.positive);
        mark.skin_with(move |skin| skin.fill(ground).icon(ink).icon_hover(ink))
    } else {
        mark
    };
    let which = format!(
        "묶음 {}/{}{}",
        hunk + 1,
        changed.hunks.len(),
        if seen { " · 봤음" } else { "" }
    );
    let left = diff.state.hidden(file, hunk).filter(|&lines| lines > 0);
    let mut all = vec![which.clone()];
    all.extend(left.map(|lines| format!("바뀌지 않은 {lines}줄 뒤")));
    all.push(part.header());
    let all = all.join(", ");
    // What git wrote after the second `@@`, which names the function. It is cut where the line
    // ends, and only then a tooltip above the head says all: below, it would lie on the code.
    let place = if !part.section.is_empty() {
        tag(part.section.as_str(), theme::CODE, k.fg.subtle)
            .truncate()
            .min_w(0.0)
            .shrink()
            .help_when_truncated(all.clone())
            .help_above()
    } else if let Some(lines) = left {
        tag(
            format!("앞의 {lines}줄은 그대로"),
            theme::SMALL,
            k.fg.subtle,
        )
    } else {
        el()
    };
    let bin = discard_button(k, port, file, Some(hunk), "이 묶음 버리기");
    // The ring lies against the button: with a gap it would leave the head and be cut.
    let ring = |button: El| button.focus_ring(theme::RING, 0.0, k.fg.accent);
    let mark = ring(mark.build(k).help_side(HelpSide::Left));
    let buttons = row().gap(S1).child(mark).child(ring(bin));
    let head = row()
        .key(format!("hunk {file} {hunk}"))
        .role("group")
        .label(all)
        .w_full()
        .h(theme::HUNK_HEAD)
        .px(S4)
        .gap(S2)
        .center_y()
        .fill(k.bg.default.rest)
        .child(tag(which, theme::SMALL, k.fg.muted))
        .child(row().grow(1.0).min_w(0.0).child(place))
        .child(buttons);
    // The head of the file has a line of its own.
    Some(if hunk == 0 {
        head
    } else {
        head.border_sides([theme::HAIR, 0.0, 0.0, 0.0], k.stroke.muted)
    })
}

fn writing<S: 'static>(diff: &Diff, k: &Kit, port: Port<S, Diff>) -> El {
    let get_mut = port.get_mut;
    let save = move |state: &mut S, _: &mut Tx| get_mut(state).save();
    let input = TextArea::new(&diff.review.field)
        .label("의견")
        .placeholder("의견을 쓰고 Enter. Esc로 그만둡니다")
        .auto_grow(1, theme::INPUT_ROWS.1)
        .on_edit(move |state: &mut S| &mut get_mut(state).review.field)
        .on_submit(save)
        .on_key_preview(move |state: &mut S, key: &KeyEvent, _: &mut Tx| {
            // While the input method composes, the key is for it.
            if key.key != Key::Escape || (port.get)(state).review.field.is_composing() {
                return false;
            }
            get_mut(state).cancel();
            true
        });
    let keep = primary("남기기", k).on_press(move |state: &mut S| get_mut(state).save());
    let leave = quiet("취소", k).on_press(move |state: &mut S| get_mut(state).cancel());
    col()
        .w_full()
        .px(S4)
        .py(S2)
        .gap(S2)
        .child(lines_field(input, k).key(FIELD))
        .child(row().gap(S2).child(keep.build(k)).child(leave.build(k)))
}

fn korean(label: &DiffLabel<'_>) -> Option<String> {
    let words = match label {
        DiffLabel::List => "바뀐 줄",
        DiffLabel::CommentLine => "이 줄에 의견 쓰기",
        DiffLabel::NoNewlineAtEndOfFile => "파일 끝에 줄바꿈 없음",
        DiffLabel::ExpandFile => "파일 펼치기",
        DiffLabel::CollapseFile => "파일 접기",
        DiffLabel::BinaryFile => "이진 파일이라 보이지 않습니다",
        DiffLabel::MovedWithoutChanges => "내용은 그대로 옮겼습니다",
        DiffLabel::ModeChanged => "파일 권한이 바뀌었습니다",
        DiffLabel::EmptyFile => "빈 파일",
        DiffLabel::NoChanges => "바뀐 내용 없음",
        DiffLabel::FileStatus(status) => match status {
            FileStatus::Modified => "고침",
            FileStatus::Added => "새 파일",
            FileStatus::Deleted => "지움",
            FileStatus::Renamed => "이름 바꿈",
            FileStatus::Copied => "복사함",
        },
        DiffLabel::Line { kind, number, text } => {
            let kind = match kind {
                LineKind::Added => "추가",
                LineKind::Removed => "삭제",
                LineKind::Context => "그대로",
            };
            return Some(format!("{number}번째 줄, {kind}: {text}"));
        }
        DiffLabel::UnchangedLines(lines) | DiffLabel::UnmodifiedLines(lines) => {
            return Some(format!("바뀌지 않은 {lines}줄"));
        }
        DiffLabel::UnchangedLinesBefore { count, header } => {
            return Some(format!("바뀌지 않은 {count}줄, 다음은 {header}"));
        }
        DiffLabel::ShowHiddenLines(lines) | DiffLabel::ShowAllLines(lines) => {
            return Some(format!("숨은 {lines}줄 보기"));
        }
        DiffLabel::ShowMoreLinesAbove(lines) => return Some(format!("위로 {lines}줄 더 보기")),
        DiffLabel::ShowMoreLinesBelow(lines) => return Some(format!("아래로 {lines}줄 더 보기")),
        DiffLabel::FileSummary {
            path,
            renamed_from,
            additions,
            deletions,
        } => {
            let from = renamed_from.map_or_else(String::new, |old| format!(", 옛 이름 {old}"));
            return Some(format!(
                "{path}{from}, 추가 {additions}줄, 삭제 {deletions}줄"
            ));
        }
        _ => return None,
    };
    Some(words.into())
}
