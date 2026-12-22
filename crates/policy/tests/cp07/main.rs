//! CP-07: deny wins, and no other spelling of a path or host gets around it.
//!
//! Expected values are constants or stated properties, never output of the crate.
//! Each name says what is broken when the test fails.

mod collisions;
mod file;
mod host;
mod path;
mod properties;

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;

/// A broken fixture fails the test through `?`.
type Fixture = Result<(), String>;

fn policy(flavor: PathFlavor, text: &str) -> Result<Policy, String> {
    Policy::parse(text, flavor).map_err(|error| format!("fixture policy: {error:?}"))
}
