//! Small pieces that more than one page draws.

use std::f32::consts::FRAC_PI_2;
use std::ops::Range;
use std::rc::Rc;

use rune::{
    Anim, Color, Cursor, El, GrowthSpec, Icon, Key, LiveRegion, Phase, ScrollSpec, Spring,
    TextHighlight, TextStyle, Transition, Tx, col, el, icon, row, text,
};
use rune_kit::{
    ButtonVariant, ControlSize, IconButtonMetrics, IconButtonVariant, Keybind, Kit, RollingText,
    TextArea, TextAreaMetrics, TextInput,
};

use super::icons::COPY;
use super::pressed::{Button, IconButton};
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
    let ground = k.alpha(k.c.text_base, theme::BUTTON_INK);
    let edge = k
        .is_increased_contrast()
        .then_some((1.0, k.c.border_strong));
    Button::of(rune_kit::Button::new(name))
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Large)
        .skin_with(move |skin| skin.fill(ground).ring(edge).shadows(Vec::new()))
        .press_on_return(true)
}

/// A field for one line. Like a button it lies flat on a ground of its own.
pub(crate) fn field(input: TextInput, k: &Kit) -> El {
    let edge = if k.is_increased_contrast() {
        theme::HAIR
    } else {
        0.0
    };
    input
        .plain()
        .width(None)
        .height(theme::BUTTON)
        .build(k)
        .fill(k.alpha(k.c.text_base, theme::BUTTON_INK))
        .border(edge, k.c.border_strong)
        .radius(k.radius.md)
        .focus_within_ring(theme::RING, 0.0, k.c.border_focus)
}

/// A field for some lines inside a page. It looks like the input, with less room around the words.
pub(crate) fn lines_field(input: TextArea, k: &Kit) -> El {
    let mut tight = k.clone();
    tight.metrics.text_area = Some(TextAreaMetrics {
        style: theme::BODY,
        padding: theme::S2,
    });
    input
        .width(None)
        .plain()
        .build(&tight)
        .border(theme::HAIR, k.c.border_strong)
        .fill(k.c.bg_base)
        .radius(k.radius.md)
}

/// A button that answers an approval: higher, and as wide as the others beside it.
pub(crate) fn answer(name: &str, k: &Kit) -> Button {
    button(name, k)
        .control_size(ControlSize::ExtraLarge)
        .answers()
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

/// A column that comes and goes at one side of the window. It takes its width at once, so that
/// the page beside it is laid out once, and only the sheet in it moves: it slides in over the free
/// room, and out over the page.
///
/// `content` is the panel there by its id. Another one takes its place at once, and comes the
/// last `from` points from that side.
pub(crate) fn panel(
    key: &'static str,
    width: f32,
    from: f32,
    ground: rune::Color,
    content: Option<(&'static str, El)>,
) -> El {
    let shown = content.is_some();
    let leading = from < 0.0;
    let sheet = content.map(|(id, content)| {
        let comes = Transition::offset(from, 0.0).combined(Transition::opacity());
        let content = content
            .w(width)
            .key(id)
            .transition(comes)
            .transition_motion(theme::SWAP.enter, Spring::NONE);
        let sheet = if leading {
            col().pin(Some(0.0), Some(0.0), None, Some(0.0))
        } else {
            col().pin(None, Some(0.0), Some(0.0), Some(0.0))
        };
        let way = if leading { -width } else { width };
        sheet
            .key("sheet")
            .w(width)
            .fill(ground)
            // rune fades what leaves. This one is to stay opaque until it is out.
            .transition(Transition::offset(way, 0.0).fade_last(0.001))
            .transition_motion(theme::PANEL_IN, theme::PANEL_OUT)
            .child(
                col()
                    .key("content")
                    .h_full()
                    .min_h(0.0)
                    .mount_whole()
                    .child(content),
            )
    });
    // It stays at the outer edge of the window while the column has no width.
    let edge = if leading {
        el().pin(Some(0.0), Some(0.0), None, Some(0.0))
    } else {
        el().pin(None, Some(0.0), Some(0.0), Some(0.0))
    };
    col()
        .key(key)
        .h_full()
        .min_h(0.0)
        .w(if shown { width } else { 0.0 })
        .frame_motion(Anim::INSTANT)
        // The page comes after the left one in the window and would paint over its sheet.
        .paint_order(i16::from(leading))
        .child(edge.key("edge").w(0.0).children(sheet))
}

/// An icon by itself is as strong as the words beside others, not as a title.
pub(crate) fn icon_button(k: &Kit, sign: &'static Icon, name: &str) -> IconButton {
    let ink = k.c.icon_base;
    ghost(rune_kit::IconButton::new(sign), name).skin_with(move |skin| skin.icon(ink))
}

/// An icon that is one of many beside what is read. It gets as strong as the words under the
/// pointer.
pub(crate) fn faint_button(k: &Kit, sign: &'static Icon, name: &str) -> IconButton {
    let (rest, over) = (k.c.icon_muted, k.c.text_base);
    icon_button(k, sign, name).skin_with(move |skin| skin.icon(rest).icon_hover(over))
}

/// A dot that says that something goes on. It stands still.
pub(crate) fn dot(color: rune::Color) -> El {
    el().size(theme::DOT, theme::DOT)
        .radius(theme::DOT / 2.0)
        .fill(color)
        .a11y_hidden()
}

fn ghost(button: rune_kit::IconButton, name: &str) -> IconButton {
    IconButton::of(button)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Large)
        .label(name)
        .help(name)
}

/// An icon button of which one in its `group` is chosen. The ground of the chosen one is an
/// element of its own under the icon, so that it can slide from one icon to another.
pub(crate) fn choosing_button(
    k: &Kit,
    sign: &'static Icon,
    name: &str,
    group: &'static str,
    chosen: bool,
) -> IconButton {
    let ink = k.c.icon_base;
    let fill = k.alpha(k.c.text_base, theme::OPEN);
    let radius = IconButtonMetrics::kit(k).large.radius;
    let glyph = move |ink| {
        // As large as the button around the icon.
        let out = Some(-(theme::BUTTON - theme::ICON) / 2.0);
        let ground = chosen.then(|| {
            el().key("chosen")
                .pin(out, out, out, out)
                .radius(radius)
                .fill(fill)
                .matched(group)
                .matched_in_place()
                .matched_motion(theme::SLIDE)
                .transition(Transition::opacity())
        });
        el().size(theme::ICON, theme::ICON)
            .children(ground)
            .child(icon(sign, theme::ICON).color(ink))
    };
    ghost(rune_kit::IconButton::from_el_with(glyph), name)
        // rune would give a pressed toggle a ground too.
        .skin_with(move |skin| skin.icon(ink).fill(rune::Color::TRANSPARENT))
        .pressed(chosen)
}

/// What an icon says about what is behind it.
pub(crate) struct Sign {
    /// A dot if there is nothing to count.
    pub count: Option<usize>,
    /// It waits for the user, or is broken.
    pub urgent: bool,
    /// The same in words, for the tooltip and for assistive technology.
    pub words: String,
}

/// An icon button with its sign in the corner, on a ground that keeps it apart from the icon.
/// `name` is the button's alone, and stays while the count changes.
pub(crate) fn signed(k: &Kit, name: &str, button: El, sign: Option<&Sign>) -> El {
    let Some(sign) = sign else { return button };
    let color = if sign.urgent {
        k.c.warning.fg
    } else {
        k.c.text_muted
    };
    let mark = match sign.count {
        Some(count) => {
            let words = if count > 9 {
                "9+".into()
            } else {
                count.to_string()
            };
            row()
                .pin(None, Some(0.0), Some(0.0), None)
                .h(theme::COUNT.line_height)
                .min_w(theme::COUNT.line_height)
                .px(3.0)
                .center()
                .radius(theme::COUNT.line_height / 2.0)
                .fill(k.c.bg_base)
                .child(
                    RollingText::new(format!("count of {name}"), words)
                        .font(theme::COUNT)
                        .color(color)
                        .build(k),
                )
        }
        None => el()
            .pin(None, Some(theme::S1), Some(theme::S1), None)
            .size(theme::DOT, theme::DOT)
            .radius(theme::DOT / 2.0)
            .fill(color),
    };
    let motion = Transition::scale(theme::SWAP_SCALE)
        .allow_small_scale()
        .combined(Transition::opacity())
        .springs(theme::SWAP);
    button.child(mark.key("sign").transition(motion).a11y_hidden())
}

/// The edge of a panel, which the pointer moves, and the arrow keys once it has the keyboard. Two
/// clicks bring back the width from the beginning. `leading` is a panel at the left of its edge.
/// `set` gets the width, or none for that first one, and whether the user is done.
pub(crate) fn grip<S: 'static>(
    k: &Kit,
    name: String,
    width: f32,
    (least, most): (f32, f32),
    leading: bool,
    set: impl Fn(&mut S, Option<f32>, bool) + Clone + 'static,
) -> El {
    let sign = if leading { 1.0 } else { -1.0 };
    let (by_step, by_key) = (set.clone(), set.clone());
    let step = move |steps: f32| Some((width + steps * theme::GRIP_STEP).clamp(least, most));
    let edge = if leading {
        el().pin(None, Some(0.0), Some(0.0), Some(0.0))
    } else {
        el().pin(Some(0.0), Some(0.0), None, Some(0.0))
    };
    edge.key("grip")
        .role("separator")
        .label(name)
        .range_value(width.into(), least.into(), most.into())
        .range_step(theme::GRIP_STEP.into())
        .w(theme::GRIP)
        .cursor(Cursor::ResizeColumn)
        .focusable(true)
        .focus_ring(theme::RING, -theme::RING, k.c.border_focus)
        .on_drag(move |state: &mut S, drag, tx| match drag.phase {
            Phase::Down => {
                drag.data = width;
                if drag.clicks == 2 {
                    set(state, None, true);
                }
            }
            Phase::Up if drag.cancelled() => set(state, Some(drag.data), true),
            Phase::Move | Phase::Up if drag.clicks < 2 && drag.dx != 0.0 => {
                let to = (drag.data + sign * drag.dx).clamp(least, most);
                set(state, Some(to), drag.phase == Phase::Up);
                // The edge stays under the pointer.
                tx.instant();
            }
            _ => {}
        })
        .on_step(move |state: &mut S, steps, _| by_step(state, step(steps as f32), true))
        .on_key(move |state: &mut S, key, _| {
            let steps = match key.key {
                Key::Left => -sign,
                Key::Right => sign,
                _ => return false,
            };
            by_key(state, step(steps), true);
            true
        })
}

/// A sign in the colour `ink`. Another one in its place crosses over with it.
pub(crate) fn turning(sign: &'static Icon, ink: Color) -> El {
    let motion = Transition::scale(theme::SWAP_SCALE)
        .allow_small_scale()
        .springs(theme::SWAP);
    icon(sign, theme::ICON)
        .color(ink)
        .key(sign.name)
        .transition(motion)
}

/// The one button of the input. Its sign changes with what it does, and it steps back while it
/// can do nothing.
pub(crate) fn swapping(sign: &'static Icon, name: &str, idle: bool, k: &Kit) -> IconButton {
    let resting = (k.c.pressed, k.c.icon_muted);
    IconButton::of(rune_kit::IconButton::from_el_with(move |ink| {
        turning(sign, ink)
    }))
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

/// What a button just copied, for as long as it says so. One serves all buttons of a page.
#[derive(Default)]
pub(crate) struct Copied(Option<(String, f64)>);

const COPIED_WORDS: &str = "복사했습니다";

impl Copied {
    pub(crate) fn copy(&mut self, what: String, tx: &mut Tx) {
        let until = tx.clock() + theme::COPIED;
        tx.copy(&*what);
        // One wake, and no frames until then.
        tx.wake_at(until);
        tx.announce(COPIED_WORDS, LiveRegion::Polite);
        self.0 = Some((what, until));
    }

    pub(crate) fn what(&self) -> Option<&str> {
        self.0.as_ref().map(|(what, _)| what.as_str())
    }

    /// Returns whether a button stops saying so now.
    pub(crate) fn tick(&mut self, now: f64) -> bool {
        self.0.take_if(|(_, until)| now >= *until).is_some()
    }
}

/// An icon button that copies. While `copied` it shows a check and says so.
pub(crate) fn copy_button(k: &Kit, name: &str, copied: bool) -> IconButton {
    let (sign, name) = if copied {
        (k.glyph.check, COPIED_WORDS)
    } else {
        (&COPY, name)
    };
    let ink = k.c.icon_base;
    let glyph = rune_kit::IconButton::from_el_with(move |ink| turning(sign, ink));
    ghost(glyph, name).skin_with(move |skin| skin.icon(ink))
}

/// A state in a word or two. Other words are another element: the old one is gone at once and the
/// new one fades in.
pub(crate) fn turns(words: impl Into<String>, font: TextStyle, color: Color) -> El {
    let words = words.into();
    waits_for_another(tag(words.clone(), font, color)).key(words)
}

/// A row of a short list. It fades in, and those beside it move to their new places. One that goes
/// is gone at once, or its words would lie under theirs.
pub(crate) fn listed(row: El) -> El {
    waits_for_another(row).frame_motion(theme::UNFOLD.enter)
}

/// What comes and goes over the page is a little smaller while it does.
pub(crate) fn popping(content: El) -> El {
    let motion = Transition::scale(theme::POP_SCALE).combined(Transition::opacity());
    content.transition(motion.springs(theme::SWAP))
}

/// The dialog that was just put into `layers` comes a little closer as it appears, and only fades
/// as it goes.
pub(crate) fn dialog_pops(layers: &mut Vec<El>) {
    if let Some(dialog) = layers.pop() {
        let comes = Transition::scale(theme::DIALOG_SCALE).combined(Transition::opacity());
        let motion = Transition::asymmetric(comes, Transition::opacity());
        layers.push(dialog.transition(motion.springs(theme::DIALOG_MOTION)));
    }
}

/// What takes the place of something else as a whole, such as another session or page. The old
/// one is gone at once, so that nothing of it is read as part of the new one.
pub(crate) fn waits_for_another(content: El) -> El {
    content
        .transition(Transition::opacity())
        .transition_motion(theme::SWAP.enter, Spring::NONE)
}

/// What is new in the conversation. It comes up into its place from `from` below it, and leaves at
/// once.
pub(crate) fn arrives(content: El, from: f32) -> El {
    content
        .transition(Transition::offset(0.0, from).combined(Transition::opacity()))
        .transition_motion(theme::ARRIVE, Spring::NONE)
}

/// What stands there until the real thing has come, such as words about reading it. It goes at
/// once, so that nothing of it is read under what takes its place.
pub(crate) fn meanwhile(content: El) -> El {
    content.transition(Transition::none())
}

/// What floats over the page.
pub(crate) fn floating(k: &Kit, content: El) -> El {
    let (y, blur, ink) = theme::FLOATS;
    content.shadow(y, blur, k.c.black.alpha(ink))
}

/// Points down when what belongs to it is shown.
pub(crate) fn chevron(k: &Kit, open: bool) -> El {
    mark(&rune_kit::glyphs::CHEVRON_RIGHT, k.c.icon_muted)
        .rotate(if open { FRAC_PI_2 } else { 0.0 })
        .rotate_motion(theme::spring(theme::UNFOLD, open))
}

/// The grounds under the pointer of a row, which is too wide to shrink while pressed.
pub(crate) fn pressable(k: &Kit, row: El) -> El {
    k.interactive_with(row, k.c.hover, k.alpha(k.c.text_base, theme::PRESSED))
}

/// The line that shows and hides what belongs to it. Its words start where all text starts, and
/// the ground under the pointer reaches out from there.
pub(crate) fn disclosure(k: &Kit, name: impl Into<String>, open: bool, content: El) -> El {
    let line = row()
        .role("button")
        .label(name)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .h(theme::TOOL_ROW)
        .max_w_full()
        .mx(-theme::S2)
        .px(theme::S2)
        .gap(theme::S1)
        .center_y()
        .radius(k.radius.md)
        .child(content.shrink().min_w(0.0))
        .child(chevron(k, open));
    pressable(k, line)
}

/// A button among small words, which it looks like until the pointer is on it.
pub(crate) fn quiet(k: &Kit, name: String, words: String) -> El {
    let button = row()
        .role("button")
        .label(name)
        .focusable(true)
        .press_on_return()
        .h(theme::QUIET)
        .px(theme::S2)
        .center_y()
        .radius(k.radius.sm)
        .child(label(words, theme::SMALL, k.c.text_muted));
    pressable(k, button)
}

/// A line of the column at the side: what it opens, in one line.
pub(crate) fn side_row(k: &Kit, name: impl Into<String>) -> El {
    let line = row()
        .role("button")
        .label(name)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(theme::SIDE_ROW)
        .px(theme::S2)
        .gap(theme::S2)
        .center_y()
        .radius(k.radius.md);
    pressable(k, line)
}

/// The ground of code and output.
pub(crate) fn boxed(k: &Kit, content: El) -> El {
    content
        .w_full()
        .px(theme::S3)
        .py(theme::S2)
        .radius(k.radius.md)
        .fill(k.c.layer_01)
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
/// `whole` finds the text that `starts` was made from. `marks` gets a line and where it begins.
pub(crate) fn lines<S: 'static>(
    k: &Kit,
    key: impl Into<String>,
    name: &str,
    starts: Rc<[usize]>,
    whole: impl Fn(&S) -> &str + 'static,
    marks: impl Fn(&S, usize, &str) -> Vec<TextHighlight> + 'static,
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
                let line = line.and_then(|(from, to)| {
                    let line = whole(state).get(*from..to - 1)?;
                    Some((line, marks(state, *from, line)))
                });
                let (line, marks) = line.unwrap_or_default();
                paragraph(line, theme::CODE, color)
                    .text_highlights(marks)
                    .w_full()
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
