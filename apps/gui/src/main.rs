//! `piecrust-gui`: the window. `piecrust-gui --help` says how to start it.
#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::process::ExitCode;

use piecrust_client::{
    Asked, Config, LayoutFile, SettingsFile, asked, connect_beside_this_program, doctor,
    system_keys, usage, version,
};

const NAME: &str = "piecrust-gui";

fn main() -> ExitCode {
    let words = match asked() {
        Ok(Asked::Begin(open)) => {
            // The window says why there is no session: nobody may see a terminal.
            let config = Config::beside_this_program().ok();
            let layout = config.as_ref().map(LayoutFile::new);
            let settings = config.map(|config| SettingsFile::new(&config, "gui"));
            piecrust_gui::run(
                connect_beside_this_program,
                open,
                layout,
                settings,
                system_keys(),
            );
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Version) => version(NAME),
        Ok(Asked::Help) => usage(NAME),
        Ok(Asked::Doctor) => {
            let (report, well) = doctor();
            let said = writeln!(io::stdout(), "{report}");
            return ExitCode::from(u8::from(said.is_err() || !well));
        }
        Err(problem) => {
            drop(writeln!(io::stderr(), "{problem}\n\n{}", usage(NAME)));
            return ExitCode::FAILURE;
        }
    };
    let said = writeln!(io::stdout(), "{words}");
    ExitCode::from(u8::from(said.is_err()))
}
