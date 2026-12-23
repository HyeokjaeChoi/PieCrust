//! The icons that `rune_kit::glyphs` does not have. Drawn for this app, 16 by 16.

use super::Icon;

pub(crate) static SIDEBAR: Icon = Icon {
    name: "sidebar",
    view: 16.0,
    body: r#"<rect x="2.5" y="3" width="11" height="10" rx="2" stroke="currentColor"/><path d="M6.5 3V13" stroke="currentColor"/>"#,
};
/// What lies beside the conversation.
pub(crate) static PANEL: Icon = Icon {
    name: "panel",
    view: 16.0,
    body: r#"<rect x="2.5" y="3" width="11" height="10" rx="2" stroke="currentColor"/><path d="M9.5 3V13" stroke="currentColor"/>"#,
};
pub(crate) static WRITE: Icon = Icon {
    name: "write",
    view: 16.0,
    body: r#"<path d="M8 3H4.5A1.5 1.5 0 0 0 3 4.5V11.5A1.5 1.5 0 0 0 4.5 13H11.5A1.5 1.5 0 0 0 13 11.5V8" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/><path d="M7 9L7.4 7.2L12 2.6L13.4 4L8.8 8.6L7 9Z" stroke="currentColor" stroke-linejoin="round"/>"#,
};
pub(crate) static MORE: Icon = Icon {
    name: "more",
    view: 16.0,
    body: r#"<circle cx="3.5" cy="8" r="1.1" fill="currentColor"/><circle cx="8" cy="8" r="1.1" fill="currentColor"/><circle cx="12.5" cy="8" r="1.1" fill="currentColor"/>"#,
};
pub(crate) static ARROW_UP: Icon = Icon {
    name: "arrow-up",
    view: 16.0,
    body: r#"<path d="M8 13V3.5M4 7.5L8 3.5L12 7.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(crate) static ARROW_DOWN: Icon = Icon {
    name: "arrow-down",
    view: 16.0,
    body: r#"<path d="M8 3V12.5M4 8.5L8 12.5L12 8.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(crate) static STOP: Icon = Icon {
    name: "stop",
    view: 16.0,
    body: r#"<rect x="4" y="4" width="8" height="8" rx="1.5" fill="currentColor"/>"#,
};
/// Only beside what PieCrust itself says.
pub(crate) static SHIELD: Icon = Icon {
    name: "shield",
    view: 16.0,
    body: r#"<path d="M8 2L13 4V8C13 11 10.8 13.2 8 14C5.2 13.2 3 11 3 8V4L8 2Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round"/>"#,
};
