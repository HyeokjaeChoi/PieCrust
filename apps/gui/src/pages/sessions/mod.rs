//! The list of sessions: a column beside the conversation, or a page of its own in a narrow
//! window.

mod model;
mod ui;

pub(crate) use model::{Sessions, age_text};
pub(crate) use ui::{focus, focus_on, menu, view};
