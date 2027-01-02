//! The icons that `rune_kit::glyphs` does not have. Those of 16 by 16 are drawn for this app. Those
//! of 24 by 24 are from Lucide (`LICENSE-Lucide.txt`) with a thinner line, so that at the size of
//! this app all lines are as thick.

use super::Icon;

pub(crate) static SIDEBAR: Icon = Icon {
    name: "sidebar",
    view: 16.0,
    body: r#"<rect x="2.5" y="3" width="11" height="10" rx="2" stroke="currentColor"/><path d="M6.5 3V13" stroke="currentColor"/>"#,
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
pub(crate) static ARROW_LEFT: Icon = Icon {
    name: "arrow-left",
    view: 16.0,
    body: r#"<path d="M13 8H3.5M7.5 4L3.5 8L7.5 12" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(crate) static COLUMNS: Icon = Icon {
    name: "columns",
    view: 16.0,
    body: r#"<rect x="2.5" y="3" width="11" height="10" rx="2" stroke="currentColor"/><path d="M8 3V13" stroke="currentColor"/>"#,
};
/// Where a step of work is: shapes that differ, so that colour is not all that tells them.
pub(crate) static STEP_OPEN: Icon = Icon {
    name: "step-open",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor" stroke-width="1.5"/>"#,
};
pub(crate) static STEP_NOW: Icon = Icon {
    name: "step-now",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor" stroke-width="1.5"/><circle cx="8" cy="8" r="2.5" fill="currentColor"/>"#,
};
pub(crate) static STEP_DONE: Icon = Icon {
    name: "step-done",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor" stroke-width="1.5"/><path d="M5.5 8.25L7.25 10L10.5 6.25" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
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
pub(crate) static WARNING: Icon = Icon {
    name: "triangle-alert",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/></g>"#,
};
pub(crate) static FILE_DIFF: Icon = Icon {
    name: "file-diff",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M9 10h6"/><path d="M12 13V7"/><path d="M9 17h6"/></g>"#,
};

pub(crate) static BOX: Icon = Icon {
    name: "box",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/></g>"#,
};

pub(crate) static FOLDERS: Icon = Icon {
    name: "folder-tree",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M20 10a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1h-2.5a1 1 0 0 1-.8-.4l-.9-1.2A1 1 0 0 0 15 3h-2a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1Z"/><path d="M20 21a1 1 0 0 0 1-1v-3a1 1 0 0 0-1-1h-2.9a1 1 0 0 1-.88-.55l-.42-.85a1 1 0 0 0-.92-.6H13a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1Z"/><path d="M3 5a2 2 0 0 0 2 2h3"/><path d="M3 3v13a2 2 0 0 0 2 2h3"/></g>"#,
};
/// The name of a file for the message.
pub(crate) static AT_SIGN: Icon = Icon {
    name: "at-sign",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8"/></g>"#,
};

pub(crate) static BRANCH: Icon = Icon {
    name: "git-branch",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3v12"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/></g>"#,
};

/// A new session from an earlier message.
pub(crate) static NEW_FROM: Icon = Icon {
    name: "message-circle-plus",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M7.9 20A9 9 0 1 0 4 16.1L2 22Z"/><path d="M8 12h8"/><path d="M12 8v8"/></g>"#,
};

pub(crate) static LIST_PLAY: Icon = Icon {
    name: "list-video",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M21 5H3"/><path d="M10 12H3"/><path d="M10 19H3"/><path d="m15 11.5 6 4-6 4Z"/></g>"#,
};

pub(crate) static SQUARES: Icon = Icon {
    name: "layout-grid",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/></g>"#,
};

/// One session that goes on as several.
pub(crate) static FORK: Icon = Icon {
    name: "git-fork",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><circle cx="18" cy="6" r="3"/><path d="M18 9v2c0 .6-.4 1-1 1H7c-.6 0-1-.4-1-1V9"/><path d="M12 12v3"/></g>"#,
};

pub(crate) static COMMIT: Icon = Icon {
    name: "git-commit-horizontal",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M3 12h6"/><path d="M15 12h6"/></g>"#,
};

pub(crate) static PULL_REQUEST: Icon = Icon {
    name: "git-pull-request",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M13 6h3a2 2 0 0 1 2 2v7"/><path d="M6 9v12"/></g>"#,
};

pub(crate) static GLOBE: Icon = Icon {
    name: "globe",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M12 2a14.5 14.5 0 0 0 0 20 14.5 14.5 0 0 0 0-20"/><path d="M2 12h20"/></g>"#,
};

pub(crate) static COPY: Icon = Icon {
    name: "copy",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></g>"#,
};

pub(crate) static BOOK: Icon = Icon {
    name: "book-open",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v16"/><path d="M20.001 19A2 2 0 0 0 22 17V5a2 2 0 0 0-1.999-2L16 3.002A5 5 0 0 0 12 5a5 5 0 0 0-4-2H4a2 2 0 0 0-2 2v12a2 2 0 0 0 1.999 2H8a5 5 0 0 1 4 2 5 5 0 0 1 4-2z"/></g>"#,
};

pub(crate) static LIST_CHECKS: Icon = Icon {
    name: "list-checks",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M13 5h8"/><path d="M13 12h8"/><path d="M13 19h8"/><path d="m3 17 2 2 4-4"/><path d="m3 7 2 2 4-4"/></g>"#,
};

pub(crate) static COINS: Icon = Icon {
    name: "coins",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="6"/><path d="M18.09 10.37A6 6 0 1 1 10.34 18"/><path d="M7 6h1v4"/><path d="m16.71 13.88.7.71-2.82 2.82"/></g>"#,
};

pub(crate) static TERMINAL: Icon = Icon {
    name: "square-terminal",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m7 11 2-2-2-2"/><path d="M11 13h4"/><rect width="18" height="18" x="3" y="3" rx="2" ry="2"/></g>"#,
};

/// What runs beside the conversation.
pub(crate) static PLUG: Icon = Icon {
    name: "plug",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22v-5"/><path d="M15 8V2"/><path d="M17 8a1 1 0 0 1 1 1v4a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V9a1 1 0 0 1 1-1z"/><path d="M9 8V2"/></g>"#,
};

pub(crate) static TRASH: Icon = Icon {
    name: "trash-2",
    view: 16.0,
    body: r#"<path d="M3 4.5H13M6 4.5V3.5A1 1 0 0 1 7 2.5H9A1 1 0 0 1 10 3.5V4.5M4.5 4.5L5 12.5A1 1 0 0 0 6 13.5H10A1 1 0 0 0 11 12.5L11.5 4.5" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(crate) static UNDO: Icon = Icon {
    name: "undo-2",
    view: 16.0,
    body: r#"<path d="M6 9.5L3 6.5L6 3.5M3 6.5H9.5A3.5 3.5 0 0 1 9.5 13.5H7.5" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(crate) static TO_INPUT: Icon = Icon {
    name: "message-square-plus",
    view: 16.0,
    body: r#"<path d="M2.5 3.5A1 1 0 0 1 3.5 2.5H12.5A1 1 0 0 1 13.5 3.5V10A1 1 0 0 1 12.5 11H5.5L2.5 13.5V3.5ZM8 4.5V9M5.75 6.75H10.25" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(crate) static CORNER_DOWN_RIGHT: Icon = Icon {
    name: "corner-down-right",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"><path d="m15 10 5 5-5 5"/><path d="M4 4v7a4 4 0 0 0 4 4h12"/></g>"#,
};

/// Attaching a file.
pub(crate) static PAPERCLIP: Icon = Icon {
    name: "paperclip",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48"/></g>"#,
};

/// Voice input.
pub(crate) static MIC: Icon = Icon {
    name: "mic",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"><path d="M12 19v3"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><rect x="9" y="2" width="6" height="13" rx="3"/></g>"#,
};
/// The agent's tab.
pub(crate) static BOT: Icon = Icon {
    name: "bot",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 8V4H8"/><rect width="16" height="12" x="4" y="8" rx="2"/><path d="M2 14h2"/><path d="M20 14h2"/><path d="M15 13v2"/><path d="M9 13v2"/></g>"#,
};
pub(crate) static RELOAD: Icon = Icon {
    name: "rotate-cw",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/></g>"#,
};
pub(crate) static EXTERNAL: Icon = Icon {
    name: "external-link",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/></g>"#,
};

pub(crate) static CAMERA: Icon = Icon {
    name: "camera",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3l-2.5-3z"/><circle cx="12" cy="13" r="3"/></g>"#,
};

pub(crate) static CROSSHAIR: Icon = Icon {
    name: "crosshair",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M22 12h-4M6 12H2M12 6V2M12 22v-4"/></g>"#,
};

/// A hunk that the user has seen.
pub(crate) static SEEN: Icon = Icon {
    name: "seen",
    view: 16.0,
    body: r#"<path d="M3.5 8.5L6.5 11.5L12.5 5" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// The goal.
pub(crate) static TARGET: Icon = Icon {
    name: "target",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" fill="none"><circle cx="12" cy="12" r="10"/><circle cx="12" cy="12" r="6"/><circle cx="12" cy="12" r="2"/></g>"#,
};

/// A side question.
pub(crate) static ASIDE: Icon = Icon {
    name: "message-circle-question-mark",
    view: 24.0,
    body: r#"<g stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"><path d="M2.992 16.342a2 2 0 0 1 .094 1.167l-1.065 3.29a1 1 0 0 0 1.236 1.168l3.413-.998a2 2 0 0 1 1.099.092 10 10 0 1 0-4.777-4.719"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"/><path d="M12 17h.01"/></g>"#,
};
