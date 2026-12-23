//! The terminal UI of PieCrust: it draws a `Session` and turns keys into commands.
//!
//! It is a client of the session process and holds nothing of its own but what is on the screen.
//! [`Link`] is the only way in and out: [`Update`]s come in, [`Command`]s go out.
//!
//! ```no_run
//! use std::sync::mpsc::sync_channel;
//! use piecrust_tui::{Link, run};
//!
//! let (to_ui, updates) = sync_channel(256);
//! let (commands, from_ui) = sync_channel(16);
//! // Hand `to_ui` and `from_ui` to the thread that talks to the session process. Then:
//! let status = run(Link { updates, commands })?;
//! # drop((to_ui, from_ui, status));
//! # Ok::<(), std::io::Error>(())
//! ```
//!
//! The modules follow Feature-Sliced Design: `app` > `pages` > (`features`, from M3) > `shared`.
//! A module uses only what is to the right of it, and no page uses another.
//! `scripts/arch-check.mjs` checks that.
#![forbid(unsafe_code)]

mod app;
mod pages;
mod shared;
#[cfg(test)]
mod tests;

pub use app::run;
pub use shared::link::{Command, Link, SessionEntry, Update};
