use std::rc::Rc;

use piecrust_client::Changes;

use super::model::Diff;
use crate::shared::kit::theme::{self, S1, S2, S4};
use crate::shared::kit::{
    ARROW_LEFT, COLUMNS, DiffLabel, DiffLook, DiffMode, DiffRowMeta, DiffView, El, FileStatus,
    GrowthSpec, Kit, LineKind, ScrollSpec, Side, Tx, col, el, icon_button, label, paragraph, path,
    row, side_row, tag,
};
use crate::shared::{Port, Request};

const PAGE: &str = "diff-page";

/// Gives the keyboard to the first control of the page.
pub(crate) fn focus(tx: &mut Tx) {
    tx.focus_next_in(PAGE, true);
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
    let cut = match &diff.found {
        Some(Ok(changes)) => changes.cut.as_ref(),
        _ => None,
    };
    let list = diff.files > theme::FEW_FILES && width >= theme::FILES + theme::DIFF;
    let lines_width = if list { width - theme::FILES } else { width };
    let page = col()
        .key(PAGE)
        .role("region")
        .label("바뀐 내용")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_base)
        .child(head(diff, k, port, lines_width, covers))
        .child(
            col()
                .w_full()
                .px(S4)
                .pb(S2)
                .child(paragraph(
                    "샌드박스 안에서 온 내용입니다. 승인의 근거가 아닙니다.",
                    theme::SMALL,
                    k.c.text_muted,
                ))
                .child(paragraph(Changes::LEFT_OUT, theme::SMALL, k.c.text_muted))
                .children(cut.map(|cut| paragraph(cut.as_str(), theme::SMALL, k.c.warning.fg))),
        );
    if diff.files == 0 {
        let words = match &diff.found {
            None => "바뀐 내용을 읽는 중입니다",
            Some(Ok(_)) => "바뀐 것이 없습니다",
            Some(Err(why)) => why.as_str(),
        };
        let note = paragraph(words, theme::UI, k.c.text_muted);
        return page.child(col().w_full().grow(1.0).center().px(S4).child(note));
    }
    let lines = signed(rows(port), k, port, lines_width)
        .key("diff")
        .focusable(true)
        .header_height(theme::BAR)
        .labels(|label| korean(&label))
        .look(look(k))
        // The list marks it.
        .on_visible_file(|_, _| ())
        .build(state, k)
        .label("바뀐 줄");
    page.child(
        row()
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
                let row = side_row(k, format!("{name}{words}"))
                    .help(name)
                    .child(path(name, theme::SMALL, k.c.text_base).grow(1.0))
                    .on_press(move |state: &mut S, tx: &mut Tx| {
                        (port.get_mut)(state).state.scroll_to_file(at, tx);
                    });
                if seen {
                    row.fill(k.alpha(k.c.text_base, theme::OPEN))
                } else {
                    row
                }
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
        .added_number(k.c.text_muted)
        .removed_number(k.c.text_muted)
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
            tag(sign, theme::CODE, k.c.text_base)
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
    let back = icon_button(k, &ARROW_LEFT, "돌아가기")
        .shortcut("Esc")
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::Leave, tx));
    let split = diff.state.mode() == DiffMode::Split;
    let columns = icon_button(k, &COLUMNS, "두 열로 보기")
        .press_on_return(true)
        .pressed(split)
        .on_press(move |state: &mut S| (port.get_mut)(state).split(!split));
    let columns = if split {
        let ground = k.alpha(k.c.text_base, theme::OPEN);
        columns.skin_with(move |skin| skin.fill(ground))
    } else {
        columns
    };
    let summary = match diff.files {
        0 => String::new(),
        files => format!(
            "파일 {files}개 · 추가 {}줄 · 삭제 {}줄",
            diff.added, diff.removed
        ),
    };
    // The page says so itself while it has nothing else to say.
    let summary = if diff.reading && diff.found.is_some() {
        format!("{summary} · 다시 읽는 중")
    } else {
        summary
    };
    let two = split || width >= theme::SPLIT_DIFF;
    row()
        .w_full()
        .h(theme::BAR)
        .pl(covers.unwrap_or(S4))
        .pr(S2)
        .gap(S2)
        .center_y()
        .window_drag()
        .children(covers.map(|_| back.build(k)))
        .child(
            tag("바뀐 내용", theme::UI_STRONG, k.c.text_base)
                .role("heading")
                .level(1)
                // Clear of the ring around the way back.
                .pl(if covers.is_some() { S1 } else { 0.0 }),
        )
        .child(label(summary, theme::SMALL, k.c.text_muted).grow(1.0))
        .children(two.then(|| columns.build(k)))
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
