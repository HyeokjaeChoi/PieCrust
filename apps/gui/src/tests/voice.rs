//! Voice input in the window, with shell scripts in the place of the recorder and whisper.

use std::thread;
use std::time::Instant;

use piecrust_client::approval::Event as Decision;
use piecrust_client::voice::Dictation;
use piecrust_core::Block;
use piecrust_testkit::{FakeVoice, fixtures};

use super::*;

impl Ui {
    /// The line of the conversation by voice, not the button that turns it off.
    fn says_it_talks(&self) -> bool {
        let mut texts = self.texts().into_iter();
        texts.any(|text| text == "음성 대화" || text.starts_with("음성 대화 ·"))
    }

    /// Frames until the window has it. What hears runs beside the window.
    fn until(&mut self, what: &str, has: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.settle();
            if has(self) {
                return;
            }
            assert!(Instant::now() < deadline, "{what}: {:#?}", self.texts());
            thread::park_timeout(Duration::from_millis(10));
        }
    }

    /// Listening, and the recorder has written.
    fn listens(&mut self, voice: &FakeVoice) {
        self.until("listening", |ui| ui.shows("듣는 중"));
        voice.hears();
    }

    /// Frames for this long.
    fn pass(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.settle();
            thread::park_timeout(Duration::from_millis(10));
        }
    }
}

#[test]
fn issue_73_gui_dictated_words_are_sent_or_cannot_be_taken_back() {
    let voice = FakeVoice::new("gui-words", "테스트를 돌려 줘");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.write("cargo");
    ui.click("button", "받아쓰기");
    ui.listens(&voice);
    // Enter ends the recording and sends nothing.
    ui.press(Key::Enter);
    ui.until("the words", |ui| ui.window.state.draft().contains("돌려"));
    assert_eq!(ui.window.state.draft(), "cargo 테스트를 돌려 줘 ");
    assert_eq!(ui.sent(), []);
    ui.chord(Key::Command('z'), COMMAND);
    assert_eq!(ui.window.state.draft(), "cargo");
}

#[test]
fn issue_73_gui_escape_stops_the_run_in_place_of_the_recording() {
    let voice = FakeVoice::new("gui-escape", "버릴 말");
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(3));
    ui.window.state.listens(Some(voice.dictation()));
    ui.chord(
        Key::Command('r'),
        Mods {
            shift: true,
            ..COMMAND
        },
    );
    ui.listens(&voice);
    ui.press(Key::Escape);
    assert!(!ui.shows("듣는 중"));
    assert_eq!(ui.sent(), []);
    assert_eq!(ui.window.state.draft(), "");
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn issue_73_gui_without_voice_input_does_not_say_why() {
    // Neither a helper beside the test program nor settings in this home.
    let mut ui = Ui::new(USUAL);
    let home = std::env::temp_dir().join("piecrust-no-voice");
    ui.window.state.listens(Some(Dictation::new(&home)));
    // Typed, so that the window is drawn with it.
    ui.write("글");
    // This build has none on macOS, so nothing offers it there. On Linux it can be set up.
    if cfg!(target_os = "macos") {
        assert!(!ui.names("button").contains(&"받아쓰기".into()));
        ui.chord(
            Key::Command('r'),
            Mods {
                shift: true,
                ..COMMAND
            },
        );
    } else {
        ui.click("button", "받아쓰기");
    }
    assert!(ui.shows("음성 입력"));
    ui.click("button", "닫기");
    assert!(!ui.shows("음성 입력"));
}

#[test]
fn issue_73_gui_question_that_comes_while_recording_is_answered_by_the_words() {
    let voice = FakeVoice::new("gui-asked", "테스트를 돌려 줘");
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(1));
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens(&voice);
    ui.events([Event::Asked {
        id: "q1".into(),
        question: "어느 쪽을 고칠까요?".into(),
        choices: Vec::new(),
    }]);
    ui.press(Key::Enter);
    ui.until("the words", |ui| ui.window.state.draft().contains("돌려"));
    ui.press(Key::Enter);
    let sent = ui.sent();
    assert!(
        !matches!(sent.as_slice(), [Command::Reply { .. }]),
        "{sent:?}"
    );
}

#[test]
fn issue_73_gui_enter_right_after_the_words_sends_nothing() {
    let voice = FakeVoice::new("gui-held", "rm -rf build 를 실행해 줘");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens(&voice);
    ui.press(Key::Enter);
    ui.until("the words", |ui| ui.window.state.draft().contains("rm"));
    // Nobody has read them yet.
    let shift = Mods {
        shift: true,
        ..Mods::NONE
    };
    ui.press(Key::Enter);
    ui.chord(Key::Enter, COMMAND);
    ui.chord(
        Key::Enter,
        Mods {
            shift: true,
            ..COMMAND
        },
    );
    assert_eq!(ui.sent(), []);
    // A break of the line is no send.
    assert!(!ui.window.state.draft().contains('\n'));
    ui.chord(Key::Enter, shift);
    assert!(ui.window.state.draft().contains('\n'));
    assert_eq!(ui.sent(), []);
    ui.pass(Duration::from_millis(1100));
    ui.press(Key::Enter);
    let sent = ui.sent();
    assert!(
        matches!(sent.as_slice(), [Command::Submit { .. }]),
        "{sent:?}"
    );
}

#[test]
fn issue_73_gui_words_that_came_under_an_approval_wait_for_enter() {
    let voice = FakeVoice::new("gui-card", "들은 데까지");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens(&voice);
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    // The card stays longer than the hold.
    ui.pass(Duration::from_millis(1500));
    ui.update(Update::Approval(Decision::Approved(question.id)));
    ui.until("the words", |ui| ui.window.state.draft().contains("들은"));
    // The yes itself makes the window ask for the jobs.
    drop(ui.sent());
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("저절로 끝났습니다"), "{:#?}", ui.texts());
}

#[test]
fn issue_73_gui_recording_goes_when_a_page_covers_the_conversation() {
    let voice = FakeVoice::new("gui-hidden", "가려진 채 들은 말");
    let mut ui = Ui::new(SMALL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens(&voice);
    ui.chord(Key::Command('b'), COMMAND);
    // Nothing starts where the conversation is not drawn.
    ui.chord(
        Key::Command('r'),
        Mods {
            shift: true,
            ..COMMAND
        },
    );
    ui.press(Key::Escape);
    ui.pass(Duration::from_millis(500));
    assert!(!ui.shows("듣는 중"), "{:#?}", ui.texts());
    assert!(ui.shows("가려져"), "{:#?}", ui.texts());
    assert_eq!(ui.window.state.draft(), "");
}

#[test]
fn issue_73_gui_recording_goes_when_a_dialog_covers_the_conversation() {
    let voice = FakeVoice::new("gui-dialog", "가려진 채 들은 말");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.click("button", "받아쓰기");
    ui.listens(&voice);
    ui.chord(Key::Command('/'), COMMAND);
    ui.pass(Duration::from_millis(500));
    ui.press(Key::Escape);
    assert!(!ui.shows("듣는 중"), "{:#?}", ui.texts());
    assert!(ui.shows("가려져"), "{:#?}", ui.texts());
    assert_eq!(ui.window.state.draft(), "");
}

impl Ui {
    fn converse(&mut self) {
        self.write("/음성대화");
        self.press(Key::Enter);
        assert!(self.says_it_talks(), "{:#?}", self.texts());
    }

    /// Frames until something is sent.
    fn sends(&mut self) -> Vec<Command> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.settle();
            let sent = self.sent();
            if !sent.is_empty() {
                return sent;
            }
            assert!(Instant::now() < deadline, "{:#?}", self.texts());
            thread::park_timeout(Duration::from_millis(10));
        }
    }
}

/// A run whose answer has these words, still growing.
fn answering(words: &str) -> [Event; 4] {
    [
        Event::RunStarted,
        Event::MessageStarted,
        Event::BlockStarted {
            block: 0,
            content: Block::Answer(String::new()),
        },
        Event::BlockGrew {
            block: 0,
            text: words.to_owned(),
        },
    ]
}

#[test]
fn issue_107_gui_in_the_conversation_the_next_press_sends() {
    let voice = FakeVoice::new("gui-talk", "테스트를 돌려 줘");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.converse();
    let heard = Command::Submit("테스트를 돌려 줘 ".into());
    // By the button, and by Enter.
    ui.click("button", "말하기");
    ui.listens(&voice);
    ui.click("button", "말 끝내고 보내기");
    assert_eq!(ui.sends(), std::slice::from_ref(&heard));
    ui.click("button", "말하기");
    ui.listens(&voice);
    ui.press(Key::Enter);
    assert_eq!(ui.sends(), [heard]);
    ui.click("button", "음성 대화 끄기");
    assert!(!ui.says_it_talks(), "{:#?}", ui.texts());
    ui.click("button", "받아쓰기");
    ui.listens(&voice);
    ui.press(Key::Enter);
    ui.until("the words", |ui| ui.window.state.draft().contains("돌려"));
    ui.pass(Duration::from_millis(300));
    assert_eq!(ui.sent(), []);
}

#[test]
fn issue_107_gui_words_that_no_press_ended_are_not_sent() {
    let voice = FakeVoice::new("gui-kept", "들은 데까지");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.converse();
    // With other words in the input, the press sends nothing.
    ui.write("cargo");
    ui.click("button", "말하기");
    ui.listens(&voice);
    ui.press(Key::Enter);
    ui.until("the words", |ui| ui.window.state.draft().contains("들은"));
    ui.pass(Duration::from_millis(300));
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("보내지 않았습니다"), "{:#?}", ui.texts());
    ui.chord(Key::Command('z'), COMMAND);
    // A card ends the recording.
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.converse();
    ui.click("button", "말하기");
    ui.listens(&voice);
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    ui.update(Update::Approval(Decision::Approved(question.id)));
    ui.until("the words", |ui| ui.window.state.draft().contains("들은"));
    ui.pass(Duration::from_millis(300));
    assert!(
        !ui.sent()
            .iter()
            .any(|sent| matches!(sent, Command::Submit(_)))
    );
}

#[test]
fn cp32_gui_words_that_were_heard_ask_a_side_question_or_begin_a_goal() {
    for heard in ["/btw 지금 뭐 해", "/goal 다 고쳐 줘"] {
        let voice = FakeVoice::new("gui-commands", heard);
        let mut ui = Ui::new(USUAL);
        ui.window.state.listens(Some(voice.dictation()));
        ui.converse();
        ui.click("button", "말하기");
        ui.listens(&voice);
        // The press that sends what was heard, in the conversation by voice.
        ui.press(Key::Enter);
        ui.until("the words", |ui| !ui.window.state.draft().is_empty());
        ui.pass(Duration::from_millis(300));
        assert_eq!(ui.sent(), [], "{heard}");
        assert!(ui.window.state.draft().starts_with(heard), "{heard}");
        assert!(ui.shows("보내지 않았습니다"), "{:#?}", ui.texts());
    }
}

#[test]
fn issue_107_gui_escape_stops_the_reading_before_it_stops_the_run() {
    let voice = FakeVoice::new("gui-read", "");
    voice.hold_reading();
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.converse();
    ui.events(answering(&"읽을 문장입니다. ".repeat(20)));
    ui.settle();
    assert!(ui.shows("읽는 중"), "{:#?}", ui.texts());
    ui.press(Key::Escape);
    assert!(!ui.shows("읽는 중"), "{:#?}", ui.texts());
    assert_eq!(ui.sent(), []);
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn issue_107_gui_it_is_told_on_every_page() {
    let voice = FakeVoice::new("gui-pages", "");
    let mut ui = Ui::new(SMALL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.converse();
    ui.chord(Key::Command('b'), COMMAND);
    assert!(ui.says_it_talks(), "{:#?}", ui.texts());
    // What the model asks is only announced.
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question)));
    ui.until("the announcement", |_| voice.said().contains("승인"));
    assert_eq!(voice.said(), "승인을 기다립니다\n");
}

#[test]
fn cp07_gui_words_by_voice_go_without_a_file_that_is_still_being_read() {
    let voice = FakeVoice::new("gui-attach", "이 파일을 봐");
    let mut ui = Ui::new(USUAL);
    ui.window.state.listens(Some(voice.dictation()));
    ui.converse();
    let (read, reads) = piecrust_testkit::HeldReads::new();
    ui.window.state.chat().reads_with(read);
    ui.window
        .drop_files(vec!["note.txt".into()], Some((600.0, 300.0)));
    ui.settle();
    let lets = reads.begins("note.txt").unwrap();
    ui.click("button", "말하기");
    ui.listens(&voice);
    ui.click("button", "말 끝내고 보내기");
    ui.until("the words", |ui| ui.window.state.draft().contains("파일"));
    ui.pass(Duration::from_millis(300));
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("보내지 않았습니다"), "{:#?}", ui.texts());
    drop(lets);
}
