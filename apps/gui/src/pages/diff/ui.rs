use std::rc::Rc;

use super::model::Diff;
use crate::shared::kit::theme::{self, S2, S3};
use crate::shared::kit::{
    DiffLabel, DiffLook, DiffMode, DiffRowMeta, DiffView, El, FileStatus, Kit, LineKind, Side, Tx,
    button, col, label, paragraph, row, tag,
};
use crate::shared::link::Command;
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
    let page = col()
        .key(PAGE)
        .role("region")
        .label("바뀐 내용")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_base)
        .child(head(diff, k, port, width, covers))
        .child(
            col()
                .w_full()
                .px(S3)
                .pb(S2)
                .child(paragraph(
                    "샌드박스 안에서 온 내용입니다. 승인의 근거가 아닙니다.",
                    theme::SMALL,
                    k.c.text_muted,
                ))
                .children((diff.dropped > 0).then(|| {
                    let words = format!("너무 길어서 뒤의 {}바이트를 버렸습니다", diff.dropped);
                    paragraph(words, theme::SMALL, k.c.warning.fg)
                })),
        );
    if diff.files == 0 {
        let note = |words: &str| label(words, theme::UI, k.c.text_muted);
        let note = if diff.arrived {
            note("바뀐 것이 없습니다")
        } else {
            // Most of them arrive before anyone could read this.
            note("바뀐 내용을 불러오는 중입니다").enter_delay(theme::PATIENCE)
        };
        return page.child(col().w_full().grow(1.0).center().child(note));
    }
    let lines = signed(rows(port), k, port, width)
        .key("diff")
        .focusable(true)
        .header_height(theme::BAR)
        .labels(|label| korean(&label))
        .look(look(k))
        .build(state, k)
        .label("바뀐 줄");
    page.child(col().w_full().grow(1.0).min_h(0.0).child(lines))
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
    let back = button("돌아가기", k)
        .on_press(move |state: &mut S, tx: &mut Tx| (port.ask)(state, Request::Leave, tx));
    let split = diff.state.mode() == DiffMode::Split;
    let columns = button(
        if split {
            "한 열로 보기"
        } else {
            "두 열로 보기"
        },
        k,
    )
    .on_press(move |state: &mut S| (port.get_mut)(state).split(!split));
    let again = button("다시 읽기", k).on_press(move |state: &mut S, tx: &mut Tx| {
        (port.ask)(state, Request::Send(Command::ShowDiff), tx);
    });
    let summary = match diff.files {
        0 => String::new(),
        _ if diff.waits => "다시 불러오는 중".into(),
        files => format!(
            "파일 {files}개 · 추가 {}줄 · 삭제 {}줄",
            diff.added, diff.removed
        ),
    };
    row()
        .w_full()
        .h(theme::BAR)
        .pl(covers.unwrap_or(S3))
        .pr(S3)
        .gap(S2)
        .center_y()
        .children(covers.map(|_| back.build(k)))
        .child(
            tag("바뀐 내용", theme::UI_STRONG, k.c.text_base)
                .role("heading")
                .level(1),
        )
        .child(label(summary, theme::SMALL, k.c.text_muted).grow(1.0))
        .children((split || width >= theme::SPLIT_DIFF).then(|| columns.build(k)))
        .child(again.build(k))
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
