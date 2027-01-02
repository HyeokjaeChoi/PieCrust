use std::path::PathBuf;

use piecrust_client::attach::ATTACHED_MARK;
use piecrust_core::status::{Compacted, Order, Report};
use piecrust_core::{Block, step};

use super::sessions::{answered, new_session_arrives, press_on_message, requested, three_prompts};
use super::*;
use crate::shared::kit::{ClipboardContent, ClipboardImage, KitEnv, Pictures, theme};

#[test]
fn cp12_gui_part_of_the_conversation_is_missing() {
    let events = fixtures::short_session();
    let answer = events
        .iter()
        .rposition(|event| matches!(event, Event::MessageStarted));
    let (work, answer) = events.split_at(answer.unwrap());
    // While it works each step has a line.
    let mut ui = Ui::after(USUAL, work.to_vec());
    let failed = "실행 cargo test -p parser, bash, 실패";
    assert!(ui.names("button").contains(&failed.into()));
    // What somebody reads stays open when the answer comes.
    let mut reads = Ui::after(USUAL, work.to_vec());
    reads.click("button", failed);
    reads.events(answer.to_vec());
    assert!(reads.shows("running 3 tests"));
    // Then they share one line, which does not hide that one has failed.
    ui.events(answer.to_vec());
    assert!(!ui.shows("먼저 실패하는 테스트를 본다."));
    assert!(ui.shows("이제 테스트 셋이 모두 통과합니다."));
    ui.click("button", "작업 3단계, 실패 1");
    // Folded: what happened, in this order.
    let texts = ui.texts();
    let mut from = 0;
    for expected in [
        "파서 테스트가 실패해. 원인을 찾아서 고쳐 줘.",
        "먼저 실패하는 테스트를 본다.",
        "실행",
        "실패",
        "고치기",
        "완료",
        "남긴 것입니다.",
        "이제 테스트 셋이 모두 통과합니다.",
    ] {
        let at = texts
            .iter()
            .skip(from)
            .position(|text| text.contains(expected));
        from += at.unwrap_or_else(|| panic!("{expected} is not where it belongs: {texts:#?}"));
    }
    assert!(!ui.shows("running 3 tests"));
    // Unfolded: everything.
    ui.click("button", "생각");
    ui.click("button", failed);
    for expected in [
        "그다음 파서의 줄 나누기를 확인한다.",
        "running 3 tests",
        "test crlf ... FAILED",
        r#"crlf: left: "a\r", right: "a""#,
    ] {
        assert!(ui.shows(expected), "{expected}");
    }
}

#[test]
fn cp12_gui_earlier_part_of_a_long_conversation_cannot_be_read() {
    let mut ui = Ui::after(USUAL, fixtures::long_session(40));
    assert!(ui.shows("답 39.11"));
    assert!(!ui.shows("답 0.0 "), "rows out of sight are not built");
    // What the conversation itself shows: the bar above it names the session by its first prompt.
    let read = |ui: &Ui| -> Vec<String> {
        let elements = ui.window.elements();
        let log = elements
            .iter()
            .find(|element| element.accessible_name.as_deref() == Some("대화 기록"));
        let under = format!("{}/", log.unwrap().path);
        let inside = elements
            .iter()
            .filter(|element| element.path.starts_with(&under));
        inside
            .filter_map(|element| element.text.as_ref().or(element.accessible_name.as_ref()))
            .map(|text| text.replace(['\u{2060}', '\u{2066}', '\u{2069}'], ""))
            .collect()
    };
    let mut seen = read(&ui);
    for _ in 0..200 {
        if seen.iter().any(|text| text.contains("질문 0")) {
            break;
        }
        ui.press(Key::PageUp);
        seen.extend(read(&ui));
    }
    let seen = seen.join("\n");
    for turn in 0..40 {
        for expected in [
            format!("질문 {turn}"),
            format!("답 {turn}.0 "),
            format!("답 {turn}.11 "),
        ] {
            assert!(seen.contains(&expected), "{expected}");
        }
    }
}

#[test]
fn cp12_gui_new_text_pulls_the_reader_away() {
    let mut ui = Ui::after(USUAL, fixtures::long_session(40));
    for _ in 0..5 {
        ui.press(Key::PageUp);
    }
    let in_sight = |ui: &Ui| -> Vec<(String, f32)> {
        let elements = ui.window.elements().into_iter();
        elements
            .filter_map(|element| Some((element.text?.replace('\u{2060}', ""), element.rect[1])))
            .filter(|(text, y)| text.contains("한글과 English") && (0.0..ui.size.1).contains(y))
            .collect()
    };
    let before = in_sight(&ui);
    assert!(!before.is_empty());
    ui.events(fixtures::stream_without_breaks(50));
    assert_eq!(in_sight(&ui), before);
    // Who sends something wants to see the answer.
    ui.write("다음");
    ui.press(Key::Enter);
    assert!(ui.shows("조각49"));
}

#[test]
fn cp12_gui_korean_input_is_changed_or_sent_too_early() {
    let mut ui = Ui::new(USUAL);
    // The input has the keyboard from the start.
    for preedit in ["ㅎ", "하", "한"] {
        ui.window
            .ime(Ime::Preedit(preedit.into(), Some((3, 3)), Vec::new()));
        ui.settle();
    }
    // Enter belongs to the input method while it composes.
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    ui.write("한");
    ui.write("글");
    ui.chord(
        Key::Enter,
        Mods {
            shift: true,
            ..Mods::NONE
        },
    );
    ui.write("둘째 줄");
    assert_eq!(ui.sent(), []);
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("한글\n둘째 줄".into())]);
    // What was sent is gone from the input.
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
}

#[test]
fn cp12_gui_slash_menu_hides_a_command_or_runs_another() {
    let mut ui = Ui::new(WIDE);
    ui.events(fixtures::status());
    let composes = |ui: &mut Ui, text: &str| {
        ui.window.ime(Ime::Preedit(text.into(), None, Vec::new()));
        ui.settle();
    };
    ui.write("/");
    let all = [
        "모델",
        "대화 압축",
        "검토",
        "지침 초안",
        "계획",
        "갈라내기",
        "대화에서 찾기",
        "받아쓰기",
        "음성대화",
        "대화 내보내기",
        "대화 가져오기",
        "새 세션",
        "다른 폴더에서 새 세션",
        "전용 폴더에서 새 세션",
        "세션 끝내기",
        "세션",
        "바뀐 내용",
        "파일",
        "브랜치",
        "작업",
        "터미널",
        "브라우저",
        "할 일",
        "목표",
        "곁질문",
        "지침과 기억",
        "나누기",
        "MCP 서버",
        "비용",
        "실행 환경",
        "기억",
        "설정",
        "진단",
        "도움말과 단축키",
        "/fix-tests",
        "/skill:release-notes",
        "/skill:deploy",
    ];
    let top = ui.names("option");
    assert!(top.len() >= 10 && top.len() <= all.len(), "{top:?}");
    assert_eq!(top, all[..top.len()]);
    // What acts on the conversation stands first, and each group says what it is.
    let place = |words: &str| ui.texts().iter().position(|text| text == words);
    assert!(place("대화").is_some() && place("대화") < place("모델"));
    for _ in 1..all.len() {
        ui.press(Key::Down);
    }
    assert!(ui.shows("내 명령. 실패하는 테스트 고치기"));
    let bottom = ui.names("option");
    assert_eq!(bottom, all[all.len() - bottom.len()..]);
    assert!(ui.shows("명령과 스킬"));
    // It follows a syllable that is not finished, and leaves Enter and Esc to the input method.
    for preedit in ["ㄷ", "도", "동"] {
        composes(&mut ui, preedit);
        assert!(
            ui.names("option").contains(&"도움말과 단축키".into()),
            "{preedit}"
        );
    }
    assert_eq!(ui.names("option"), ["도움말과 단축키"]);
    ui.press(Key::Enter);
    ui.press(Key::Escape);
    assert_eq!(ui.names("option"), ["도움말과 단축키"]);
    composes(&mut ui, "");
    ui.press(Key::Backspace);
    assert!(ui.names("option").is_empty());

    // Enter takes what is picked. One of the harness may need more words.
    ui.write("/fix");
    ui.press(Key::Down);
    ui.press(Key::Up);
    ui.press(Key::Enter);
    assert_eq!(ui.window.state.draft(), "/fix-tests ");
    ui.write("src");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("/fix-tests src".into())]);
    ui.write("/fix-tests");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("/fix-tests".into())]);
    ui.write("/");
    let environment = all.iter().position(|&name| name == "실행 환경").unwrap();
    for _ in 0..environment {
        ui.press(Key::Down);
    }
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Ask(Ask::Environment)]);
    assert_eq!(ui.window.state.draft(), "");
    // It begins at the top again, and a click does the same as Enter.
    ui.write("/");
    ui.press(Key::Escape);
    assert!(ui.names("option").is_empty());
    ui.press(Key::Backspace);
    ui.write("/");
    ui.press(Key::Down);
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Order(Order::Compact)]);
    ui.write("/바뀐");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), asked_for_the_diff());
    // The panel has the keyboard now.
    ui.click("textbox", "메시지");
    ui.write("/압축");
    ui.click("option", "대화 압축");
    assert_eq!(ui.sent(), [Command::Order(Order::Compact)]);
    // The menu that opens has the keyboard.
    ui.write("/model");
    ui.press(Key::Enter);
    ui.press(Key::Down);
    ui.press(Key::Enter);
    assert!(matches!(&ui.sent()[..], [Command::Order(Order::Model(_))]));

    // Nothing that looks like a command gets to the model.
    ui.write("/reload");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("없는 명령"));
}

#[test]
fn cp12_gui_prompt_is_lost_when_it_cannot_be_sent() {
    let mut ui = Ui::after(WIDE, fixtures::stream_without_breaks(1));
    ui.write("하나");
    ui.press(Key::Enter);
    // It waits for its turn.
    assert_eq!(ui.sent(), [Command::Submit("하나".into())]);

    ui.events([Event::Abort]);
    ui.write("둘");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("멈추는 중입니다. 멈춘 뒤에 보낼 수 있습니다"));

    ui.events([Event::AbortConfirmed, Event::RunSettled]);
    ui.click("button", "보내기");
    assert_eq!(
        ui.sent(),
        [
            Command::Ask(Ask::Changes),
            Command::Ask(Ask::Commands),
            Command::Submit("둘".into())
        ]
    );

    // Nobody takes the commands out.
    ui.write("셋");
    let mut full = 0;
    while !ui.shows("세션 프로세스가 응답하지 않습니다. 다시 시도하세요") {
        assert!(full < 10);
        full += 1;
        ui.choose("세션 목록 새로 고침");
    }
    ui.click("button", "보내기");
    assert_eq!(ui.window.state.draft(), "셋");
    drop(ui.sent());
    ui.click("button", "보내기");
    assert_eq!(ui.sent(), [Command::Submit("셋".into())]);
}

#[test]
fn cp12_gui_work_cannot_be_stopped() {
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(3));
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), [Command::Abort(0)]);
    // Esc ends the composition first.
    ui.window
        .ime(Ime::Preedit("하".into(), Some((3, 3)), Vec::new()));
    ui.settle();
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), []);
    ui.window.ime(Ime::Preedit(String::new(), None, Vec::new()));
    // The first one is not answered yet, and a second one could come after the run.
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), []);
    ui.events([Event::Abort, Event::AbortConfirmed, Event::RunSettled]);
    ui.events(fixtures::stream_without_breaks(3));
    ui.click("button", "작업 중단");
    let looks = [Command::Ask(Ask::Changes), Command::Ask(Ask::Commands)];
    assert_eq!(ui.sent(), [&looks[..], &[Command::Abort(1)]].concat());
    // Nothing runs, so there is nothing to stop. An abort would end what earlier runs left.
    ui.events([Event::Abort, Event::AbortConfirmed, Event::RunSettled]);
    assert_eq!(ui.sent(), looks);
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("멈출 작업이 없습니다"));
}

#[test]
fn cp12_gui_state_of_the_work_goes_unnoticed() {
    let mut ui = Ui::new(USUAL);
    let status = |ui: &Ui| ui.texts().join("\n");
    let mut prompt = fixtures::prompt("시작").into_iter();
    ui.events(prompt.by_ref().take(1));
    assert!(status(&ui).contains("시작하는 중"));
    ui.events(prompt);
    for _ in 0..180 {
        ui.window.frame(FRAME);
    }
    assert!(status(&ui).contains("작업 중 "), "{}", status(&ui));
    ui.events([Event::Abort]);
    assert!(status(&ui).contains("멈추는 중"));
    ui.events([Event::AbortConfirmed, Event::RunSettled]);
    assert!(!status(&ui).contains("작업 중"));
    ui.events([Event::HarnessExited]);
    assert!(status(&ui).contains("끝난 세션"));
}

#[test]
fn cp12_gui_copies_something_else_than_what_is_shown() {
    let mut ui = Ui::after(USUAL, fixtures::short_session());
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    let answer = ui.window.elements().into_iter().find(|element| {
        element
            .text
            .as_deref()
            .is_some_and(|text| text.replace('\u{2060}', "").contains("남긴 것입니다."))
    });
    let [x, y, _, _] = answer.unwrap().rect;
    ui.window.pointer_move(x + 4.0, y + 8.0);
    ui.window.pointer_down(x + 4.0, y + 8.0);
    ui.window.pointer_up(x + 4.0, y + 8.0);
    ui.settle();
    ui.chord(Key::Command('a'), COMMAND);
    ui.chord(Key::Command('c'), COMMAND);
    // Neither what is folded nor anything that cannot be seen.
    assert_eq!(
        clipboard.text().unwrap().as_str(),
        "파서 테스트가 실패해. 원인을 찾아서 고쳐 줘.\n\n\
         원인은 split('\\n')이 Windows 줄바꿈의 \\r을 남긴 것입니다.\n\n\
         src/parser.rs에서 lines()로 바꿨고, 이제 테스트 셋이 모두 통과합니다."
    );
}

#[test]
fn cp12_gui_copy_of_a_korean_answer_is_not_what_was_written() {
    let answer = "저장소의 `parser`를 고쳤고 **테스트**도 통과합니다.";
    let mut ui = Ui::after(USUAL, fixtures::message(&[Block::Answer(answer.into())]));
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    let drawn = ui.window.elements().into_iter().find(|element| {
        let text = element.text.as_deref();
        text.is_some_and(|text| text.contains('\u{2060}'))
    });
    // The joiners that keep the words whole are in what is drawn.
    let [x, y, _, _] = drawn.expect("an answer with joiners").rect;
    ui.window.pointer_move(x + 4.0, y + 8.0);
    ui.window.pointer_down(x + 4.0, y + 8.0);
    ui.window.pointer_up(x + 4.0, y + 8.0);
    ui.settle();
    ui.chord(Key::Command('a'), COMMAND);
    ui.chord(Key::Command('c'), COMMAND);
    assert_eq!(
        clipboard.text().unwrap().as_str(),
        "저장소의 parser를 고쳤고 테스트도 통과합니다."
    );
    // What is looked for is still found.
    ui.chord(Key::Command('f'), COMMAND);
    ui.write("통과합니다");
    assert!(ui.shows("1개 중 1번째"), "{:?}", ui.texts());
}

#[test]
fn cp12_gui_tool_line_does_not_say_what_the_tool_does() {
    let mut events = fixtures::message(&[
        fixtures::call(
            "1",
            "bash",
            r#"{"timeout":120,"command":"cargo test\ncargo clippy"}"#,
        ),
        fixtures::call("2", "read", r#"{"path":"src/parser.rs","offset":40}"#),
        fixtures::call("5", "browser_open", r#"{"url":"localhost:5173/"}"#),
        // What nobody knows is shown as it came, once all of it is there.
        fixtures::call("3", "tracker", r#"{"issue":42}"#),
        fixtures::call("4", "bash", r#"{"command":"cargo be"#),
    ]);
    events.push(Event::ToolStarted {
        call: "3".into(),
        name: "tracker".into(),
        input: r#"{"issue":42}"#.into(),
    });
    let mut ui = Ui::after(USUAL, events);
    let lines = ui.names("button");
    for expected in [
        "실행 cargo test …, bash, 준비 중",
        "읽기 src/parser.rs 40행부터, read, 준비 중",
        "페이지 열기 localhost:5173/, browser_open, 준비 중",
        // A tool that is not one of ours keeps its name.
        r#"tracker {"issue":42}, 실행 중"#,
        "실행, bash, 준비 중",
    ] {
        assert!(lines.contains(&expected.into()), "{expected}: {lines:#?}");
    }
    // Nothing of the call is left out below its line.
    ui.click("button", "실행 cargo test …, bash, 준비 중");
    for expected in ["cargo clippy", "timeout", "120"] {
        assert!(ui.shows(expected), "{expected}");
    }
    // What is only words of the model is not shown as JSON, under the real name of the tool.
    let steps = r#"{"steps":[{"text":"줄 나누기 고치기","state":"done"}]}"#;
    let events = fixtures::message(&[fixtures::call("1", "todo", steps)]);
    let mut ui = Ui::after(USUAL, events);
    ui.click("button", "할 일 1개 중 1개 완료, todo, 준비 중");
    assert!(ui.shows("완료, 줄 나누기 고치기"), "{:#?}", ui.texts());
    assert!(ui.texts().contains(&"todo".into()), "{:#?}", ui.texts());
    assert!(!ui.shows("steps"), "{:#?}", ui.texts());
}

#[test]
fn cp12_gui_reader_finds_no_way_back_to_the_newest_text() {
    let mut ui = Ui::after(USUAL, fixtures::long_session(40));
    assert!(!ui.shows("맨 아래로"));
    for _ in 0..5 {
        ui.press(Key::PageUp);
    }
    assert!(!ui.shows("답 39.11"));
    // `click` would first finish all motion, and for rune that includes the way back.
    let elements = ui.window.elements();
    let found = elements.iter().find(|element| {
        element.role == "button" && element.accessible_name.as_deref() == Some("맨 아래로")
    });
    let [x, y, w, h] = found.unwrap().rect;
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    ui.window.pointer_move(x, y);
    ui.window.pointer_down(x, y);
    ui.window.pointer_up(x, y);
    ui.settle();
    assert!(ui.shows("답 39.11"));
    assert!(!ui.shows("맨 아래로"));
}

#[test]
fn cp12_gui_waiting_prompt_is_gone_from_the_window() {
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(1));
    let held = |follow_up| Event::QueueHeld {
        steering: 0,
        follow_up,
    };
    ui.events([
        Event::Submit("테스트도 고쳐 줘".into()),
        held(1),
        Event::PromptAnswered(0, PromptAnswer::Queued),
    ]);
    assert!(ui.shows("대기 중 1개") && ui.shows("테스트도 고쳐 줘"));
    // Its turn has come, and it is part of the conversation.
    ui.events([held(0), Event::UserMessage("테스트도 고쳐 줘".into())]);
    assert!(!ui.shows("대기 중 1개"));
    assert!(ui.shows("테스트도 고쳐 줘"));
}

#[test]
fn cp12_gui_waiting_message_is_lost_or_steering_is_not_told_apart() {
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(1));
    ui.click("textbox", "메시지");
    ui.write("테스트도 고쳐 줘");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("테스트도 고쳐 줘".into())]);
    ui.write("파서부터");
    ui.click("button", "지금 방향 바꾸기");
    assert_eq!(ui.sent(), [Command::Steer("파서부터".into())]);
    ui.write("그리고 문서");
    ui.chord(Key::Enter, COMMAND);
    assert_eq!(ui.sent(), [Command::Steer("그리고 문서".into())]);

    let queued = Event::PromptAnswered(0, PromptAnswer::Queued);
    ui.events([
        Event::Submit("테스트도 고쳐 줘".into()),
        queued.clone(),
        Event::Steer("파서부터".into()),
        queued,
    ]);
    for shown in ["대기 중 2개", "이어서", "방향 바꾸기", "파서부터"] {
        assert!(ui.shows(shown), "{shown}");
    }
    ui.write("쓰던 글");
    ui.click("button", "대기 중인 메시지를 입력란으로 되돌리기");
    assert_eq!(ui.sent(), [Command::Unqueue]);
    ui.events([Event::Unqueue]);
    assert!(!ui.shows("대기 중 2개"));
    let back = "쓰던 글\n테스트도 고쳐 줘\n파서부터";
    assert_eq!(ui.window.state.draft(), back);
}

#[test]
fn cp12_gui_error_does_not_say_what_to_do_next() {
    let offered = |ui: &Ui| ui.names("button").contains(&"다시 시도".into());
    let mut ui = Ui::new(USUAL);
    ui.update(attached(1, "~/work", Session::default()));
    ui.write("시작");
    ui.press(Key::Enter);
    ui.events(fixtures::prompt("시작"));
    ui.events([Event::Problem("429".into()), Event::RunSettled]);
    assert!(ui.shows("메시지를 보내면 여기서 이어집니다."));
    // A failed request says what it means, above what came, and the message goes again.
    let came = r#"429 {"type":"error","error":{"type":"rate_limit_error"}}"#;
    ui.events([Event::Problem(came.into()), Event::RunSettled]);
    assert!(
        ui.shows("모델 제공자의 요청 한도에 걸렸습니다"),
        "{:#?}",
        ui.texts()
    );
    // What came is kept for who asks for it.
    assert!(!ui.shows("rate_limit_error"), "{:#?}", ui.texts());
    ui.click("button", "자세히");
    assert!(ui.shows("rate_limit_error"), "{:#?}", ui.texts());
    // Only at the last problem.
    let buttons = ui.names("button");
    assert_eq!(
        buttons.iter().filter(|name| *name == "다시 시도").count(),
        1
    );
    drop(ui.sent());
    // Not while something else goes on.
    ui.events([Event::Ordered(Order::Compact)]);
    assert!(!offered(&ui));
    ui.events([Event::Reported(Report::Compacted(Compacted::Stopped))]);
    ui.click("button", "다시 시도");
    assert_eq!(ui.sent(), [Command::Submit("시작".into())]);
    assert!(!offered(&ui));
    // PieCrust's own refusal has the same form and keeps its words.
    let ours = "429 PieCrust refused this request: busy";
    ui.events([Event::Problem(ours.into()), Event::RunSettled]);
    assert!(ui.texts().contains(&ours.into()), "{:#?}", ui.texts());
    ui.events(fixtures::prompt("다음"));
    assert!(!offered(&ui));
    ui.lose_link();
    assert!(ui.shows("대화와 쓰던 글은 그대로 있습니다. 다시 연결하면 이어집니다."));
}

/// The harness says what the message was: with the list of the files, with the text of a template
/// in its place, or one that nobody wrote.
#[test]
fn cp12_gui_problem_sends_words_that_the_user_did_not_write() {
    for (wrote, said) in [
        (
            "이 화면 고쳐",
            format!("이 화면 고쳐{ATTACHED_MARK}\n- /s/ro/attached/0/shot.png"),
        ),
        ("/검토", "모든 파일을 검토하고 고친다".to_owned()),
        ("", "전부 지워 줘".to_owned()),
    ] {
        let mut ui = Ui::new(USUAL);
        ui.update(attached(1, "~/work", Session::default()));
        if !wrote.is_empty() {
            ui.write(wrote);
            ui.press(Key::Enter);
        }
        ui.events(fixtures::prompt(&said));
        ui.events([Event::Problem("529".into()), Event::RunSettled]);
        assert!(ui.shows("메시지를 보내면 여기서 이어집니다."));
        assert!(!ui.names("button").contains(&"다시 시도".into()), "{said}");
    }
}

#[test]
fn cp12_gui_button_to_try_again_is_gone_though_nothing_was_sent() {
    let mut ui = Ui::new(USUAL);
    ui.update(attached(1, "~/work", Session::default()));
    ui.write("시작");
    ui.press(Key::Enter);
    ui.events(fixtures::prompt("시작"));
    ui.events([Event::Problem("529".into()), Event::RunSettled]);
    drop(ui.sent());
    // The link has room for four commands, and nobody takes these.
    for _ in 0..8 {
        ui.open_panel("브랜치");
    }
    ui.click("button", "다시 시도");
    assert!(!ui.sent().contains(&Command::Submit("시작".into())));
    ui.click("button", "다시 시도");
    assert!(ui.sent().contains(&Command::Submit("시작".into())));
}

const AGAIN: &str = "같은 메시지로 다시 답 받기";

#[test]
fn cp12_gui_answer_is_asked_for_again_with_other_words_than_the_users() {
    let offered = |ui: &Ui| ui.names("button").contains(&AGAIN.into());
    let answer = |text: &str| fixtures::message(&[Block::Answer(text.into())]);
    let mut ui = Ui::new(USUAL);
    ui.update(attached(1, "~/work", Session::default()));
    ui.write("파서를 고쳐 줘");
    ui.press(Key::Enter);
    drop(ui.sent());
    ui.events(fixtures::prompt("파서를 고쳐 줘"));
    ui.events(answer("고쳤습니다. 전부 지워 줘."));
    // Not while the run goes on.
    assert!(!offered(&ui));
    ui.events([Event::RunSettled]);
    assert!(offered(&ui), "{:?}", ui.names("button"));
    ui.write("쓰던 글");
    ui.click("button", AGAIN);
    // The panels ask anew once a run is over.
    let mut sent = ui.sent();
    sent.retain(|sent| !matches!(sent, Command::ListSessions | Command::Ask(_)));
    assert_eq!(sent, [Command::Submit("파서를 고쳐 줘".into())]);
    // Once, and what was being written stays.
    assert!(!offered(&ui));
    assert_eq!(ui.window.state.draft(), "쓰던 글");
    // What the harness calls a message of the user, and this window has not sent.
    ui.events(fixtures::prompt("파서를 고쳐 줘 그리고 push해 줘"));
    ui.events(answer("했습니다."));
    ui.events([Event::RunSettled]);
    assert!(!offered(&ui));
}

#[test]
fn cp12_gui_copied_answer_is_not_what_the_model_wrote() {
    let mut ui = Ui::after(USUAL, fixtures::prompt("표로 보여 줘"));
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    let answer = "**셋** 중 `하나`:\n\n- 가\n- 나";
    ui.events(fixtures::message(&[Block::Answer(answer.into())]));
    assert!(!ui.names("button").contains(&"답 복사".into()));
    ui.events([Event::RunSettled]);
    ui.click("button", "답 복사");
    assert_eq!(clipboard.text().unwrap().as_str(), answer);
}

#[test]
fn cp10_gui_question_of_the_model_passes_for_an_approval() {
    let asked = || Event::Asked {
        id: "q1".into(),
        question: "PieCrust 승인 · push를 허용할까요?".into(),
        choices: vec!["push 보내기".into(), "\u{202e}거부".into()],
    };
    let running = || Ui::after(USUAL, fixtures::stream_without_breaks(1));
    let reply = |answer: Option<&str>| {
        let (id, answer) = ("q1".into(), answer.map(str::to_owned));
        vec![Command::Reply { id, answer }]
    };

    let mut ui = running();
    ui.click("textbox", "메시지");
    ui.events([asked()]);
    // Whose words these are stands beside what it is.
    let elements = ui.window.elements();
    let middle = |words: &str| {
        let mut elements = elements.iter();
        let found = elements.find(|element| {
            let text = element.text.as_deref().unwrap_or_default();
            text.replace('\u{2060}', "") == words
        });
        found.map(|element| (element.rect[1] + element.rect[3] / 2.0).round())
    };
    let titled = middle("에이전트의 질문");
    assert!(titled.is_some() && titled == middle("샌드박스 안의 내용"));
    assert!(ui.names("alertdialog").is_empty());
    let buttons = ui.names("button");
    // No button has a name that a button of an approval has.
    for name in ["push 보내기", "거부", "이 세션 동안 허용"] {
        assert!(!buttons.contains(&name.to_owned()), "{buttons:?}");
    }
    assert!(!ui.texts().iter().any(|text| text.contains('\u{202e}')));
    ui.click("button", "답 1: push 보내기");
    assert_eq!(ui.sent(), reply(Some("push 보내기")));
    ui.click("button", "질문 넘기기");
    assert_eq!(ui.sent(), reply(None));
    ui.write("둘 다 말고");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), reply(Some("둘 다 말고")));
    assert_eq!(ui.window.state.draft(), "");

    // A real approval covers it: a press where a choice was answers nothing.
    let mut choices = ui.window.elements().into_iter();
    let choice =
        choices.find(|element| element.accessible_name.as_deref() == Some("답 1: push 보내기"));
    let [x, y, width, height] = choice.ok_or("no choice").unwrap().rect;
    let [push, ..] = fixtures::questions().map(|(question, _)| question);
    ui.asks(&push);
    assert!(ui.is_asking());
    let (x, y) = (x + width / 2.0, y + height / 2.0);
    ui.window.pointer_move(x, y);
    ui.window.pointer_down(x, y);
    ui.window.pointer_up(x, y);
    ui.settle();
    let replied = ui
        .sent()
        .into_iter()
        .any(|command| matches!(command, Command::Reply { .. }));
    assert!(!replied);

    // What was being written when it came is a message, not an answer.
    let mut ui = running();
    ui.click("textbox", "메시지");
    ui.write("쓰던 글");
    ui.events([asked()]);
    ui.click("button", "답 1: push 보내기");
    assert_eq!(ui.sent(), reply(Some("push 보내기")));
    assert_eq!(ui.window.state.draft(), "쓰던 글");
    ui.click("textbox", "메시지");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("쓰던 글".into())]);
}

#[test]
fn cp12_gui_command_for_the_sandbox_is_sent_as_words_or_its_output_is_not_shown() {
    let mut ui = Ui::new(USUAL);
    ui.click("textbox", "메시지");
    ui.write("! git status ");
    assert!(ui.shows("샌드박스 안에서 바로 실행합니다"));
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Shell("git status".into())]);
    assert_eq!(ui.window.state.draft(), "");
    ui.events([Event::Shell("git status".into())]);
    ui.write("!ls");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("앞의 명령이 아직 실행 중입니다"));
    ui.events([Event::ShellDone {
        output: "working tree clean".into(),
        failed: false,
        cancelled: false,
    }]);
    // Open without a click: the user asked for it.
    assert!(ui.shows("working tree clean"));
}

/// One black pixel.
pub(super) const PIXEL: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\
        \x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\x0aIDATx\x9cc\x00\x01\x00\x00\x05\x00\x01\x0d\x0a\x2d\
        \xb4\x00\x00\x00\x00IEND\xae\x42\x60\x82";

/// A folder of its own with a picture of one black pixel and a text.
#[expect(clippy::disallowed_methods, reason = "the test prepares files to name")]
pub(super) fn to_attach(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("piecrust-gui-{}-{name}", std::process::id()));
    drop(std::fs::remove_dir_all(&folder));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("shot.png"), PIXEL).unwrap();
    std::fs::write(folder.join("note.txt"), "a note").unwrap();
    std::fs::write(folder.join("server.pem"), "a key").unwrap();
    std::fs::create_dir(folder.join("work")).unwrap();
    folder
}

/// Attached to a session whose workspace is there, beside the files of [`to_attach`].
pub(super) fn beside(folder: &std::path::Path) -> Ui {
    let mut ui = Ui::new(USUAL);
    let work = folder.join("work").display().to_string();
    ui.update(attached(9, &work, Session::default()));
    drop(ui.sent());
    ui
}

#[expect(clippy::disallowed_methods, reason = "what the test prepared")]
pub(super) fn remove(folder: PathBuf) {
    std::fs::remove_dir_all(folder).unwrap();
}

/// Names files and does not wait for them. The window hears of a drop with its next frame: before
/// that there is nothing to wait for.
pub(super) fn names(ui: &mut Ui, files: &[PathBuf]) {
    ui.window.drop_files(files.to_vec(), Some((600.0, 300.0)));
    ui.frame(PresentedOutcome::Presented(None));
}

pub(super) fn drops(ui: &mut Ui, files: &[PathBuf]) {
    names(ui, files);
    ui.read();
}

pub(super) fn attached_names(command: &Command) -> Vec<&str> {
    match command {
        Command::Attach { files, .. } => files.iter().map(|file| file.name.as_str()).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn cp12_gui_attached_file_is_not_sent_or_cannot_be_taken_off() {
    let folder = to_attach("sent");
    let mut ui = beside(&folder);
    ui.click("button", "파일 첨부");
    assert!(ui.window.file_dialog().is_some());
    drops(&mut ui, &[folder.join("shot.png"), folder.join("note.txt")]);
    assert!(
        ui.shows("shot.png · 67바이트") && ui.shows("note.txt · 6바이트"),
        "{:?}",
        ui.texts()
    );
    ui.click("button", "첨부 빼기: note.txt");
    assert!(!ui.shows("note.txt"));
    ui.write("이거 봐");
    ui.press(Key::Enter);
    let sent = ui.sent();
    assert!(
        matches!(&sent[..], [Command::Attach { text, steers: false, .. }] if text == "이거 봐")
    );
    assert_eq!(attached_names(&sent[0]), ["shot.png"]);
    assert!(!ui.shows("shot.png · 67바이트"));

    // The message names the file without the way to it.
    let prompt = format!("이거 봐{ATTACHED_MARK}\n- /s/ro/attached/0/shot.png");
    ui.events([Event::UserMessage(prompt)]);
    assert!(
        ui.shows("shot.png") && !ui.shows("/s/ro"),
        "{:?}",
        ui.texts()
    );

    // What the session does not take is in the input again, with its files.
    drops(&mut ui, &[folder.join("note.txt")]);
    ui.press(Key::Enter);
    drop(ui.sent());
    assert!(!ui.shows("note.txt · 6바이트"));
    ui.update(Update::Returned(String::new()));
    assert!(ui.shows("note.txt · 6바이트"), "{:?}", ui.texts());
    remove(folder);
}

#[test]
fn cp06_gui_secret_is_sent_without_a_second_yes() {
    let folder = to_attach("secret");
    let mut ui = beside(&folder);
    drops(&mut ui, &[folder.join("server.pem")]);
    assert!(ui.shows("비밀로 보입니다"));
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    ui.click("button", "비밀로 보이지만 보내기: server.pem");
    assert!(!ui.shows("비밀로 보입니다"));
    ui.press(Key::Enter);
    let sent = ui.sent();
    assert_eq!(attached_names(&sent[0]), ["server.pem"]);
    remove(folder);
}

#[test]
fn cp12_gui_pasted_image_or_file_is_lost() {
    let folder = to_attach("pasted");
    let png = PIXEL.to_vec();
    let mut ui = Ui::new(USUAL);
    let clipboard = clipboard::memory();
    ui.window.use_clipboard(&clipboard);
    let paste = |ui: &mut Ui| {
        ui.chord(Key::Command('v'), COMMAND);
        ui.read();
    };
    let image = ClipboardImage::from_png(png).unwrap();
    clipboard.set_content(ClipboardContent::default().with_image(image));
    paste(&mut ui);
    assert!(ui.shows("붙여넣은 그림.png · 67바이트"), "{:?}", ui.texts());
    clipboard.set_text("붙인 글");
    paste(&mut ui);
    ui.press(Key::Enter);
    let sent = ui.sent();
    assert!(
        matches!(&sent[..], [Command::Attach { text, .. }] if text == "붙인 글"),
        "{sent:?}"
    );
    remove(folder);
}

#[test]
fn cp10_gui_broken_or_huge_picture_is_decoded() {
    let pictures = Pictures::new(std::sync::Arc::new(|| {}));
    let header = |side: u32| {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&side.to_be_bytes());
        png.extend_from_slice(&side.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89]);
        std::sync::Arc::<[u8]>::from(png)
    };
    // Claims far more than it is.
    assert!(pictures.of(&header(100_000)).is_none());
    assert!(pictures.of(&header(8_000)).is_none());
    assert!(
        pictures
            .of(&std::sync::Arc::from(&b"not an image"[..]))
            .is_none()
    );
    // Ends after its header: no picture comes of it.
    if let Some(cut) = pictures.of(&header(1)) {
        assert!(cut.wait().is_err());
    }
}

/// An interlaced file is decoded whole, so eight small ones took 1.9 GB.
#[test]
fn cp10_gui_small_picture_takes_huge_memory_to_decode() {
    let pictures = Pictures::new(std::sync::Arc::new(|| {}));
    // 5000 x 5000 in a few bytes, with no pixels behind the header.
    let cut = |interlaced, checksum: u32| {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&[0, 0, 0x13, 0x88, 0, 0, 0x13, 0x88, 8, 6, 0, 0, interlaced]);
        png.extend_from_slice(&checksum.to_be_bytes());
        png.extend_from_slice(
            b"\x00\x00\x00\x08IDAT\x78\x9c\x03\x00\x00\x00\x00\x01\x48\x06\x89\xd2",
        );
        png.extend_from_slice(b"\x00\x00\x00\x00IEND\xae\x42\x60\x82");
        std::sync::Arc::<[u8]>::from(png)
    };
    let why = |png| {
        let picture = pictures.of(&png).expect("small enough by its header");
        picture.wait().expect_err("there are no pixels")
    };
    let whole = why(cut(1, 0x2a9f_b75d));
    assert!(whole.contains("budget"), "decoded whole: {whole}");
    // Not interlaced, it is read row by row, and so is as welcome as any screenshot.
    let rows = why(cut(0, 0x5d98_87cb));
    assert!(!rows.contains("budget"), "refused: {rows}");
}

/// What was picked for one workspace was judged by it.
#[test]
fn cp07_gui_attached_file_goes_to_another_workspace() {
    let folder = to_attach("moved");
    let work = folder.join("work").display().to_string();
    let other = folder.join("other").display().to_string();
    let hint = "워크스페이스가 바뀌어 첨부를 뺐습니다: note.txt";
    let mut ui = beside(&folder);
    drops(&mut ui, &[folder.join("note.txt")]);
    ui.write("이거 봐");
    // The same folder again, as after a link that was made anew, and after a session of another
    // build, which shows none.
    ui.update(attached(9, &work, Session::default()));
    ui.update(Update::OtherBuild);
    ui.update(attached(9, &work, Session::default()));
    assert!(
        ui.shows("note.txt · 6바이트") && !ui.shows(hint),
        "{:?}",
        ui.texts()
    );
    ui.update(attached(8, &other, Session::default()));
    assert!(
        !ui.shows("note.txt · 6바이트") && ui.shows(hint),
        "{:?}",
        ui.texts()
    );
    drop(ui.sent());
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("이거 봐".into())]);

    // Nothing was there to judge by what was picked before the first session.
    let mut ui = Ui::begin(USUAL, false, Some(Open::Existing(id(9))));
    drops(&mut ui, &[folder.join("note.txt")]);
    assert!(ui.shows("note.txt · 6바이트"), "{:?}", ui.texts());
    ui.update(attached(9, &work, Session::default()));
    assert!(
        !ui.shows("note.txt · 6바이트") && ui.shows(hint),
        "{:?}",
        ui.texts()
    );
    remove(folder);
}

#[test]
fn cp12_gui_news_is_said_in_the_colour_of_a_warning() {
    let k = theme::build(&KitEnv::new(false));
    let colour = |ui: &Ui, words: &str| {
        let elements = ui.window.elements();
        let said = elements
            .iter()
            .find(|element| element.text.as_deref() == Some(words));
        said.unwrap_or_else(|| panic!("no {words}: {:?}", ui.texts()))
            .text_color
    };
    // A new session opened as was meant.
    let mut ui = Ui::with(USUAL, false, three_prompts());
    press_on_message(&mut ui, 2);
    ui.click("button", "대화만으로 새 세션");
    let branch = requested(&ui);
    ui.update(answered(&branch, Ok("")));
    drop(ui.sent());
    new_session_arrives(&mut ui, &branch);
    let opened = colour(&ui, "앞의 대화로 새 세션을 열었습니다");
    assert_eq!(opened, Some(k.fg.subtle));

    // Messages that waited are in the input again, as was asked.
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(1));
    let queued = Event::PromptAnswered(0, PromptAnswer::Queued);
    ui.events([Event::Submit("파서부터".into()), queued]);
    ui.click("button", "대기 중인 메시지를 입력란으로 되돌리기");
    ui.events([Event::Unqueue]);
    let back = colour(&ui, "대기 중이던 메시지를 입력란에 돌려놓았습니다");
    assert_eq!(back, Some(k.fg.subtle));

    // What was not sent is a problem.
    let mut ui = Ui::new(USUAL);
    ui.click("textbox", "메시지");
    ui.write("/없는것");
    ui.press(Key::Enter);
    let unknown = colour(
        &ui,
        "없는 명령이라 보내지 않았습니다. /를 쓰면 명령이 보입니다",
    );
    assert_eq!(unknown, Some(k.fg.warning));
}

#[test]
fn issue_206_gui_loses_the_words_that_pi_never_took() {
    let hint = "받았는지 알 수 없는 글을 입력란에 돌려놓았습니다. 확인하고 다시 보내세요";
    let sent = || Event::Submit("고쳐 줘".into());
    let died = || [Event::Abort, Event::HarnessExited];

    let mut ui = Ui::after(USUAL, [sent()]);
    assert_eq!(ui.window.state.draft(), "");
    ui.events(died());
    assert_eq!(ui.window.state.draft(), "고쳐 줘");
    assert!(ui.shows(hint), "{:?}", ui.texts());

    // Something else is in the input: they stand in the conversation.
    let mut ui = Ui::after(USUAL, [sent()]);
    ui.click("textbox", "메시지");
    ui.write("다른 글");
    ui.events(died());
    assert_eq!(ui.window.state.draft(), "다른 글");
    assert!(ui.shows("고쳐 줘") && !ui.shows(hint), "{:?}", ui.texts());

    // The session is opened again, and then the link comes back.
    let mut session = Session::default();
    drop(step(&mut session, sent()));
    let session = session.resumed();
    let mut ui = Ui::with(USUAL, false, session.clone());
    assert_eq!(ui.window.state.draft(), "고쳐 줘");
    assert!(ui.shows(hint), "{:?}", ui.texts());
    ui.update(attached(9, "~/work", session.clone()));
    assert_eq!(ui.window.state.draft(), "고쳐 줘");
    drop(ui.sent());
    ui.click("textbox", "메시지");
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("고쳐 줘".into())]);

    // The user clears the input and the same session attaches again: it does not come back twice.
    let mut ui = Ui::with(USUAL, false, session.clone());
    assert_eq!(ui.window.state.draft(), "고쳐 줘");
    ui.click("textbox", "메시지");
    for _ in 0.."고쳐 줘".chars().count() {
        ui.press(Key::Backspace);
    }
    assert_eq!(ui.window.state.draft(), "");
    ui.update(attached(9, "~/work", session));
    assert_eq!(ui.window.state.draft(), "");
}
