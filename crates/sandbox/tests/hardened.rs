//! `harden_process` in a process of its own.
//!
//! It must run before the first thread starts, and the usual test harness starts threads. So
//! this file is its own harness: `main` is the one test, and the processes that the test starts
//! from itself: one with the limits of a fresh process, and from that the one that hardens
//! itself. It lists and runs the way `cargo nextest` asks.

use std::io::{self, Write};
use std::process::{Command, ExitCode, Stdio};

const TEST: &str = "cp04_session_process_leaves_a_core_dump_or_keeps_loader_variables";
/// Set for the process that hardens itself.
const HARDENED: &str = "PIECRUST_TEST_HARDENED";
/// Set for the process between the two, which has the limits and adds the loader variables.
const LIMITED: &str = "PIECRUST_TEST_LIMITED";

fn said(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Writes the limits on core dumps and on open descriptors as a program started from here gets
/// them, soft then hard, whether it gets descriptor 9 too, and the loader variables of this
/// process.
#[expect(
    clippy::disallowed_methods,
    reason = "reads the environment that harden_process changed, and a child's limits"
)]
fn tell(label: &str) -> Result<(), String> {
    // `ulimit -c` counts blocks, and one byte is none of them.
    let core = if cfg!(target_os = "linux") {
        "awk '/^Max core/ { print $5; print $6 }' /proc/self/limits"
    } else {
        "ulimit -Sc; ulimit -Hc"
    };
    let limits = Command::new("/bin/sh")
        .args([
            "-c",
            &format!("{core}; ulimit -Sn; ulimit -Hn; (: <&9) 2>/dev/null && echo 9 || echo none"),
        ])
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
    let (core, descriptors) = limits.split_at_checked(2).ok_or("two limits")?;
    writeln!(
        io::stdout(),
        "{label}: core {core:?}, descriptors {descriptors:?}, loader {loader:?}"
    )
    .map_err(said)
}

fn harden_and_tell() -> Result<(), String> {
    tell("before")?;
    piecrust_sandbox::harden_process().map_err(said)?;
    tell("after")
}

/// Starts the process that hardens itself, with loader variables, and passes on how it ended.
#[expect(
    clippy::disallowed_methods,
    reason = "starts the process that hardens itself"
)]
fn start_hardened() -> Result<(), String> {
    let hardened = Command::new(std::env::current_exe().map_err(said)?)
        .env_clear()
        .env(HARDENED, "1")
        .env("DYLD_LIBRARY_PATH", "/nonexistent")
        .env("LD_LIBRARY_PATH", "/nonexistent")
        .stdin(Stdio::null())
        .status()
        .map_err(said)?;
    if hardened.success() {
        Ok(())
    } else {
        Err(said(hardened))
    }
}

/// Starts this program again with these limits on open descriptors, and returns what the
/// process told that hardened itself under them.
#[expect(
    clippy::disallowed_methods,
    reason = "starts the process that starts the one that hardens itself"
)]
fn hardened(soft: u32, hard: u32) -> Result<String, String> {
    // Only a shell can set the limits of the process that it becomes, and leave it a descriptor
    // that has no mark. The system takes the
    // `DYLD_*` variables away from a shell, so the process after it adds them.
    let limited = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!(
            r#"ulimit -Sc 0 && ulimit -Sn {soft} && ulimit -Hn {hard} &&
                exec 9</dev/null "$0""#
        ))
        .arg(std::env::current_exe().map_err(said)?)
        .env_clear()
        .env(LIMITED, "1")
        .stdin(Stdio::null())
        .output()
        .map_err(said)?;
    let told = String::from_utf8(limited.stdout).map_err(said)?;
    if limited.status.success() {
        Ok(told)
    } else {
        Err(format!(
            "{:?}\n{told}{}",
            limited.status,
            String::from_utf8_lossy(&limited.stderr)
        ))
    }
}

fn test() -> Result<(), String> {
    // The twin is the first line of each: a core dump was possible, the variables were there,
    // the limit on descriptors was the one a process starts with, and 9 was handed on.
    // Linux hands a dump to a program unless the limit is 1, and the only other way out is a file.
    let none = if cfg!(target_os = "linux") { "1" } else { "0" };
    for (soft, hard, expected) in [
        (
            256,
            2048,
            "before: core [\"0\", \"unlimited\"], descriptors [\"256\", \"2048\", \"9\"], loader [\"DYLD_LIBRARY_PATH\", \"LD_LIBRARY_PATH\"]\n\
             after: core [\"NONE\", \"NONE\"], descriptors [\"1024\", \"2048\", \"none\"], loader []\n",
        ),
        // No more than the hard limit allows.
        (
            256,
            512,
            "before: core [\"0\", \"unlimited\"], descriptors [\"256\", \"512\", \"9\"], loader [\"DYLD_LIBRARY_PATH\", \"LD_LIBRARY_PATH\"]\n\
             after: core [\"NONE\", \"NONE\"], descriptors [\"512\", \"512\", \"none\"], loader []\n",
        ),
        // A limit that is higher already stays.
        (
            2048,
            4096,
            "before: core [\"0\", \"unlimited\"], descriptors [\"2048\", \"4096\", \"9\"], loader [\"DYLD_LIBRARY_PATH\", \"LD_LIBRARY_PATH\"]\n\
             after: core [\"NONE\", \"NONE\"], descriptors [\"2048\", \"4096\", \"none\"], loader []\n",
        ),
    ] {
        let told = hardened(soft, hard)?;
        if told != expected.replace("NONE", none) {
            return Err(format!("with {soft} of {hard} descriptors:\n{told}"));
        }
    }
    a_test_that_is_not_here_fails()
}

/// What `main` says to a run that names another test.
#[expect(clippy::disallowed_methods, reason = "runs this test program again")]
fn a_test_that_is_not_here_fails() -> Result<(), String> {
    let absent = Command::new(std::env::current_exe().map_err(said)?)
        .args(["--exact", "cp05_no_such_test"])
        .env_clear()
        // Were the name not checked, the test would not start itself for ever.
        .env(HARDENED, "1")
        .stdin(Stdio::null())
        .output()
        .map_err(said)?;
    if absent.status.success() {
        return Err("a test that is not here passed".to_owned());
    }
    Ok(())
}

#[expect(
    clippy::disallowed_methods,
    reason = "learns which of the two processes this is"
)]
fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().collect();
    let asks = |flag: &str| arguments.iter().any(|argument| argument == flag);
    // A run that names no test of this file is no pass.
    if asks("--exact") && !asks(TEST) {
        drop(writeln!(io::stderr(), "no such test"));
        return ExitCode::FAILURE;
    }
    let done = if std::env::var_os(HARDENED).is_some() {
        harden_and_tell()
    } else if std::env::var_os(LIMITED).is_some() {
        start_hardened()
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
