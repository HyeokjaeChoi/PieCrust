//! The only module that names the window toolkit. `scripts/arch-check.mjs` holds the others to it,
//! so that rune can be replaced here.
//!
//! What it leaves out on purpose: pictures (`Markdown::images`), links that open by themselves
//! (`El::href`), and `Tx::open_url` anywhere but in `app`, which asks first.

mod fonts;
mod icons;
mod parts;
mod pictures;
mod prose;
pub(crate) mod theme;
mod words;

pub(crate) use fonts::{FAMILIES, FILES as FONTS};
pub(crate) use icons::{
    ARROW_DOWN, ARROW_LEFT, ARROW_UP, AT_SIGN, BOOK, BOX, BRANCH, COINS, COLUMNS, COMMIT, COPY,
    FILE_DIFF, FOLDERS, GLOBE, LIST_CHECKS, MORE, PLUG, PULL_REQUEST, SHIELD, SIDEBAR, STOP,
    TERMINAL, TO_INPUT, TRASH, UNDO, WARNING, WRITE,
};
pub(crate) use icons::{CORNER_DOWN_RIGHT, MIC, PAPERCLIP};
pub(crate) use parts::{
    Sign, answer, arrives, boxed, button, check, chevron, disclosure, field, floating, grip,
    icon_button, keycaps, label, lines, mark, panel, paragraph, path, quiet, side_row, signed,
    starts, swapping, tag, unfolding, waits_for_another,
};
pub(crate) use pictures::{Picture, Pictures, thumbnail};
pub(crate) use prose::{copies_words, prose};
pub(crate) use rune::ColorScheme;
pub(crate) use rune_kit::Switch;
pub(crate) use rune_notify::{Notification, bring_to_front, on_click, post};
pub(crate) use theme::kit;
pub(crate) use words::speak_korean;

pub(crate) use rune::{
    Align, App as Window, AppSpec, AutoComplete, ClipboardContent, Color, Cx, El,
    FileDialogOptions, FileDialogResult, FocusGroupAxis, GrowthSpec, Icon, InputMode, Key,
    KeyEvent, LiveRegion, PointerPress, PresentedOutcome, ScrollSpec, Side as HelpSide, TextEdit,
    TextHighlight, Tx, Waker, col, el, row,
};
pub(crate) use rune_kit::diff::{
    Annotation, DiffLabel, DiffLook, DiffMode, DiffRowMeta, DiffState, DiffView, FileDiff,
    FileStatus, LineKind, LineRange, LineRef, PreparedDiff, Side, parse,
};
pub(crate) use rune_kit::{
    ButtonVariant, Checkbox, Dialog, FindBar, Kit, Menu, MenuItem, MenuState, Placement, PopupItem,
    PopupList, SegmentedControl, StateColors, TextArea, TextInput, context_menu, glyphs,
};

#[cfg(test)]
pub(crate) use rune::file_dialog::choice::{DialogAnswer, SaveFileChoice};
#[cfg(test)]
pub(crate) use rune::{
    ClipboardImage, ElementInfo, Env, FileDialogKind, Ime, Mods, Runtime, clipboard,
};
#[cfg(test)]
pub(crate) use rune_kit::over;
