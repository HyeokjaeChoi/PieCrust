//! The terminal UI of PieCrust: it draws a `Session` and turns keys into commands.
//!
//! It is a client of the session process and holds nothing of its own but what is on the screen.
//! A `piecrust_client::Link` is the only way in and out: updates come in, commands go out.
//!
//! ```no_run
//! use piecrust_client::{Open, connect_beside_this_program};
//!
//! let open = Open::New("/work/project".into());
//! let status = piecrust_tui::run(connect_beside_this_program, Some(open), None)?;
//! # drop(status);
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
