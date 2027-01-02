//! Every colour, size, space and time of the app. Pages name them and write no numbers.

use std::ops::Deref;
use std::rc::Rc;

use rune::{
    Anim, Color, Curve, Easing, GrowthSpec, HelpLook, Shadow, Spring, SpringPair, TextStyle, edge,
};
use rune_kit::{
    ButtonMetrics, BySize, CheckboxColors, DialogMetrics, IconButtonMetrics, KeybindMetrics,
    KitEnv, KitTheme, MenuMetrics, PopoverMetrics, Radius, SegmentedLook, SegmentedMetrics,
    SwitchLook, TextAreaMetrics,
};

use super::Cx;

/// The window: at first, at least, and from where one more column fits.
pub(crate) const WINDOW: (f32, f32) = (1120.0, 760.0);
pub(crate) const SMALLEST: (f32, f32) = (480.0, 520.0);
pub(crate) const TWO_COLUMNS: f32 = 800.0;
/// The least that a panel beside it leaves of the conversation.
pub(crate) const PAGE: f32 = 400.0;

/// The bar at the top of every column. The buttons of the window are in the middle of its height.
pub(crate) const BAR: f32 = 48.0;
/// The column of icons at the right edge.
pub(crate) const RAIL: f32 = 48.0;
/// The least that the sheet at the bottom leaves of the conversation: three lines, and the room
/// under the last one.
pub(crate) const TALK: f32 = 3.0 * 26.0 + S5;
/// The sentence in the bar of the terminal wraps rather than get narrower than this, and then what
/// is beside it goes below.
pub(crate) const SENTENCE: f32 = 200.0;
/// The edge of a panel that the pointer can take, and how far one press of an arrow moves it.
pub(crate) const GRIP: f32 = 8.0;
pub(crate) const GRIP_STEP: f32 = 16.0;
/// The widest a line of the conversation gets.
pub(crate) const MEASURE: f32 = 720.0;
/// The widest the ground of a message of the user gets, where it is as wide as its words.
pub(crate) const PROMPT: f32 = MEASURE * 0.8;
/// Room for two columns of code. A page over a window of the usual size has this much.
pub(crate) const SPLIT_DIFF: f32 = 800.0;
/// The list of changed files, and the least width of the lines beside it.
pub(crate) const FILES: f32 = 200.0;
pub(crate) const DIFF: f32 = 400.0;
/// The tree of the workspace beside an open file, and the most that a name in it moves in.
pub(crate) const TREE: f32 = 240.0;
pub(crate) const TREE_INSET: f32 = 96.0;
/// With as many files or fewer the list is not worth its room.
pub(crate) const FEW_FILES: usize = 8;
pub(crate) const DIALOG: f32 = 440.0;
/// The card of the settings, and what of them is in view at once, on each of their pages.
pub(crate) const SETTINGS: f32 = 520.0;
pub(crate) const SETTINGS_TALL: f32 = 520.0;
pub(crate) const SEGMENTED: f32 = 28.0;
pub(crate) const APPROVAL: f32 = 600.0;
/// The space around the card of an approval, and the least width of its buttons.
pub(crate) const APPROVAL_MARGIN: f32 = 24.0;
pub(crate) const ANSWER: f32 = 88.0;
/// In a lower window hardly a line of an approval is in sight.
pub(crate) const APPROVAL_LEAST: f32 = 320.0;
/// The names of the fields of an approval.
pub(crate) const FIELD: f32 = 112.0;
/// The same in a window that has less room.
pub(crate) const FIELD_LEAST: f32 = 80.0;
/// The id of a commit in the code font, whole.
pub(crate) const ID: f32 = 280.0;
/// Between the two lines at the end of an approval.
pub(crate) const FOOTNOTES: f32 = 2.0;
/// The names of facts in a list of them. What they are begins at one edge.
pub(crate) const TERM: f32 = 96.0;
/// A line of the help.
pub(crate) const HELP_ROW: f32 = 28.0;
/// A column of prices.
pub(crate) const PRICE: f32 = 64.0;
pub(crate) const INPUT_ROWS: (usize, usize) = (1, 6);

/// The most letters of a Korean word that a line keeps together.
pub(crate) const WHOLE_WORD: usize = 12;

/// The ring around what has the keyboard, and the gap to it.
pub(crate) const RING: f32 = 2.0;
/// What an arrow key scrolls, as rune does in a view that has the keyboard.
pub(crate) const LINE_STEP: f32 = 40.0;
/// The mark that says where something comes from.
pub(crate) const MARK: f32 = 20.0;

pub(crate) const S1: f32 = 4.0;
pub(crate) const S2: f32 = 8.0;
pub(crate) const S3: f32 = 12.0;
pub(crate) const S4: f32 = 16.0;
pub(crate) const S5: f32 = 24.0;
/// Above a section of a panel, so that each one reads as a block.
pub(crate) const SECTION: f32 = S5;
/// A row of a list in a panel: with one line, and with what is said of it below.
pub(crate) const ITEM: (f32, f32) = (32.0, 48.0);

/// A line of the column at the side.
pub(crate) const SIDE_ROW: f32 = 32.0;
/// The same with the line that was found below it.
pub(crate) const FOUND_ROW: f32 = 52.0;
pub(crate) const TOOL_ROW: f32 = 28.0;
/// The height of a button.
pub(crate) const BUTTON: f32 = 32.0;
/// How much of the ink is on the ground of a button without one, under the pointer and pressed.
pub(crate) const WASH: [f32; 2] = [0.06, 0.1];
/// From its edge to its words.
pub(crate) const BUTTON_PAD: f32 = S3;
/// A field for a short number.
pub(crate) const NUMBER: f32 = 72.0;
/// A row of the settings: a switch or a shortcut.
pub(crate) const SETTING_ROW: f32 = 32.0;
/// At the right edge of such a row, for the switch and the space before it.
pub(crate) const SWITCH: f32 = 48.0;
/// The highest that the reason of a notice gets before it scrolls.
pub(crate) const NOTICE: f32 = 120.0;
/// The same for one whose explanation the user opened: what fits the smallest window.
pub(crate) const NOTICE_OPENED: f32 = 260.0;
/// A tab of the browser.
pub(crate) const TAB: f32 = 160.0;
/// The least of an address that tells one from another.
pub(crate) const ADDRESS: f32 = 160.0;
/// What a page says beside its picture, and a list of it, take no more room than this and scroll.
pub(crate) const PAGE_SAYS: f32 = 96.0;
pub(crate) const PAGE_LIST: f32 = 128.0;
/// Points that the page keeps, however much is said above it.
pub(crate) const PAGE_LEAST: f32 = 120.0;
/// The highest that the question of the model and its choices get before they scroll.
pub(crate) const ASKED: f32 = 220.0;
pub(crate) const STATUS_ROW: f32 = 32.0;
/// From this width on the row below the input has room for all of its buttons, and the most
/// letters of the folder that it names.
pub(crate) const ROOMY: f32 = 480.0;
pub(crate) const FOLDER: usize = 24;
/// How much sooner than what is beside it something gives up its room: all of it goes before the
/// other loses any that could be seen.
pub(crate) const FIRST: f32 = 1e6;
/// A button in a row of small words.
pub(crate) const QUIET: f32 = 24.0;
pub(crate) const ICON: f32 = 16.0;
/// The cap of a key with one sign, whatever its letter: the widest is that of the command key.
pub(crate) const CAP: f32 = 24.0;
/// The side of the box of a choice that is on or off.
pub(crate) const CHECK: f32 = 16.0;
/// How far the sign of PieCrust's own words is out in the margin: the icon and the gap to them.
pub(crate) const MARGIN_SIGN: f32 = ICON + S1;
/// The output of a tool scrolls inside this height.
pub(crate) const OUTPUT: f32 = 356.0;
/// As many lines of code as fit in it.
pub(crate) const OUTPUT_LINES: usize = 17;
/// The lines at the end of an output that a job shows.
pub(crate) const JOB_LINES: usize = 8;
/// How soft the edge is under which a list goes on.
pub(crate) const FADE: f32 = 8.0;
/// How strong the ink of the shell is where it asks for dim, and the ground of its caret, which
/// lets the letter under it be read.
pub(crate) const DIM_INK: f32 = 0.65;
pub(crate) const CARET: f32 = 0.5;
/// The least and the most of a line that the name of a tool takes. The short names are the common
/// ones, and what they work on starts at one edge.
pub(crate) const TOOL_NAME: (f32, f32) = (40.0, 200.0);
/// The side of the small picture of an attached image.
pub(crate) const THUMBNAIL: f32 = 24.0;
pub(crate) const THUMBNAIL_ROUND: f32 = 6.0;
/// The shadows of what floats, as offset, blur and strength on a light and on a dark page: a
/// round button, a menu and a dialog.
const ROUND_SHADOW: (f32, f32, f32, f32) = (1.0, 4.0, 0.08, 0.5);
const MENU_SHADOW: (f32, f32, f32, f32) = (2.0, 10.0, 0.10, 0.68);
const DIALOG_SHADOW: (f32, f32, f32, f32) = (4.0, 16.0, 0.12, 0.80);
const SCRIM: f32 = 0.45;
pub(crate) const LIVE: f32 = 8.0;
/// More steps of work than this fold into one line once the answer goes on.
pub(crate) const FEW_STEPS: usize = 2;
/// How much of the free height is below the input while there is no conversation, to 1 above it.
pub(crate) const EMPTY_BELOW: f32 = 1.2;
/// The line between two pages.
pub(crate) const HAIR: f32 = 1.0;
/// The line before words that come from the sandbox, among words that do not. And the one under
/// the tab that is chosen.
pub(crate) const QUOTE: f32 = 2.0;
/// The least width of the menu.
pub(crate) const MENU: f32 = 208.0;
/// One whose items have long names, or something after them.
pub(crate) const WIDE_MENU: f32 = 264.0;
/// From where the words of a menu begin to where the mark of an item does, less than its width.
pub(crate) const MENU_MARK: f32 = 42.0;
/// The menu of the slash commands, and at most.
pub(crate) const COMMANDS: (f32, f32) = (400.0, 280.0);
/// This far from the end the way back to it shows.
pub(crate) const BEHIND: f32 = 120.0;
/// Where the sign of a changed line is, from the end of the numbers and from the top.
pub(crate) const DIFF_SIGN: (f32, f32) = (2.0, 0.0);
/// The head above a hunk: its buttons and the room for their ring.
pub(crate) const HUNK_HEAD: f32 = 36.0;
/// A guess for rows that were never drawn.
pub(crate) const MESSAGE_GUESS: f32 = 96.0;

/// Motions as seconds in and out, without a bounce. rune turns a move into a short fade, or
/// leaves it out, when the system asks for less motion.
pub(crate) const UNFOLD: SpringPair =
    SpringPair::new(Spring::new(0.3, 0.0), Spring::new(0.24, 0.0));
/// The sheet of a panel on its way in and out: it starts fast and eases into its place.
pub(crate) const PANEL_IN: Curve = Curve::tween(0.18, Easing::EASE_OUT);
pub(crate) const PANEL_OUT: Curve = Curve::tween(0.16, Easing::EASE_OUT);
/// The ground of the chosen icon, on its way to another one.
pub(crate) const SLIDE: Spring = Spring::new(0.22, 0.0);
/// How far a panel that takes the place of another comes from its side.
pub(crate) const PANEL_FROM: f32 = 8.0;
/// A height in the conversation is final in the frame it comes. rune would ease it, so that what
/// is new pushes its way in and is unrolled under a soft edge.
pub(crate) const CONVERSATION: GrowthSpec = GrowthSpec {
    spring: Spring::NONE,
    edge: edge::NO_MASK,
};
/// A line of the conversation that arrives, and how far below its place it starts.
pub(crate) const ARRIVE: Spring = Spring::new(0.28, 0.0);
pub(crate) const ARRIVE_FROM: f32 = 6.0;
/// A message that the user sent comes from the input, from further down.
pub(crate) const SENT_FROM: f32 = 16.0;
/// How small what pops up over the page starts and ends, and a dialog, which comes less far.
pub(crate) const POP_SCALE: f32 = 0.9;
pub(crate) const DIALOG_SCALE: f32 = 0.98;
pub(crate) const DIALOG_MOTION: SpringPair =
    SpringPair::new(Spring::new(0.2, 0.0), Spring::new(0.12, 0.0));
/// Seconds that a button says that it copied.
pub(crate) const COPIED: f64 = 1.6;
/// Another session, or another sign on the button.
pub(crate) const SWAP: SpringPair = SpringPair::new(Spring::new(0.18, 0.0), Spring::new(0.12, 0.0));
/// How small a sign starts and ends when another takes its place.
pub(crate) const SWAP_SCALE: f32 = 0.5;
/// How small what is pressed gets: each edge of it moves about a point, however large it is. The
/// width is 0 where it is not known.
pub(crate) fn pressed_scale(width: f32, height: f32) -> f32 {
    let basis = height.max(width / 4.0).max(24.0);
    (basis - 2.0) / basis
}

/// How fast what is pressed goes down and comes back up.
pub(crate) const PRESS: SpringPair = SpringPair::new(Spring::new(0.1, 0.0), Spring::new(0.2, 0.0));
/// The ground under the pointer comes at once and goes this fast.
const HOVER_OUT: Spring = Spring::new(0.15, 0.0);
/// Seconds before a note says that something is on its way.
pub(crate) const PATIENCE: f32 = 0.4;

pub(crate) fn spring(pair: SpringPair, enters: bool) -> Spring {
    if enters { pair.enter } else { pair.exit }
}

// The files have these two weights and nothing between them. Bold is for titles and for the one
// word that a line is about. What is pressed is told by its ground, and a name over a list by its
// place, so both stay Regular.
const REGULAR: f32 = 400.0;
const STRONG: f32 = 700.0;

pub(crate) const TITLE: TextStyle = TextStyle::new(26.0, STRONG).lh(34.0).tracking(-0.52);
pub(crate) const APPROVAL_TITLE: TextStyle = TextStyle::new(20.0, STRONG).lh(28.0).tracking(-0.2);
/// A host, a path or an argument that is agreed to.
pub(crate) const APPROVAL_VALUE: TextStyle = TextStyle::new(14.0, REGULAR).lh(22.0).mono();
/// What an approval warns of.
pub(crate) const WARNS: TextStyle = TextStyle::new(14.0, REGULAR).lh(22.0);
/// The title of a dialog, and a sum that stands for a panel.
pub(crate) const DIALOG_TITLE: TextStyle = TextStyle::new(18.0, STRONG).lh(26.0).tracking(-0.18);
/// The title of a panel, and of the conversation beside it.
pub(crate) const PANEL_TITLE: TextStyle = TextStyle::new(16.0, STRONG).lh(24.0).tracking(-0.16);
pub(crate) const BODY: TextStyle = TextStyle::new(16.0, REGULAR).lh(26.0);
pub(crate) const BODY_STRONG: TextStyle = TextStyle::new(16.0, STRONG).lh(26.0);
/// One line of a list, or a field.
pub(crate) const UI: TextStyle = TextStyle::new(14.0, REGULAR).lh(20.0);
/// Sentences in panels and dialogs.
pub(crate) const NOTE: TextStyle = TextStyle::new(14.0, REGULAR).lh(22.0);
/// What explains something: a size below what it explains.
pub(crate) const ABOUT: TextStyle = TextStyle::new(13.0, REGULAR).lh(20.0);
/// What is pressed: the words of a button, a line that opens.
pub(crate) const LABEL: TextStyle = TextStyle::new(14.0, REGULAR).lh(20.0);
pub(crate) const UI_STRONG: TextStyle = TextStyle::new(14.0, STRONG).lh(20.0);
/// A fact in one line, in the smallest text there is. All digits of the font are as wide.
pub(crate) const SMALL: TextStyle = TextStyle::new(12.0, REGULAR).lh(18.0);
pub(crate) const SMALL_STRONG: TextStyle = TextStyle::new(12.0, STRONG).lh(18.0);
pub(crate) const DOT: f32 = 6.0;
pub(crate) const PROGRESS: f32 = 4.0;
/// The shield of the card that asks for a yes.
pub(crate) const SEAL: f32 = 20.0;
pub(crate) const CODE: TextStyle = TextStyle::new(13.0, REGULAR).lh(20.0).mono();
/// What a Hangul syllable of the code font gives up of each of its two cells, as a part of the
/// size: they are 1.056, and it needs 0.892, as in the font of the text.
pub(crate) const HANGUL_IN_CODE: f32 = -0.082;
/// The shell. Its lines stand close, as those of a terminal do.
pub(crate) const TERMINAL: TextStyle = TextStyle::new(13.0, REGULAR).lh(18.0).mono();
/// The width of a Latin letter in it and the height of a line. A Hangul syllable is two cells.
/// The width is that of the code font: 528 of the 1000 units of its size.
pub(crate) const CELL: (f32, f32) = (13.0 * 0.528, 18.0);

/// The colours of a ground, at rest and under the pointer. All are opaque.
#[derive(Clone, Copy)]
pub(crate) struct Ground {
    pub rest: Color,
    pub hover: Color,
    pub pressed: Color,
}

#[derive(Clone, Copy)]
pub(crate) struct Bg {
    pub basement: Ground,
    pub default: Ground,
    pub floating: Ground,
    pub neutral_weak: Ground,
    pub accent_solid: Ground,
    pub critical_solid: Ground,
    pub critical_weak: Color,
    /// Behind a mark that is on.
    pub positive_weak: Color,
    pub warning_weak: Color,
}

#[derive(Clone, Copy)]
pub(crate) struct Fg {
    pub neutral: Color,
    pub muted: Color,
    pub subtle: Color,
    pub disabled: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub link: Color,
    pub critical: Color,
    pub informative: Color,
    pub warning: Color,
    pub positive: Color,
}

#[derive(Clone, Copy)]
pub(crate) struct Stroke {
    /// A line between two areas.
    pub muted: Color,
    /// The outline of something that floats.
    pub weak: Color,
    /// The outline of a control.
    pub contrast: Color,
}

/// rune's tokens, and the colours that the app names by what they are for.
pub(crate) struct Kit {
    kit: Rc<rune_kit::Kit>,
    pub fg: Fg,
    pub bg: Bg,
    pub stroke: Stroke,
    /// The system shows its scroll bars for as long as there is more.
    pub bars: bool,
    /// The inks and grounds of the shell, by their numbers from 1. None of them is a colour of
    /// the card of an approval.
    pub term: [Color; 16],
}

impl Deref for Kit {
    type Target = Rc<rune_kit::Kit>;

    fn deref(&self) -> &Self::Target {
        &self.kit
    }
}

impl Kit {
    /// Each role on a light and on a dark page. All greys are neutral. The main action is ink, and
    /// blue is only for what goes on, for what has the keyboard or is chosen, and for links.
    fn over(kit: Rc<rune_kit::Kit>, env: &KitEnv) -> Self {
        let one = |light: u32, night: u32| Color::srgb(if env.dark { night } else { light });
        let ground = |[rest, hover, pressed]: [(u32, u32); 3]| Ground {
            rest: one(rest.0, rest.1),
            hover: one(hover.0, hover.1),
            pressed: one(pressed.0, pressed.1),
        };
        let blue = one(0x0B62D6, 0x6FB1FF);
        let bg = Bg {
            basement: ground([
                (0xF6F6F6, 0x101010),
                (0xECECEC, 0x1F1F1F),
                (0xE6E6E6, 0x292929),
            ]),
            default: ground([
                (0xFFFFFF, 0x1A1A1A),
                (0xF5F5F5, 0x262626),
                (0xEBEBEB, 0x303030),
            ]),
            floating: ground([
                (0xFFFFFF, 0x262626),
                (0xF2F2F2, 0x303030),
                (0xE6E6E6, 0x383838),
            ]),
            neutral_weak: ground([
                (0xF2F2F2, 0x2E2E2E),
                (0xECECEC, 0x343434),
                (0xE6E6E6, 0x383838),
            ]),
            accent_solid: ground([
                (0x171717, 0xEDEDED),
                (0x333333, 0xFFFFFF),
                (0x000000, 0xCFCFCF),
            ]),
            critical_solid: ground([
                (0xCA1D13, 0xC93A2D),
                (0xB3180F, 0xD14539),
                (0x921708, 0xB33024),
            ]),
            critical_weak: one(0xFDF0F0, 0x322323),
            positive_weak: one(0xEDFAF6, 0x202926),
            warning_weak: one(0xFFF6DB, 0x2E2819),
        };
        let mut fg = Fg {
            neutral: one(0x171717, 0xEDEDED),
            muted: one(0x525252, 0xB4B4B4),
            subtle: one(0x676767, 0xA2A2A2),
            disabled: one(0xADADAD, 0x5E5E5E),
            accent: blue,
            on_accent: one(0xFFFFFF, 0x141414),
            link: blue,
            critical: one(0xB81F14, 0xFF8A7D),
            informative: blue,
            warning: one(0x7A5A12, 0xDDB04A),
            positive: one(0x006B56, 0x46C99C),
        };
        let stroke = Stroke {
            muted: one(0xE6E6E6, 0x2C2C2C),
            weak: one(0xD6D6D6, 0x3A3A3A),
            contrast: one(0x868686, 0x7E7E7E),
        };
        let term = [
            (0x171717, 0x8C8C8C),
            (0xB3261E, 0xF07A70),
            (0x1E6B33, 0x5FC98A),
            (0x6F5B00, 0xD9C25A),
            (0x1D4FB8, 0x79AEF5),
            (0x8E2C8A, 0xD58FD6),
            (0x00697A, 0x55C3D0),
            (0x5E5E5E, 0xC7C7C7),
            (0x686868, 0xA2A2A2),
            (0xC62F22, 0xFF9C90),
            (0x237D3C, 0x7FDDA4),
            (0x8A6500, 0xEBD67A),
            (0x2563D6, 0x9CC4FA),
            (0xA83AA3, 0xE6AAE6),
            (0x007A8C, 0x7FD9E4),
            (0x3C3C3C, 0xF3F3F3),
        ]
        .map(|(light, night)| one(light, night));
        // With increased contrast rune already goes further than these words. Its strong edge is
        // translucent, though, and weaker than ours.
        if env.increased_contrast {
            fg.muted = kit.c.text_muted;
            fg.subtle = kit.c.text_faint;
            fg.link = kit.c.text_accent;
        }
        Self {
            kit,
            fg,
            bg,
            stroke,
            bars: env.increased_contrast,
            term,
        }
    }
}

/// The tokens for the appearance that the user chose, or else the one that the system asks for.
pub(crate) fn kit<S>(cx: &Cx<S>, dark: Option<bool>) -> Rc<Kit> {
    thread_local! {
        static THEME: KitTheme = KitTheme::new(rune_kit_of);
    }
    let mut env = KitEnv::of(cx);
    // Not every system repaints a window in the scheme that it was told to have.
    env.dark = dark.unwrap_or(env.dark);
    let kit = THEME.with(|theme| theme.kit(&env));
    let mut kit = Kit::over(kit, &env);
    kit.bars |= !cx.overlay_scroll_bars();
    Rc::new(kit)
}

#[cfg(test)]
pub(crate) fn build(env: &KitEnv) -> Kit {
    Kit::over(Rc::new(rune_kit_of(env)), env)
}

/// Our look for the tooltips that rune draws: that of a menu, with small words. Where they open
/// and how long they wait stays rune's.
pub(crate) fn help_look(k: &Kit) -> HelpLook {
    let line = if k.is_increased_contrast() {
        k.stroke.contrast
    } else {
        k.stroke.weak
    };
    let font = SMALL.lh(16.0);
    // Every colour of the look of the system is replaced, so either scheme of it does.
    HelpLook::system(true)
        .fill(k.bg.floating.rest)
        .ink(k.fg.neutral)
        .ring(HAIR, line)
        .radius(k.radius.sm)
        .font(font)
        .shadows(k.elevation.floating.clone())
        // The keys of a shortcut are quieter words, without a cap of their own.
        .keycaps(Color::TRANSPARENT, k.fg.muted, font, false)
}

/// rune's own tokens with our colours in them, for its controls.
fn rune_kit_of(env: &KitEnv) -> rune_kit::Kit {
    let mut k = rune_kit::Kit::clone(&KitTheme::neutral().kit(env));
    let roles = Kit::over(Rc::new(k.clone()), env);
    let (fg, bg, stroke) = (roles.fg, roles.bg, roles.stroke);
    k.c.bg_base = bg.default.rest;
    k.c.bg_deep = bg.basement.rest;
    k.c.layer_01 = bg.neutral_weak.rest;
    // The track of a switch that is off.
    k.c.layer_04 = stroke.weak;
    k.c.surface_raised = bg.floating.rest;
    // The row that the keyboard is on has to be seen in a menu too.
    k.c.hover = bg.floating.hover;
    k.c.pressed = bg.floating.pressed;
    k.c.text_base = fg.neutral;
    k.c.text_muted = fg.muted;
    k.c.text_faint = fg.subtle;
    k.c.icon_base = fg.muted;
    k.c.icon_muted = fg.subtle;
    k.c.icon_faint = fg.disabled;
    k.c.border_weak = stroke.muted;
    k.c.border_base = stroke.weak;
    k.c.border_strong = stroke.contrast;
    k.c.border_focus = fg.accent;
    k.c.bg_accent = bg.accent_solid.rest;
    k.c.bg_contrast = bg.accent_solid.rest;
    k.c.bg_icon_button_contrast = bg.accent_solid.rest;
    k.c.text_contrast = fg.on_accent;
    k.c.icon_contrast = fg.on_accent;
    k.c.icon_accent = fg.accent;
    k.c.text_accent = fg.link;
    k.roles.link = Some(fg.link);
    k.c.knob_on = fg.on_accent;
    k.c.knob = Color::WHITE;
    for (state, ink, ground) in [
        (&mut k.c.danger, fg.critical, bg.critical_weak),
        (&mut k.c.warning, fg.warning, bg.warning_weak),
        (&mut k.c.success, fg.positive, bg.positive_weak),
    ] {
        state.fg = ink;
        state.icon = ink;
        state.bg = ground;
    }
    // With increased contrast what floats has an edge too: its ground alone says little. The
    // edge is a shadow, which takes no room.
    let edge = env.increased_contrast.then_some(Shadow {
        x: 0.0,
        y: 0.0,
        blur: 0.0,
        spread: HAIR,
        color: stroke.contrast,
        inset: false,
    });
    let shadow = |(y, blur, light, night): (f32, f32, f32, f32)| {
        let strength = if env.dark { night } else { light };
        let mut shadows = vec![Shadow {
            x: 0.0,
            y,
            blur,
            spread: 0.0,
            color: Color::BLACK.alpha(strength),
            inset: false,
        }];
        shadows.extend(edge);
        shadows
    };
    // A round button over the text.
    k.elevation.raised = shadow(ROUND_SHADOW);
    k.elevation.md = shadow(MENU_SHADOW);
    k.elevation.floating = shadow(MENU_SHADOW);
    k.elevation.overlay = shadow(DIALOG_SHADOW);
    k.c.scrim = Color::BLACK.alpha(SCRIM);
    k.ty.ui = UI;
    // For every control, those of rune_kit too.
    k.motion = k
        .motion
        .press_motion(PRESS.enter, PRESS.exit)
        .hover_motion(Anim::INSTANT, HOVER_OUT);
    k.ty.ui_medium = LABEL;
    // The items of a menu take this one, and the words of a field.
    k.ty.ui_compact = UI;
    k.ty.small = SMALL;
    // The name of a group in a menu, which is a label as any other.
    k.ty.small_medium = SMALL;
    k.glyph.caret_right = &rune_kit::glyphs::CHEVRON_RIGHT;
    k.ty.body = BODY;
    k.ty.body_medium = BODY_STRONG;
    k.ty.text_small = UI;
    k.ty.text_small_medium = UI_STRONG;
    k.ty.text_xsmall = SMALL;
    k.ty.text_xsmall_medium = SMALL_STRONG;
    k.ty.mono = CODE;
    // A control is 8, and what holds controls is 8 and its padding, at most 20.
    k.radius = Radius {
        xs: 4.0,
        sm: 6.0,
        md: 8.0,
        lg: 12.0,
        xl: 20.0,
    };
    k.metrics.button = Some(BySize {
        extra_large: ButtonMetrics {
            radius: k.radius.md,
            padding_x: BUTTON_PAD,
            ..ButtonMetrics::kit(&k).extra_large
        },
        large: ButtonMetrics {
            height: BUTTON,
            radius: k.radius.md,
            padding_x: BUTTON_PAD,
            ..ButtonMetrics::kit(&k).large
        },
        ..ButtonMetrics::kit(&k)
    });
    k.metrics.icon_button = Some(BySize {
        large: IconButtonMetrics {
            size: BUTTON,
            radius: k.radius.md,
            ..IconButtonMetrics::kit(&k).large
        },
        extra_large: IconButtonMetrics {
            size: BUTTON,
            radius: k.radius.md,
            icon: ICON,
        },
        ..IconButtonMetrics::kit(&k)
    });
    let edge = if env.increased_contrast {
        stroke.contrast
    } else {
        stroke.weak
    };
    k.metrics.menu = Some(MenuMetrics {
        fill: Some(bg.floating.rest),
        border_width: HAIR,
        border_color: Some(edge),
        padding: S1,
        // rune marks with a dot what is chosen. `chosen` draws a check in its place.
        check_color: Some(Color::TRANSPARENT),
        ..MenuMetrics::kit(&k)
    });
    // The list of commands and files takes this one.
    k.metrics.popover = Some(PopoverMetrics {
        border_width: HAIR,
        border_color: Some(edge),
        ..PopoverMetrics::kit(&k)
    });
    k.metrics.dialog = Some(DialogMetrics {
        radius: k.radius.xl,
        padding: S4,
        fill: Some(bg.floating.rest),
        border_width: HAIR,
        border_color: Some(stroke.weak),
        title: Some(DIALOG_TITLE),
        ..DialogMetrics::kit(&k)
    });
    k.metrics.keybind = Some(KeybindMetrics {
        height: SMALL.line_height,
        padding_x: 6.0,
        radius: k.radius.xs,
        border_width: HAIR,
        border_color: stroke.weak,
        label: SMALL,
        fill: Some(Color::TRANSPARENT),
        text_color: Some(fg.muted),
    });
    // rune's box has an edge that can hardly be seen while it is off.
    k.metrics.checkbox = Some(CheckboxColors {
        size: CHECK,
        fill: k.c.bg_accent,
        border: k.c.bg_accent,
        mark: k.c.knob_on,
        unchecked_border: Some(k.c.border_strong),
        ..CheckboxColors::kit(&k)
    });
    k.metrics.text_area = Some(TextAreaMetrics {
        style: BODY,
        padding: S4,
    });
    k.metrics.segmented = Some(SegmentedMetrics {
        height: SEGMENTED,
        inset: 2.0,
        ..SegmentedMetrics::kit(&k)
    });
    // Its edge tells it from the page while it is off.
    k.metrics.switch_look = Some(SwitchLook {
        track_border: HAIR,
        track_border_off: stroke.contrast,
        ..SwitchLook::flat(&k)
    });
    k.metrics.segmented_look = Some(SegmentedLook {
        track_fill: Color::TRANSPARENT,
        track_border_width: HAIR,
        track_border_color: edge,
        indicator_fill: bg.floating.rest,
        indicator_border_width: HAIR,
        indicator_border_color: fg.neutral,
        active_ink: fg.neutral,
        inactive_ink: fg.muted,
        ..SegmentedLook::flat(&k)
    });
    k
}
