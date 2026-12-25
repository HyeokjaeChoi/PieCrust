//! `piecrust-inside`: the one PieCrust program that runs inside the sandbox. Outside, it watches
//! a host command.
#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    piecrust_sandbox::inside()
}
