//! Every colour, size, space and time of the app. Pages name them and write no numbers.

use std::rc::Rc;

use rune::{Color, Spring, SpringPair, TextStyle};
use rune_kit::{
    ButtonMetrics, BySize, CheckboxColors, DialogMetrics, IconButtonMetrics, KeybindMetrics, Kit,
    KitEnv, KitTheme, MenuMetrics, Radius, TextAreaMetrics,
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
/// The edge of a panel that the pointer can take, and how far one press of an arrow moves it.
pub(crate) const GRIP: f32 = 8.0;
pub(crate) const GRIP_STEP: f32 = 16.0;
/// The widest a line of the conversation gets.
pub(crate) const MEASURE: f32 = 720.0;
/// Room for two columns of code.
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
pub(crate) const APPROVAL: f32 = 600.0;
/// The space around the card of an approval, and the least width of its buttons.
pub(crate) const APPROVAL_MARGIN: f32 = 24.0;
pub(crate) const ANSWER: f32 = 104.0;
/// In a lower window hardly a line of an approval is in sight.
pub(crate) const APPROVAL_LEAST: f32 = 320.0;
/// The names of the fields of an approval.
pub(crate) const FIELD: f32 = 104.0;
/// The width of a shortcut in the list of them.
pub(crate) const KEYS: f32 = 120.0;
/// The widest a message of the user gets. The empty side says whose it is.
pub(crate) const PROMPT: f32 = 600.0;
/// How far the button of the input reaches into the space around the text, so that a single line
/// is as high as the button.
pub(crate) const BUTTON_REACH: f32 = 4.0;
pub(crate) const INPUT_ROWS: (usize, usize) = (1, 6);

/// The most letters of a Korean word that a line keeps together.
pub(crate) const WHOLE_WORD: usize = 12;

/// The ring around what has the keyboard, and the gap to it.
pub(crate) const RING: f32 = 2.0;

pub(crate) const S1: f32 = 4.0;
pub(crate) const S2: f32 = 8.0;
pub(crate) const S3: f32 = 12.0;
pub(crate) const S4: f32 = 16.0;
pub(crate) const S5: f32 = 24.0;

/// A line of the column at the side.
pub(crate) const SIDE_ROW: f32 = 32.0;
/// The same with the line that was found below it.
pub(crate) const FOUND_ROW: f32 = 52.0;
pub(crate) const TOOL_ROW: f32 = 28.0;
/// The height of a button.
pub(crate) const BUTTON: f32 = 32.0;
/// The highest that the reason of a notice gets before it scrolls.
pub(crate) const NOTICE: f32 = 120.0;
/// A tab of the browser.
pub(crate) const TAB: f32 = 160.0;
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
/// A button in a row of small words.
pub(crate) const QUIET: f32 = 24.0;
pub(crate) const ICON: f32 = 16.0;
/// The side of the box of a choice that is on or off.
pub(crate) const CHECK: f32 = 16.0;
/// How far the sign of PieCrust's own words is out in the margin: the icon and the gap to them.
pub(crate) const MARGIN_SIGN: f32 = ICON + S1;
/// The output of a tool scrolls inside this height.
pub(crate) const OUTPUT: f32 = 324.0;
/// As many lines of code as fit in it.
pub(crate) const OUTPUT_LINES: usize = 17;
/// The lines at the end of an output that a job shows.
pub(crate) const JOB_LINES: usize = 8;
/// How soft the edge is under which a list goes on.
pub(crate) const FADE: f32 = 16.0;
/// The least and the most of a line that the name of a tool takes. The short names are the common
/// ones, and what they work on starts at one edge.
pub(crate) const TOOL_NAME: (f32, f32) = (36.0, 200.0);
/// How much ink is in the ground of the open session. More would leave its faint words unreadable.
pub(crate) const OPEN: f32 = 0.08;
/// How much ink is in a button.
pub(crate) const BUTTON_INK: f32 = 0.06;
/// The input, and a message of the user.
pub(crate) const INPUT_ROUND: f32 = 20.0;
/// The side of the small picture of an attached image.
pub(crate) const THUMBNAIL: f32 = 32.0;
pub(crate) const THUMBNAIL_ROUND: f32 = 8.0;
pub(crate) const PROMPT_ROUND: f32 = 16.0;
/// The shadow under what lies over the text, as offset, blur and strength.
pub(crate) const FLOATS: (f32, f32, f32) = (2.0, 8.0, 0.08);
/// More steps of work than this fold into one line once the answer goes on.
pub(crate) const FEW_STEPS: usize = 2;
/// How much of the free height is below the input while there is no conversation, to 1 above it.
pub(crate) const EMPTY_BELOW: f32 = 1.2;
/// The line between two pages.
pub(crate) const HAIR: f32 = 1.0;
/// The line before words that come from the sandbox, among words that do not.
pub(crate) const QUOTE: f32 = 2.0;
/// The least width of the menu.
pub(crate) const MENU: f32 = 208.0;
/// The menu of the slash commands, and at most.
pub(crate) const COMMANDS: (f32, f32) = (400.0, 280.0);
/// This far from the end the way back to it shows.
pub(crate) const BEHIND: f32 = 120.0;
/// Where the sign of a changed line is, from the end of the numbers and from the top.
pub(crate) const DIFF_SIGN: (f32, f32) = (2.0, 0.0);
/// A guess for rows that were never drawn.
pub(crate) const MESSAGE_GUESS: f32 = 96.0;

/// Motions as seconds in and out, without a bounce. rune turns a move into a short fade, or
/// leaves it out, when the system asks for less motion.
pub(crate) const UNFOLD: SpringPair =
    SpringPair::new(Spring::new(0.3, 0.0), Spring::new(0.24, 0.0));
pub(crate) const PANEL: SpringPair =
    SpringPair::new(Spring::new(0.32, 0.0), Spring::new(0.26, 0.0));
/// A line of the conversation that arrives, and how far below its place it starts.
pub(crate) const ARRIVE: Spring = Spring::new(0.28, 0.0);
pub(crate) const ARRIVE_FROM: f32 = 6.0;
/// Another session, or another sign on the button.
pub(crate) const SWAP: SpringPair = SpringPair::new(Spring::new(0.18, 0.0), Spring::new(0.12, 0.0));
/// How small a sign starts and ends when another takes its place.
pub(crate) const SWAP_SCALE: f32 = 0.5;
/// Seconds before a note says that something is on its way.
pub(crate) const PATIENCE: f32 = 0.4;

pub(crate) fn spring(pair: SpringPair, enters: bool) -> Spring {
    if enters { pair.enter } else { pair.exit }
}

// The two weights that the files have.
const REGULAR: f32 = 400.0;
const STRONG: f32 = 700.0;

pub(crate) const TITLE: TextStyle = TextStyle::new(22.0, STRONG).lh(32.0);
pub(crate) const APPROVAL_TITLE: TextStyle = TextStyle::new(20.0, STRONG).lh(28.0);
/// A host, a path or an argument that is agreed to.
pub(crate) const APPROVAL_VALUE: TextStyle = TextStyle::new(14.0, REGULAR).lh(22.0).mono();
/// The title of a dialog.
const HEADING: TextStyle = TextStyle::new(16.0, STRONG).lh(24.0);
pub(crate) const BODY: TextStyle = TextStyle::new(15.0, REGULAR).lh(24.0);
pub(crate) const BODY_STRONG: TextStyle = TextStyle::new(15.0, STRONG).lh(24.0);
pub(crate) const UI: TextStyle = TextStyle::new(13.0, REGULAR).lh(20.0);
pub(crate) const UI_STRONG: TextStyle = TextStyle::new(13.0, STRONG).lh(20.0);
/// The smallest text there is. Its digits are all as wide.
pub(crate) const SMALL: TextStyle = TextStyle::new(12.0, REGULAR).lh(18.0).features("'tnum' 1");
/// The count on an icon, the one thing smaller than that. Its tooltip says it in words.
pub(crate) const COUNT: TextStyle = TextStyle::new(10.0, STRONG).lh(14.0);
pub(crate) const DOT: f32 = 6.0;
pub(crate) const SMALL_STRONG: TextStyle = TextStyle::new(12.0, STRONG).lh(18.0);
pub(crate) const CODE: TextStyle = TextStyle::new(12.0, REGULAR).lh(18.0).mono();

/// The tokens for the appearance that the user chose, or else the one that the system asks for.
pub(crate) fn kit<S>(cx: &Cx<S>, dark: Option<bool>) -> Rc<Kit> {
    thread_local! {
        static THEME: KitTheme = KitTheme::new(build);
    }
    let mut env = KitEnv::of(cx);
    // Not every system repaints a window in the scheme that it was told to have.
    env.dark = dark.unwrap_or(env.dark);
    THEME.with(|theme| theme.kit(&env))
}

pub(crate) fn build(env: &KitEnv) -> Kit {
    let mut k = Kit::clone(&KitTheme::neutral().kit(env));
    // Greys without a tint. rune's are blue, which next to white looks cold. The column of the
    // sessions is one step off the page and has no line, and what lies on a page is another step.
    let (page, side, layer) = if env.dark {
        (0x001C_1C1C, 0x0015_1515, 0x0027_2727)
    } else {
        (0x00FF_FFFF, 0x00F6_F6F5, 0x00F2_F2F1)
    };
    k.c.bg_base = Color::srgb(page);
    k.c.bg_deep = Color::srgb(side);
    k.c.layer_01 = Color::srgb(layer);
    // The row that the keyboard is on has to be seen in a menu too, which is lighter than the page.
    k.c.hover = k.alpha(k.c.text_base, 0.08);
    // rune's own values stay under 4.5:1 as text and under 3:1 as the edge of a control. With
    // increased contrast rune already goes further than these.
    if !env.increased_contrast {
        let (muted, faint, edge, link) = if env.dark {
            (0x00A4_A5A4, 0x0095_9695, 0x006E_6F6E, 0x004A_97F8)
        } else {
            (0x005F_605F, 0x006A_6B6A, 0x008E_8F8E, 0x0018_6CCE)
        };
        k.c.text_muted = Color::srgb(muted);
        k.c.text_faint = Color::srgb(faint);
        k.c.icon_base = Color::srgb(muted);
        k.c.icon_muted = Color::srgb(faint);
        k.c.border_strong = Color::srgb(edge);
        k.c.text_accent = Color::srgb(link);
        k.roles.link = Some(Color::srgb(link));
    }
    // The track of a switch that is off. rune's is white, which cannot be seen on a white card.
    k.c.layer_04 = Color::srgb(if env.dark { 0x0073_7473 } else { 0x008E_8F8E });
    k.ty.ui = UI;
    // The label of a button. Its ground says what it is, not its weight.
    k.ty.ui_medium = UI;
    k.ty.ui_compact = UI;
    k.ty.small = SMALL;
    k.ty.small_medium = SMALL_STRONG;
    k.ty.body = BODY;
    k.ty.body_medium = BODY_STRONG;
    k.ty.text_small = UI;
    k.ty.text_small_medium = UI_STRONG;
    k.ty.text_xsmall = SMALL;
    k.ty.text_xsmall_medium = SMALL_STRONG;
    k.ty.mono = CODE;
    // Soft, but nothing with words is a pill: a line and what is in a menu `sm` or `md`, a button
    // `lg`, what floats `xl`.
    k.radius = Radius {
        xs: 4.0,
        sm: 6.0,
        md: 8.0,
        lg: 10.0,
        xl: 16.0,
    };
    k.metrics.button = Some(BySize {
        extra_large: ButtonMetrics {
            radius: k.radius.lg,
            ..ButtonMetrics::kit(&k).extra_large
        },
        large: ButtonMetrics {
            height: BUTTON,
            ..ButtonMetrics::kit(&k).large
        },
        ..ButtonMetrics::kit(&k)
    });
    k.metrics.icon_button = Some(BySize {
        large: IconButtonMetrics {
            size: BUTTON,
            ..IconButtonMetrics::kit(&k).large
        },
        extra_large: IconButtonMetrics {
            size: BUTTON,
            radius: BUTTON / 2.0,
            icon: ICON,
        },
        ..IconButtonMetrics::kit(&k)
    });
    // What floats has a shadow. On a dark page that can hardly be seen, so there it is lighter too.
    let raised = if env.dark { layer } else { page };
    k.c.surface_raised = Color::srgb(raised);
    k.metrics.menu = Some(MenuMetrics {
        fill: Some(Color::srgb(raised)),
        padding: S1,
        ..MenuMetrics::kit(&k)
    });
    k.metrics.dialog = Some(DialogMetrics {
        radius: k.radius.xl,
        fill: Some(Color::srgb(raised)),
        title: Some(HEADING),
        ..DialogMetrics::kit(&k)
    });
    k.metrics.keybind = Some(KeybindMetrics {
        height: SMALL.line_height,
        padding_x: 6.0,
        label: SMALL,
        fill: Some(k.alpha(k.c.text_base, BUTTON_INK)),
        ..KeybindMetrics::kit(&k)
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
    k
}
