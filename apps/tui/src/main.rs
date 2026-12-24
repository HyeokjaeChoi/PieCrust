//! `piecrust`: the terminal UI. `piecrust --help` says how to start it.
#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;

use piecrust_client::{Asked, Config, asked, connect_beside_this_program, usage};

const NAME: &str = "piecrust";

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    // Without a screen, and in a crate of its own.
    if arguments.iter().any(|argument| argument == "-p") {
        return piecrust_headless::run(&arguments);
    }
    let open = match asked() {
        Ok(Asked::Begin(open)) => open,
        Ok(Asked::Version) => return say(&format!("{NAME} {}", env!("CARGO_PKG_VERSION"))),
        Ok(Asked::Help) => return say(&format!("{}\n\n{}", usage(NAME), piecrust_headless::USAGE)),
        Err(problem) => return fail(&format!("{problem}\n\n{}", usage(NAME))),
    };
    // Said here, before the screen is taken: the remedy is a command to copy.
    if let Err(problem) = Config::beside_this_program() {
        return fail(&problem);
    }
    match piecrust_tui::run(connect_beside_this_program, open) {
        Ok(status) => ExitCode::from(status),
        Err(error) => fail(&format!("이 터미널에는 그릴 수 없습니다: {error}")),
    }
}

fn say(words: &str) -> ExitCode {
    let said = writeln!(io::stdout(), "{words}");
    ExitCode::from(u8::from(said.is_err()))
}

fn fail(problem: &str) -> ExitCode {
    drop(writeln!(io::stderr(), "{problem}"));
    ExitCode::FAILURE
}
