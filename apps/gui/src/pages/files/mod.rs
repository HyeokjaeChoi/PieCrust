//! The files of the workspace: their tree, a search by name, and the text of one. All of it comes
//! from inside the sandbox.

mod model;
mod ui;

pub(crate) use model::Page;
pub(crate) use ui::{NAME, focus, view};
