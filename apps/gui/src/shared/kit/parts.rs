//! Small pieces that more than one page draws.

use std::f32::consts::FRAC_PI_2;
use std::ops::Range;
use std::rc::Rc;

use rune::{El, GrowthSpec, Icon, ScrollSpec, Spring, TextStyle, Transition, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Keybind, Kit};

use super::theme;

/// One line that ends in `…` when it does not fit. Then the pointer brings up all of it.
pub(crate) fn label(words: impl Into<String>, font: TextStyle, color: rune::Color) -> El {
    let words = words.into();
    text(words.clone())
        .help_when_truncated(words)
        .font(font)
        .color(color)
        .truncate()
        .shrink()
        .min_w(0.0)
}

/// The end of a path names the folder, so the beginning goes when it does not fit.
pub(crate) fn path(path: &str, font: TextStyle, color: rune::Color) -> El {
    label(path, font, color).elide_head()
}

/// One line that is always whole, such as a state.
pub(crate) fn tag(words: impl Into<String>, font: TextStyle, color: rune::Color) -> El {
    text(words.into()).font(font).color(color)
}

/// Text that wraps, inside a long word too, and that can be selected.
pub(crate) fn paragraph(words: impl Into<String>, font: TextStyle, color: rune::Color) -> El {
    let words = words.into();
    let whole = korean_words(&words);
    text(words)
        .font(font)
        .color(color)
        .wrap_anywhere()
        .no_wrap_ranges(whole)
        .selectable(true)
        .shrink()
        .min_w(0.0)
}

/// Where the Korean words are that a line should not break, as it does not break Latin ones. rune
/// would let them run over the edge, so the long ones are not here.
fn korean_words(text: &str) -> Vec<Range<usize>> {
    let mut next = 0;
    text.split_inclusive(char::is_whitespace)
        .map(|word| {
            let start = next;
            next += word.len();
            (start, word.trim_end())
        })
        .filter(|(_, word)| {
            word.chars().any(|letter| ('가'..='힣').contains(&letter))
                && word.chars().count() <= theme::WHOLE_WORD
        })
        .map(|(start, word)| start..start + word.len())
        .collect()
}

/// A sign beside words that say the same, so assistive technology does not hear of it.
pub(crate) fn mark(sign: &'static Icon, color: rune::Color) -> El {
    icon(sign, theme::ICON).color(color).a11y_hidden()
}

/// A button with words. It has a ground, so that nobody takes it for a title, and an edge for
/// whoever asks the system for more contrast.
pub(crate) fn button(name: &str, k: &Kit) -> Button {
    let ground = k.alpha(k.c.text_base, theme::BUTTON_INK.0);
    let edge = k
        .is_increased_contrast()
        .then_some((1.0, k.c.border_strong));
    Button::new(name)
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Large)
        .skin_with(move |skin| skin.fill(ground).ring(edge).shadows(Vec::new()))
        .press_on_return(true)
}

/// The ground of a button that is switched on.
pub(crate) fn switched_on(k: &Kit) -> rune::Color {
    k.alpha(k.c.text_base, theme::BUTTON_INK.1)
}

/// The keys of a shortcut, each on a cap of its own.
pub(crate) fn keycaps(keys: &[&str], k: &Kit) -> El {
    Keybind::new(keys).build(k)
}

/// What opens and closes below its line. A part that moves gets no other motion.
pub(crate) fn unfolding(content: Option<El>) -> El {
    let motion = theme::spring(theme::UNFOLD, content.is_some());
    col()
        .w_full()
        .animated_height_auto(content.is_some(), motion)
        .children(content.map(|content| content.key("unfolded")))
}

/// A column that comes and goes at one side of the window. What is in it does not wrap again on
/// the way.
pub(crate) fn panel(key: &'static str, width: f32, content: Option<El>) -> El {
    let shown = content.is_some();
    col()
        .key(key)
        .h_full()
        .min_h(0.0)
        .animated_width(
            if shown { width } else { 0.0 },
            theme::spring(theme::PANEL, shown),
        )
        .clip_x()
        .children(content.map(|content| content.w(width).key("content")))
}

pub(crate) fn icon_button(sign: &'static Icon, name: &str) -> IconButton {
    IconButton::new(sign)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Large)
        .label(name)
        .help(name)
}

/// The one button of the input. Its sign changes with what it does, and it steps back while it
/// can do nothing.
pub(crate) fn swapping(sign: &'static Icon, name: &str, idle: bool, k: &Kit) -> IconButton {
    let resting = (k.c.pressed, k.c.icon_muted);
    let motion = Transition::scale(theme::SWAP_SCALE)
        .allow_small_scale()
        .springs(theme::SWAP);
    IconButton::from_el_with(move |ink| {
        icon(sign, theme::ICON)
            .color(ink)
            .key(sign.name)
            .transition(motion)
    })
    .variant(IconButtonVariant::Contrast)
    .control_size(ControlSize::ExtraLarge)
    // A flat ground, as everything else has.
    .skin_with(move |skin| {
        let skin = skin.sheen(None).disabled_opacity(1.0);
        if !idle {
            return skin;
        }
        let (fill, ink) = resting;
        skin.fill(fill).icon(ink).shadows(Vec::new())
    })
    .aria_disabled(idle)
    .press_on_return(true)
    .label(name)
    .help(name)
}

/// What takes the place of something else as a whole, such as another session or page. The old
/// one is gone at once, so that nothing of it is read as part of the new one.
pub(crate) fn waits_for_another(content: El) -> El {
    content
        .transition(Transition::opacity())
        .transition_motion(theme::SWAP.enter, Spring::NONE)
}

/// What is new in the conversation. It comes up a little into its place, and leaves at once.
pub(crate) fn arrives(content: El) -> El {
    content
        .transition(Transition::offset(0.0, theme::ARRIVE_FROM).combined(Transition::opacity()))
        .transition_motion(theme::ARRIVE, Spring::NONE)
}

/// A line of the conversation on the ground that it shares with the lines of the same work above
/// and below. Each is drawn on its own, so each draws its part of the ground.
pub(crate) fn grouped(k: &Kit, first: bool, last: bool, content: El) -> El {
    let round = |ends: bool| if ends { k.radius.xl } else { 0.0 };
    let room = |ends: bool, room: f32| if ends { room } else { 0.0 };
    let (top, bottom) = (round(first), round(last));
    let part = col()
        .w_full()
        .px(theme::S1)
        .pt(room(first, theme::S1))
        .pb(room(last, theme::S1))
        .corners([top, top, bottom, bottom])
        .fill(k.c.layer_01)
        .child(content);
    col()
        .pt(room(first, theme::S2))
        .pb(room(last, theme::S2))
        .child(part)
}

/// A page that lies on the ground of the window as a sheet, with `gap` above and below. Without a
/// gap it fills the window. What is on it stays at the same height either way.
pub(crate) fn sheet(k: &Kit, gap: f32, content: El) -> El {
    let round = if gap > 0.0 { k.radius.xl } else { 0.0 };
    let sheet = col()
        .key("sheet")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pt(theme::GAP - gap)
        .fill(k.c.bg_base)
        .radius(round)
        .clip_rounded(round)
        .child(content.grow(1.0));
    col()
        .h_full()
        .min_h(0.0)
        .py(gap)
        .motion(theme::PANEL.enter)
        .child(sheet)
}

/// What floats over the page.
pub(crate) fn floating(k: &Kit, content: El) -> El {
    theme::FLOATS
        .into_iter()
        .fold(content, |content, (y, blur, ink)| {
            content.shadow(y, blur, k.c.black.alpha(ink))
        })
}

/// The line that shows and hides what belongs to it.
pub(crate) fn disclosure(k: &Kit, name: impl Into<String>, open: bool, content: El) -> El {
    let sign = mark(&rune_kit::glyphs::CHEVRON_RIGHT, k.c.icon_muted)
        .rotate(if open { FRAC_PI_2 } else { 0.0 })
        .rotate_motion(theme::spring(theme::UNFOLD, open));
    row()
        .role("button")
        .label(name)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(theme::TOOL_ROW)
        .px(theme::S2)
        .gap(theme::S2)
        .center_y()
        .radius(k.radius.lg)
        .hover(k.c.hover)
        .child(sign)
        .child(content.grow(1.0).min_w(0.0))
}

/// The ground of code and output, inside a group.
pub(crate) fn boxed(k: &Kit, content: El) -> El {
    content
        .w_full()
        .px(theme::S3)
        .py(theme::S2)
        .radius(k.radius.md)
        .fill(k.c.bg_base)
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
    key: impl Into<String>,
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
    boxed(k, col())
        .key(key.into())
        .role("group")
        .label(name)
        .focusable(true)
        .min_h(shown)
        .max_h(theme::OUTPUT)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .child(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line that is broken inside a word reads badly, and one that cannot break runs over the
    /// edge.
    #[test]
    fn cp12_gui_korean_word_breaks_at_the_end_of_a_line() {
        let long = "가".repeat(theme::WHOLE_WORD + 1);
        let text = format!("목록에서\u{3000}다시, cargo {long} 봐요\n끝");
        let whole: Vec<_> = korean_words(&text)
            .into_iter()
            .filter_map(|word| text.get(word))
            .collect();
        assert_eq!(whole, ["목록에서", "다시,", "봐요", "끝"]);
        assert!(korean_words("").is_empty());
    }
}
