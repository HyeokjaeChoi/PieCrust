//! Small pieces that more than one page draws.

use std::f32::consts::FRAC_PI_2;
use std::ops::Range;
use std::rc::Rc;

use piecrust_core::makers::{self, Maker};
use piecrust_core::status::Step;
use rune::{
    Anim, Color, Cursor, El, Family, GrowthSpec, Icon, Key, KeyEvent, LiveRegion, Phase,
    ScrollSpec, Span, SpanStyle, Spring, TextHighlight, TextStyle, Transition, Tx, col, el, icon,
    row, text,
};
use rune_kit::headless::{TabItem, Tabs};
use rune_kit::{
    ButtonSkin, ButtonVariant, Checkbox, ControlSize, IconButtonMetrics, IconButtonVariant,
    MenuItem, ScrollBar, ScrollBarStyle, Switch, TextArea, TextAreaMetrics, TextInput,
};

use super::icons::{COPY, SHIELD, STEP_DONE, STEP_NOW, STEP_OPEN, WARNING};
use super::pressed::{Button, IconButton};
use super::prose::unmarked;
use super::theme::{self, Ground, Kit};

/// One line that ends in `…` when it does not fit. Then the pointer brings up all of it.
pub(crate) fn label(words: impl Into<String>, font: TextStyle, color: rune::Color) -> El {
    let words = words.into();
    text(words.clone())
        .span_styles(hangul_in(&words, font))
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
    let words = words.into();
    let hangul = hangul_in(&words, font);
    text(words).span_styles(hangul).font(font).color(color)
}

/// The Hangul of words in a code font at its own width, and not two cells wide as the font has it.
/// Latin letters stay on their cells. The terminal and the diff are grids and do not come here, and
/// what a yes is for keeps its columns (CP-13).
fn hangul_in(words: &str, font: TextStyle) -> Vec<SpanStyle> {
    match font.family {
        Family::Mono if font != theme::APPROVAL_VALUE => {
            own_width(words, 0..words.len(), font.size)
        }
        _ => Vec::new(),
    }
}

/// The same for a part of `words` that is in the code font. rune puts a wide letter into two cells
/// and in their middle, and takes the spacing for each of them.
fn own_width(words: &str, code: Range<usize>, size: f32) -> Vec<SpanStyle> {
    let part = words.get(code.clone()).unwrap_or_default();
    if part.is_ascii() {
        return Vec::new();
    }
    let other = |letter: char| !matches!(letter, '가'..='힣' | 'ㄱ'..='ㆎ');
    let runs = part.split(other).filter(|run| !run.is_empty());
    let runs = runs.filter_map(|run| {
        let at = part.substr_range(run)?;
        let at = SpanStyle::new(code.start + at.start, code.start + at.end);
        Some(at.letter_spacing(theme::HANGUL_IN_CODE * size))
    });
    runs.collect()
}

/// Text that wraps, inside a long word too, and that can be selected.
pub(crate) fn paragraph(words: impl Into<String>, font: TextStyle, color: rune::Color) -> El {
    let words = words.into();
    let whole = korean_words(&words);
    let hangul = hangul_in(&words, font);
    text(words)
        .span_styles(hangul)
        .font(font)
        .color(color)
        .wrap_anywhere()
        .no_wrap_ranges(whole)
        .selectable(true)
        .shrink()
        .min_w(0.0)
}

/// Prose in which the parts at `code` are in the code font.
pub(crate) fn with_code(
    words: String,
    code: Vec<Range<usize>>,
    font: TextStyle,
    color: rune::Color,
) -> El {
    let (spans, hangul) = in_code(&words, code, font);
    paragraph(words, font, color)
        .spans(spans)
        .span_styles(hangul)
}

fn in_code(words: &str, code: Vec<Range<usize>>, font: TextStyle) -> (Vec<Span>, Vec<SpanStyle>) {
    let hangul = code.iter().cloned();
    let hangul = hangul.flat_map(|part| own_width(words, part, font.size));
    let hangul = hangul.collect();
    let spans = code
        .into_iter()
        .map(|part| Span::new(part.start, part.end).mono());
    (spans.collect(), hangul)
}

/// Prose that ends in names from code. The names are in the code font, and the prose is not.
pub(crate) fn named(words: &str, names: &[String], font: TextStyle, color: rune::Color) -> El {
    let mut all = words.to_owned();
    let mut spans = Vec::new();
    for (nth, name) in names.iter().enumerate() {
        all.push_str(if nth == 0 { " " } else { ", " });
        spans.push(all.len()..all.len() + name.len());
        all.push_str(name);
    }
    with_code(all, spans, font, color)
}

/// Text whose inline code stands in the code font, without the marks. Not for what a yes is for:
/// that is shown letter for letter.
pub(crate) fn coded(words: &str, font: TextStyle, color: rune::Color) -> El {
    let (words, code) = unmarked(words);
    with_code(words, code, font, color)
}

/// [`coded`] in one line, which ends in `…` where there is no room.
pub(crate) fn coded_line(words: &str, font: TextStyle, color: rune::Color) -> El {
    let (words, code) = unmarked(words);
    let (spans, hangul) = in_code(&words, code, font);
    label(words, font, color).spans(spans).span_styles(hangul)
}

/// A sentence of ours with names in it that somebody else chose, as `quoted` writes them. They
/// stand in the code font, without the marks around them. What does not show is still an escape in
/// them, and a screen reader hears the marks.
pub(crate) fn foreign(words: &str, font: TextStyle, color: rune::Color) -> El {
    let (mut all, mut spans, mut begun) = (String::new(), Vec::new(), None);
    let mut rest = words.chars();
    while let Some(letter) = rest.next() {
        match (letter, begun) {
            ('"', None) => begun = Some(all.len()),
            ('"', Some(from)) => {
                spans.push(from..all.len());
                begun = None;
            }
            (letter, _) => {
                all.push(letter);
                // In a name it stands before what is no end of it.
                if begun.is_some() && letter == '\\' {
                    all.extend(rest.next());
                }
            }
        }
    }
    if begun.is_some() {
        return paragraph(words, font, color);
    }
    with_code(all, spans, font, color).label(words)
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

/// A sign that says what no words beside it say.
pub(crate) fn told(sign: &'static Icon, color: rune::Color, words: &str) -> El {
    icon(sign, theme::ICON)
        .color(color)
        .role("img")
        .label(words)
        .help(words)
}

/// A sign beside words that say the same, so assistive technology does not hear of it.
pub(crate) fn mark(sign: &'static Icon, color: rune::Color) -> El {
    icon(sign, theme::ICON).color(color).a11y_hidden()
}

/// The shield of the card that asks for a yes.
pub(crate) fn seal(color: rune::Color) -> El {
    icon(&SHIELD, theme::SEAL).color(color).a11y_hidden()
}

/// How much of something is done, as a thin line. Words beside it say the same.
pub(crate) fn progress(k: &Kit, done: u32, of: u32) -> El {
    let part = |share: u32, ink| {
        let share = f32::from(u16::try_from(share).unwrap_or(u16::MAX));
        el().h_full().grow(share).fill(ink)
    };
    row()
        .w_full()
        .h(theme::PROGRESS)
        .clip_rounded(theme::PROGRESS / 2.0)
        .a11y_hidden()
        .child(part(done.min(of), k.fg.accent))
        .child(part(of.saturating_sub(done), k.stroke.muted))
}

/// What a surface is for: solid ink, and one at most on each of them.
pub(crate) fn primary(name: &str, k: &Kit) -> Button {
    worded(name, k, k.bg.accent_solid, k.fg.on_accent, None)
}

/// Another way that is as real as the first one: the ground of the surface inside a hairline.
pub(crate) fn secondary(name: &str, k: &Kit) -> Button {
    worded(name, k, bare(k), k.fg.neutral, Some(k.stroke.weak))
}

/// The way out, or what can wait: words alone. Only beside another button or in the head of a
/// card, as words that stand alone in a column read as text. At the left edge it is [`flush`].
///
/// [`flush`]: Button::flush
pub(crate) fn quiet(name: &str, k: &Kit) -> Button {
    worded(name, k, bare(k), k.fg.muted, None)
}

/// [`secondary`], where it ends or removes something and nobody asks again.
pub(crate) fn secondary_danger(name: &str, k: &Kit) -> Button {
    worded(name, k, bare(k), k.fg.critical, Some(k.stroke.weak))
}

/// What ends or removes something for good, in the dialog that asks whether to.
pub(crate) fn danger(name: &str, k: &Kit) -> Button {
    worded(name, k, k.bg.critical_solid, Color::WHITE, None)
}

/// No ground at rest. Under the pointer comes a little of the ink, which shows on whatever the
/// button lies on.
fn bare(k: &Kit) -> Ground {
    let [hover, pressed] = theme::WASH.map(|part| k.fg.neutral.alpha(part));
    Ground {
        rest: Color::TRANSPARENT,
        hover,
        pressed,
    }
}

/// A button with words. At rest it has solid ink, solid red or no ground at all, and never a grey
/// one. Whoever asks the system for more contrast gets an edge around each of them.
fn worded(name: &str, k: &Kit, ground: Ground, ink: Color, edge: Option<Color>) -> Button {
    let edge = if k.is_increased_contrast() {
        Some(k.stroke.contrast)
    } else {
        edge
    };
    Button::of(rune_kit::Button::new(name))
        .named(name)
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Large)
        .skin_with(move |skin| {
            skin.fill(ground.rest)
                .hover(ground.hover)
                .pressed(ground.pressed)
                .ink(ink)
                .icon(ink)
                .ring(edge.map(|edge| (theme::HAIR, edge)))
                .shadows(Vec::new())
        })
        .press_on_return(true)
}

/// With increased contrast, what its ground alone sets apart has an edge too. It is drawn
/// inside, so that nothing moves.
pub(crate) fn edged(k: &Kit, content: El) -> El {
    if k.is_increased_contrast() {
        content.outline(theme::HAIR, -theme::HAIR, k.stroke.contrast)
    } else {
        content
    }
}

/// What lies on the frame of the window: the ground of what floats, with a light edge, which is
/// a strong one with increased contrast.
pub(crate) fn card(k: &Kit, content: El) -> El {
    let edge = if k.is_increased_contrast() {
        k.stroke.contrast
    } else {
        k.stroke.weak
    };
    content.fill(k.bg.floating.rest).border(theme::HAIR, edge)
}

/// rune writes its own words in a diff, such as the note on a binary file, in the face of the
/// code, where Korean is wide. The code itself has its face by the look of the diff.
pub(crate) fn interface_words(k: &Kit) -> rune_kit::Kit {
    let mut words = rune_kit::Kit::clone(k);
    words.ty.mono = words.ty.small;
    words
}

/// The edge that a field is found by: light at rest, stronger under the pointer. In use its ring
/// shows it, which is inside, where no scrolling body cuts it.
fn field_edge(field: El, k: &Kit) -> El {
    let rest = if k.is_increased_contrast() {
        k.stroke.contrast
    } else {
        k.stroke.weak
    };
    field
        .fill(k.bg.default.rest)
        .border(theme::HAIR, rest)
        .hover_border(k.stroke.contrast)
        .radius(k.radius.md)
        .focus_within_ring(theme::RING, -theme::RING, k.fg.accent)
}

/// A field for one line.
pub(crate) fn field(input: TextInput, k: &Kit) -> El {
    let input = input.plain().width(None).height(theme::BUTTON);
    field_edge(input.build(k), k)
}

/// A field that looks like the rows around it until the keyboard is in it.
pub(crate) fn search_field(input: TextInput, k: &Kit, key: &'static str) -> El {
    const BOX: &str = "search box";
    // Comes with the keyboard.
    let under = el()
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(k.radius.md)
        .fill(k.bg.default.rest)
        .group_opacity(0.0, 1.0)
        .group_focus_within(BOX);
    // It has an edge only with increased contrast: the rows around it have none.
    let edge = if k.is_increased_contrast() {
        theme::HAIR
    } else {
        0.0
    };
    let input = field(input, k)
        .border(edge, k.stroke.contrast)
        .hover_border(k.stroke.contrast)
        .focus_within_ring(theme::RING, 0.0, k.fg.accent)
        .fill(Color::TRANSPARENT)
        .hover_fill(k.bg.basement.hover)
        .key(key);
    col().key(BOX).w_full().child(under).child(input)
}

/// A field for some lines inside a page. It looks like the input, with less room around the words.
pub(crate) fn lines_field(input: TextArea, k: &Kit) -> El {
    let mut tight = rune_kit::Kit::clone(k);
    tight.metrics.text_area = Some(TextAreaMetrics {
        style: theme::BODY,
        padding: theme::S2,
    });
    field_edge(input.width(None).plain().build(&tight), k)
}

/// A choice that is on or off, with what it means below its name. All of it can be pressed.
pub(crate) fn check<S: 'static>(
    k: &Kit,
    name: &str,
    about: &str,
    on: bool,
    toggle: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let words = |words: &str, font, color| paragraph(words, font, color).selectable(false);
    let text = col()
        .child(words(name, theme::UI, k.fg.neutral))
        .child(words(about, theme::ABOUT, k.fg.muted));
    check_row(k, name, about, text, on, toggle)
}

/// The same with other words beside the box, such as prices in columns. Assistive technology
/// hears `name` and `about`.
pub(crate) fn check_row<S: 'static>(
    k: &Kit,
    name: &str,
    about: &str,
    content: El,
    on: bool,
    toggle: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    // The middle of its first line is at the middle of the box.
    // The box gives its words no more room than they ask for.
    let content = content
        .w(theme::MEASURE)
        .max_w_full()
        .mt((theme::CHECK - theme::UI.line_height) / 2.0);
    Checkbox::new(on)
        .label(name)
        .description(about)
        .content(content)
        // So that it is no wider than its place.
        .wrap_anywhere()
        .on_toggle_tx(toggle)
        .build(k)
        .items_start()
}

/// The words at the left and the switch at the right edge, and all of the row presses it.
/// `words` is what assistive technology calls the switch, and `name` what is seen. It does not make
/// the row higher.
pub(crate) fn switch_row<S: 'static>(
    k: &Kit,
    on: bool,
    key: &str,
    words: &str,
    name: El,
    toggle: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    Switch::new(on)
        .key(key.to_owned())
        .label(words)
        .hide_label()
        .on_toggle_tx(toggle)
        .build(k)
        .w_full()
        .h(theme::SETTING_ROW)
        .justify_end()
        .child(
            row()
                .pin(Some(0.0), Some(0.0), Some(theme::SWITCH), Some(0.0))
                .center_y()
                .child(name),
        )
}

/// A switch with its name, and below that what it does, in one line.
pub(crate) fn switch_item<S: 'static>(
    k: &Kit,
    on: bool,
    key: &str,
    name: &str,
    about: Option<&str>,
    toggle: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let (one, two) = theme::ITEM;
    let height = if about.is_some() { two } else { one };
    let about = about.map(|about| label(about, theme::SMALL, k.fg.subtle));
    let title = label(name, theme::UI, k.fg.neutral).a11y_hidden();
    let words = col().shrink().min_w(0.0).child(title).children(about);
    switch_row(k, on, key, name, words, toggle).h(height)
}

/// The check at the right edge of a menu of this `width`, for the lead of an item that is one to
/// choose. rune has room for a mark there and draws only a dot.
pub(crate) fn chosen(k: &Kit, on: bool, width: f32) -> El {
    let check = || mark(&rune_kit::glyphs::CHECK, k.fg.neutral);
    el().size(0.0, theme::ICON)
        // The gap after it.
        .mr(-theme::S2)
        .children(on.then(|| check().absolute(width - theme::MENU_MARK, 0.0)))
}

/// A row of a menu that leads somewhere and is no choice: its words are quieter than those of the
/// choices. rune has no quieter ink for one label, so they come before an empty one.
pub(crate) fn quiet_item(k: &Kit, name: &str) -> MenuItem {
    MenuItem::new("")
        .a11y_label(name)
        .lead(label(name, k.ty.ui_compact, k.fg.muted))
}

/// The same button as one that answers an approval: higher, and still under the pointer.
pub(crate) fn answer(button: Button) -> Button {
    button.control_size(ControlSize::ExtraLarge).answers()
}

/// The keys of a shortcut, each on a cap of its own.
pub(crate) fn keycaps(keys: &[&str], k: &Kit) -> El {
    // rune gives each cap the width of its letter, so they would not line up below each other.
    let caps = keys.iter().map(|key| {
        row()
            .min_w(theme::CAP)
            .h(theme::SMALL.line_height)
            .px(6.0)
            .center()
            .radius(k.radius.xs)
            .border(theme::HAIR, k.stroke.weak)
            .child(tag(*key, theme::SMALL, k.fg.muted))
            .a11y_hidden()
    });
    row()
        .role("group")
        .label(keys.join(" "))
        .gap(2.0)
        .children(caps)
}

/// What opens and closes below its line. A part that moves gets no other motion.
pub(crate) fn unfolding(content: Option<El>) -> El {
    let motion = theme::spring(theme::UNFOLD, content.is_some());
    col()
        .w_full()
        .animated_height_auto(content.is_some(), motion)
        .children(content.map(|content| content.key("unfolded")))
}

/// Where in the window a panel is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Edge {
    Left,
    Right,
    Bottom,
}

/// A column that comes and goes at one side of the window, or a sheet at its bottom. It takes its
/// size at once, so that the page beside it is laid out once, and only the sheet in it moves: it
/// slides in over the free room, and out over the page.
///
/// `size` is its width, at the bottom its height. `content` is the panel there by its id. Another
/// one takes its place at once, and comes the last few points from that side.
pub(crate) fn panel(
    key: &'static str,
    size: f32,
    at: Edge,
    ground: rune::Color,
    content: Option<(&'static str, El)>,
) -> El {
    let shown = content.is_some();
    let below = at == Edge::Bottom;
    // Which way it goes out of the window.
    let (x, y) = match at {
        Edge::Left => (-1.0, 0.0),
        Edge::Right => (1.0, 0.0),
        Edge::Bottom => (0.0, 1.0),
    };
    let sized = move |part: El| if below { part.h(size) } else { part.w(size) };
    let outermost = |part: El| match at {
        Edge::Left => part.pin(Some(0.0), Some(0.0), None, Some(0.0)),
        Edge::Right => part.pin(None, Some(0.0), Some(0.0), Some(0.0)),
        Edge::Bottom => part.pin(Some(0.0), None, Some(0.0), Some(0.0)),
    };
    let sheet = content.map(|(id, content)| {
        let comes = Transition::offset(x * theme::PANEL_FROM, y * theme::PANEL_FROM)
            .combined(Transition::opacity());
        let content = sized(content)
            .key(id)
            .transition(comes)
            .transition_motion(theme::SWAP.enter, Spring::NONE);
        sized(outermost(col()))
            .key("sheet")
            .fill(ground)
            // rune fades what leaves. This one is to stay opaque until it is out.
            .transition(Transition::offset(x * size, y * size).fade_last(0.001))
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
    // It stays at the outer edge of the window while the column has no size.
    let edge = outermost(el());
    let edge = if below { edge.h(0.0) } else { edge.w(0.0) };
    let size = if shown { size } else { 0.0 };
    let column = col().key(key).min_h(0.0).frame_motion(Anim::INSTANT);
    let column = if below {
        column.w_full().h(size)
    } else {
        column.h_full().w(size)
    };
    column
        // The page comes after the left one in the window and would paint over its sheet.
        .paint_order(i16::from(at == Edge::Left))
        .child(edge.key("edge").children(sheet))
}

/// An icon by itself is as strong as the words beside others, not as a title.
pub(crate) fn icon_button(k: &Kit, sign: &'static Icon, name: &str) -> IconButton {
    let (ink, ground) = (k.fg.muted, k.bg.neutral_weak);
    ghost(rune_kit::IconButton::new(sign), name).skin_with(move |skin| inked(skin, ink, ground))
}

/// An icon that is one of many beside what is read. It gets as strong as the words under the
/// pointer.
pub(crate) fn faint_button(k: &Kit, sign: &'static Icon, name: &str) -> IconButton {
    let (rest, over, ground) = (k.fg.subtle, k.fg.neutral, k.bg.neutral_weak);
    icon_button(k, sign, name)
        .named(name)
        .skin_with(move |skin| inked(skin, rest, ground).icon_hover(over))
}

/// The ground under the pointer is one that shows on the page and on the column at its side.
fn inked(skin: ButtonSkin, ink: Color, ground: Ground) -> ButtonSkin {
    skin.icon(ink).hover(ground.hover).pressed(ground.pressed)
}

/// A dot that says that something goes on. It stands still.
pub(crate) fn dot(color: rune::Color) -> El {
    disc(theme::DOT, color)
}

fn disc(size: f32, color: Color) -> El {
    el().size(size, size)
        .radius(size / 2.0)
        .fill(color)
        .a11y_hidden()
}

/// A run goes on. The words for it are in the name of what holds the mark.
pub(crate) fn live(k: &Kit) -> El {
    disc(theme::LIVE, k.fg.accent)
}

/// Something went wrong.
pub(crate) fn failed(k: &Kit) -> El {
    mark(&rune_kit::glyphs::CIRCLE_X, k.fg.critical)
}

/// Shows with the pointer on the `hover_group` around it or the keyboard in it. At once, as it is
/// looked for there, and as who wants less motion wants no fade either.
pub(crate) fn shown_with(hover: El) -> El {
    hover
        .group_opacity(0.0, 1.0)
        .group_motion(Anim::INSTANT, Anim::INSTANT)
}

/// A step went wrong, and the work went on.
pub(crate) fn stumbled(k: &Kit) -> El {
    mark(&rune_kit::glyphs::CIRCLE_X, k.fg.subtle)
}

/// How something stands, whatever it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stands {
    /// Nothing has come of it yet.
    Open,
    /// The step that is at work.
    Doing,
    Runs,
    /// The user has to do something first.
    Waits,
    Done,
    Failed,
    /// It ended, and neither well nor badly.
    Stopped,
    /// Nobody can say what came of it.
    Unknown,
}

/// The one sign of each state, in a column of its own. What ends has a ring, so that colour is not
/// all that tells them. The words for it stand beside it.
pub(crate) fn stands(how: Stands, k: &Kit) -> El {
    let sign = match how {
        Stands::Open => turning(&STEP_OPEN, k.fg.subtle),
        Stands::Doing => turning(&STEP_NOW, k.fg.accent),
        Stands::Runs => live(k),
        Stands::Waits => dot(k.fg.warning),
        Stands::Done => turning(&STEP_DONE, k.fg.positive),
        Stands::Failed => turning(&rune_kit::glyphs::CIRCLE_X, k.fg.critical),
        Stands::Stopped => dot(k.fg.subtle),
        Stands::Unknown => turning(&WARNING, k.fg.warning),
    };
    row()
        .size(theme::ICON, theme::ICON)
        .center()
        .a11y_hidden()
        .child(sign)
}

/// What a step is called, how its words look, and its sign.
pub(crate) fn step_stands(step: Step, k: &Kit) -> (&'static str, Color, El) {
    let (state, ink, how) = match step {
        Step::Done => ("완료", k.fg.muted, Stands::Done),
        Step::Doing => ("지금", k.fg.neutral, Stands::Doing),
        Step::Open => ("남음", k.fg.neutral, Stands::Open),
    };
    (state, ink, stands(how, k))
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
    // None for one that shows a list beside the page: it chooses nothing, so it looks the same.
    group: Option<&'static str>,
    chosen: bool,
) -> IconButton {
    let tile = group.filter(|_| chosen);
    let ink = if tile.is_some() {
        k.fg.accent
    } else {
        k.fg.muted
    };
    let (fill, ground) = (k.bg.default.rest, k.bg.neutral_weak);
    let radius = IconButtonMetrics::kit(k).large.radius;
    // As `edged` draws it, on the ground that slides to the chosen one.
    let outline = if k.is_increased_contrast() {
        theme::HAIR
    } else {
        0.0
    };
    let edge = k.stroke.contrast;
    let glyph = move |ink| {
        // As large as the button around the icon.
        let out = Some(-(theme::BUTTON - theme::ICON) / 2.0);
        let ground = tile.map(|group| {
            el().key("chosen")
                .pin(out, out, out, out)
                .radius(radius)
                .fill(fill)
                .outline(outline, -outline, edge)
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
        .skin_with(move |skin| inked(skin, ink, ground).fill(rune::Color::TRANSPARENT))
        .pressed(chosen)
}

/// What an icon says about what is behind it.
#[derive(PartialEq, Eq)]
pub(crate) struct Sign {
    /// It waits for the user, or is broken.
    pub urgent: bool,
    /// The same in words, for the tooltip and for assistive technology.
    pub words: String,
}

/// An icon button with its sign in the corner: a dot, whose number is in the words.
pub(crate) fn signed(k: &Kit, button: El, sign: Option<&Sign>) -> El {
    let Some(sign) = sign else { return button };
    let color = if sign.urgent {
        k.fg.warning
    } else {
        k.fg.muted
    };
    // It lies on the corner of what is drawn, which ends 2 inside the box of the icon.
    let corner = (theme::BUTTON - theme::ICON - theme::DOT) / 2.0 + 2.0;
    let mark = disc(theme::DOT, color).pin(None, Some(corner), Some(corner), None);
    let motion = Transition::scale(theme::SWAP_SCALE)
        .allow_small_scale()
        .combined(Transition::opacity())
        .springs(theme::SWAP);
    button.child(mark.key("sign").transition(motion).a11y_hidden())
}

/// What a row of a menu shows before its label when something waits there: its icon and name, the
/// mark of the rail and the words for it. rune draws a badge after the shortcut, which would push
/// the shortcut out of its column, so the label of such a row is empty.
pub(crate) fn waiting_item(k: &Kit, sign: &'static Icon, name: &str, waits: &Sign) -> El {
    let color = if waits.urgent {
        k.fg.warning
    } else {
        k.fg.muted
    };
    let state = row()
        .gap(theme::S1)
        .center_y()
        .child(disc(theme::DOT, color))
        .child(label(waits.words.clone(), theme::SMALL, k.fg.muted));
    row()
        .gap(theme::S2)
        .center_y()
        // As rune draws the icon and the label of the other rows.
        .child(icon(sign, k.text_size(14.0)).color(k.c.icon_base))
        .child(label(name.to_owned(), k.ty.ui_compact, k.c.text_base))
        .child(state)
}

/// The edge of a panel, which the pointer moves, and the arrow keys once it has the keyboard. Two
/// clicks bring back the size from the beginning. `at` is where its panel is. `set` gets the width,
/// at the bottom the height, or none for that first one, and whether the user is done.
pub(crate) fn grip<S: 'static>(
    k: &Kit,
    name: String,
    size: f32,
    (least, most): (f32, f32),
    at: Edge,
    set: impl Fn(&mut S, Option<f32>, bool) + Clone + 'static,
) -> El {
    // Which way makes it larger, and the keys that move the edge back and forth.
    let (sign, cursor, back, forth) = match at {
        Edge::Left => (1.0, Cursor::ResizeColumn, Key::Left, Key::Right),
        Edge::Right => (-1.0, Cursor::ResizeColumn, Key::Left, Key::Right),
        Edge::Bottom => (-1.0, Cursor::ResizeRow, Key::Up, Key::Down),
    };
    let (by_step, by_key) = (set.clone(), set.clone());
    let step = move |steps: f32| Some((size + steps * theme::GRIP_STEP).clamp(least, most));
    let edge = match at {
        Edge::Left => el()
            .pin(None, Some(0.0), Some(0.0), Some(0.0))
            .w(theme::GRIP),
        Edge::Right => el()
            .pin(Some(0.0), Some(0.0), None, Some(0.0))
            .w(theme::GRIP),
        // Half of it lies above the sheet, whose buttons begin right below.
        Edge::Bottom => el()
            .pin(Some(0.0), Some(-theme::GRIP / 2.0), Some(0.0), None)
            .h(theme::GRIP),
    };
    edge.key("grip")
        .role("separator")
        .label(name)
        .range_value(size.into(), least.into(), most.into())
        .range_step(theme::GRIP_STEP.into())
        .cursor(cursor)
        .focusable(true)
        .focus_ring(theme::RING, -theme::RING, k.fg.accent)
        .on_drag(move |state: &mut S, drag, tx| match drag.phase {
            Phase::Down => {
                drag.data = size;
                if drag.clicks == 2 {
                    set(state, None, true);
                }
            }
            Phase::Up if drag.cancelled() => set(state, Some(drag.data), true),
            Phase::Move | Phase::Up if drag.clicks < 2 => {
                let moved = if at == Edge::Bottom { drag.dy } else { drag.dx };
                if moved == 0.0 {
                    return;
                }
                let to = (drag.data + sign * moved).clamp(least, most);
                set(state, Some(to), drag.phase == Phase::Up);
                // The edge stays under the pointer.
                tx.instant();
            }
            _ => {}
        })
        .on_step(move |state: &mut S, steps, _| by_step(state, step(steps as f32), true))
        .on_key(move |state: &mut S, key, _| {
            let steps = if key.key == back {
                -sign
            } else if key.key == forth {
                sign
            } else {
                return false;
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

/// The one button of the input. Its sign changes with what it does, and it is the sign alone while
/// it can do nothing.
pub(crate) fn swapping(sign: &'static Icon, name: &str, idle: bool, k: &Kit) -> IconButton {
    let (resting, ink) = (Color::TRANSPARENT, k.fg.subtle);
    let (ground, on) = (k.bg.accent_solid, k.fg.on_accent);
    let button = rune_kit::IconButton::from_el_with(move |ink| turning(sign, ink));
    IconButton::of(button)
        .variant(IconButtonVariant::Contrast)
        .control_size(ControlSize::ExtraLarge)
        // A flat ground, as everything else has.
        .skin_with(move |skin| {
            let skin = skin.sheen(None).disabled_opacity(1.0).shadows(Vec::new());
            if idle {
                return skin.fill(resting).hover(resting).pressed(resting).icon(ink);
            }
            skin.fill(ground.rest)
                .hover(ground.hover)
                .pressed(ground.pressed)
                .icon(on)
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
    let (ink, ground) = (k.fg.muted, k.bg.neutral_weak);
    let glyph = rune_kit::IconButton::from_el_with(move |ink| turning(sign, ink));
    ghost(glyph, name).skin_with(move |skin| inked(skin, ink, ground))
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
    k.elevate(content, &k.elevation.raised)
}

/// Points down when what belongs to it is shown.
pub(crate) fn chevron(k: &Kit, open: bool) -> El {
    mark(&rune_kit::glyphs::CHEVRON_RIGHT, k.fg.subtle)
        .rotate(if open { FRAC_PI_2 } else { 0.0 })
        .rotate_motion(theme::spring(theme::UNFOLD, open))
}

/// The grounds under the pointer of a row, which is too wide to shrink while pressed.
pub(crate) fn pressable(k: &Kit, ground: Ground, row: El) -> El {
    k.interactive_with(row, ground.hover, ground.pressed)
}

/// What is in a wide row, which gets a little smaller while the row is pressed. Its ground stays.
/// `width` and `height` are those of the row.
pub(crate) fn gives(content: El, width: f32, height: f32) -> El {
    content.group_press_scale(theme::pressed_scale(width, height))
}

/// The line that shows and hides what belongs to it. Its words start where all text starts, and
/// the ground under the pointer reaches out from there.
pub(crate) fn disclosure(k: &Kit, name: impl Into<String>, open: bool, content: El) -> El {
    opening(k, name, open, content, chevron(k, open))
}

/// [`disclosure`] for one of many lines that end at different places. Its sign shows with the
/// pointer on the line or the keyboard on it, and while the line is open.
pub(crate) fn step(k: &Kit, name: impl Into<String>, open: bool, content: El) -> El {
    let sign = chevron(k, open);
    let sign = if open { sign } else { shown_with(sign) };
    opening(k, name, open, content, sign).hover_group()
}

fn opening(k: &Kit, name: impl Into<String>, open: bool, content: El, sign: El) -> El {
    let inner = row()
        .shrink()
        .min_w(0.0)
        .gap(theme::S1)
        .center_y()
        .child(content.shrink().min_w(0.0))
        .child(sign);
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
        .center_y()
        .radius(k.radius.md)
        .press_group()
        .child(gives(inner, theme::MEASURE, theme::TOOL_ROW));
    pressable(k, k.bg.default, line)
}

/// A button among small words, which it looks like until the pointer is on it. `ground` is that
/// of the layer it lies on.
pub(crate) fn inline(k: &Kit, ground: Ground, name: String, words: String) -> El {
    let button = row()
        .role("button")
        .label(name)
        .focusable(true)
        .press_on_return()
        .h(theme::QUIET)
        .px(theme::S2)
        .center_y()
        .radius(k.radius.sm)
        .child(label(words, theme::SMALL, k.fg.subtle));
    pressable(k, ground, button)
}

/// A button that says what is chosen and opens what else there is, beside the icons of the input.
pub(crate) fn picker(k: &Kit, name: &str, words: String) -> El {
    let button = row()
        .role("button")
        .label(format!("{name}, {words}"))
        .focusable(true)
        .press_on_return()
        .h(theme::BUTTON)
        .px(theme::S2)
        .gap(theme::S1)
        .center_y()
        .radius(k.radius.md)
        .child(label(words, theme::LABEL, k.fg.muted))
        .child(mark(&rune_kit::glyphs::CHEVRON_DOWN, k.fg.subtle));
    pressable(k, k.bg.floating, button)
}

/// A line of a list at the side: what it opens, in one line.
pub(crate) fn side_row(
    k: &Kit,
    ground: Ground,
    name: impl Into<String>,
    width: f32,
    content: El,
) -> El {
    let content = content.w_full().gap(theme::S2).center_y();
    let line = row()
        .role("button")
        .label(name)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(theme::SIDE_ROW)
        .px(theme::S2)
        .center_y()
        .radius(k.radius.md)
        .press_group()
        .child(gives(content, width, theme::SIDE_ROW));
    pressable(k, ground, line)
}

/// `viewport` scrolls, fades at the edge that has more, and shows a light scroll bar while it
/// does or the pointer is over it, or all the time if the system is told so. It takes no keyboard:
/// [`scrolls`] reaches it from whatever has it.
pub(crate) fn scrolling(k: &Kit, viewport: El) -> El {
    if k.bars {
        return scrolling_marked(k, viewport);
    }
    let bar = ScrollBarStyle::scroll_view(k)
        .thumb(k.stroke.weak)
        .thumb_hover(k.stroke.contrast);
    with_bar(viewport, bar)
}

/// As [`scrolling`], with a bar that is there from the start, as below the edge lies what the user
/// agrees to.
pub(crate) fn scrolling_marked(k: &Kit, viewport: El) -> El {
    let bar = ScrollBarStyle::native(k.stroke.contrast, k.fg.muted);
    with_bar(viewport, bar.inside().always_visible())
}

fn with_bar(viewport: El, bar: ScrollBarStyle) -> El {
    viewport
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .scroll_bar_styled(bar)
}

/// What a key that nothing else took does to the viewport keyed `target`. Returns whether it is
/// one that scrolls.
pub(crate) fn scrolls(key: &KeyEvent, target: &str, tx: &mut Tx) -> bool {
    if key.mods.cmd || key.mods.ctrl || key.mods.alt {
        return false;
    }
    let line = f64::from(theme::LINE_STEP);
    match &key.key {
        Key::PageUp => tx.scroll_page(target, -1),
        Key::PageDown => tx.scroll_page(target, 1),
        Key::Up => tx.scroll_by_f64(target, None, Some(-line)),
        Key::Down => tx.scroll_by_f64(target, None, Some(line)),
        Key::Home => tx.scroll_to_y(target, 0.0),
        Key::End => tx.scroll_to_bottom_instant(target),
        Key::Text(text) if text == " " => {
            tx.scroll_page(target, if key.mods.shift { -1 } else { 1 });
        }
        _ => return false,
    }
    true
}

/// The ground of code and output, and of nothing else: it says that these letters are copied from
/// elsewhere, one for one. A fact, a memory or a proposal lies on the page.
pub(crate) fn boxed(k: &Kit, content: El) -> El {
    content
        .w_full()
        .px(theme::S3)
        .py(theme::S2)
        .radius(k.radius.md)
        .fill(k.bg.neutral_weak.rest)
}

/// Words in a row of which one is chosen, as a line under it says. `pick` gets its place among
/// `names`.
pub(crate) fn tabs<S: 'static>(
    k: &Kit,
    key: &str,
    label: &str,
    names: &[&str],
    chosen: usize,
    pick: impl Fn(&mut S, usize, &mut Tx) + 'static,
) -> El {
    let (on, off) = (k.fg.neutral, k.fg.subtle);
    let item = |name: &&str| TabItem::new(*name, *name);
    Tabs::new(key)
        .label(label)
        .tablist(row().gap(theme::S4))
        .tabs(names.iter().map(item))
        .selected(chosen)
        .render_tab(move |tab| {
            let line = tab.selected.then(|| {
                el().pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(theme::QUOTE)
                    .fill(on)
            });
            let ink = if tab.selected { on } else { off };
            row()
                .h(theme::BUTTON)
                .center_y()
                .hover_group()
                .child(tag(tab.label, theme::UI, ink).group_color(on))
                .children(line)
        })
        .on_select_tx(move |state: &mut S, at, _: &str, tx: &mut Tx| pick(state, at, tx))
        .build_tablist()
}

/// rune darkens a pressed segment of a segmented control. Here a press says nothing until the
/// segment is chosen.
pub(crate) fn still(k: &Kit) -> rune_kit::Kit {
    let mut still = rune_kit::Kit::clone(k);
    still.c.pressed = still.c.hover;
    still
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
    let color = k.fg.muted;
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
    let key = key.into();
    // The keyboard alone can scroll it, so it is a stop.
    let view = boxed(k, col())
        .key(key.clone())
        .role("group")
        .label(name)
        .focusable(true)
        .no_focus_ring()
        .min_h(shown)
        .max_h(theme::OUTPUT)
        .scroll(ScrollSpec::default())
        .scroll_edge_fade(theme::FADE)
        .child(rows);
    // Around the box itself, its fade would cut the ring.
    col()
        .w_full()
        .radius(k.radius.md)
        .focus_ring_for(key, theme::RING, -theme::RING, k.fg.accent)
        .child(view)
}

/// A step of the list of what is to do, with the sign of its state.
pub(crate) fn step_line(k: &Kit, step: Step, words: &str, code: Vec<Range<usize>>) -> El {
    let (state, color, sign) = step_stands(step, k);
    // At the first line of the words.
    let sign = sign.mt((theme::NOTE.line_height - theme::ICON) / 2.0);
    let line = row()
        .role("listitem")
        .label(format!("{state}, {words}"))
        .w_full()
        .gap(theme::S2)
        .items_start()
        .child(sign)
        .child(with_code(words.to_owned(), code, theme::NOTE, color).grow(1.0));
    listed(line)
}

/// Under a message that asks for a command: whether the rest of it is open, and what was copied.
#[derive(Default)]
pub(crate) struct Steps {
    pub(crate) open: bool,
    pub(crate) copied: Copied,
}

/// Words with a command in them: a line breaks at their spaces only, so that no `-` is left alone
/// at the end of one.
fn unbroken(words: &str, font: TextStyle, color: Color) -> El {
    let mut next = 0;
    let whole = words
        .split_inclusive(char::is_whitespace)
        .filter_map(|word| {
            let start = next;
            next += word.len();
            let word = word.trim_end();
            // A longer one is broken rather than run over the edge.
            (word.chars().count() <= 2 * theme::WHOLE_WORD).then(|| start..start + word.len())
        });
    let whole: Vec<_> = whole.collect();
    paragraph(words, font, color).no_wrap_ranges(whole)
}

/// A command in a box of its own, with a button that copies it.
pub(crate) fn copyable<S: 'static>(
    k: &Kit,
    command: &str,
    steps: &Steps,
    of: impl Fn(&mut S) -> &mut Steps + 'static,
) -> El {
    let command = command.to_owned();
    let words = unbroken(&command, theme::CODE, k.fg.neutral).grow(1.0);
    let copied = steps.copied.what() == Some(&*command);
    let copy = copy_button(k, "명령 복사", copied)
        .press_on_return(true)
        .on_press(move |state: &mut S, tx: &mut Tx| {
            of(state).copied.copy(command.clone(), tx);
        })
        .build(k);
    boxed(k, row().gap(theme::S2).center_y().child(words).child(copy)).pr(theme::S1)
}

/// What is to be done, with its command in a box of its own. The command may be all of it, or end
/// the sentence after a colon.
pub(crate) fn remedy<S: 'static>(
    k: &Kit,
    words: &str,
    steps: &Steps,
    of: impl Fn(&mut S) -> &mut Steps + 'static,
) -> El {
    if command(words) {
        return copyable(k, words, steps, of);
    }
    match words.split_once(": ").filter(|(_, last)| command(last)) {
        Some((sentence, last)) => col()
            .w_full()
            .gap(theme::S2)
            .child(paragraph(format!("{sentence}:"), theme::NOTE, k.fg.neutral))
            .child(copyable(k, last, steps, of)),
        None => paragraph(words, theme::NOTE, k.fg.neutral),
    }
}

/// Whether what to do is only a command, such as `chmod 700 'a folder'`, and no sentence, which
/// is Korean. A folder in quotes may have any name.
fn command(fix: &str) -> bool {
    let unquoted = fix.split('\'').next().unwrap_or_default();
    !unquoted.chars().any(|c| ('가'..='힣').contains(&c))
}

/// The maker whose key a message of PieCrust misses or cannot read.
pub(crate) fn of_a_key(message: &str) -> Option<&'static Maker> {
    makers::all().find(|maker| {
        let rest = message.strip_prefix(maker.name);
        rest.is_some_and(|rest| rest.starts_with("의 API key"))
    })
}

/// The message of the missing key of a maker: a sentence, then what `put` makes for it, which
/// leads to the field. The command for a terminal and what explains it stay closed. Nothing for any
/// other words.
pub(crate) fn commanded<S: 'static>(
    k: &Kit,
    message: &str,
    steps: &Steps,
    of: impl Fn(&mut S) -> &mut Steps + Clone + 'static,
    put: impl FnOnce(&'static Maker) -> El,
) -> Option<El> {
    const NAME: &str = "터미널에서 넣기";
    let maker = of_a_key(message)?;
    let mut lines = message.splitn(3, '\n');
    let (sentence, command) = (lines.next()?, lines.next()?);
    // The end of it is about the command.
    let end = [" 다시 넣으려면 터미널", " 터미널에서 이 명령"];
    let end = end.iter().find_map(|end| sentence.split_once(end));
    let sentence = end.map_or(sentence, |(sentence, _)| sentence);
    let line = label(NAME, theme::NOTE, k.fg.muted);
    let toggles = of.clone();
    let head = disclosure(k, NAME, steps.open, line)
        .on_press(move |state: &mut S| toggles(state).open ^= true);
    let rest = steps.open.then(|| {
        let rest = lines.next();
        let rest = rest.map(|rest| unbroken(rest, theme::NOTE, k.fg.muted));
        col()
            .w_full()
            .gap(theme::S2)
            .child(copyable(k, command, steps, of))
            .children(rest)
    });
    Some(
        col()
            .w_full()
            .gap(theme::S2)
            .items_start()
            .child(paragraph(sentence, theme::NOTE, k.fg.neutral))
            .child(put(maker))
            .child(head)
            .child(unfolding(rest)),
    )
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
