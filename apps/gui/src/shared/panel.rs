//! What every panel beside the conversation has: a name, the way back, and where what it shows
//! comes from.

use piecrust_core::Source;

use super::Request;
use super::kit::theme::{self, S1, S2, S4};
use super::kit::{ARROW_LEFT, Color, El, Kit, Tx, col, icon_button, label, paragraph, row, tag};

/// What a panel says about all of itself: in parts for the eye, and in one sentence for who
/// cannot see them.
pub(crate) struct Summary {
    pub(crate) said: String,
    pub(crate) parts: Vec<(String, Color)>,
}

pub(crate) struct Top {
    /// Its key too: the keyboard goes into it by this name.
    pub(crate) name: &'static str,
    /// Beside the name.
    pub(crate) summary: Option<Summary>,
    /// Of everything in the panel. `None` if its sections say it themselves.
    pub(crate) source: Option<Source>,
    /// The panel hides the conversation. It needs a way back, and its bar starts that far from
    /// the edge.
    pub(crate) covers: Option<f32>,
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
    let bar = row()
        .w_full()
        .h(theme::BAR)
        .pl(covers.unwrap_or(S4))
        .pr(S2)
        .gap(S2)
        .center_y()
        .window_drag()
        .children(back)
        .child(
            tag(name, theme::PANEL_TITLE, k.fg.neutral)
                .role("heading")
                .level(1)
                // Clear of the ring around the way back.
                .pl(if covers.is_some() { S1 } else { 0.0 }),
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
            let words = paragraph(source.words(), theme::NOTE, k.fg.muted);
            col().w_full().px(S4).child(words)
        }))
}
