//! `piecrust -p`: a UI without a screen. It gives the session process one prompt, prints what
//! comes of it, refuses whatever asks for an approval, and ends the session.
//!
//! There is no way to approve anything here and none to leave the sandbox. What the policy of the
//! workspace already allows works.
#![forbid(unsafe_code)]

mod app;
mod shared;

pub use app::run;
pub use shared::args::USAGE;
