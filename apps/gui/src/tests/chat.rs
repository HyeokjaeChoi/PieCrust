use super::*;

#[test]
fn cp12_gui_part_of_the_conversation_is_missing() {
    let mut ui = Ui::after(USUAL, fixtures::short_session());
    // Folded: what happened, in this order.
    let texts = ui.texts();
    let mut from = 0;
    for expected in [
        "파서 테스트가 실패해. 원인을 찾아서 고쳐 줘.",
        "먼저 실패하는 테스트를 본다.",
        "bash",
        "실패",
        "edit",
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
    ui.click("button", "bash cargo test -p parser, 실패");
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
    let mut seen: Vec<String> = ui.texts();
    for _ in 0..200 {
        if ui.shows("답 0.0 ") {
            break;
        }
        ui.press(Key::PageUp);
        seen.extend(ui.texts());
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
            .filter_map(|element| Some((element.text?, element.rect[1])))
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
    assert_eq!(ui.sent(), [Command::Submit("둘".into())]);

    // Nobody takes the commands out.
    ui.write("셋");
    let mut full = 0;
    while !ui.shows("세션 프로세스가 응답하지 않습니다. 다시 시도하세요") {
        assert!(full < 10);
        full += 1;
        ui.chord(
            Key::Command('d'),
            Mods {
                shift: true,
                ..COMMAND
            },
        );
    }
    ui.press(Key::Enter);
    drop(ui.sent());
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), [Command::Submit("셋".into())]);

    ui.write("넷");
    ui.updates.try_send(None).unwrap();
    ui.settle();
    ui.press(Key::Enter);
    assert_eq!(ui.sent(), []);
    assert!(ui.shows("세션 프로세스와 연결이 끊겼습니다"));
    assert_eq!(ui.window.state.draft(), "넷");
}

#[test]
fn cp12_gui_work_cannot_be_stopped() {
    let mut ui = Ui::after(USUAL, fixtures::stream_without_breaks(3));
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), [Command::Abort]);
    // Esc ends the composition first.
    ui.window
        .ime(Ime::Preedit("하".into(), Some((3, 3)), Vec::new()));
    ui.settle();
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), []);
    ui.window.ime(Ime::Preedit(String::new(), None, Vec::new()));
    ui.click("button", "작업 중단");
    assert_eq!(ui.sent(), [Command::Abort]);
    // Nothing runs, so there is nothing to stop.
    ui.events([Event::Abort, Event::AbortConfirmed, Event::RunSettled]);
    ui.press(Key::Escape);
    assert_eq!(ui.sent(), []);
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
            .is_some_and(|text| text.contains("남긴 것입니다."))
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
fn cp12_gui_tool_line_does_not_say_what_the_tool_does() {
    let mut events = fixtures::message(&[
        fixtures::call(
            "1",
            "bash",
            r#"{"timeout":120,"command":"cargo test\ncargo clippy"}"#,
        ),
        fixtures::call("2", "read", r#"{"path":"src/parser.rs","offset":40}"#),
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
        "bash cargo test …, 준비 중",
        "read src/parser.rs, 준비 중",
        r#"tracker {"issue":42}, 실행 중"#,
        "bash, 준비 중",
    ] {
        assert!(lines.contains(&expected.into()), "{expected}: {lines:#?}");
    }
    // Nothing of the call is left out below its line.
    ui.click("button", "bash cargo test …, 준비 중");
    for expected in ["cargo clippy", "timeout", "120"] {
        assert!(ui.shows(expected), "{expected}");
    }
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
    ui.events([
        Event::Submit("테스트도 고쳐 줘".into()),
        Event::PromptAnswered(PromptAnswer::Queued),
    ]);
    assert!(ui.shows("다음 차례") && ui.shows("테스트도 고쳐 줘"));
    // Its turn has come, and it is part of the conversation.
    ui.events([Event::UserMessage("테스트도 고쳐 줘".into())]);
    assert!(!ui.shows("다음 차례"));
    assert!(ui.shows("테스트도 고쳐 줘"));
}

#[test]
fn cp12_gui_error_does_not_say_what_to_do_next() {
    let mut ui = Ui::after(USUAL, fixtures::prompt("시작"));
    ui.events([Event::Problem("429".into()), Event::RunSettled]);
    assert!(ui.shows("메시지를 보내면 여기서 이어집니다."));
    ui.write("쓰던 글");
    ui.updates.try_send(None).unwrap();
    ui.settle();
    assert!(ui.shows("PieCrust를 다시 열고 세션 목록에서 이 대화를 고르면 이어집니다."));
    assert!(ui.shows("쓰던 글은 복사해 두세요."));
}
