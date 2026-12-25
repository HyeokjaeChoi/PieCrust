//! Voice input without a microphone: shell scripts in the place of the recorder and whisper.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use piecrust_client::voice::{Dictation, Engine, Speak};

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
            // In place of `say`: what it is to say goes into a file, and no sound is made.
            (
                "say",
                format!("exec /bin/cat >>'{}'", folder.join("said").display()),
            ),
        ];
        for (name, body) in scripts {
            let path = folder.join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("a script");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("its mode");
        }
        Self(folder)
    }

    /// Keeps `say` alive until stopped, so tests of stopping reading never race with fast frames.
    #[expect(
        clippy::expect_used,
        reason = "a fake that cannot be made fails the test"
    )]
    pub fn hold_reading(&self) {
        let path = self.0.join("say");
        let body = format!(
            "#!/bin/sh\n/bin/cat >>'{}'; exec /bin/sleep 30\n",
            self.0.join("said").display()
        );
        fs::write(&path, body).expect("a script");
    }

    pub fn dictation(&self) -> Dictation {
        let engine = Engine::Whisper {
            recorder: self.0.join("recorder"),
            whisper: self.0.join("whisper"),
            model: self.0.join("model"),
        };
        let mut dictation = Dictation::with(engine, &self.0.join("made"));
        dictation.speaks_with(Speak::Say(self.0.join("say")));
        dictation
    }

    /// What was given to be read aloud, a line for each utterance.
    pub fn said(&self) -> String {
        let said = fs::read(self.0.join("said")).unwrap_or_default();
        String::from_utf8_lossy(&said).into_owned()
    }
}

impl Drop for FakeVoice {
    fn drop(&mut self) {
        // What stays behind is in the temporary folder of the system.
        fs::remove_dir_all(&self.0).ok();
    }
}
