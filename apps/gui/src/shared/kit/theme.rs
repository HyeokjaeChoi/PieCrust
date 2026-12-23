//! Every colour, size, space and time of the app. Pages name them and write no numbers.

use std::rc::Rc;

use rune::{Color, TextStyle};
use rune_kit::{Kit, KitEnv, KitTheme};

use super::Cx;

/// The window: at first, at least, and from where one more column fits.
pub(crate) const WINDOW: (f32, f32) = (1120.0, 760.0);
pub(crate) const SMALLEST: (f32, f32) = (480.0, 520.0);
pub(crate) const TWO_COLUMNS: f32 = 800.0;
pub(crate) const THREE_COLUMNS: f32 = 1200.0;

pub(crate) const BAR: f32 = 44.0;
pub(crate) const SIDEBAR: f32 = 240.0;
/// The part of the width beside the sidebar that the diff takes when both fit.
pub(crate) const DIFF_SHARE: f32 = 0.48;
/// The widest a line of the conversation gets.
pub(crate) const MEASURE: f32 = 720.0;
/// Room for two columns of code.
pub(crate) const SPLIT_DIFF: f32 = 880.0;
pub(crate) const DIALOG: f32 = 440.0;
/// The width of a shortcut in the list of them.
pub(crate) const KEYS: f32 = 120.0;
pub(crate) const INPUT_ROWS: (usize, usize) = (1, 6);

/// The ring around what has the keyboard, and the gap to it.
pub(crate) const RING: f32 = 2.0;

pub(crate) const S1: f32 = 4.0;
pub(crate) const S2: f32 = 8.0;
pub(crate) const S3: f32 = 12.0;
pub(crate) const S4: f32 = 16.0;
pub(crate) const S5: f32 = 24.0;

pub(crate) const LIST_ROW: f32 = 48.0;
pub(crate) const TOOL_ROW: f32 = 28.0;
pub(crate) const STATUS_ROW: f32 = 24.0;
pub(crate) const ICON: f32 = 16.0;
/// The sign of a running session.
pub(crate) const DOT: f32 = 6.0;
/// The output of a tool scrolls inside this height.
pub(crate) const OUTPUT: f32 = 324.0;
/// A guess for rows that were never drawn.
pub(crate) const MESSAGE_GUESS: f32 = 96.0;

const REGULAR: f32 = 400.0;
const STRONG: f32 = 600.0;

pub(crate) const TITLE: TextStyle = TextStyle::new(15.0, STRONG).lh(22.0);
pub(crate) const BODY: TextStyle = TextStyle::new(14.0, REGULAR).lh(22.0);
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
    k.ty.ui_medium = UI_STRONG;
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
    k
}
