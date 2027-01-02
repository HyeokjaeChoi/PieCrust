//! The desktop window. It draws a [`piecrust_core::Session`] and holds no rules of its own.
//!
//! ```no_run
//! use piecrust_client::{Open, connect_beside_this_program};
//!
//! let open = Open::New("/work/project".into());
//! piecrust_gui::run(connect_beside_this_program, Some(open), None, None, None);
//! ```
#![forbid(unsafe_code)]

mod app;
mod features;
mod pages;
mod shared;
#[cfg(test)]
mod tests;

pub use app::run;
#[cfg(feature = "tooling")]
pub use app::{run_with_planned_panels, run_with_voice};
