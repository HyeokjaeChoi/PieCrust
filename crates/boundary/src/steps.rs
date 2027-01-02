//! How long the steps of a session take, for its tests: where a slow machine of the CI works or
//! waits. A release has nothing of this.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Instant;

/// The variable with the path of a file. Every process of a test adds a line for each step that it
/// is done with: the microseconds, and the name.
pub const FILE: &str = "PIECRUST_TEST_STEPS";

#[expect(
    clippy::disallowed_methods,
    reason = "only the tests set it, and a release does not read it"
)]
static WHERE: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| std::env::var_os(FILE).map(PathBuf::from));

/// Is over when it is dropped.
#[derive(Debug)]
pub struct Step(&'static str, Instant);

pub fn step(name: &'static str) -> Option<Step> {
    (cfg!(debug_assertions) && WHERE.is_some()).then(|| Step(name, Instant::now()))
}

impl Drop for Step {
    fn drop(&mut self) {
        let Some(file) = &*WHERE else { return };
        let line = format!("{} {}\n", self.1.elapsed().as_micros(), self.0);
        let file = OpenOptions::new().create(true).append(true).open(file);
        drop(file.and_then(|mut file| file.write_all(line.as_bytes())));
    }
}
