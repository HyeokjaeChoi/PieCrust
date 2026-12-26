//! `piecrust`: the terminal UI. `piecrust --help` says how to start it.
#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;

use piecrust_client::{
    Asked, Config, SettingsFile, asked, connect_beside_this_program, doctor, usage,
};

const NAME: &str = "piecrust";

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    // Without a screen, and in crates of their own. A folder of that name is `./acp`.
    if let Some((first, rest)) = arguments.split_first()
        && first == "acp"
    {
        return piecrust_acp::run(rest);
    }
    if arguments.iter().any(|argument| argument == "-p") {
        return piecrust_headless::run(&arguments);
    }
    let open = match asked() {
        Ok(Asked::Begin(open)) => open,
        Ok(Asked::Version) => return say(&format!("{NAME} {}", env!("CARGO_PKG_VERSION"))),
        Ok(Asked::Help) => {
            let more = [piecrust_headless::USAGE, piecrust_acp::USAGE].join("\n\n");
            return say(&format!("{}\n\n{more}", usage(NAME)));
        }
        Ok(Asked::Doctor) => {
            let (report, well) = doctor();
            let said = writeln!(io::stdout(), "{report}");
            return ExitCode::from(u8::from(said.is_err() || !well));
        }
        Err(problem) => return fail(&format!("{problem}\n\n{}", usage(NAME))),
    };
    // Said here, before the screen is taken: the remedy is a command to copy.
    let config = match Config::beside_this_program() {
        Ok(config) => config,
        Err(problem) => return fail(&problem),
    };
    let settings = SettingsFile::new(&config, "tui");
    match piecrust_tui::run(connect_beside_this_program, open, Some(settings)) {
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
