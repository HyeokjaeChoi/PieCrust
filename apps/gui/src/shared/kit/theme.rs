//! Every colour, size, space and time of the app. Pages name them and write no numbers.

use std::rc::Rc;

use rune::{Color, Spring, SpringPair, TextStyle};
use rune_kit::{DialogMetrics, Kit, KitEnv, KitTheme, Radius, TextAreaMetrics};

use super::Cx;

/// The window: at first, at least, and from where one more column fits.
pub(crate) const WINDOW: (f32, f32) = (1120.0, 760.0);
pub(crate) const SMALLEST: (f32, f32) = (480.0, 520.0);
pub(crate) const TWO_COLUMNS: f32 = 800.0;
pub(crate) const THREE_COLUMNS: f32 = 1200.0;

pub(crate) const BAR: f32 = 40.0;
/// The ground of the window that shows around a sheet.
pub(crate) const GAP: f32 = 8.0;
pub(crate) const SIDEBAR: f32 = 240.0;
/// The part of the width beside the sidebar that the diff takes when both fit.
pub(crate) const DIFF_SHARE: f32 = 0.48;
/// The widest a line of the conversation gets.
pub(crate) const MEASURE: f32 = 720.0;
/// Room for two columns of code.
pub(crate) const SPLIT_DIFF: f32 = 860.0;
pub(crate) const DIALOG: f32 = 440.0;
/// The width of a shortcut in the list of them.
pub(crate) const KEYS: f32 = 120.0;
/// The widest a message of the user gets. The empty side says whose it is.
pub(crate) const PROMPT: f32 = 600.0;
/// How far the button of the input reaches into the space around the text, so that a single line
/// is as high as the button.
pub(crate) const BUTTON_REACH: f32 = 6.0;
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

pub(crate) const LIST_ROW: f32 = 48.0;
pub(crate) const TOOL_ROW: f32 = 32.0;
/// The height of a button.
pub(crate) const BUTTON: f32 = 28.0;
/// The highest that the reason of a notice gets before it scrolls.
pub(crate) const NOTICE: f32 = 120.0;
pub(crate) const STATUS_ROW: f32 = 24.0;
pub(crate) const ICON: f32 = 16.0;
/// How far the sign of PieCrust's own words is out in the margin: the icon and the gap to them.
pub(crate) const MARGIN_SIGN: f32 = ICON + S1;
/// The sign of a running session.
pub(crate) const DOT: f32 = 6.0;
/// The output of a tool scrolls inside this height.
pub(crate) const OUTPUT: f32 = 324.0;
/// As many lines of code as fit in it.
pub(crate) const OUTPUT_LINES: usize = 17;
/// How soft the edge is under which a list goes on.
pub(crate) const FADE: f32 = 16.0;
/// The least and the most of a line that the name of a tool takes. The short names are the common
/// ones, and what they work on starts at one edge.
pub(crate) const TOOL_NAME: (f32, f32) = (36.0, 200.0);
/// How much ink is in the ground of the open session. More would leave its faint words unreadable.
pub(crate) const OPEN: f32 = 0.08;
/// How much ink is in a button, and in one that is switched on.
pub(crate) const BUTTON_INK: (f32, f32) = (0.06, 0.12);
/// Half the height of the input and of the button in it, so that one line makes a pill.
pub(crate) const INPUT_ROUND: f32 = 28.0;
pub(crate) const SEND_ROUND: f32 = 18.0;
/// Half the height of a message of one line.
pub(crate) const PROMPT_ROUND: f32 = 20.0;
/// The shadow under the input, as offset, blur and strength: where it lies, and that it floats.
pub(crate) const FLOATS: [(f32, f32, f32); 2] = [(1.0, 2.0, 0.05), (6.0, 24.0, 0.07)];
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

const REGULAR: f32 = 400.0;
const STRONG: f32 = 600.0;

pub(crate) const TITLE: TextStyle = TextStyle::new(17.0, STRONG).lh(26.0);
/// The title of a dialog.
const HEADING: TextStyle = TextStyle::new(15.0, STRONG).lh(22.0);
pub(crate) const BODY: TextStyle = TextStyle::new(15.0, REGULAR).lh(24.0);
pub(crate) const UI: TextStyle = TextStyle::new(13.0, REGULAR).lh(20.0);
pub(crate) const UI_STRONG: TextStyle = TextStyle::new(13.0, STRONG).lh(20.0);
/// The smallest text there is. Its digits are all as wide.
pub(crate) const SMALL: TextStyle = TextStyle::new(12.0, REGULAR).lh(18.0).features("'tnum' 1");
pub(crate) const SMALL_STRONG: TextStyle = TextStyle::new(12.0, STRONG).lh(18.0);
pub(crate) const CODE: TextStyle = TextStyle::new(12.0, REGULAR).lh(18.0).mono();

/// The tokens for the appearance that the system asks for.
pub(crate) fn kit<S>(cx: &Cx<S>) -> Rc<Kit> {
    thread_local! {
        static THEME: KitTheme = KitTheme::new(build);
    }
    THEME.with(|theme| theme.kit(&KitEnv::of(cx)))
}

pub(crate) fn build(env: &KitEnv) -> Kit {
    let mut k = Kit::clone(&KitTheme::neutral().kit(env));
    if env.dark {
        // What lies on a page is a little lighter than it. rune's value is a hole in the page.
        k.c.layer_01 = Color::srgb(0x0026_272B);
    }
    // rune's own values stay under 4.5:1 as text and under 3:1 as the edge of a control. With
    // increased contrast rune already goes further than these.
    if !env.increased_contrast {
        let (faint, edge, link) = if env.dark {
            (0x0090_9297, 0x0072_747B, 0x0043_92F7)
        } else {
            (0x0069_6C72, 0x0083_868C, 0x0018_6CCE)
        };
        k.c.text_faint = Color::srgb(faint);
        k.c.border_strong = Color::srgb(edge);
        k.c.text_accent = Color::srgb(link);
        k.roles.link = Some(Color::srgb(link));
    }
    k.ty.ui = UI;
    // The label of a button. Its ground says what it is, not its weight.
    k.ty.ui_medium = UI;
    k.ty.ui_compact = UI;
    k.ty.small = SMALL;
    k.ty.small_medium = SMALL_STRONG;
    k.ty.body = BODY;
    k.ty.body_medium = TextStyle {
        weight: STRONG,
        ..BODY
    };
    k.ty.text_small = UI;
    k.ty.text_small_medium = UI_STRONG;
    k.ty.text_xsmall = SMALL;
    k.ty.text_xsmall_medium = SMALL_STRONG;
    k.ty.mono = CODE;
    // A corner inside another one is as much smaller as it lies further in: the ground of a group is
    // `xl`, a line in it `lg`.
    k.radius = Radius {
        xs: 4.0,
        sm: 6.0,
        md: 10.0,
        lg: 12.0,
        xl: 16.0,
    };
    k.metrics.dialog = Some(DialogMetrics {
        radius: k.radius.xl,
        fill: Some(k.c.bg_base),
        title: Some(HEADING),
        ..DialogMetrics::kit(&k)
    });
    k.metrics.text_area = Some(TextAreaMetrics {
        style: BODY,
        padding: S4,
    });
    k
}
