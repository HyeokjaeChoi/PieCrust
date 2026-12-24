//! The whole assembly on macOS and Linux: the real pi 1.10.0 in the real sandbox, with the real proxy
//! before a fake model. The key, the homes and the repositories are made up by each test.
//!
//! This file is its own harness. The session process has to protect itself before it has a
//! second thread, so `main` does that and then runs the test. The same program is
//! `piecrust-inside` when the sandbox starts it, and the session process that a test kills. It
//! lists and runs the way `cargo nextest` asks. Elsewhere there is no sandbox yet and it lists
//! nothing.

#[cfg(unix)]
mod unix;

fn main() -> std::process::ExitCode {
    #[cfg(unix)]
    return unix::main();
    #[cfg(not(unix))]
    return nothing_to_run();
}

/// Nothing is listed here, so a run that names a test has not run it.
#[cfg(not(unix))]
fn nothing_to_run() -> std::process::ExitCode {
    use std::io::Write as _;
    if std::env::args().all(|argument| argument != "--exact") {
        return std::process::ExitCode::SUCCESS;
    }
    drop(writeln!(std::io::stderr(), "no such test"));
    std::process::ExitCode::FAILURE
}
