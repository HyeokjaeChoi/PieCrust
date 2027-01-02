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
//! the place of the microphone, which fail with `VOICE=broken`. Files are only attached in a
//! folder that is there: `WORK=folder`.
//! It prints `attached` when the window has taken in the session.
#![forbid(unsafe_code)]

use std::error::Error;
use std::sync::Arc;

use piecrust_client::{KeyStore, Open};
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
    #[expect(clippy::disallowed_methods, reason = "as above")]
    let work = std::env::var("WORK").unwrap_or_else(|_| "~/work/parser".into());
    let open = Open::New(work.into());
    let connect = move |open| replay.connect(open);
    #[cfg(feature = "tooling")]
    #[expect(clippy::disallowed_methods, reason = "as above")]
    if std::env::var_os("PLANNED").is_some() {
        piecrust_gui::run_with_planned_panels(connect, Some(open));
        return Ok(());
    }
    #[cfg(all(feature = "tooling", unix))]
    #[expect(clippy::disallowed_methods, reason = "as above")]
    if let Some(kind) = std::env::var_os("VOICE") {
        let voice = piecrust_testkit::FakeVoice::new("replay", "테스트를 돌려 줘");
        let dictation = voice.dictation();
        // Without its scripts a recording fails.
        let _scripts = (kind != *"broken").then_some(voice);
        piecrust_gui::run_with_voice(connect, Some(open), dictation);
        return Ok(());
    }
    // The field is there, and what is put into it goes nowhere.
    let keys: KeyStore = Arc::new(|_, _| Ok(()));
    piecrust_gui::run(connect, Some(open), None, None, Some(keys));
    Ok(())
}
