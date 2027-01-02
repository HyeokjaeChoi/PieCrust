//! Typing, sending and stopping.

use std::collections::HashSet;

use crossterm::event::{KeyCode, KeyModifiers};
use piecrust_client::review::Review;
use piecrust_client::{Ask, Command, Open, Update};
use piecrust_core::status::Order;
use piecrust_core::{Event, PromptAnswer, Session, step};
use piecrust_testkit::fixtures;
use piecrust_testkit::replay::{attached, id};

use super::{NONE, Ui};
use crate::app::menu::MENU;

fn submitted(text: &str) -> Vec<Command> {
    vec![Command::Submit(text.into())]
}

#[test]
fn cp12_korean_input_is_changed_or_the_cursor_is_beside_it() {
    let mut ui = Ui::new(80, 24);
    ui.write("안녕 PieCrust");
    let (row, column) = ui.find("안녕 PieCrust").unwrap();
    assert_eq!(ui.cursor(), (row, column + 4 + 9));

    // One key takes a whole syllable, also one that is written as three characters.
    ui.write("\u{1112}\u{1161}\u{11ab}");
    assert_eq!(ui.cursor(), (row, column + 4 + 9 + 2));
    ui.key(KeyCode::Backspace, NONE);
    for _ in 0..9 {
        ui.key(KeyCode::Left, NONE);
    }
    ui.key(KeyCode::Backspace, NONE);
    assert_eq!(ui.cursor(), (row, column + 2));
    ui.write("반");
    assert_eq!(ui.cursor(), (row, column + 4));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("안반 PieCrust"));
}

#[test]
fn cp12_line_break_in_the_input_sends_it_or_is_lost() {
    let mut ui = Ui::new(80, 24);
    ui.write("첫 줄");
    ui.ctrl('j');
    ui.write("둘째 줄");
    ui.key(KeyCode::Enter, KeyModifiers::ALT);
    ui.write("셋째");
    assert_eq!(ui.sent(), []);
    let (first, column) = ui.find("첫 줄").unwrap();
    assert_eq!(ui.find("둘째 줄"), Some((first + 1, column)));
    // Up keeps the column where it can.
    ui.key(KeyCode::Up, NONE);
    assert_eq!(ui.cursor(), (first + 1, column + 4));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("첫 줄\n둘째 줄\n셋째"));
}

#[test]
fn cp12_pasted_text_is_sent_line_by_line_or_changed_unseen() {
    let mut ui = Ui::new(80, 24);
    let long = "x".repeat(10_000);
    ui.paste(&format!("한 줄\r\n두 줄\r\u{1b}[31m{long}"));
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    // Terminals paste a line break as a carriage return.
    assert_eq!(ui.sent(), submitted(&format!("한 줄\n두 줄\n␛[31m{long}")));
}

#[test]
fn cp12_input_wider_than_the_screen_cannot_be_seen() {
    let mut ui = Ui::new(20, 12);
    ui.write(&"가나다라마바사아자차".repeat(3));
    let (row, _) = ui.cursor();
    assert!(ui.rows()[row].contains("차"), "{}", ui.screen());
    for text in ["첫", "둘", "셋", "넷", "다섯", "여섯"] {
        ui.ctrl('j');
        ui.write(text);
        let (row, column) = ui.cursor();
        assert!(ui.rows()[row].trim_end().ends_with(text), "{}", ui.screen());
        assert!(column < 20);
    }
}

#[test]
fn cp12_prompt_is_lost_when_it_cannot_be_sent() {
    // Core drops a prompt while the session stops or after it ended.
    for (last, note) in [
        (Event::Abort, "멈추는 중"),
        (Event::HarnessExited, "끝난 세션"),
    ] {
        let mut ui = Ui::after(80, 24, fixtures::prompt("시작").into_iter().chain([last]));
        ui.write("다음 질문");
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), []);
        assert!(ui.screen().contains("다음 질문"), "{}", ui.screen());
        assert!(ui.rows().last().unwrap().contains(note), "{}", ui.screen());
    }

    // The session process takes nothing any more.
    let mut ui = Ui::new(80, 24);
    for n in 0..4 {
        ui.write(&n.to_string());
        ui.key(KeyCode::Enter, NONE);
    }
    ui.write("다섯째");
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.screen().contains("다섯째"));
    assert_eq!(ui.sent().len(), 4);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("다섯째"));
    assert!(!ui.screen().contains("다섯째"));
}

#[test]
fn cp08_stop_key_does_not_reach_the_session() {
    for (code, modifiers) in [
        (KeyCode::Esc, NONE),
        (KeyCode::Char('c'), KeyModifiers::CONTROL),
    ] {
        for start in [vec![Event::Submit("일".into())], fixtures::prompt("일")] {
            let mut ui = Ui::after(80, 24, start);
            ui.write("쓰던 글");
            ui.key(code, modifiers);
            assert_eq!(ui.sent(), [Command::Abort(0)]);
            assert!(ui.screen().contains("쓰던 글"));
            assert!(!ui.app.is_done());
        }
    }
    // Ctrl+C stops from every page. There Esc goes back.
    let mut ui = Ui::after(80, 24, fixtures::prompt("일"));
    ui.ctrl('t');
    ui.ctrl('c');
    let asked = [Ask::Changes, Ask::Review(Review::Discarded)].map(Command::Ask);
    assert_eq!(ui.sent(), [&asked[..], &[Command::Abort(0)]].concat());
}

#[test]
fn cp12_one_key_press_closes_the_app_and_loses_the_input() {
    // In the input Ctrl+D deletes, and on another page it asks first.
    let mut ui = Ui::new(80, 24);
    ui.write("쓰던 글");
    ui.key(KeyCode::Left, NONE);
    ui.ctrl('d');
    ui.ctrl('d');
    assert!(!ui.app.is_done());
    assert!(ui.screen().contains("쓰던\n"), "{}", ui.screen());
    ui.ctrl('s');
    ui.ctrl('d');
    assert!(!ui.app.is_done());
    ui.key(KeyCode::Down, NONE);
    ui.ctrl('d');
    assert!(!ui.app.is_done(), "the first press was taken back");
    ui.ctrl('d');
    assert!(ui.app.is_done());
    assert_eq!(ui.sent(), [Command::ListSessions]);

    let mut ui = Ui::new(80, 24);
    ui.write("쓰던 글");
    ui.ctrl('c');
    assert!(!ui.screen().contains("쓰던 글"));
    ui.ctrl('c');
    assert!(!ui.app.is_done());
    ui.ctrl('c');
    assert!(ui.app.is_done());
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp12_command_reaches_the_model_or_a_message_is_taken_for_one() {
    let mut ui = Ui::new(80, 24);
    for (command, sent) in [
        (
            "/변경",
            [Ask::Changes, Ask::Review(Review::Discarded)]
                .map(Command::Ask)
                .into(),
        ),
        ("/sessions ", vec![Command::ListSessions]),
        ("/도움말", vec![]),
    ] {
        ui.write(command);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), sent);
        assert!(
            ui.screen().contains("돌아가기"),
            "{command}: {}",
            ui.screen()
        );
        ui.key(KeyCode::Esc, NONE);
        assert!(!ui.screen().contains(command.trim()), "{}", ui.screen());
    }
    for command in ["/reload", "/diff 전부", "/ "] {
        ui.write(command);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), []);
        assert!(ui.screen().contains("없는 명령"));
        assert!(ui.screen().contains(command.trim_end()));
        ui.ctrl('c');
    }
    for message in ["/usr/bin/env가 없대", "a/b", "무슨 뜻이야?"] {
        ui.write(message);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), submitted(message));
    }
    // Another session can still be chosen from one that ended.
    let mut ui = Ui::after(80, 24, [Event::HarnessExited]);
    ui.write("/세션");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::ListSessions]);
}

#[test]
fn cp12_slash_menu_hides_a_command_or_runs_another() {
    let mut ui = Ui::new(80, 24);
    ui.events(fixtures::status());
    // It lists every command, though not all at once.
    ui.write("/");
    for entry in MENU {
        assert!(ui.screen().contains(entry.about), "{}", ui.screen());
        ui.key(KeyCode::Down, NONE);
    }
    let screen = ui.screen();
    assert!(
        screen.contains("▌ /fix-tests      내 명령. 실패하는 테스트"),
        "{screen}"
    );
    // One of the harness may need more words, and nothing is sent before they are there.
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.screen().contains("▸ /fix-tests"), "{}", ui.screen());
    assert!(!ui.screen().contains("내 명령"));
    assert_eq!(ui.sent(), []);
    ui.write("src");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("/fix-tests src"));
    ui.write("/fix-tests");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("/fix-tests"));

    // What is written picks one, and Enter runs what is picked.
    ui.write("/압");
    assert!(!ui.screen().contains("/바뀐 내용"), "{}", ui.screen());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Order(Order::Compact)]);
    ui.write("/");
    ui.key(KeyCode::Up, NONE);
    let model = MENU.iter().position(|entry| entry.names[0] == "모델");
    for _ in 0..=model.unwrap() {
        ui.key(KeyCode::Down, NONE);
    }
    ui.key(KeyCode::Up, NONE);
    ui.key(KeyCode::Enter, NONE);
    assert!(ui.rows()[0].starts_with("모델 "), "{}", ui.screen());
    ui.key(KeyCode::Esc, NONE);

    // Esc closes it, and only then stops the work.
    let mut ui = Ui::after(80, 24, fixtures::prompt("시작"));
    ui.write("/새");
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), []);
    assert!(!ui.screen().contains("새 세션"), "{}", ui.screen());
    assert!(ui.screen().contains("/새"));
    ui.key(KeyCode::Esc, NONE);
    assert_eq!(ui.sent(), [Command::Abort(0)]);
    // A path, and a name with something behind it, are for the arrows of the input.
    ui.ctrl('c');
    ui.write("/tmp/a");
    assert!(!ui.screen().contains("고르기"), "{}", ui.screen());
}

#[test]
fn cp12_earlier_prompt_does_not_come_back_or_replaces_what_was_written() {
    let mut events = fixtures::prompt("첫 질문");
    events.extend(fixtures::prompt("둘째\n질문"));
    let mut ui = Ui::after(80, 24, events);
    ui.write("쓰던 글");
    ui.ctrl('p');
    ui.ctrl('p');
    ui.ctrl('p');
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("첫 질문"));

    ui.write("쓰던 글");
    ui.ctrl('n');
    ui.ctrl('p');
    ui.ctrl('p');
    ui.ctrl('n');
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("둘째\n질문"));

    ui.write("쓰던 글");
    ui.ctrl('p');
    ui.ctrl('n');
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("쓰던 글"));
}

#[test]
fn cp12_tui_help_is_cut_in_a_narrow_terminal() {
    for width in [40, 80] {
        let mut ui = Ui::new(width, 200);
        ui.write("?");
        let shown: String = ui.screen().split_whitespace().collect();
        let keys = ["작업 중단, 쉴 때는 그대로. 다른 화면에서는 돌아가기"];
        for words in MENU.iter().map(|entry| entry.about).chain(keys) {
            let words: String = words.split_whitespace().collect();
            assert!(shown.contains(&words), "{width}: {words}: {}", ui.screen());
        }
    }
}

#[test]
fn cp12_tui_command_menu_stops_a_very_narrow_terminal() {
    for width in 1..24 {
        let mut ui = Ui::new(width, 24);
        ui.write("/");
        ui.key(KeyCode::Down, NONE);
    }
}

#[test]
fn cp12_key_that_help_names_does_something_else() {
    let mut ui = Ui::new(80, 32);
    ui.write("?");
    let mut help = ui.screen();
    // The commands grow in number, and the keys below them go further down: read it to its end.
    loop {
        let before = ui.screen();
        ui.key(KeyCode::Down, NONE);
        let now = ui.screen();
        if now == before {
            break;
        }
        help = format!("{help}\n{now}");
    }
    for (key, meaning) in [
        ("Enter", "보내기"),
        ("Ctrl+J", "줄바꿈"),
        ("Esc", "중단"),
        ("Ctrl+T", "바뀐 내용"),
        ("Ctrl+S", "세션"),
        ("Ctrl+O", "복사"),
    ] {
        assert!(
            help.lines()
                .any(|line| line.contains(key) && line.contains(meaning)),
            "{key}:\n{help}"
        );
    }
    // Every command in its place, on a screen that has room for all.
    let mut tall = Ui::new(80, 64);
    tall.write("?");
    let command = |row: &String| {
        let (_, words) = row.split_once(" /")?;
        let (name, _) = words.split_once("  ")?;
        (!name.is_empty()).then(|| name.to_owned())
    };
    let commands: Vec<String> = tall.rows().iter().filter_map(command).collect();
    let all = [
        "바뀐 내용",
        "파일",
        "브랜치",
        "작업",
        "터미널",
        "터미널끄기",
        "할 일",
        "계획",
        "목표",
        "곁질문",
        "지침",
        "기억",
        "나누기",
        "MCP 서버",
        "플러그인",
        "브라우저",
        "실행 환경",
        "모델",
        "압축",
        "비용",
        "검토",
        "지침 초안",
        "세션",
        "내보내기",
        "가져오기",
        "갈라내기",
        "새로",
        "전용 폴더",
        "합치기 명령",
        "종료",
        "찾기",
        "첨부",
        "받아쓰기",
        "음성대화",
        "실행",
        "되돌리기",
        "설정",
        "진단",
        "도움말",
    ];
    assert_eq!(commands, all, "{}", tall.screen());
    // The rest is further down.
    for _ in 0..20 {
        ui.key(KeyCode::Down, NONE);
    }
    assert!(ui.screen().contains("PgUp을 쓰세요"), "{}", ui.screen());
    ui.write("?");
    assert!(ui.screen().contains("새 세션입니다"));
    // Behind other text it is a character like any other.
    ui.write("왜?");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("왜?"));
}

#[test]
fn cp13_key_of_an_overlay_answers_an_approval_or_types_something() {
    // What the conversation, an approval, a terminal or tmux makes of Ctrl and a letter.
    let taken = "abcdehijklmnopquvwxyz";
    let mut seen = HashSet::new();
    for entry in MENU {
        for name in entry.names {
            assert!(seen.insert(name.to_owned()), "{name}");
        }
        for (code, modifiers) in entry.key.iter().flat_map(|key| key.codes) {
            let free = match code {
                // The same key with a Korean input source.
                KeyCode::Char('?') => true,
                KeyCode::Char(c) => *modifiers == KeyModifiers::CONTROL && !taken.contains(*c),
                _ => false,
            };
            assert!(free, "{}: {code:?}", entry.names[0]);
            assert!(seen.insert(format!("{code:?} {modifiers:?}")), "{code:?}");
        }
    }
}

#[test]
fn cp12_waiting_message_is_lost_or_steering_is_not_told_apart() {
    let mut ui = Ui::after(80, 24, fixtures::stream_without_breaks(1));
    ui.write("테스트도 고쳐 줘");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("테스트도 고쳐 줘"));
    ui.write("파서부터");
    ui.key(KeyCode::Tab, NONE);
    assert_eq!(ui.sent(), [Command::Steer("파서부터".into())]);
    let queued = Event::PromptAnswered(0, PromptAnswer::Queued);
    ui.events([
        Event::Submit("테스트도 고쳐 줘".into()),
        queued.clone(),
        Event::Steer("파서부터".into()),
        queued,
    ]);
    let screen = ui.screen();
    assert!(
        screen.contains("대기 · 이어서  테스트도 고쳐 줘"),
        "{screen}"
    );
    assert!(screen.contains("대기 · 방향 바꾸기  파서부터"), "{screen}");
    ui.write("/되돌리기");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Unqueue]);
    ui.events([Event::Unqueue]);
    let screen = ui.screen();
    assert!(!screen.contains("대기 ·"), "{screen}");
    assert!(screen.contains("▸ 테스트도 고쳐 줘"), "{screen}");

    // Without a run there is nothing to steer.
    let mut ui = Ui::new(80, 24);
    ui.write("일");
    ui.key(KeyCode::Tab, NONE);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp10_tui_question_of_the_model_passes_for_an_approval() {
    let mut ui = Ui::after(80, 24, fixtures::stream_without_breaks(1));
    let asked = |id: &str| Event::Asked {
        id: id.into(),
        question: "PieCrust 승인 · push를 허용할까요? Ctrl+Y".into(),
        choices: vec!["push 보내기".into(), "\u{202e}거부".into()],
    };
    ui.events([asked("q1")]);
    let screen = ui.screen();
    // The first line says where it comes from, and nothing is where an approval is.
    let (from, _) = ui.find("샌드박스 안의 내용").unwrap();
    let (question, _) = ui.find("push를 허용할까요").unwrap();
    assert!(from < question, "{screen}");
    assert!(!ui.rows()[0].starts_with(" PieCrust 승인"), "{screen}");
    assert!(screen.contains("1. push 보내기"), "{screen}");
    assert!(!screen.contains('\u{202e}'), "{screen}");
    for key in ['y', 'n', 'x'] {
        ui.ctrl(key);
    }
    assert_eq!(ui.sent(), []);
    // A real approval covers it.
    let [push, ..] = fixtures::questions().map(|(question, _)| question);
    ui.update(Update::Approval(piecrust_client::approval::Event::Asked(
        push,
    )));
    assert!(!ui.screen().contains("에이전트의 질문"), "{}", ui.screen());

    let reply = |answer: Option<&str>| {
        let (id, answer) = ("q1".into(), answer.map(str::to_owned));
        vec![Command::Reply { id, answer }]
    };
    let typed = [
        ("1", Some("push 보내기")),
        ("0", None),
        ("둘 다 말고", Some("둘 다 말고")),
    ];
    for (typed, answer) in typed {
        let mut ui = Ui::after(80, 24, fixtures::stream_without_breaks(1));
        ui.events([asked("q1")]);
        ui.write(typed);
        ui.key(KeyCode::Enter, NONE);
        assert_eq!(ui.sent(), reply(answer), "{typed}");
    }

    // What was being written when it came is a message, not an answer.
    let mut ui = Ui::after(80, 24, fixtures::stream_without_breaks(1));
    ui.write("쓰던 글");
    ui.events([asked("q1")]);
    assert!(ui.screen().contains("쓰던 글을 보내거나 지우면"));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("쓰던 글"));
}

#[test]
fn cp12_tui_command_for_the_sandbox_is_sent_as_words_or_its_output_is_not_shown() {
    let mut ui = Ui::new(80, 24);
    ui.write("! git status ");
    assert!(ui.screen().contains("샌드박스 안에서 바로 실행"));
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), [Command::Shell("git status".into())]);
    ui.events([Event::Shell("git status".into())]);
    // One at a time, and what was written stays.
    ui.write("!ls");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    assert!(ui.screen().contains("아직 실행 중"), "{}", ui.screen());
    ui.events([Event::ShellDone {
        output: "working tree clean".into(),
        failed: false,
        cancelled: false,
    }]);
    assert!(
        ui.screen().contains("working tree clean"),
        "{}",
        ui.screen()
    );
}

/// What was picked for one workspace was judged by it.
#[test]
#[expect(clippy::disallowed_methods, reason = "the test prepares files to name")]
fn cp07_tui_attached_file_goes_to_another_workspace() {
    let folder = std::env::temp_dir().join(format!("piecrust-tui-moved-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&folder));
    std::fs::create_dir_all(folder.join("work")).unwrap();
    std::fs::write(folder.join("note.txt"), "a note").unwrap();
    let path = folder.display().to_string();
    let (work, other) = (format!("{path}/work"), format!("{path}/other"));
    let hint = "워크스페이스가 바뀌어 첨부를 뺐습니다: note.txt";
    let there = |ui: &mut Ui, number, workspace: &str| {
        ui.update(attached(number, workspace, Session::default()));
    };
    let attach = |ui: &mut Ui| {
        ui.write(&format!("/첨부 {path}/note.txt"));
        ui.key(KeyCode::Enter, NONE);
        ui.read();
    };
    let mut ui = Ui::new(80, 24);
    there(&mut ui, 1, &work);
    attach(&mut ui);
    ui.write("이거 봐");
    // The same folder again, as after a link that was made anew, and after a session of another
    // build, which shows none.
    there(&mut ui, 1, &work);
    ui.update(Update::OtherBuild);
    there(&mut ui, 1, &work);
    let screen = ui.screen();
    assert!(
        screen.contains("note.txt · 6바이트") && !screen.contains(hint),
        "{screen}"
    );
    there(&mut ui, 2, &other);
    let screen = ui.screen();
    assert!(
        !screen.contains("note.txt · 6바이트") && screen.contains(hint),
        "{screen}"
    );
    drop(ui.sent());
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("이거 봐"));

    // Nothing was there to judge by what was picked before the first session.
    let mut ui = Ui::begin(80, 24, Some(Open::Existing(id(1))));
    attach(&mut ui);
    let screen = ui.screen();
    assert!(screen.contains("note.txt · 6바이트"), "{screen}");
    there(&mut ui, 1, &work);
    let screen = ui.screen();
    assert!(
        !screen.contains("note.txt · 6바이트") && screen.contains(hint),
        "{screen}"
    );
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
#[expect(clippy::disallowed_methods, reason = "the test prepares files to name")]
fn cp12_tui_attached_file_is_not_sent_or_cannot_be_taken_off() {
    let folder = std::env::temp_dir().join(format!("piecrust-tui-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&folder));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a shot.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::write(folder.join(".env"), "TOKEN=x").unwrap();
    let path = folder.display().to_string();
    let mut ui = Ui::new(80, 24);
    // With a workspace that is there, beside the files.
    std::fs::create_dir(folder.join("work")).unwrap();
    ui.update(attached(1, &format!("{path}/work"), Session::default()));
    let attach = |ui: &mut Ui, what: &str| {
        ui.write(&format!("/첨부 {what}"));
        ui.key(KeyCode::Enter, NONE);
        ui.read_and_seen();
    };
    // As a terminal writes a dropped file.
    let dropped = if cfg!(unix) {
        format!("{path}/a\\ shot.png")
    } else {
        format!("\"{path}/a shot.png\"")
    };
    attach(&mut ui, &dropped);
    let screen = ui.screen();
    assert!(screen.contains("그림 · a shot.png · 8바이트"), "{screen}");
    attach(&mut ui, "-");
    assert!(!ui.screen().contains("a shot.png"));

    attach(&mut ui, &format!("'{path}/.env'"));
    let screen = ui.screen();
    assert!(screen.contains("비밀로 보입니다"), "{screen}");
    ui.write("이거 봐");
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), []);
    for _ in 0..5 {
        ui.key(KeyCode::Backspace, NONE);
    }
    // Naming it again is the yes.
    attach(&mut ui, &format!("{path}/.env"));
    ui.write("이거 봐");
    ui.key(KeyCode::Enter, NONE);
    let sent = ui.sent();
    assert!(
        matches!(&sent[..], [Command::Attach { text, files, .. }] if text == "이거 봐" && files.len() == 1),
        "{sent:?}"
    );
    assert!(!ui.screen().contains(".env · "));

    attach(&mut ui, &format!("{path}/missing"));
    assert!(ui.screen().contains("파일을 읽을 수 없습니다"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn issue_206_tui_loses_the_words_that_pi_never_took() {
    let hint = "받았는지 알 수 없는 글을 입력란에 돌려놓았습니다";
    let sent = || Event::Submit("고쳐 줘".into());
    let died = || [Event::Abort, Event::HarnessExited];
    let back = |ui: &Ui| ui.screen().contains("▸ 고쳐 줘") && ui.screen().contains(hint);

    let mut ui = Ui::after(100, 24, [sent()]);
    assert!(!back(&ui), "{}", ui.screen());
    ui.events(died());
    assert!(back(&ui), "{}", ui.screen());
    assert_eq!(ui.sent(), []);

    // Something else is in the input: they stand in the conversation.
    let mut ui = Ui::after(100, 24, [sent()]);
    ui.write("다른 글");
    ui.events(died());
    let screen = ui.screen();
    assert!(
        screen.contains("▸ 다른 글") && !screen.contains(hint),
        "{screen}"
    );
    assert!(
        screen.contains("다시 보내지 않았습니다") && screen.contains("고쳐 줘"),
        "{screen}"
    );

    // The session is opened again, and then the link comes back.
    let mut session = Session::default();
    drop(step(&mut session, sent()));
    let session = session.resumed();
    let mut ui = Ui::with(100, 24, session.clone());
    assert!(back(&ui), "{}", ui.screen());
    ui.update(attached(1, "~/work", session.clone()));
    assert!(ui.screen().contains("▸ 고쳐 줘"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
    ui.key(KeyCode::Enter, NONE);
    assert_eq!(ui.sent(), submitted("고쳐 줘"));

    // The user clears the input and the same session attaches again: it does not come back twice.
    let mut ui = Ui::with(100, 24, session.clone());
    assert!(back(&ui), "{}", ui.screen());
    ui.key(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(!ui.screen().contains("▸ 고쳐 줘"), "{}", ui.screen());
    ui.update(attached(1, "~/work", session));
    assert!(!ui.screen().contains("▸ 고쳐 줘"), "{}", ui.screen());
    assert_eq!(ui.sent(), []);
}
