//! What every panel beside the conversation has: a name, the way back, and where what it shows
//! comes from.

use piecrust_core::Source;

use super::Request;
use super::kit::theme::{self, S1, S2, S3, S4};
use super::kit::{
    self, ARROW_LEFT, Color, El, Icon, IntoPressHandler, Kit, SHIELD, Tx, col, disclosure, glyphs,
    icon_button, label, paragraph, row, scrolling, shown_with, tag, unfolding,
};

/// The key of what scrolls in a panel.
pub(crate) const BODY: &str = "panel body";
/// The key of the title.
const TITLE: &str = "panel title";
/// The key of the button that leaves a page inside a panel.
pub(crate) const BACK: &str = "panel back";
/// The key of the row of tabs, in a panel that has one.
pub(crate) const TABS: &str = "panel tabs";
/// The key of the buttons at the end of the bar.
pub(crate) const BUTTONS: &str = "panel buttons";
/// The key of the line that shows the explanations.
const DETAILS: &str = "panel details";

/// What a panel says about all of itself: in parts for the eye, and in one sentence for who
/// cannot see them.
pub(crate) struct Summary {
    pub(crate) said: String,
    pub(crate) parts: Vec<(String, Color)>,
}

pub(crate) struct Top {
    /// Its key too.
    pub(crate) name: &'static str,
    /// Beside the name.
    pub(crate) summary: Option<Summary>,
    /// Of everything in the panel whose section does not say another one, see [`source_of`].
    /// `None` if its sections say it themselves.
    pub(crate) source: Option<Source>,
    /// The panel hides the conversation. It needs a way out, and its bar starts that far from the
    /// edge.
    pub(crate) covers: Option<f32>,
}

/// The keyboard of a panel that opens. A key brings it to `control`, or to the first one inside
/// what is keyed so. With none, or for the pointer, it goes to the title.
pub(crate) fn focus(control: Option<&str>, tx: &mut Tx) {
    let control = control.filter(|_| tx.by_keys());
    tx.focus(control.unwrap_or(TITLE), tx.by_keys());
}

/// For a control that had the keyboard and is gone: the title of the panel inside `scope` takes
/// it, so that Tab goes on from there and not from the start of the window.
pub(crate) fn keep_keyboard(scope: &'static str, tx: &mut Tx) {
    tx.focus_in(scope, TITLE, true);
}

/// The empty panel. What it shows goes below, as further children.
pub(crate) fn panel<S: 'static>(
    top: Top,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
    buttons: impl IntoIterator<Item = El>,
) -> El {
    with_tabs(top, k, ask, None, buttons)
}

/// The same with a row of tabs in its bar, beside the name. They get the room that is left.
pub(crate) fn with_tabs<S: 'static>(
    top: Top,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
    tabs: Option<El>,
    buttons: impl IntoIterator<Item = El>,
) -> El {
    // A cross at the end: an arrow at the left goes back inside of a panel, or of a page in it.
    let leave = top.covers.map(|_| {
        icon_button(k, &glyphs::CLOSE, "돌아가기")
            .shortcut("Esc")
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Leave, tx))
            .build(k)
    });
    barred(top, None, k, tabs, buttons, leave)
}

/// A page inside a panel, which the button at its left leaves for the one before.
pub(crate) fn inner<S: 'static>(
    top: Top,
    k: &Kit,
    back: (&str, fn() -> Request),
    ask: fn(&mut S, Request, &mut Tx),
) -> El {
    let (name, to) = back;
    let back = icon_button(k, &ARROW_LEFT, name)
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| ask(state, to(), tx))
        .build(k)
        .key(BACK);
    barred(top, Some(back), k, None, None, None)
}

fn barred(
    top: Top,
    back: Option<El>,
    k: &Kit,
    tabs: Option<El>,
    buttons: impl IntoIterator<Item = El>,
    leave: Option<El>,
) -> El {
    let Top {
        name,
        summary,
        source,
        covers,
    } = top;
    let summary = summary.map(|Summary { said, parts }| {
        let parts = parts
            .into_iter()
            .map(|(words, color)| label(words, theme::SMALL, color));
        row()
            .role("group")
            .label(said)
            .shrink()
            .min_w(0.0)
            .gap(S2)
            .children(parts)
    });
    // The heading takes the keyboard where no control can, and is no stop of Tab. It is nothing to
    // press, so it has no ring.
    let title = label(name, theme::PANEL_TITLE, k.fg.neutral)
        .key(TITLE)
        .role("heading")
        .level(1)
        .focusable(true)
        .tab_index(-1)
        .keyboard_focus_only()
        .no_focus_ring();
    let buttons: Vec<El> = buttons.into_iter().collect();
    let buttons = (!buttons.is_empty()).then(|| row().key(BUTTONS).gap(S2).children(buttons));
    let inside = back.is_some();
    let bar = row()
        .w_full()
        .h(theme::BAR)
        .pl(covers.unwrap_or(if inside { S2 } else { S4 }))
        .pr(S2)
        .gap(S2)
        .center_y()
        .window_drag()
        .children(back)
        // Clear of the ring around the way back.
        .child(title.ml(if inside { S1 } else { 0.0 }).mr(S1))
        .child(row().grow(1.0).min_w(0.0).children(summary).children(tabs))
        // It comes and goes without moving anything, and nothing else is ever in its place.
        .children(source.map(|source| source_mark(source, k)))
        .children(buttons)
        .children(leave);
    col()
        .key(name)
        .role("region")
        .label(name)
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.bg.default.rest)
        .child(bar)
}

/// A part of a panel under its label. `mark` says where the part comes from, if the bar does not
/// say it of everything. Where the two do not fit beside each other it goes below.
pub(crate) fn section(title: &'static str, mark: Option<El>, k: &Kit) -> El {
    let heading = tag(title, theme::SMALL, k.fg.subtle)
        .role("heading")
        .level(2);
    let head = row()
        .w_full()
        .flex_wrap()
        .gap(S2)
        .center_y()
        .justify_between();
    col()
        .key(title)
        .role("group")
        .label(title)
        .w_full()
        .gap(S1)
        .child(head.child(heading).children(mark))
}

/// What the bar says of a panel of parts from these places, and each part that is from another one
/// says so itself. Only a panel whose every part was checked is called that: what nobody marked is
/// never taken for checked.
pub(crate) fn source_of(parts: impl IntoIterator<Item = Source>) -> Option<Source> {
    let mut parts = parts.into_iter().peekable();
    parts.peek()?;
    let checked = parts.all(|part| part == Source::Outside);
    Some(if checked {
        Source::Outside
    } else {
        Source::Inside
    })
}

/// Where what follows comes from: a short word, and the whole sentence for who asks. What was
/// checked outside has the shield of `PieCrust` with it, and nothing from inside has. The words
/// beside it give way, and it is never cut: inside and outside differ in one letter near its end.
pub(crate) fn source_mark(source: Source, k: &Kit) -> El {
    let words = source.words();
    row()
        .role("note")
        .label(words)
        .help(words)
        .h(theme::MARK)
        .gap(S1)
        .center_y()
        .children((source == Source::Outside).then(|| kit::mark(&SHIELD, k.fg.muted)))
        .child(tag(source.label(), theme::SMALL, k.fg.muted))
}

/// What comes from the sandbox among words of `PieCrust`: it stands behind a line, as whoever
/// wrote it chose the words, and they may read like ours.
pub(crate) fn quoted(k: &Kit, content: El) -> El {
    col()
        .gap(theme::HAIR)
        .pl(S2)
        .border_sides([0.0, 0.0, 0.0, theme::QUOTE], k.stroke.contrast)
        .child(content)
}

/// The rows of a part, with a hairline between them.
pub(crate) fn ruled(rows: impl IntoIterator<Item = El>, k: &Kit) -> El {
    let rows = rows.into_iter().enumerate();
    col()
        .w_full()
        .children(rows.map(|(at, row)| nth(at, row, k)))
}

/// The row `at` this place of [`ruled`], for a list that builds only what is in sight.
pub(crate) fn nth(at: usize, row: El, k: &Kit) -> El {
    match at {
        0 => row,
        _ => row.border_sides([theme::HAIR, 0.0, 0.0, 0.0], k.stroke.muted),
    }
}

/// A row: one thing in one line, with [`named`] or a [`kit::path`], and below it what is said of
/// it, with [`meta`]. `sign` has a column of its own: if one row of a list has one, the others
/// give an empty one. `trailing` is a value, a switch or an icon button. What a row does is hidden
/// with [`acts`] until the pointer or the keyboard is on it.
pub(crate) fn item(
    sign: Option<El>,
    title: El,
    meta: Option<El>,
    trailing: impl IntoIterator<Item = El>,
) -> El {
    // The first line has the sign at its left and what trails at its right.
    let line = || row().h(theme::UI.line_height).center_y();
    let (one, two) = theme::ITEM;
    let (height, below) = match meta {
        Some(_) => (two, theme::SMALL.line_height),
        None => (one, 0.0),
    };
    row()
        .w_full()
        .min_h(height)
        .py((height - theme::UI.line_height - below) / 2.0)
        .gap(S2)
        .items_start()
        .hover_group()
        .children(sign.map(|sign| line().w(theme::ICON).child(sign)))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(title)
                .children(meta),
        )
        .children(trailing.into_iter().map(|part| line().child(part)))
}

/// An [`item`] whose title somebody else wrote: it stands behind the line of [`quoted`]. What
/// `PieCrust` says below it has no line and starts where the words of the title do.
pub(crate) fn wrote(
    k: &Kit,
    sign: Option<El>,
    title: El,
    meta: Option<El>,
    trailing: impl IntoIterator<Item = El>,
) -> El {
    let meta = meta.map(|meta| col().w_full().pl(S2).child(meta));
    item(sign, quoted(k, title), meta, trailing)
}

/// An [`item`] that shows and hides what belongs to it below. All of it can be pressed, and
/// `beside` stands at its end for what is pressed on its own.
pub(crate) fn opens<M>(
    k: &Kit,
    name: impl Into<String>,
    open: bool,
    flip: impl IntoPressHandler<M>,
    item: El,
    beside: Option<El>,
    content: Option<El>,
) -> El {
    let first = |part: El| {
        let line = row().h(theme::UI.line_height).center_y();
        line.my((theme::ITEM.0 - theme::UI.line_height) / 2.0)
            .child(part)
    };
    let inner = row()
        .w_full()
        .gap(S2)
        .items_start()
        .child(item.grow(1.0).shrink().min_w(0.0))
        .child(first(kit::chevron(k, open)));
    let line = row()
        .role("button")
        .label(name)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .on_press(flip)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        // Its words stand where all do, and the ground under the pointer reaches out from there.
        .mx(-S2)
        .px(S2)
        .radius(k.radius.md)
        .hover_group()
        .press_group()
        .child(kit::gives(inner, theme::MEASURE, theme::ITEM.0));
    let line = kit::pressable(k, k.bg.default, line);
    let head = row()
        .w_full()
        .gap(S3)
        .items_start()
        .child(line)
        .children(beside.map(first));
    col()
        .w_full()
        .child(head)
        .child(unfolding(content.filter(|_| open)))
}

/// Words in quotation marks, as [`piecrust_core::quoted`] writes them, for the title of [`wrote`]:
/// its line is there in the place of the marks. What does not show is still an escape, and a
/// screen reader hears the marks.
pub(crate) fn theirs(k: &Kit, words: &str) -> El {
    let bare = words.strip_prefix('"').and_then(|it| it.strip_suffix('"'));
    paragraph(bare.unwrap_or(words), theme::UI, k.fg.neutral).label(words)
}

/// What a row of a list is, in one line.
pub(crate) fn named(words: impl Into<String>, k: &Kit) -> El {
    label(words, theme::UI, k.fg.neutral)
}

/// What is said of a row below it, and a word at its end.
pub(crate) fn meta(words: impl Into<String>, k: &Kit) -> El {
    label(words, theme::SMALL, k.fg.subtle)
}

/// A button of an [`item`], which shows with the pointer on the row or the keyboard on the button.
/// Its room is there without it, so nothing moves.
pub(crate) fn acts(button: El) -> El {
    shown_with(button)
}

/// A state that is a sentence. Only its sign has a colour.
pub(crate) fn said(sign: &'static Icon, ink: Color, words: impl Into<String>, k: &Kit) -> El {
    signed(sign, ink, paragraph(words, theme::UI, k.fg.neutral))
}

/// The same for a sentence with names from code in it.
pub(crate) fn signed(sign: &'static Icon, ink: Color, sentence: El) -> El {
    let sign = row()
        .h(theme::UI.line_height)
        .center_y()
        .child(kit::mark(sign, ink));
    row()
        .w_full()
        .gap(S2)
        .items_start()
        .child(sign)
        .child(sentence)
}

/// What explains the part that it stands in, in few words.
pub(crate) fn about(words: impl Into<String>, k: &Kit) -> El {
    paragraph(words, theme::ABOUT, k.fg.muted)
}

/// What something is called, and what it is. All of them in a list begin at one edge. Something
/// long, such as a path, is an [`item`] instead.
pub(crate) fn fact(name: impl Into<String>, value: impl Into<String>, k: &Kit) -> El {
    row()
        .w_full()
        .py(S1)
        .gap(S3)
        .items_start()
        .child(paragraph(name, theme::UI, k.fg.muted).w(theme::TERM))
        .child(paragraph(value, theme::UI, k.fg.neutral).grow(1.0))
}

/// A [`fact`] that is a number. All of them in a list end at one edge.
pub(crate) fn amount(name: &str, value: impl Into<String>, k: &Kit) -> El {
    row()
        .w_full()
        .py(S1)
        .gap(S3)
        .items_start()
        .justify_between()
        .child(paragraph(name, theme::UI, k.fg.muted))
        .child(paragraph(value, theme::UI, k.fg.neutral))
}

/// The name over a field, which assistive technology has from the field itself.
pub(crate) fn field_name(words: &str, k: &Kit) -> El {
    tag(words, theme::ABOUT, k.fg.neutral).pb(S1).a11y_hidden()
}

/// The explanations that are worth keeping, closed at the end of a panel.
pub(crate) fn details<S: 'static>(
    open: bool,
    k: &Kit,
    flip: impl Fn(&mut S) + 'static,
    content: impl IntoIterator<Item = El>,
) -> El {
    let words = label("자세히", theme::SMALL, k.fg.muted);
    let line = disclosure(k, "자세히", open, words)
        .on_press(flip)
        .key(DETAILS);
    let content = open.then(|| col().w_full().pt(S1).gap(S2).children(content));
    col().w_full().child(line).child(unfolding(content))
}

/// What scrolls below the bar, one for each panel. `name` says what it is.
pub(crate) fn body(k: &Kit, name: &str, content: El) -> El {
    let content = content
        .key(BODY)
        .role("group")
        .label(name)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        // A press on its words brings the keyboard here, for the page keys. It is no stop of
        // Tab, and has no ring around all of it.
        .focusable(true)
        .tab_index(-1)
        .no_focus_ring();
    scrolling(k, content)
}
