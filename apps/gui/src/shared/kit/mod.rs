//! The only module that names the window toolkit. `scripts/arch-check.mjs` holds the others to it,
//! so that rune can be replaced here.
//!
//! What it leaves out on purpose: pictures (`Markdown::images`), links that open by themselves
//! (`El::href`), and `Tx::open_url` anywhere but in `app`, which asks first.

mod fonts;
mod icons;
mod parts;
mod prose;
pub(crate) mod theme;
mod words;

pub(crate) use fonts::{FAMILIES, FILES as FONTS};
pub(crate) use icons::{ARROW_DOWN, ARROW_UP, MORE, PANEL, SHIELD, SIDEBAR, STOP, WRITE};
pub(crate) use parts::{
    arrives, boxed, button, disclosure, floating, icon_button, keycaps, label, lines, mark, panel,
    paragraph, path, side_row, starts, swapping, tag, unfolding, waits_for_another,
};
pub(crate) use prose::prose;
pub(crate) use theme::kit;
pub(crate) use words::speak_korean;

pub(crate) use rune::{
    Align, App as Window, AppSpec, Color, Cx, El, GrowthSpec, Icon, Key, KeyEvent, LiveRegion,
    ScrollSpec, TextEdit, Tx, Waker, col, el, row,
};
pub(crate) use rune_kit::diff::{
    DiffLabel, DiffLook, DiffMode, DiffRowMeta, DiffState, DiffView, FileDiff, FileStatus,
    LineKind, PreparedDiff, Side, parse,
};
pub(crate) use rune_kit::{
    ButtonVariant, Dialog, Kit, Menu, MenuItem, MenuState, Placement, TextArea, glyphs,
};

#[cfg(test)]
pub(crate) use rune::{Env, Ime, Mods, Runtime, clipboard};
#[cfg(test)]
pub(crate) use rune_kit::over;
