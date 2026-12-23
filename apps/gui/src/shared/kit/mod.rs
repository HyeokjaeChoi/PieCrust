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
pub(crate) use icons::{ARROW_UP, SIDEBAR, STOP};
pub(crate) use parts::{disclosure, icon_button, label, lines, mark, paragraph, starts, tag};
pub(crate) use prose::prose;
pub(crate) use theme::kit;
pub(crate) use words::speak_korean;

pub(crate) use rune::{
    Align, App as Window, AppSpec, Color, Cx, El, GrowthSpec, Icon, Key, KeyEvent, LiveRegion,
    ScrollSpec, TextEdit, Tx, Waker, col, el, row,
};
pub(crate) use rune_kit::diff::{
    DiffLabel, DiffMode, DiffState, DiffView, FileDiff, FileStatus, LineKind, PreparedDiff, parse,
};
pub(crate) use rune_kit::{
    Button, ButtonVariant, Dialog, IconButtonVariant, Kit, TextArea, glyphs,
};

#[cfg(test)]
pub(crate) use rune::{Env, Ime, Mods, Runtime};
#[cfg(test)]
pub(crate) use rune_kit::KitEnv;
