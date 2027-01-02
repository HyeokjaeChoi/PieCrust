//! S5 of the master plan: the same conversation once by pi alone and once through `PieCrust`, and
//! what the API says it read from its prompt cache. `docs/evidence/s5-prompt-cache.md` has the
//! results.
//!
//! ```text
//! cargo run -p piecrust-session --example prompt_cache -- fake <empty folder>
//! cargo run -p piecrust-session --example prompt_cache -- real <empty folder>
//! ```
//!
//! `real` reads the user's key and spends their money, about a cent. It asks the API a fixed number
//! of times and stops at the first surprise. No test and no CI runs it.

#![forbid(unsafe_code)]

use std::process::ExitCode;

#[cfg(unix)]
mod harness;

#[cfg(unix)]
fn main() -> ExitCode {
    use std::io::Write;

    // The sandbox starts this program again as its helper.
    if matches!(
        std::env::args().nth(1).as_deref(),
        Some("try" | "watch" | "host" | "read" | "put")
    ) {
        return piecrust_sandbox::inside();
    }
    // Before any thread exists.
    let hardened = piecrust_boundary::harden().map_err(|refusal| refusal.to_string().into());
    match hardened.and_then(|()| harness::run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            drop(writeln!(std::io::stderr(), "prompt_cache: {problem}"));
            ExitCode::FAILURE
        }
    }
}

/// There is no sandbox.
#[cfg(not(unix))]
fn main() -> ExitCode {
    ExitCode::FAILURE
}
