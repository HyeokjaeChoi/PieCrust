//! `piecrust-session` and `piecrust-inside` in one program, with a made-up key and a fake model in
//! place of the Keychain and the network. The end-to-end tests of the UIs start it through
//! `piecrust_testkit::RealHome`. Everything between a UI and the model is the real thing.
#![forbid(unsafe_code)]

use std::process::ExitCode;

#[cfg(target_os = "macos")]
#[path = "../tests/assembly/macos/program.rs"]
mod program;

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    use std::io::Write;

    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let first = arguments.first().map(String::as_str);
    if matches!(first, Some("try" | "watch" | "host" | "read" | "put")) {
        return piecrust_sandbox::inside();
    }
    program::be_the_program(&arguments).unwrap_or_else(|error| {
        drop(writeln!(std::io::stderr(), "{error}"));
        ExitCode::FAILURE
    })
}

/// There is no sandbox yet.
#[cfg(not(target_os = "macos"))]
fn main() -> ExitCode {
    ExitCode::FAILURE
}
