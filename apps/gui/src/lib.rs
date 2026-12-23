//! The desktop window. It draws a [`piecrust_core::Session`] and holds no rules of its own.
//!
//! ```no_run
//! use std::sync::mpsc::sync_channel;
//!
//! use piecrust_core::{Session, Text};
//! use piecrust_gui::{Link, Update, run};
//!
//! let (to_ui, updates) = sync_channel(256);
//! let (commands, from_ui) = sync_channel(16);
//! to_ui.send(Update::Attached {
//!     workspace: Text::new("~/work/parser"),
//!     session: Box::new(Session::default()),
//! })?;
//! // Another thread sends updates and answers what comes out of `from_ui`.
//! run(Link { updates, commands });
//! # drop(from_ui);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![forbid(unsafe_code)]

mod app;
mod features;
mod pages;
mod shared;
#[cfg(test)]
mod tests;

pub use app::run;
pub use shared::link::{Command, Link, SessionEntry, Update};
