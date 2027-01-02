//! What the transcript shows, and moving through it.

use crossterm::event::KeyCode;
use piecrust_core::{Block, Event, MessageEnd, PromptAnswer, Session, step};
use piecrust_testkit::fixtures;
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::test_runner::Config;
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};

use super::{CTRL, NONE, Ui};
use crate::shared::text::{width, wrap};

fn answer(text: &str) -> Block {
    Block::Answer(text.into())
}

pub(super) fn session_after(events: impl IntoIterator<Item = Event>) -> Session {
    let (mut session, mut answers) = (Session::default(), 0);
    for event in events {
        step(&mut session, fixtures::numbered(&mut answers, event));
    }
    session
}

#[test]
fn cp12_part_of_the_conversation_is_missing_from_the_screen() {
    let ui = Ui::after(80, 40, fixtures::short_session());
    let screen = ui.screen();
    for text in [
        "파서 테스트가 실패해. 원인을 찾아서 고쳐 줘.",
        "생각",
        "접힘 2줄",
        "실행 실패  cargo test -p parser",
        "crlf: left: \"a\\r\", right: \"a\"",
        "고치기 완료  src/parser.rs",
        "`src/parser.rs`에서 `lines()`로 바꿨고, 이제 테스트 셋이 모두 통과합니다.",
    ] {
        assert!(screen.contains(text), "{text} is not in\n{screen}");
    }
    assert!(!screen.contains("작업 중"), "{screen}");

    let call = fixtures::call("1", "browser_open", r#"{"url":"localhost:5173/"}"#);
    let screen = Ui::after(80, 24, fixtures::message(&[call])).screen();
    assert!(
        screen.contains("페이지 열기 준비 중  localhost:5173/"),
        "{screen}"
    );

    let mut ui = Ui::after(80, 24, fixtures::prompt("시작"));
    for (event, text) in [
        (Event::MessageStarted, "작업 중"),
        (
            Event::BlockStarted {
                block: 0,
                content: answer("절반만"),
            },
            "절반만",
        ),
        (
            Event::MessageFinished {
                blocks: vec![answer("절반만")],
                end: MessageEnd::Failed("모델이 답하지 않음".into()),
            },
            "여기서 끊겼습니다",
        ),
        (Event::Notice("확장이 알림".into()), "확장이 알림"),
        (Event::Problem("확장이 고장".into()), "오류"),
        (Event::Abort, "멈추는 중"),
        (Event::HarnessExited, "끝난 세션"),
    ] {
        ui.events([event]);
        assert!(ui.screen().contains(text), "{text}:\n{}", ui.screen());
    }
    assert!(ui.screen().contains("모델이 답하지 않음"));
}

#[test]
fn cp12_long_output_or_thought_cannot_be_unfolded() {
    let lines: String = (0..40).map(|n| format!("줄{n}\n")).collect();
    let mut events = fixtures::prompt("시작");
    events.extend(fixtures::message(&[
        Block::Thinking(lines.clone()),
        fixtures::call("1", "bash", "{}"),
    ]));
    events.push(Event::ToolStarted {
        call: "1".into(),
        name: "bash".into(),
        input: "{\"긴\":\"입력\"}".into(),
    });
    events.push(Event::ToolOutput {
        call: "1".into(),
        output: lines,
    });
    let mut ui = Ui::after(60, 30, events);
    assert!(ui.screen().contains("줄39"));
    assert!(!ui.screen().contains("줄20"));
    assert!(ui.screen().contains("접혀 있습니다"));

    ui.ctrl('o');
    ui.key(KeyCode::Char(' '), NONE);
    // The item starts at the top now, and all of it can be read.
    let mut seen = ui.screen();
    for _ in 0..3 {
        ui.key(KeyCode::PageDown, NONE);
        seen += &ui.screen();
    }
    for n in 0..40 {
        assert!(seen.contains(&format!("│ 줄{n}\n")), "줄{n}:\n{seen}");
    }
    ui.key(KeyCode::Char(' '), NONE);
    assert!(!ui.screen().contains("줄20"));
}

#[test]
fn cp12_earlier_part_of_a_long_conversation_cannot_be_read() {
    let mut ui = Ui::after(80, 24, fixtures::long_session(30));
    // From the end to the start, page by page, and each line exactly in order.
    let mut pages = vec![ui.rows()];
    loop {
        let before = ui.screen();
        ui.key(KeyCode::PageUp, NONE);
        if ui.screen() == before {
            break;
        }
        pages.push(ui.rows());
        assert!(pages.len() < 200, "never reaches the start");
    }
    let start = ui.screen();
    assert!(start.contains("▸ 질문 0"), "{start}");
    // Pages overlap, so keep the first sight of each line, reading from the start.
    let mut answers: Vec<String> = Vec::new();
    for row in pages.iter().rev().flatten() {
        if row.starts_with("  답 ") && !answers.contains(row) {
            answers.push(row.clone());
        }
    }
    let expected: Vec<String> = (0..30)
        .flat_map(|turn| (0..12).map(move |line| (turn, line)))
        .map(|(turn, line)| format!("  답 {turn}.{line} 한글과 English가 섞인 줄입니다."))
        .collect();
    assert_eq!(answers, expected);

    ui.key(KeyCode::End, CTRL);
    assert!(ui.screen().contains("답 29.11"));
    ui.key(KeyCode::Home, CTRL);
    assert_eq!(ui.screen(), start);
}

#[test]
fn cp12_new_text_pulls_the_reader_away_or_goes_unnoticed() {
    let mut ui = Ui::after(80, 24, fixtures::long_session(10));
    ui.key(KeyCode::PageUp, NONE);
    let read = ui.rows();
    ui.events(fixtures::long_session(3));
    let after = ui.rows();
    // Everything above the input stands still.
    assert_eq!(after[..20], read[..20]);
    assert!(ui.screen().contains("아래에 더 있음"));

    // At the end it follows again, by scrolling there as well as by the key.
    while ui.screen().contains("아래에 더 있음") {
        ui.key(KeyCode::PageDown, NONE);
    }
    ui.events(fixtures::prompt("마지막 질문"));
    assert!(ui.screen().contains("마지막 질문"));
}

#[test]
fn cp12_resize_loses_the_place_in_the_text() {
    let text: String = (0..200).map(|n| format!("낱말{n} ")).collect();
    let mut events = fixtures::prompt("시작");
    events.extend(fixtures::message(&[answer(&text)]));
    let mut ui = Ui::after(80, 18, events);
    ui.key(KeyCode::PageUp, NONE);
    let first_word = |ui: &Ui| {
        let row = ui.rows()[1].trim().to_owned();
        row.split(' ').next().unwrap().to_owned()
    };
    let word = first_word(&ui);
    ui.resize(30, 18);
    assert!(ui.rows()[1].contains(&word), "{word}:\n{}", ui.screen());
    ui.resize(200, 50);
    assert!(ui.screen().contains(&word));
    ui.resize(80, 18);
    assert!(ui.screen().contains("낱말199"));
}

#[test]
fn cp10_hostile_text_leaves_its_place_on_the_screen() {
    let mut events = fixtures::hostile_session();
    events.extend(fixtures::prompt("끝"));
    let mut ui = Ui::after(80, 24, events);
    ui.ctrl('o');
    for _ in 0..12 {
        for row in ui.rows() {
            assert!(width(&row) <= 80);
            for c in row.chars() {
                assert!(!c.is_control(), "{row:?}");
                assert!(
                    !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}'),
                    "{row:?}"
                );
            }
        }
        // Only the user's own text and the input begin at the edge.
        let rows = ui.rows();
        for row in rows.get(1..21).unwrap() {
            assert!(
                !row.contains("가짜 입력") || !row.starts_with('▸'),
                "{row:?}"
            );
        }
        assert!(rows[0].starts_with("PieCrust  ~/work"));
        ui.key(KeyCode::Up, NONE);
        ui.key(KeyCode::Char(' '), NONE);
    }
    let screen = ui.screen();
    assert!(!screen.contains("bash␛[31m 완료 완료"), "{screen}");
}

#[test]
fn cp10_copy_puts_something_else_than_the_shown_text_on_the_clipboard() {
    let mut ui = Ui::after(
        80,
        24,
        fixtures::message(&[answer("첫 줄\u{1b}[31m\n둘째 줄\u{202e}")]),
    );
    ui.ctrl('o');
    ui.key(KeyCode::Enter, NONE);
    let copied = ui.app.take_copied();
    assert_eq!(copied.as_deref(), Some("첫 줄␛[31m\n둘째 줄\u{fffd}"));
    assert_eq!(ui.app.take_copied(), None);
    assert!(ui.screen().contains("복사"));
}

/// Mostly the characters that matter for breaking lines.
fn text() -> impl Strategy<Value = String> {
    let piece = prop_oneof![
        "[가-힣]{1,12}",
        "[a-z]{1,30}",
        " {1,4}",
        Just("\n".to_owned()),
        Just("\r".to_owned()),
        Just("\u{301}".to_owned()),
        Just("\u{1b}\t".to_owned()),
        Just("🇰🇷ᄒ\u{1161}ᆫ".to_owned()),
        any::<char>().prop_map(String::from),
    ];
    vec(piece, 0..12).prop_map(|pieces| pieces.concat())
}

proptest! {
    #![proptest_config(Config { failure_persistence: None, ..Config::default() })]

    #[test]
    fn cp12_row_is_too_wide_or_loses_text(text in text(), columns in 2_usize..20) {
        let text = piecrust_core::Text::new(&text);
        let text = text.as_str();
        let mut next = 0;
        wrap(text, 0, columns, |start, end| {
            // Between two rows there is nothing but the space or line break that ended the first.
            let between = text.get(next..start).unwrap();
            assert!(matches!(between, "" | " " | "\n"), "{between:?} is lost");
            assert!(width(text.get(start..end).unwrap()) <= columns);
            next = end;
        });
        prop_assert_eq!(next, text.len());
    }

    #[test]
    fn cp12_streamed_text_looks_different_from_the_same_text_at_once(
        pieces in vec(text(), 1..8),
        thinking in any::<bool>(),
        columns in 8_u16..40,
    ) {
        let block = |text: String| if thinking { Block::Thinking(text) } else { Block::Answer(text) };
        let mut events = vec![
            Event::MessageStarted,
            Event::BlockStarted { block: 0, content: block(String::new()) },
        ];
        let mut ui = Ui::after(columns, 20, events.clone());
        // Unfolded, a thought grows like an answer.
        ui.ctrl('o');
        ui.key(KeyCode::Char(' '), NONE);
        for piece in pieces {
            let grew = Event::BlockGrew { block: 0, text: piece };
            events.push(grew.clone());
            ui.events([grew]);
            let mut fresh = Ui::with(columns, 20, session_after(events.clone()));
            fresh.ctrl('o');
            fresh.key(KeyCode::Char(' '), NONE);
            ui.key(KeyCode::End, CTRL);
            fresh.key(KeyCode::End, CTRL);
            prop_assert_eq!(ui.screen(), fresh.screen());
        }
    }

    #[test]
    fn cp12_window_of_some_size_breaks_the_screen(
        sizes in vec((1_u16..50, 1_u16..20), 1..6),
        keys in vec(0_usize..12, 0..20),
        hostile in any::<bool>(),
    ) {
        let events = if hostile { fixtures::hostile_session() } else { fixtures::long_session(3) };
        let mut ui = Ui::after(80, 24, events);
        ui.write("입력 중");
        let mut keys = keys.into_iter().cycle();
        for (width, height) in sizes {
            ui.resize(width, height);
            for _ in 0..4 {
                match keys.next() {
                    Some(0) => ui.key(KeyCode::PageUp, NONE),
                    Some(1) => ui.key(KeyCode::PageDown, NONE),
                    Some(2) => ui.key(KeyCode::Up, NONE),
                    Some(3) => ui.key(KeyCode::Down, NONE),
                    Some(4) => ui.ctrl('o'),
                    Some(5) => ui.key(KeyCode::Char(' '), NONE),
                    Some(6) => ui.ctrl('g'),
                    Some(7) => ui.ctrl('r'),
                    Some(8) => ui.key(KeyCode::Esc, NONE),
                    Some(9) => ui.key(KeyCode::Home, CTRL),
                    Some(10) => ui.write("가 a"),
                    Some(_) => ui.ctrl('j'),
                    None => {}
                }
            }
            let (row, column) = ui.cursor();
            let hidden = !ui.terminal.backend().cursor_visible();
            prop_assert!(hidden || row < height.into() && column < width.into());
        }
    }
}

#[test]
fn cp12_text_runs_across_the_whole_of_a_wide_screen() {
    let text = "낱말 ".repeat(200);
    let mut events = fixtures::prompt("시작");
    events.extend(fixtures::message(&[answer(&text)]));
    let ui = Ui::after(200, 30, events);
    let longest = ui
        .rows()
        .iter()
        .filter(|row| row.contains("낱말"))
        .map(|row| width(row))
        .max();
    // Two columns, and 20 words of five columns without the last space.
    assert_eq!(longest, Some(2 + 99));
    assert!(
        ui.rows().iter().any(|row| width(row) == 200),
        "the divider is short"
    );
}

#[test]
fn cp12_low_screen_hides_that_the_connection_is_lost() {
    let mut ui = Ui::after(80, 10, fixtures::short_session());
    assert!(!ui.screen().contains("PieCrust"));
    ui.app.link_lost();
    ui.draw();
    assert!(ui.screen().contains("연결 끊김"));
}

#[test]
fn cp10_escape_hidden_in_json_reaches_the_screen() {
    let mut ui = Ui::after(
        80,
        24,
        fixtures::message(&[fixtures::call(
            "1",
            "bash",
            r#"{"command":"echo \u001b[31m\u202e\u0007 가\nrm -rf"}"#,
        )]),
    );
    let label = ui
        .rows()
        .into_iter()
        .find(|row| row.contains("실행"))
        .unwrap();
    assert_eq!(label, "  실행 준비 중  echo ␛[31m\u{fffd}␇ 가 …");
    // All of the arguments are there when it is unfolded.
    ui.ctrl('o');
    ui.key(KeyCode::Char(' '), NONE);
    assert!(ui.screen().contains("rm -rf"), "{}", ui.screen());
}

#[test]
fn cp12_waiting_prompt_or_refusal_goes_unnoticed() {
    let mut ui = Ui::after(80, 24, [Event::Submit("첫 질문".into())]);
    assert!(ui.screen().contains("시작하는 중"));
    ui.events([Event::PromptAnswered(
        0,
        PromptAnswer::Refused("모델이 없음".into()),
    )]);
    assert!(ui.screen().contains("모델이 없음"));
    assert!(!ui.screen().contains("시작하는 중"));
}

#[test]
fn cp12_tui_refusal_of_the_provider_is_shown_as_it_came_alone() {
    for width in [40, 80] {
        let mut ui = Ui::new(width, 24);
        let came = r#"429 {"type":"error","error":{"type":"rate_limit_error"}}"#;
        ui.events([Event::Problem(came.into()), Event::RunSettled]);
        let rows = ui.rows();
        let at = |words: &str| rows.iter().position(|row| row.contains(words));
        let means = at("요청 한도에 걸렸습니다").unwrap();
        // What came stands behind a mark, as all that is not ours.
        let came = at("│ 429").unwrap();
        assert!(means < came, "{rows:#?}");
    }
    let mut ui = Ui::new(80, 24);
    ui.events([Event::Problem(
        "429 PieCrust refused this request: busy".into(),
    )]);
    assert!(!ui.screen().contains("요청 한도"), "{}", ui.screen());
}
