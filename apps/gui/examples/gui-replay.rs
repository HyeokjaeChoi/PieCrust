//! Shows the window without a session process, for development and for the check of a real window
//! in CI.
//!
//! ```sh
//! REPLAY=short cargo run -p piecrust-gui --example gui-replay
//! ```
//!
//! `piecrust_testkit::replay::Replay` says which names there are and what the prompts `quit`,
//! `panic`, `refuse` and `say` do. The arguments belong to the window toolkit, such as
//! `--snap picture.png` with the feature `tooling`. With it, `PLANNED=1` shows an icon for every
//! panel that is planned, to see that the frame holds them, and `VOICE=1` records with scripts in
//! the place of the microphone.
//! It prints `attached` when the window has taken in the session.
#![forbid(unsafe_code)]

use std::error::Error;

use piecrust_client::Open;
use piecrust_testkit::replay::Replay;

fn main() -> Result<(), Box<dyn Error>> {
    #[expect(
        clippy::disallowed_methods,
        reason = "a development tool; the UI itself reads none"
    )]
    let name = std::env::var("REPLAY").unwrap_or_else(|_| "short".into());
    let mut replay = Replay::new(&name)?;
    // The window asks for the list as soon as it has the session.
    #[expect(clippy::print_stdout, reason = "scripts/open-window.mjs waits for it")]
    let attached = || println!("attached");
    replay.on_list = Some(attached);
    let open = Open::New("~/work/parser".into());
    let connect = move |open| replay.connect(open);
    #[cfg(feature = "tooling")]
    #[expect(clippy::disallowed_methods, reason = "as above")]
    if std::env::var_os("PLANNED").is_some() {
        piecrust_gui::run_with_planned_panels(connect, Some(open));
        return Ok(());
    }
    #[cfg(all(feature = "tooling", unix))]
    #[expect(clippy::disallowed_methods, reason = "as above")]
    if std::env::var_os("VOICE").is_some() {
        let voice = piecrust_testkit::FakeVoice::new("replay", "테스트를 돌려 줘");
        piecrust_gui::run_with_voice(connect, Some(open), voice.dictation());
        return Ok(());
    }
    piecrust_gui::run(connect, Some(open), None);
    Ok(())
}
