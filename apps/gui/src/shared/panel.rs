//! What every panel beside the conversation has: a name, the way back, and where what it shows
//! comes from.

use piecrust_core::Source;

use super::Request;
use super::kit::theme::{self, S1, S2, S4};
use super::kit::{
    ARROW_LEFT, Color, El, Kit, Tx, col, disclosure, icon_button, label, row, scrolling, tag,
    unfolding,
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

/// The empty panel. What it shows goes below, as further children.
pub(crate) fn panel<S: 'static>(
    top: Top,
    k: &Kit,
    ask: fn(&mut S, Request, &mut Tx),
    buttons: impl IntoIterator<Item = El>,
) -> El {
    let Top {
        name,
        summary,
        source,
        covers,
    } = top;
    let back = covers.map(|_| {
        icon_button(k, &ARROW_LEFT, "돌아가기")
            .shortcut("Esc")
            .press_on_return(true)
            .on_press(move |state: &mut S, tx: &mut Tx| ask(state, Request::Leave, tx))
            .build(k)
    });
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
    // The heading takes the keyboard where no control can, and is no stop of Tab.
    let title = tag(name, theme::PANEL_TITLE, k.fg.neutral)
        .key(TITLE)
        .role("heading")
        .level(1)
        .focusable(true)
        .tab_index(-1)
        .keyboard_focus_only()
        .radius(k.radius.sm)
        .focus_ring(theme::RING, S1, k.fg.accent);
    let buttons: Vec<El> = buttons.into_iter().collect();
    let buttons = (!buttons.is_empty()).then(|| row().key(BUTTONS).gap(S2).children(buttons));
    let bar = row()
        .w_full()
        .h(theme::BAR)
        .pl(covers.unwrap_or(S4))
        .pr(S2)
        .gap(S2)
        .center_y()
        .window_drag()
        .children(back)
        // Clear of the ring around the way back, and what follows is clear of its own.
        .child(
            title
                .ml(if covers.is_some() { S1 } else { 0.0 })
                .mr(S1 + theme::RING),
        )
        .child(row().grow(1.0).min_w(0.0).children(summary))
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
        .children(source.map(|source| {
            col()
                .w_full()
                .px(S4)
                .child(row().child(source_mark(source, k)))
        }))
}

/// Where what follows comes from: a short word, and the whole sentence for who asks.
pub(crate) fn source_mark(source: Source, k: &Kit) -> El {
    let words = source.words();
    row()
        .role("note")
        .label(words)
        .help(words)
        .shrink()
        .h(theme::MARK)
        .px(S2)
        .center_y()
        .radius(k.radius.sm)
        .fill(k.bg.neutral_weak.rest)
        .child(label(source.label(), theme::SMALL, k.fg.muted))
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
