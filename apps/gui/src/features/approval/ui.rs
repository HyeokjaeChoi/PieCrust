use piecrust_client::approval::{Answer, What};
use piecrust_client::{Field, Line, Part, Yes};
use ring::digest::{SHA256, digest};

use super::Approval;
use crate::shared::kit::theme::{self, S1, S2, S3, S4, S5};
use crate::shared::kit::{
    ARROW_DOWN, Color, Dialog, El, Kit, LiveRegion, SHIELD, ScrollSpec, TextStyle, Tx, WARNING,
    answer, col, el, icon_button, mark, not_ours, paragraph, primary, quiet, row, seal, secondary,
    tag,
};
use crate::shared::{Port, Request};

/// The question scrolls with this name, whichever it is.
const QUESTION: &str = "question";

pub(crate) fn scroll(approval: &Approval, pages: i32, tx: &mut Tx) {
    tx.scroll_page(approval.key(QUESTION), pages);
}

impl Approval {
    /// Another question is another element, so that it begins at its top, with the keyboard on
    /// its own "거부".
    fn key(&self, name: &str) -> String {
        let id = self.asking.question().map(|question| &question.id);
        id.map_or_else(String::new, |id| {
            format!("{name} {} {}", id.process, id.number)
        })
    }
}

/// How far an action reaches, as the ink of the signs on its card. The words say it too.
fn ink(what: &What, k: &Kit) -> Color {
    match what {
        What::Push { .. } | What::McpCall { .. } => k.fg.warning,
        What::Host { .. } => k.fg.informative,
        What::Command { .. } => k.fg.critical,
    }
}

/// The row that stays while the card is put down.
pub(crate) fn band<S: 'static>(
    approval: &Approval,
    k: &Kit,
    port: Port<S, Approval>,
) -> Option<El> {
    let card = approval.asking.card("").filter(|_| !approval.open)?;
    let ink = ink(&approval.asking.question()?.what, k);
    let words = format!("PieCrust 승인 대기 · {} · {}", card.kind, card.until);
    Some(
        row()
            .key("approval waits")
            .w_full()
            .px(S4)
            .py(S2)
            .gap(S3)
            .center_y()
            .child(mark(&SHIELD, ink))
            .child(
                paragraph(words, theme::UI_STRONG, k.fg.neutral)
                    .live_region(LiveRegion::Assertive)
                    .grow(1.0),
            )
            .child(
                primary("승인 보기", k)
                    .on_press(move |state: &mut S, _: &mut Tx| (port.get_mut)(state).show())
                    .build(k),
            ),
    )
}

/// `size` is that of the window.
pub(crate) fn view<S: 'static>(
    approval: &Approval,
    workspace: &str,
    (width, height): (f32, f32),
    k: &Kit,
    port: Port<S, Approval>,
    layers: &mut Vec<El>,
) {
    let (Some(card), Some(asked)) = (approval.asking.card(workspace), approval.asking.question())
    else {
        return;
    };
    if !approval.open {
        return;
    }
    let ink = ink(&asked.what, k);
    let title = format!("PieCrust 승인 · {}", card.kind);
    let ask = |request: fn() -> Request| {
        move |state: &mut S, tx: &mut Tx| (port.ask)(state, request(), tx)
    };
    let words = |words: &str| paragraph(words, theme::WARNS, k.fg.neutral).w_full();
    // How long the yes holds. What Enter does stands right below, by the answers.
    let list = |lines: &[String]| {
        let line = |line: &String| paragraph(line, theme::ABOUT, k.fg.muted).w_full();
        col().w_full().children(lines.iter().map(line))
    };
    let stands_out = |lines: &[String], unseen: &[Option<String>]| {
        let line = |(at, line): (usize, &String)| {
            let unseen = unseen.get(at).and_then(Option::as_deref);
            let says = col().shrink().min_w(0.0).w_full().child(words(line));
            row()
                .w_full()
                .gap(S2)
                // One sign for all of them. The others begin where its words do.
                .child(
                    row()
                        .w(theme::ICON)
                        .h(theme::WARNS.line_height)
                        .center_y()
                        .children((at == 0).then(|| mark(&WARNING, ink))),
                )
                .child(says.children(unseen.map(|words| not_drawn(words, k))))
        };
        let lines = lines.iter().enumerate().map(line);
        (lines.len() > 0).then(|| col().w_full().gap(S2).children(lines))
    };
    let inside = (width - 2.0 * theme::APPROVAL_MARGIN).min(theme::APPROVAL) - 2.0 * S5;
    let names = [theme::FIELD, theme::FIELD_LEAST];
    let names = names
        .into_iter()
        .find(|names| inside - names - S3 >= theme::ID);
    let [of_fields, of_warnings] = approval.unseen.get_or_init(|| {
        let values = card.fields.iter().map(|one| unseen("값", &one.value));
        // One of them ends with a path that decides, and it is not among the values.
        let warnings = card.warnings.iter().map(|line| unseen("경고", line));
        [values.collect(), warnings.collect()]
    });
    let fields = card.fields.iter().zip(of_fields);
    let fields = fields.map(|(one, unseen)| field(one, unseen.as_deref(), names, k));
    let fields = col().gap(S2).children(fields);

    let head = row()
        .w_full()
        .pl(S5)
        .pr(S3)
        .pt(S3)
        .gap(S2)
        .center_y()
        .child(seal(ink))
        .child(paragraph(&title, theme::UI_STRONG, k.fg.neutral).grow(1.0))
        .child(
            quiet("나중에", k)
                .help("답하지 않고 내려 둡니다. Esc")
                .on_press(ask(|| Request::PutDown))
                .build(k),
        );
    let question = col()
        .key(approval.key(QUESTION))
        .role("group")
        .label("승인할 내용")
        .w_full()
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .on_scroll_tail_gap(1.0, move |state: &mut S, more| {
            (port.get_mut)(state).end = !more;
        })
        .child(
            col()
                .w_full()
                .px(S5)
                .pt(S3)
                .gap(if names == Some(theme::FIELD) { S5 } else { S4 })
                .child(
                    col()
                        .w_full()
                        .gap(S1)
                        .child(
                            paragraph(&card.asks, theme::APPROVAL_TITLE, k.fg.neutral)
                                .w_full()
                                .role("heading"),
                        )
                        .child(paragraph(
                            format!("{}.", card.until),
                            theme::NOTE,
                            k.fg.muted,
                        )),
                )
                .children(stands_out(&card.first, &[]))
                .child(fields)
                .children(stands_out(&card.warnings, of_warnings))
                .child(list(&card.last)),
        );

    let yes = approval.yes();
    let small = height < theme::APPROVAL_LEAST;
    let note = approval.note.unwrap_or(match yes {
        _ if small => "창을 키우면 승인할 수 있습니다.",
        _ if approval.has_more() => "아래에 내용이 더 있습니다. 끝까지 읽으면 승인할 수 있습니다.",
        Yes::Blocked => "지금은 거부만 할 수 있습니다.",
        Yes::Answered => "답을 보냈습니다.",
        Yes::Unread | Yes::TooEarly | Yes::Counts => "Enter로는 승인되지 않습니다.",
    });
    let way_down = approval.has_more().then(|| {
        icon_button(k, &ARROW_DOWN, "아래 내용 보기")
            // The line beside it says so. A tooltip would lie over the answers.
            .help("")
            .on_press(move |state: &mut S, tx: &mut Tx| scroll((port.get)(state), 1, tx))
            .build(k)
            // The keyboard has Page Down, and stays on "거부".
            .focusable(false)
    });
    let stop =
        answer(quiet("거부하고 작업 중단", k).flush()).on_press(ask(|| Request::RefuseAndStop));
    let refuse = answer(secondary("거부", k)).on_press(ask(|| Request::Answer(Answer::Deny)));
    let approve = answer(primary(card.yes, k))
        .aria_disabled(small || yes != Yes::Counts)
        .on_press(ask(|| Request::Answer(Answer::Approve)));
    let answers = col()
        .key(approval.key("answers"))
        .w_full()
        .px(S5)
        .pb(S5)
        .gap(S5)
        .child(
            // Where the question goes on below, or its last line and the note read as one. It has
            // its room also without the line: the answers do not move.
            el().w_full()
                .h(theme::HAIR)
                .mb(S3 - S5)
                .fill(if approval.has_more() {
                    k.stroke.weak
                } else {
                    Color::TRANSPARENT
                }),
        )
        .child(
            // As high with the way down as without it: the answers do not move.
            row()
                .w_full()
                .pr(theme::BUTTON + S2)
                .child(paragraph(note, theme::ABOUT, k.fg.muted).grow(1.0))
                .children(way_down.map(|down| {
                    let above = (theme::ABOUT.line_height - theme::BUTTON) / 2.0;
                    down.pin(None, Some(above), Some(0.0), None)
                })),
        )
        .child(
            // Without room beside each other, the two answers go below what also ends the work.
            row()
                .w_full()
                .flex_wrap()
                .gap(S2)
                .child(stop.build(k))
                .child(
                    row()
                        .grow(1.0)
                        .justify_end()
                        // The ring around one stays clear of the other.
                        .gap(S3)
                        .child(
                            refuse
                                .build(k)
                                .min_w(theme::ANSWER)
                                .autofocus()
                                // Also when the card came while the mouse was in use.
                                .focus_ring_always(),
                        )
                        .child(approve.build(k).min_w(theme::ANSWER)),
                ),
        );
    Dialog::alert("approval", title)
        .open(true)
        .fit()
        .header(false)
        .body_padded(false)
        .body_scrollable(false)
        .width(theme::APPROVAL)
        .layer_margin(theme::APPROVAL_MARGIN)
        .on_close_tx(ask(|| Request::PutDown))
        .child(head)
        .child(question)
        .child(answers)
        .build(k, layers);
    // The next question may come together with something that moves. Its card would grow out of
    // the old one, with both questions over one another and answers that pass under the pointer.
    if let Some(card) = layers.pop() {
        layers.push(card.instant_changes());
    }
}

/// Which characters of a value may be an empty box on this screen, as code points: two values that
/// differ only there would look the same. Of many, only the first are written out. The digest is
/// that of the whole value, so what is left out still tells one value from another. `of` is what
/// the value is called.
fn unseen(of: &str, value: &str) -> Option<String> {
    const WRITTEN: usize = 16;
    let signs = not_ours(value);
    let points = signs.iter().take(WRITTEN);
    let points = points.map(|&sign| format!("U+{:04X}", u32::from(sign)));
    let points = points.collect::<Vec<_>>().join(" ");
    let count = signs.len();
    let rest = match count {
        0 => return None,
        1..=WRITTEN => String::new(),
        _ => {
            let digest = digest(&SHA256, value.as_bytes());
            let digest = digest.as_ref().iter().map(|byte| format!("{byte:02x}"));
            format!(
                "\n그 밖에 {}개. {of} 전체의 SHA-256\n{}",
                count - WRITTEN,
                digest.collect::<String>()
            )
        }
    };
    Some(format!(
        "제대로 보이지 않을 수 있는 글자 {count}개: {points}{rest}"
    ))
}

/// What [`unseen`] says, on the ground of what is not of the value.
fn not_drawn(words: &str, k: &Kit) -> El {
    let ground = k.bg.neutral_weak.pressed;
    row()
        .w_full()
        .mt(S1)
        .px(S2)
        .py(S1)
        .gap(S2)
        .items_start()
        .radius(k.radius.xs)
        // A value can have these words in it, but no ground.
        .fill(ground)
        .child(
            row()
                .h(theme::NOTE.line_height)
                .center_y()
                .child(mark(&WARNING, k.fg.warning)),
        )
        .child(
            paragraph(words, theme::NOTE, k.fg.neutral)
                .grow(1.0)
                .fill(ground),
        )
}

/// The name has a column of its own, `names` wide. Without room for it beside an id of 40
/// characters it stands above.
fn field(field: &Field, unseen: Option<&str>, names: Option<f32>, k: &Kit) -> El {
    // Its lines are cut to so many letters, and none of them may break.
    let names = names.filter(|names| *names == theme::FIELD || field.name != "인수");
    match names {
        Some(_) => row().gap(S3),
        None => col(),
    }
    .role("group")
    .label(field.name.clone())
    .w_full()
    .child(paragraph(field.name.clone(), theme::NOTE, k.fg.muted).w(names.unwrap_or(theme::FIELD)))
    .child(
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .children(
                field
                    .lines
                    .iter()
                    .map(|one| line(one, looks(&field.name, k), k)),
            )
            .children(unseen.map(|words| not_drawn(words, k))),
    )
}

/// How the value of the field with this name is written. Where a push goes decides more than the
/// two ids, and a size is counted by `PieCrust` and is no code.
fn looks(name: &str, k: &Kit) -> (TextStyle, Color) {
    match name {
        "이전 SHA" | "새 SHA" => (theme::CODE, k.fg.muted),
        "올리는 크기" | "인수의 크기" => (theme::WARNS, k.fg.neutral),
        _ => (theme::APPROVAL_VALUE, k.fg.neutral),
    }
}

/// Nothing of a value is cut. What is not of the value stands on another ground.
fn line(line: &Line, (font, color): (TextStyle, Color), k: &Kit) -> El {
    let parts = line.parts.iter().map(|part| match part {
        Part::Value(text) => paragraph(text.as_str(), font, color),
        // The space in front of a line needs no ground.
        Part::Ours(text) if text.trim().is_empty() => {
            tag(text.as_str(), theme::APPROVAL_VALUE, k.fg.muted)
        }
        Part::Ours(text) => tag(text.as_str(), theme::APPROVAL_VALUE, k.fg.muted)
            .radius(k.radius.xs)
            .fill(k.bg.neutral_weak.pressed),
    });
    let note = (!line.note.is_empty())
        .then(|| paragraph(format!("({})", line.note), theme::NOTE, k.fg.muted));
    col()
        .w_full()
        .child(row().w_full().children(parts))
        .children(note)
}
