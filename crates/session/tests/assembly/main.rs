//! The whole assembly on macOS: the real pi 1.10.0 in the real sandbox, with the real proxy
//! before a fake model. The key, the homes and the repositories are made up by each test.
//!
//! This file is its own harness. The session process has to protect itself before it has a
//! second thread, so `main` does that and then runs the test. The same program is
//! `piecrust-inside` when the sandbox starts it, and the session process that a test kills. It
//! lists and runs the way `cargo nextest` asks. Elsewhere there is no sandbox yet and it lists
//! nothing.

#[cfg(target_os = "macos")]
mod macos;

fn main() -> std::process::ExitCode {
    #[cfg(target_os = "macos")]
    return macos::main();
    #[cfg(not(target_os = "macos"))]
    std::process::ExitCode::SUCCESS
}
