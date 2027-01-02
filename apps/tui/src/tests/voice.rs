//! Voice input in the terminal, with shell scripts in the place of the recorder and whisper.

use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::approval::Event as Decision;
use piecrust_core::Block;
use piecrust_testkit::{FakeVoice, fixtures};

use super::*;

impl Ui {
    /// Turns of the loop until the screen has it. What hears runs beside the UI.
    fn until(&mut self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.app.tick(Instant::now());
            self.draw();
            if self.screen().contains(text) {
                return;
            }
            assert!(Instant::now() < deadline, "{text}: {}", self.screen());
            thread::park_timeout(Duration::from_millis(10));
        }
    }

    fn dictate(&mut self, voice: &FakeVoice) {
        self.write("/받아쓰기");
        self.key(KeyCode::Enter, NONE);
        self.listens(voice);
    }

    /// Listening, and the recorder has written.
    fn listens(&mut self, voice: &FakeVoice) {
        self.until("듣는 중");
        voice.hears();
    }

    /// Turns of the loop until nothing is read aloud any more.
    fn hears_out(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.app.next_change().is_some() {
            assert!(Instant::now() < deadline, "it reads on: {}", self.screen());
            self.pass(Duration::from_millis(10));
        }
    }

    /// Turns of the loop for this long.
    fn pass(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.app.tick(Instant::now());
            self.draw();
            thread::park_timeout(Duration::from_millis(10));
        }
    }
}

fn hearing(voice: &FakeVoice, events: impl IntoIterator<Item = Event>) -> Ui {
    let mut ui = Ui::after(80, 24, events);
    ui.app.listens(Some(voice.dictation()));
    ui
}

#[test]
fn issue_73_dictated_words_are_sent_or_cannot_be_taken_back() {
    let voice = FakeVoice::new("tui-words", "테스트를 돌려 줘");
    let mut ui = hearing(&voice, []);
    ui.dictate(&voice);
    // The input stays what it is while the recording runs.
    ui.write("cargo");
    // Enter ends the recording and sends nothing.
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ cargo 테스트를 돌려 줘");
    assert_eq!(ui.sent(), []);
    ui.ctrl('z');
    // There is nothing to fetch, and asking for it sends nothing either.
    ui.ctrl('c');
    ui.write("/받아쓰기 받기");
    ui.key(KeyCode::Enter, NONE);
    assert!(
        ui.screen().contains("받을 음성 모델이 없습니다"),
        "{}",
        ui.screen()
    );
    ui.ctrl('c');
    ui.write("cargo");
    assert!(ui.screen().contains("▸ cargo"));
    assert!(!ui.screen().contains("돌려"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
}

#[test]
fn issue_73_escape_stops_the_run_in_place_of_the_recording() {
    let voice = FakeVoice::new("tui-escape", "버릴 말");
    let mut ui = hearing(&voice, fixtures::stream_without_breaks(3));
    ui.dictate(&voice);
    ui.key(KeyCode::Esc, NONE);
    assert!(!ui.screen().contains("듣는 중"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn issue_73_recording_goes_on_behind_an_approval_or_another_page() {
    let voice = FakeVoice::new("tui-covered", "들은 데까지");
    let mut ui = hearing(&voice, []);
    ui.dictate(&voice);
    // The card takes the keys. What was said until then is not lost.
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    ui.app.tick(Instant::now());
    ui.update(Update::Approval(Decision::Approved(question.id)));
    ui.until("▸ 들은 데까지");
    // Going elsewhere throws a recording away.
    ui.ctrl('z');
    ui.dictate(&voice);
    ui.ctrl('s');
    ui.app.tick(Instant::now());
    assert_eq!(ui.app.next_change(), None);
}

#[test]
fn issue_73_question_that_comes_while_recording_is_answered_by_the_words() {
    let voice = FakeVoice::new("tui-asked", "테스트를 돌려 줘");
    let mut ui = hearing(&voice, fixtures::stream_without_breaks(1));
    ui.dictate(&voice);
    ui.events([Event::Asked {
        id: "q1".into(),
        question: "어느 쪽을 고칠까요?".into(),
        choices: Vec::new(),
    }]);
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ 테스트를 돌려 줘");
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert!(
        !matches!(sent.as_slice(), [Command::Reply { .. }]),
        "{sent:?}"
    );
}

#[test]
fn issue_73_enter_right_after_the_words_sends_nothing() {
    let voice = FakeVoice::new("tui-held", "rm -rf build 를 실행해 줘");
    let mut ui = hearing(&voice, []);
    ui.dictate(&voice);
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ rm -rf build");
    // Nobody has read them yet. Tab sends too while a run goes on.
    ui.key(KeyCode::Enter, NONE);
    ui.key(KeyCode::Tab, NONE);
    assert_eq!(ui.sent(), []);
    ui.pass(Duration::from_millis(1100));
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert!(
        matches!(sent.as_slice(), [Command::Submit { .. }]),
        "{sent:?}"
    );
}

#[test]
fn issue_73_words_that_came_under_an_approval_wait_for_enter() {
    let voice = FakeVoice::new("tui-card", "들은 데까지");
    let mut ui = hearing(&voice, []);
    ui.dictate(&voice);
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    // The card stays longer than the hold.
    ui.pass(Duration::from_millis(1500));
    ui.update(Update::Approval(Decision::Approved(question.id)));
    ui.until("▸ 들은 데까지");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains("저절로 끝났습니다"), "{}", ui.screen());
}

#[test]
fn issue_73_ctrl_c_ends_the_recording_first() {
    let voice = FakeVoice::new("tui-interrupt", "버릴 말");
    let mut ui = hearing(&voice, fixtures::stream_without_breaks(3));
    ui.dictate(&voice);
    ui.ctrl('c');
    assert!(!ui.screen().contains("듣는 중"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    ui.ctrl('c');
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn issue_73_a_recording_that_another_page_ends_is_told() {
    let voice = FakeVoice::new("tui-left", "버릴 말");
    let mut ui = hearing(&voice, []);
    ui.dictate(&voice);
    ui.ctrl('s');
    ui.pass(Duration::from_millis(100));
    ui.key(KeyCode::Esc, NONE);
    assert!(ui.screen().contains("가려져"), "{}", ui.screen());
}

impl Ui {
    fn converse(&mut self) {
        self.write("/음성대화");
        self.key(KeyCode::Enter, NONE);
        assert!(self.screen().contains("● 음성 대화"), "{}", self.screen());
    }

    /// Turns of the loop until something is sent.
    fn sends(&mut self) -> Vec<Command> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.app.tick(Instant::now());
            self.draw();
            let sent = self.sent();
            if !sent.is_empty() {
                return sent;
            }
            assert!(Instant::now() < deadline, "{}", self.screen());
            thread::park_timeout(Duration::from_millis(10));
        }
    }

    /// Turns of the loop until this is read aloud.
    fn reads(&mut self, voice: &FakeVoice, words: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !voice.said().contains(words) {
            self.app.tick(Instant::now());
            assert!(Instant::now() < deadline, "{words}: {}", voice.said());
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
fn issue_107_in_the_conversation_one_press_speaks_and_the_next_sends() {
    let voice = FakeVoice::new("tui-talk", "테스트를 돌려 줘");
    let mut ui = hearing(&voice, []);
    ui.converse();
    assert!(ui.screen().contains("Enter 말하기"), "{}", ui.screen());
    // Enter in the empty input listens, and the next one sends what was heard.
    ui.key(KeyCode::Enter, NONE);
    ui.listens(&voice);
    assert!(ui.screen().contains("Enter 보내기"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sends(), [Command::Submit("테스트를 돌려 줘 ".into())]);
    // It is shown on the other pages too.
    ui.ctrl('s');
    assert!(ui.screen().contains("● 음성 대화"), "{}", ui.screen());
}

#[test]
fn issue_107_words_that_no_press_ended_are_not_sent() {
    let voice = FakeVoice::new("tui-kept", "들은 데까지");
    let mut ui = hearing(&voice, []);
    ui.converse();
    ui.key(KeyCode::Enter, NONE);
    ui.listens(&voice);
    // A card ends the recording.
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    ui.app.tick(Instant::now());
    ui.update(Update::Approval(Decision::Approved(question.id)));
    ui.until("▸ 들은 데까지");
    ui.pass(Duration::from_millis(300));
    assert!(
        !ui.sent()
            .iter()
            .any(|sent| matches!(sent, Command::Submit(_)))
    );
    // The card was announced aloud. While that goes on, Ctrl+C stops it and leaves the words.
    ui.hears_out();
    // With other words in the input, the press sends nothing either.
    ui.ctrl('c');
    // Until then Enter is held: the words came by themselves.
    ui.pass(Duration::from_secs(1));
    ui.key(KeyCode::Enter, NONE);
    ui.listens(&voice);
    ui.write("cargo");
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ cargo 들은 데까지");
    ui.pass(Duration::from_millis(300));
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains("보내지 않았습니다"), "{}", ui.screen());
}

#[test]
fn issue_107_nothing_is_answered_and_no_command_is_run_by_voice() {
    let voice = FakeVoice::new("tui-answer", "예");
    let mut ui = hearing(&voice, fixtures::stream_without_breaks(1));
    ui.converse();
    ui.key(KeyCode::Enter, NONE);
    ui.listens(&voice);
    ui.events([Event::Asked {
        id: "q1".into(),
        question: "지울까요?".into(),
        choices: vec!["예".into()],
    }]);
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ 예");
    ui.pass(Duration::from_millis(300));
    assert_eq!(ui.sent(), []);

    let voice = FakeVoice::new("tui-shell", "!rm -rf build");
    let mut ui = hearing(&voice, []);
    ui.converse();
    ui.key(KeyCode::Enter, NONE);
    ui.listens(&voice);
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ !rm -rf build");
    ui.pass(Duration::from_millis(300));
    assert_eq!(ui.sent(), []);
}

#[test]
fn issue_107_escape_stops_the_reading_before_it_stops_the_run() {
    let voice = FakeVoice::new("tui-read", "");
    let mut ui = hearing(&voice, []);
    ui.converse();
    ui.events(answering(&"읽을 문장입니다. ".repeat(20)));
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), []);
    ui.events([Event::BlockGrew {
        block: 0,
        text: "나중 문장입니다. ".into(),
    }]);
    ui.pass(Duration::from_millis(300));
    assert!(voice.said().lines().count() <= 1, "{}", voice.said());
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), [Command::Abort(0)]);
}

#[test]
fn issue_107_an_approval_is_only_announced_and_another_session_is_not_read() {
    let voice = FakeVoice::new("tui-said", "");
    let mut ui = hearing(&voice, []);
    ui.converse();
    let [(question, _), ..] = fixtures::questions();
    ui.update(Update::Approval(Decision::Asked(question.clone())));
    ui.reads(&voice, "승인을 기다립니다");
    assert_eq!(voice.said(), "승인을 기다립니다\n");
    ui.update(Update::Approval(Decision::Approved(question.id)));
    ui.events(answering(&"옛 세션의 문장입니다. ".repeat(20)));
    ui.events([Event::RunSettled]);
    assert!(ui.app.next_change().is_some(), "it reads");
    ui.update(attached(2, "~/other", Session::default()));
    assert_eq!(ui.app.next_change(), None);
    assert!(ui.screen().contains("● 음성 대화"), "{}", ui.screen());
}

#[test]
fn cp07_tui_words_by_voice_go_without_a_file_that_is_still_being_read() {
    let voice = FakeVoice::new("tui-attach", "이 파일을 봐");
    let mut ui = hearing(&voice, []);
    ui.converse();
    let (read, reads) = piecrust_testkit::HeldReads::new();
    ui.app.reads_with(read);
    ui.write("/첨부 note.txt");
    ui.key(KeyCode::Enter, NONE);
    let lets = reads.begins("note.txt").unwrap();
    ui.dictate(&voice);
    ui.key(KeyCode::Enter, NONE);
    ui.until("▸ 이 파일을 봐");
    ui.pass(Duration::from_millis(300));
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains("보내지 않았습니다"), "{}", ui.screen());
    drop(lets);
}
