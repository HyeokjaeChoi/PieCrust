//! Voice input without a microphone: shell scripts in the place of the recorder and whisper.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use piecrust_client::voice::{Dictation, Engine};

/// The programs of one test. They go with it.
pub struct FakeVoice(PathBuf);

impl FakeVoice {
    /// `name` is the test's own. Every recording says `said`, which has no `'`.
    #[expect(
        clippy::expect_used,
        reason = "a fake that cannot be made fails the test"
    )]
    pub fn new(name: &str, said: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("piecrust-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).expect("a folder");
        let scripts = [
            // Silence and more, then it records on.
            (
                "recorder",
                "/usr/bin/head -c 32000 /dev/zero; exec /bin/sleep 30".to_owned(),
            ),
            ("whisper", format!("printf '%s\\n' '{said}'")),
            ("model", String::new()),
        ];
        for (name, body) in scripts {
            let path = folder.join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("a script");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("its mode");
        }
        Self(folder)
    }

    pub fn dictation(&self) -> Dictation {
        let engine = Engine::Whisper {
            recorder: self.0.join("recorder"),
            whisper: self.0.join("whisper"),
            model: self.0.join("model"),
        };
        Dictation::with(engine, &self.0.join("made"))
    }
}

impl Drop for FakeVoice {
    fn drop(&mut self) {
        // What stays behind is in the temporary folder of the system.
        fs::remove_dir_all(&self.0).ok();
    }
}
