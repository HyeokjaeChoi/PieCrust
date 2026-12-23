//! Small pieces that more than one page draws.

use std::rc::Rc;

use rune::{El, GrowthSpec, Icon, ScrollSpec, TextStyle, col, icon, row, text};
use rune_kit::{ControlSize, IconButton, IconButtonVariant, Kit};

use super::theme;

/// One line that ends in `…` when it does not fit.
pub(crate) fn label(words: impl Into<String>, font: TextStyle, color: rune::Color) -> El {
    text(words.into())
        .font(font)
        .color(color)
        .truncate()
        .shrink()
        .min_w(0.0)
}

/// One line that is always whole, such as a state.
pub(crate) fn tag(words: impl Into<String>, font: TextStyle, color: rune::Color) -> El {
    text(words.into()).font(font).color(color)
}

/// Text that wraps, inside a word too, and that can be selected.
pub(crate) fn paragraph(words: impl Into<String>, font: TextStyle, color: rune::Color) -> El {
    text(words.into())
        .font(font)
        .color(color)
        .wrap_anywhere()
        .selectable(true)
        .shrink()
        .min_w(0.0)
}

/// A sign beside words that say the same, so assistive technology does not hear of it.
pub(crate) fn mark(sign: &'static Icon, color: rune::Color) -> El {
    icon(sign, theme::ICON).color(color).a11y_hidden()
}

pub(crate) fn icon_button(sign: &'static Icon, name: &str) -> IconButton {
    IconButton::new(sign)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Large)
        .label(name)
        .help(name)
}

/// The line that shows and hides what belongs to it.
pub(crate) fn disclosure(k: &Kit, name: impl Into<String>, open: bool, content: El) -> El {
    let sign = if open {
        k.glyph.chevron_down
    } else {
        &rune_kit::glyphs::CHEVRON_RIGHT
    };
    row()
        .role("button")
        .label(name)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(theme::TOOL_ROW)
        .px(theme::S1)
        .gap(theme::S2)
        .center_y()
        .radius(k.radius.md)
        .hover(k.c.hover)
        .child(mark(sign, k.c.icon_muted))
        .child(content.grow(1.0).shrink().min_w(0.0))
}

/// Where each line of `output` starts, and its end. A last line break starts no line.
pub(crate) fn starts(output: &str) -> Rc<[usize]> {
    let output = output.strip_suffix('\n').unwrap_or(output);
    let breaks = output.match_indices('\n').map(|(at, _)| at + 1);
    std::iter::once(0)
        .chain(breaks)
        .chain([output.len() + 1])
        .collect()
}

/// Fixed-width text of any length that scrolls in a box. Only the lines in sight are built.
/// `whole` finds the text that `starts` was made from.
pub(crate) fn lines<S: 'static>(
    k: &Kit,
    key: &str,
    name: &str,
    starts: Rc<[usize]>,
    whole: impl Fn(&S) -> &str + 'static,
) -> El {
    let color = k.c.text_muted;
    let height = theme::CODE.line_height;
    let count = starts.len().saturating_sub(1);
    let rows = col()
        .w_full()
        .selection_group(true)
        .growth(GrowthSpec::default())
        .virtual_rows::<S>(
            count,
            height,
            |_, at| at.to_string().into(),
            move |state, at| {
                let line = starts.get(at).zip(starts.get(at + 1));
                let line = line.and_then(|(from, to)| whole(state).get(*from..to - 1));
                paragraph(line.unwrap_or_default(), theme::CODE, color).w_full()
            },
        )
        .virtual_rows_version(count);
    let shown = (count as f32 * height + 2.0 * theme::S2).min(theme::OUTPUT);
    col()
        .key(key)
        .role("group")
        .label(name)
        .focusable(true)
        .w_full()
        .min_h(shown)
        .max_h(theme::OUTPUT)
        .px(theme::S3)
        .py(theme::S2)
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .scroll(ScrollSpec::default())
        .child(rows)
}
