//! Without a microphone: shell scripts in the place of the recorder and whisper, and a thread in
//! the place of the helper app.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::*;

/// A folder of one test, short enough for a socket, gone with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("pv-{}-{name}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        fs::create_dir(&folder).expect("a folder");
        Self(folder)
    }

    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("a script");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("its mode");
        path
    }

    /// Recorder, whisper and model, with what is left of a recording in `made`.
    fn dictation(&self, recorder: &str, whisper: &str) -> Dictation {
        let engine = Engine::Whisper {
            recorder: self.script("recorder", recorder),
            whisper: self.script("whisper", whisper),
            model: self.script("model", ""),
        };
        Dictation::with(engine, &self.0.join("made"))
    }

    fn left(&self) -> usize {
        fs::read_dir(self.0.join("made")).map_or(0, Iterator::count)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// A tenth of a second of silence and more, then it records on.
const RECORDS: &str = "/usr/bin/head -c 32000 /dev/zero; exec /bin/sleep 30";

fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} did not happen");
        thread::park_timeout(Duration::from_millis(10));
    }
}

fn listening(dictation: &mut Dictation) {
    dictation.toggle();
    until("listening", || {
        assert_eq!(dictation.poll(), None);
        dictation.status().filter(|line| line.starts_with('●'))
    });
}

#[test]
fn issue_73_what_was_said_becomes_one_clean_line() {
    let folder = Folder::new("line");
    // The first word is the start of the file that whisper is given.
    let whisper =
        "for last; do :; done; /usr/bin/head -c 4 \"$last\"; printf '\\n run\\t \\033tests\\n'";
    let mut dictation = folder.dictation(RECORDS, whisper);
    listening(&mut dictation);
    // The recorder has had the time to write. A recording of nothing says nothing.
    thread::park_timeout(Duration::from_millis(300));
    dictation.toggle();
    let words = until("the words", || dictation.poll());
    assert_eq!(words, "RIFF run ␛tests");
    assert!(!dictation.is_live());
    // The user ended it, so nothing to say. The words came later than the key, unread.
    assert_eq!(dictation.status(), None);
    assert!(dictation.holds_enter());
    assert_eq!(folder.left(), 0, "the recording is still on the disk");
}

#[test]
fn issue_73_dropping_a_recording_ends_the_recorder() {
    let folder = Folder::new("drop");
    let pid = folder.0.join("pid");
    let recorder = format!("echo $$ > {}; exec /bin/sleep 30", pid.display());
    let mut dictation = folder.dictation(&recorder, "");
    listening(&mut dictation);
    let pid = until("its start", || {
        fs::read_to_string(&pid).ok()?.trim().parse::<u32>().ok()
    });
    dictation.cancel();
    until("its end", || (!lives(pid)).then_some(()));
    assert!(!dictation.is_live());
}

#[expect(clippy::disallowed_methods, reason = "asks whether a process is there")]
fn lives(pid: u32) -> bool {
    let there = std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("kill");
    there.success()
}

#[test]
fn issue_73_a_recording_ends_at_its_limit() {
    let folder = Folder::new("limit");
    let mut dictation = folder.dictation(RECORDS, "echo enough");
    dictation.limit = Duration::from_secs(2);
    dictation.toggle();
    // Nobody ends it.
    assert_eq!(until("the words", || dictation.poll()), "enough");
    let said = dictation.status().expect("a line");
    assert!(said.contains("저절로 끝났습니다"), "{said}");
    // The time counts from the screen, not from the arrival.
    assert!(dictation.holds_enter());
    thread::park_timeout(HOLD + Duration::from_millis(100));
    assert!(dictation.holds_enter(), "not seen yet");
    dictation.seen();
    assert!(dictation.holds_enter());
    until("the end of the hold", || {
        (!dictation.holds_enter()).then_some(())
    });
}

#[test]
fn issue_73_a_microphone_that_never_listens_is_given_up() {
    let folder = Folder::new("opening");
    let mut dictation = folder.dictation(RECORDS, "");
    let (stop, _stops) = sync_channel(1);
    let (_says, heard) = sync_channel(1);
    dictation.live = Some(Live {
        stop,
        heard,
        phase: Phase::Opening(Instant::now()),
        by_itself: false,
    });
    dictation.limit = Duration::ZERO;
    assert_eq!(dictation.poll(), None);
    assert!(!dictation.is_live());
    let said = dictation.status().expect("a line");
    assert!(said.contains("켜지지 않습니다"), "{said}");
}

#[test]
fn issue_73_a_recorder_that_ends_by_itself_is_a_failure() {
    let folder = Folder::new("ends");
    let mut dictation = folder.dictation("exit 1", "echo never");
    dictation.toggle();
    let why = until("the failure", || {
        assert_eq!(dictation.poll(), None);
        dictation.status().filter(|_| !dictation.is_live())
    });
    assert!(why.contains("녹음 프로그램"), "{why}");
}

#[test]
fn issue_73_settings_name_whole_paths_or_nothing() {
    let folder = Folder::new("settings");
    let program = folder.script("program", "");
    let settings = folder.0.join("voice.json");
    let how = Engine::whisper(&settings).expect_err("no settings");
    assert!(how.contains("voice.json"), "{how}");
    let program = program.display();
    let named = |model: &str| {
        let text = format!(r#"{{"recorder":"{program}","whisper":"{program}","model":"{model}"}}"#);
        fs::write(&settings, text).expect("settings");
        Engine::whisper(&settings)
    };
    assert!(named("program").is_err(), "a relative path was taken");
    assert!(named("/nowhere/model.bin").is_err());
    assert!(matches!(
        named(&program.to_string()),
        Ok(Engine::Whisper { .. })
    ));
}

#[test]
fn issue_73_the_voice_helper_is_only_taken_from_beside_the_program() {
    let folder = Folder::new("beside");
    let program = folder.0.join("Contents/MacOS/piecrust-gui");
    assert!(Engine::app(&program).is_none());
    for place in ["Contents/Helpers", "Contents/MacOS"] {
        let app = folder.0.join(place).join("PieCrustVoice.app");
        fs::create_dir_all(app.join("Contents/MacOS")).expect("the app");
        fs::write(app.join("Contents/MacOS/piecrust-voice"), "").expect("its program");
        assert!(matches!(Engine::app(&program), Some(Engine::App(found)) if found == app));
    }
}

#[test]
fn issue_73_dropping_the_dictation_waits_until_whisper_is_gone() {
    let folder = Folder::new("exit");
    let pid = folder.0.join("pid");
    let whisper = format!("echo $$ > {}; exec /bin/sleep 30", pid.display());
    let mut dictation = folder.dictation(RECORDS, &whisper);
    listening(&mut dictation);
    thread::park_timeout(Duration::from_millis(300));
    dictation.toggle();
    let pid = until("whisper", || {
        fs::read_to_string(&pid).ok()?.trim().parse::<u32>().ok()
    });
    // As a UI does on its way out.
    drop(dictation);
    // Looked at first: the folder goes last, after whisper.
    assert_eq!(folder.left(), 0, "the recording is still on the disk");
    assert!(!lives(pid), "whisper goes on after the UI");
}

#[test]
fn issue_73_a_recording_that_a_dead_ui_left_goes_with_the_next_one() {
    let folder = Folder::new("left");
    let made = folder.0.join("made");
    let elsewhere = folder.0.join("elsewhere");
    fs::create_dir_all(&elsewhere).expect("a folder");
    fs::write(elsewhere.join("kept"), "").expect("a file");
    for name in ["voice-999999-0", "voice-999999-1", "voice-999999-2"] {
        fs::create_dir_all(made.join(name)).expect("a folder");
    }
    for name in ["voice-999999-0", "voice-999999-1"] {
        fs::write(made.join(name).join("said.wav"), "words").expect("a recording");
    }
    // Its UI still lives, whatever its number says.
    let used = fs::File::open(made.join("voice-999999-1")).expect("the folder");
    used.lock().expect("a lock");
    std::os::unix::fs::symlink(&elsewhere, made.join("voice-999999-3")).expect("a link");
    let mut dictation = folder.dictation(RECORDS, "");
    listening(&mut dictation);
    until("the dead one gone", || {
        (!made.join("voice-999999-0").exists()).then_some(())
    });
    dictation.cancel();
    assert!(made.join("voice-999999-1/said.wav").is_file(), "in use");
    // It may be one that is being made just now, and says nothing.
    assert!(made.join("voice-999999-2").is_dir(), "empty");
    assert!(elsewhere.join("kept").is_file(), "through a link");
}

#[test]
fn issue_73_only_folders_that_a_recording_made_are_swept() {
    let folder = Folder::new("others");
    let made = folder.0.join("made");
    // A user may keep the model for whisper here.
    let others = [
        "voice-models",
        "voice-",
        "voice-1-",
        "voice-1-2-3",
        "voice-1-2x",
    ];
    for name in others.into_iter().chain(["voice-999999-0"]) {
        fs::create_dir_all(made.join(name)).expect("a folder");
        fs::write(made.join(name).join("ggml.bin"), "kept").expect("a file");
    }
    let mut dictation = folder.dictation(RECORDS, "");
    listening(&mut dictation);
    until("the dead one gone", || {
        (!made.join("voice-999999-0").exists()).then_some(())
    });
    dictation.cancel();
    drop(dictation);
    for name in others {
        let kept = fs::read_to_string(made.join(name).join("ggml.bin"));
        assert_eq!(kept.ok().as_deref(), Some("kept"), "{name}");
    }
}

#[cfg(target_os = "macos")]
mod helper_app {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::net::UnixStream;
    use std::sync::mpsc::Receiver;

    use super::super::work::helper;
    use super::*;

    /// Runs the UI's side of a recording against `speak` in the place of the helper.
    fn against(
        folder: &Folder,
        speak: impl FnOnce(BufReader<UnixStream>, UnixStream) + Send + 'static,
    ) -> (SyncSender<()>, Receiver<Heard>) {
        let (stop, stops) = sync_channel(1);
        let (says, heard) = sync_channel(64);
        let under = folder.0.join("made");
        thread::spawn(move || {
            let launch = |socket: &Path| {
                let mode = fs::metadata(socket.parent().expect("its folder"))
                    .expect("its mode")
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o777, 0o700, "others can reach the socket");
                let stream = UnixStream::connect(socket).expect("the socket");
                let read = BufReader::new(stream.try_clone().expect("its other half"));
                thread::spawn(move || speak(read, stream));
                Ok(())
            };
            let limit = Duration::from_secs(30);
            if helper::with(&under, launch, limit, &stops, &says).is_err() {
                drop(says.send(Heard::Failed("failed".into())));
            }
        });
        (stop, heard)
    }

    fn next(heard: &Receiver<Heard>) -> Heard {
        heard
            .recv_timeout(Duration::from_secs(10))
            .expect("an answer")
    }

    #[test]
    fn issue_73_the_helper_is_heard_and_told_to_stop() {
        let folder = Folder::new("talk");
        let (stop, heard) = against(&folder, |read, mut write| {
            let says = "{\"event\":\"listening\"}\n{\"event\":\"partial\",\"text\":\"run\"}\n";
            write.write_all(says.as_bytes()).expect("says");
            let mut lines = read.take(64).lines();
            assert_eq!(lines.next().expect("a line").expect("text"), "stop");
            write
                .write_all(b"{\"event\":\"final\",\"text\":\"run tests\"}\n")
                .expect("says");
        });
        assert!(matches!(next(&heard), Heard::Listening));
        assert!(matches!(next(&heard), Heard::Partial(words) if words == "run"));
        stop.send(()).expect("stops");
        assert!(matches!(next(&heard), Heard::Text(words) if words == "run tests"));
        until("the folder gone", || (folder.left() == 0).then_some(()));
    }

    #[test]
    fn issue_73_the_helper_sees_the_end_when_the_ui_goes() {
        let folder = Folder::new("gone");
        let (ended, end) = sync_channel(1);
        let (stop, heard) = against(&folder, move |mut read, mut write| {
            write
                .write_all(b"{\"event\":\"listening\"}\n")
                .expect("says");
            let mut rest = Vec::new();
            drop(read.read_to_end(&mut rest));
            ended.send(rest).expect("tells");
        });
        assert!(matches!(next(&heard), Heard::Listening));
        drop(stop);
        let rest = end
            .recv_timeout(Duration::from_secs(10))
            .expect("the helper still has a UI");
        assert!(rest.is_empty());
    }

    #[test]
    fn issue_73_an_unknown_or_overlong_answer_fails_the_recording() {
        for (name, says) in [
            ("word", b"{\"event\":\"run\"}\n".to_vec()),
            ("json", b"listening\n".to_vec()),
            ("long", vec![b'a'; 70_000]),
        ] {
            let folder = Folder::new(name);
            let (_stop, heard) = against(&folder, move |mut read, mut write| {
                drop(write.write_all(&says));
                drop(read.read_to_end(&mut Vec::new()));
            });
            assert!(matches!(next(&heard), Heard::Failed(_)), "{name}");
        }
    }

    #[test]
    fn issue_73_a_helper_that_goes_without_words_is_a_failure() {
        let folder = Folder::new("dies");
        let (stop, heard) = against(&folder, |mut read, mut write| {
            write
                .write_all(b"{\"event\":\"listening\"}\n")
                .expect("says");
            // Until it is told to stop, then gone.
            drop(read.read_exact(&mut [0; 5]));
        });
        assert!(matches!(next(&heard), Heard::Listening));
        stop.send(()).expect("stops");
        assert!(matches!(next(&heard), Heard::Failed(_)));
    }

    #[test]
    fn issue_73_a_missing_model_is_told_and_offered() {
        let folder = Folder::new("model");
        let (_stop, heard) = against(&folder, |mut read, mut write| {
            write
                .write_all(b"{\"event\":\"error\",\"code\":\"no_model\"}\n")
                .expect("says");
            // As the helper does: it goes when the UI has.
            drop(read.read_to_end(&mut Vec::new()));
        });
        assert!(matches!(next(&heard), Heard::NoModel));
    }
}

#[test]
fn issue_73_dictated_text_is_one_line_of_what_a_paste_may_hold() {
    assert_eq!(clean(" run\r\ntests\u{2028}now\n"), "run  tests now");
    assert_eq!(clean("a\u{202e}b\u{1b}[31m"), "a�b␛[31m");
    assert_eq!(
        clean(&"가".repeat(MAX_WORDS + 1)).chars().count(),
        MAX_WORDS
    );
}
