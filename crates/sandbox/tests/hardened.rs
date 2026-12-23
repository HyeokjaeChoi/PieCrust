//! `harden_process` in a process of its own.
//!
//! It must run before the first thread starts, and the usual test harness starts threads. So
//! this file is its own harness: `main` is the one test, and the process that the test starts
//! a second time to harden itself. It lists and runs the way `cargo nextest` asks.

use std::io::{self, Write};
use std::process::{Command, ExitCode, Stdio};

const TEST: &str = "cp04_session_process_leaves_a_core_dump_or_keeps_loader_variables";
/// Set for the process that hardens itself.
const HARDENED: &str = "PIECRUST_TEST_HARDENED";

fn said(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Writes the core limits as a program started from here gets them, soft then hard, and the
/// loader variables of this process.
#[expect(
    clippy::disallowed_methods,
    reason = "reads the environment that harden_process changed, and a child's limits"
)]
fn tell(label: &str) -> Result<(), String> {
    let limits = Command::new("/bin/sh")
        .args(["-c", "ulimit -Sc; ulimit -Hc"])
        .stdin(Stdio::null())
        .output()
        .map_err(said)?;
    let limits = String::from_utf8(limits.stdout).map_err(said)?;
    let mut loader: Vec<String> = std::env::vars_os()
        .filter_map(|(name, _)| name.into_string().ok())
        .filter(|name| name.starts_with("DYLD_") || name.starts_with("LD_"))
        .collect();
    loader.sort();
    let limits: Vec<&str> = limits.lines().collect();
    writeln!(io::stdout(), "{label}: core {limits:?}, loader {loader:?}").map_err(said)
}

fn harden_and_tell() -> Result<(), String> {
    tell("before")?;
    piecrust_sandbox::harden_process().map_err(said)?;
    tell("after")
}

#[expect(
    clippy::disallowed_methods,
    reason = "starts the process that hardens itself"
)]
fn test() -> Result<(), String> {
    let hardened = Command::new(std::env::current_exe().map_err(said)?)
        .env_clear()
        .env(HARDENED, "1")
        .env("DYLD_LIBRARY_PATH", "/nonexistent")
        .env("LD_LIBRARY_PATH", "/nonexistent")
        .stdin(Stdio::null())
        .output()
        .map_err(said)?;
    let told = String::from_utf8(hardened.stdout).map_err(said)?;
    // The twin is the first line: a core dump was possible and the variables were there. The
    // soft limit differs between systems.
    let before = "\"unlimited\"], loader [\"DYLD_LIBRARY_PATH\", \"LD_LIBRARY_PATH\"]";
    let after = "after: core [\"0\", \"0\"], loader []\n";
    let as_expected = told
        .split_once('\n')
        .is_some_and(|(first, second)| first.ends_with(before) && second == after);
    if hardened.status.success() && as_expected {
        Ok(())
    } else {
        Err(format!(
            "{:?}\n{told}{}",
            hardened.status,
            String::from_utf8_lossy(&hardened.stderr)
        ))
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "learns which of the two processes this is"
)]
fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().collect();
    let asks = |flag: &str| arguments.iter().any(|argument| argument == flag);
    let done = if std::env::var_os(HARDENED).is_some() {
        harden_and_tell()
    } else if !cfg!(any(target_os = "macos", target_os = "linux")) || asks("--ignored") {
        // Nothing hardens elsewhere yet, and no test here is ignored.
        Ok(())
    } else if asks("--list") {
        writeln!(io::stdout(), "{TEST}: test").map_err(said)
    } else {
        test()
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            drop(writeln!(io::stderr(), "{TEST} failed: {error}"));
            ExitCode::FAILURE
        }
    }
}
