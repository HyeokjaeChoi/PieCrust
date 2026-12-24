//! What changed in the workspace, as the sandbox tells it.

mod model;
mod review;
mod ui;

pub(crate) use model::Diff;
pub(crate) use ui::{NAME, focus, view};
