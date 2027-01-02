//! What every panel beside the conversation has: a name, the way back, and where what it shows
//! comes from.

use piecrust_core::Source;

use super::Request;
use super::kit::theme::{self, S1, S2, S4};
use super::kit::{
    ARROW_LEFT, Color, El, Kit, Tx, col, disclosure, icon_button, label, paragraph, row, scrolling,
    tag, unfolding,
};

/// The key of what scrolls in a panel.
pub(crate) const BODY: &str = "panel body";
/// The key of the title.
const TITLE: &str = "panel title";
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
    /// Of everything in the panel. `None` if its sections say it themselves.
    pub(crate) source: Option<Source>,
    /// The panel hides the conversation. It needs a way back, and its bar starts that far from
    /// the edge.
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
    let leave = top.covers.map(|_| {
        icon_button(k, &ARROW_LEFT, "돌아가기")
            .shortcut("Esc")
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Leave, tx))
            .build(k)
    });
    barred(top, leave, k, buttons)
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
        .build(k);
    barred(top, Some(back), k, None)
}

fn barred(top: Top, back: Option<El>, k: &Kit, buttons: impl IntoIterator<Item = El>) -> El {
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
        .child(row().grow(1.0).min_w(0.0).children(summary))
        // It comes and goes without moving anything, and nothing else is ever in its place.
        .children(source.map(|source| source_mark(source, k)))
        .children(buttons);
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

/// A part of a panel under its heading. `mark` says where the part comes from, if the bar does
/// not say it of everything.
pub(crate) fn section(title: &'static str, mark: Option<El>, k: &Kit) -> El {
    let heading = paragraph(title, theme::UI_STRONG, k.fg.neutral)
        .selectable(false)
        .role("heading")
        .level(2);
    let head = row().w_full().min_h(theme::MARK).gap(S2).center_y();
    col()
        .key(title)
        .role("group")
        .label(title)
        .w_full()
        .gap(S2)
        .child(head.child(heading).child(row().grow(1.0)).children(mark))
}

/// Where what follows comes from: a short word, and the whole sentence for who asks. The words
/// beside it give way, and it is never cut: inside and outside differ in one letter near its end.
pub(crate) fn source_mark(source: Source, k: &Kit) -> El {
    let words = source.words();
    row()
        .role("note")
        .label(words)
        .help(words)
        .h(theme::MARK)
        .px(S2)
        .center_y()
        .radius(k.radius.sm)
        .fill(k.bg.neutral_weak.rest)
        .child(tag(source.label(), theme::SMALL, k.fg.muted))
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
