//! `piecrust-inside`: the one PieCrust program that runs inside the sandbox.
#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    piecrust_sandbox::inside()
}
