use std::rc::Rc;

use piecrust_client::Changes;
use piecrust_core::Sourced;

use super::model::Diff;
use crate::shared::Port;
use crate::shared::kit::glyphs::CLOSE;
use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    COLUMNS, DiffLabel, DiffLook, DiffMode, DiffRowMeta, DiffView, El, FileStatus, GrowthSpec, Key,
    KeyEvent, Kit, LineKind, ScrollSpec, Side, TextArea, Tx, button, col, disclosure, el,
    faint_button, icon_button, label, lines_field, meanwhile, paragraph, path, row, side_row, tag,
    unfolding,
};
use crate::shared::kit::{SEEN, TO_INPUT, TRASH, UNDO};
use crate::shared::panel::{Summary, Top, panel};

pub(crate) const NAME: &str = "바뀐 내용";

/// Gives the keyboard to the first control of the page.
pub(crate) fn focus(tx: &mut Tx) {
    tx.focus_next_in(NAME, tx.focus_visible());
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
    });
    let out = diff.left_out.then(|| {
        col()
            .w_full()
            .child(paragraph(Changes::LEFT_OUT, theme::NOTE, k.fg.muted))
            .children(hiding.map(|hiding| paragraph(hiding, theme::NOTE, k.fg.muted)))
    });
    let source = paragraph(Changes::SOURCE.words(), theme::NOTE, k.fg.muted);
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
                    .child(source.grow(1.0))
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
        // The list marks it.
        .on_visible_file(|_, _| ())
        .build(state, k)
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
}

/// Puts `+` and `−` before the changed lines. rune only colours them.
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
        drawn
            .children(removed.then(|| sign("−", 0.0)))
            .children(added.then(|| sign("+", right)))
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
    let columns = icon_button(k, &COLUMNS, "두 열로 보기")
        .press_on_return(true)
        .pressed(split)
        .on_press(move |state: &mut S| (port.get_mut)(state).split(!split));
    let columns = if split {
        let ground = k.bg.neutral_weak.rest;
        columns.skin_with(move |skin| skin.fill(ground))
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
    faint_button(k, &TRASH, words)
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            if let Some(request) = (port.get_mut)(state).discard(file, hunk) {
                (port.ask)(state, request, tx);
            }
        })
        .build(k)
}

/// What is below a line: a comment, the field for one, or what a hunk offers.
fn annotation<S: 'static>(diff: &Diff, id: &str, k: &Rc<Kit>, port: Port<S, Diff>) -> El {
    let mut words = id.split(' ');
    let kind = words.next();
    let mut number = || words.next().and_then(|word| word.parse::<usize>().ok());
    match (kind, number(), number()) {
        (Some("c"), Some(at), _) => {
            let comment = diff.review.comments.0.get(at);
            comment.map_or_else(el, |comment| noted(k, port, at, &comment.note))
        }
        (Some("w"), ..) => writing(diff, k, port),
        (Some("h"), Some(file), Some(hunk)) => hunk_bar(diff, k, port, file, hunk),
        _ => el(),
    }
}

fn hunk_bar<S: 'static>(diff: &Diff, k: &Kit, port: Port<S, Diff>, file: usize, hunk: usize) -> El {
    let Some(changed) = diff.review.files.get(file) else {
        return el();
    };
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
        let ground = k.bg.neutral_weak.rest;
        let (rest, over) = (k.fg.subtle, k.fg.neutral);
        mark.skin_with(move |skin| skin.fill(ground).icon(rest).icon_hover(over))
    } else {
        mark
    };
    let words = format!(
        "묶음 {}/{}{}",
        hunk + 1,
        changed.hunks.len(),
        if seen { " · 봤음" } else { "" }
    );
    row()
        .key(format!("hunk {file} {hunk}"))
        .w_full()
        .px(S4)
        .gap(S2)
        .center_y()
        .child(label(words, theme::SMALL, k.fg.muted).grow(1.0))
        .child(row().gap(S1).child(mark.build(k)).child(discard_button(
            k,
            port,
            file,
            Some(hunk),
            "이 묶음 버리기",
        )))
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
    let keep = button("남기기", k).on_press(move |state: &mut S| get_mut(state).save());
    let leave = button("취소", k).on_press(move |state: &mut S| get_mut(state).cancel());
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
