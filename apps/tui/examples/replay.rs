//! Shows the UI without a session process, for development and for the tests in a real terminal.
//!
//! ```sh
//! cargo run -p piecrust-tui --example replay -- short
//! ```
//!
//! `piecrust_testkit::replay::Replay` says which names there are and what the prompts `quit`,
//! `panic`, `refuse` and `say` do.
#![forbid(unsafe_code)]

use std::error::Error;
use std::process::ExitCode;

use piecrust_client::Open;
use piecrust_testkit::replay::Replay;
use piecrust_tui::run;

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let mut name = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        name = "short".into();
    }
    let replay = Replay::new(&name)?;
    let open = Open::New("~/work/parser".into());
    Ok(ExitCode::from(run(
        move |open| replay.connect(open),
        Some(open),
        None,
    )?))
}
