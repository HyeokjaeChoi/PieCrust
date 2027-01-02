//! The only module that names the window toolkit. `scripts/arch-check.mjs` holds the others to it,
//! so that rune can be replaced here.
//!
//! What it leaves out on purpose: pictures (`Markdown::images`), links that open by themselves
//! (`El::href`), and `Tx::open_url` anywhere but in `app`, which asks first.

mod code;
mod fonts;
mod icons;
mod parts;
mod pictures;
mod pressed;

pub(crate) use pressed::Button;
mod prose;
pub(crate) mod theme;
mod words;

pub(crate) use code::{diff_colours, syntax_theme};
#[cfg(test)]
pub(crate) use fonts::gaps;
pub(crate) use fonts::{FAMILIES, FILES as FONTS, not_ours};
pub(crate) use icons::{
    ARROW_DOWN, ARROW_LEFT, ARROW_UP, ASIDE, AT_SIGN, BACK, BOOK, BOT, BOX, BRANCH, COINS, COLUMNS,
    EXTERNAL, FILE_DIFF, FOLDERS, FORK, FORWARD, GLOBE, LIST_CHECKS, LIST_PLAY, MORE, NEW_FROM,
    PLUG, RELOAD, SEEN, SHIELD, SIDEBAR, SQUARES, STEP_DONE, STEP_NOW, STEP_OPEN, STOP, TERMINAL,
    TO_INPUT, TRASH, UNDO, WARNING, WRITE,
};
pub(crate) use icons::{CAMERA, CORNER_DOWN_RIGHT, CROSSHAIR, MIC, PAPERCLIP, TARGET};
pub(crate) use parts::{
    Copied, Edge, Sign, Stands, Steps, answer, arrives, boxed, card, check, check_row, chevron,
    choosing_button, chosen, coded, coded_line, commanded, copy_button, copyable, danger,
    dialog_pops, disclosure, dot, edged, failed, faint_button, field, floating, foreign, gives,
    grip, icon_button, inline, interface_words, keycaps, label, lines, lines_field, listed, live,
    mark, meanwhile, named, of_a_key, panel, paragraph, path, picker, popping, pressable, primary,
    progress, quiet, quiet_item, remedy, scrolling, scrolling_marked, scrolls, seal, search_field,
    secondary, secondary_danger, shown_with, side_row, signed, stands, starts, step, step_line,
    step_stands, still, stumbled, swapping, switch_item, switch_row, tabs, tag, told, unfolding,
    waiting_item, waits_for_another, with_code,
};
pub(crate) use pictures::{Picture, Pictures, Raw, page_picture, thumbnail};
pub(crate) use prose::{copies_words, prose, unmarked};
pub(crate) use rune::ColorScheme;
pub(crate) use rune_notify::{Notification, bring_to_front, on_click, post};
pub(crate) use theme::{Kit, kit};
pub(crate) use words::speak_korean;

pub(crate) use rune::{
    Align, App as Window, AppSpec, AutoComplete, ClipboardContent, Color, Cursor, Cx, Drag, El,
    FileDialogOptions, FileDialogResult, FocusGroupAxis, GrowthSpec, Icon, Ime, ImePurpose,
    InputMode, IntoPressHandler, Key, KeyEvent, LiveRegion, Mods, Phase, Pixels, PointerButton,
    PointerEvent, PointerPress, PresentedOutcome, ScrollSpec, Side as HelpSide, Span, Spring,
    SurfaceFit, TextEdit, TextHighlight, TextSelection, TextStyle, Tx, VirtualFill, Waker,
    WheelEvent, col, dom_code, dom_key, el, rich, row,
};
pub(crate) use rune_kit::diff::{
    Annotation, DiffLabel, DiffLook, DiffMode, DiffRowKind, DiffRowMeta, DiffState, DiffView,
    FileDiff, FileStatus, LineKind, LineRange, LineRef, PreparedDiff, Side, parse,
};
pub(crate) use rune_kit::{
    Checkbox, Dialog, FindBar, Menu, MenuEntry, MenuItem, MenuState, Placement, PopupItem,
    PopupList, SegmentedControl, TextArea, TextInput, context_menu, glyphs,
};

#[cfg(test)]
pub(crate) use rune::file_dialog::choice::{DialogAnswer, SaveFileChoice};
#[cfg(test)]
pub(crate) use rune::{
    ClipboardImage, ElementInfo, Env, FileDialogKind, PhysicalInput, PhysicalKeyCode, Runtime,
    clipboard,
};
#[cfg(test)]
pub(crate) use rune_kit::{KitEnv, over};
