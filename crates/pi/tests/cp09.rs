//! CP-09: pi's output is cut and read correctly, and hostile output does no harm.
//!
//! The recorded session is from pi 1.10.0 in the macOS sandbox, see
//! docs/evidence/m0-s3-pi-macos-sandbox.md. A test against the running pi is in crates/testkit.
//! Each name says what is broken when it fails.

use piecrust_core::status::{
    Command, CommandOrigin, Compacted, Compacting, Context, Effort, Model, Order, Question, Report,
    Retry, Usage,
};
use piecrust_core::{
    Block, Effect, Event, Item, MessageEnd, PromptAnswer, Session, Text, Turn, step,
};
use piecrust_pi::{Decoder, MAX_LINE, Rejected, encode, reconnect, to_extension};
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::sample::{Index, select};
use proptest::test_runner::Config;
use proptest::{prop_assert_eq, prop_oneof, proptest};

const RECORDED: &str = include_str!("fixtures/cycle.jsonl");

fn decode(bytes: impl AsRef<[u8]>) -> Vec<Result<Event, Rejected>> {
    Decoder::default().feed(bytes.as_ref())
}

/// The one result of one record.
fn one(record: &str) -> Result<Event, Rejected> {
    let mut results = decode(format!("{record}\n"));
    assert_eq!(results.len(), 1, "{record}");
    results.remove(0)
}

#[test]
fn cp09_recorded_session_is_misread() {
    let mut session = Session::default();
    // What sent these prompts named them r2 and so on.
    for event in decode(RECORDED.replace(r#""id":"r"#, r#""id":""#)) {
        step(&mut session, event.unwrap());
    }
    let shown: Vec<_> = session
        .transcript()
        .iter()
        .map(|(_, item)| match item {
            Item::User(text) => format!("> {}", text.as_str().split(' ').next().unwrap()),
            Item::Answer(text, progress) => format!("{progress:?}: {}", text.as_str()),
            Item::Tool(tool) => format!(
                "{} {} {:?}: {}",
                tool.name.as_str(),
                tool.input.as_str(),
                tool.state,
                tool.output.as_str().escape_debug()
            ),
            other => panic!("{other:?}"),
        })
        .collect();
    let expected = [
        "> SAY",
        "Complete: hello from the fake model ",
        "> TOOL",
        r#"bash {"command":"echo in-sandbox; pwd; ls"} Succeeded: in-sandbox\n/workspace\nhello.txt\n"#,
        "Complete: tool finished ",
        "> TOOL",
        r#"read {"path":"hello.txt"} Succeeded: one\ntwo\n"#,
        "Complete: tool finished ",
        "> TOOL",
        r#"edit {"path":"hello.txt","edits":[{"oldText":"two","newText":"TWO"}]} Succeeded: Successfully replaced 1 block(s) in hello.txt."#,
        "Complete: tool finished ",
        "> TOOL",
        r#"write {"path":"sub/new.txt","content":"x"} Succeeded: Successfully wrote to sub/new.txt"#,
        "Complete: tool finished ",
        "> TOOL",
        r#"bash {"command":"exit 3"} Failed: (no output)\n\nCommand exited with code 3"#,
        "Complete: tool finished ",
        "> SLOW",
        "Cut: word0 word1 word2 word3 word4 word5 ",
        "> TOOL",
        r#"bash {"command":"echo started; sleep 61.5; echo no"} Failed: Command aborted"#,
    ];
    assert_eq!(shown, expected);
    assert_eq!(session.turn(), Turn::Idle);
}

#[test]
fn cp09_separator_other_than_lf_ends_a_record() {
    let notice = |text: &str| Ok(Event::Notice(text.to_owned()));
    let record = |text: &str| {
        format!(
            r#"{{"type":"extension_ui_request","id":"1","method":"notify","message":"{text}"}}"#
        )
    };
    let text = "a\u{2028}b\u{2029}c\u{85}d";
    assert_eq!(one(&record(text)), notice(text));
    assert_eq!(decode(format!("{}\r\n", record("x"))), [notice("x")]);
    // Two records without LF between them are one broken line.
    assert_eq!(
        decode(format!("{0}\r{0}\n", record("x"))),
        [Err(Rejected::NotJson)]
    );
    // Without LF it is not a record yet.
    assert_eq!(decode(record("x")), []);
}

#[test]
fn cp09_broken_line_is_accepted_or_takes_the_next_one_with_it() {
    let good = "{\"type\":\"agent_start\"}\n";
    for broken in [
        "",
        "null",
        "[\"agent_start\"]",
        "{\"type\":\"agent_start\"",
        "{\"type\":\"agent_start\"} {}",
        "{\"type\":\"agent_start\",\"x\":nul}",
        "debug output from an extension",
    ] {
        assert_eq!(
            decode(format!("{broken}\n{good}")),
            [Err(Rejected::NotJson), Ok(Event::RunStarted)],
            "{broken}"
        );
    }
    let not_utf8 = b"{\"type\":\"agent_start\",\"x\":\"\xff\"}\n";
    assert_eq!(decode(not_utf8), [Err(Rejected::NotJson)]);
}

#[test]
fn cp09_record_with_missing_or_repeated_fields_is_guessed_at() {
    let long_id = "x".repeat(1025);
    for (record, kind) in [
        ("{}", "untyped"),
        (r#"{"type":1}"#, "untyped"),
        (
            r#"{"type":"agent_start","type":"agent_settled"}"#,
            "untyped",
        ),
        (r#"{"type":"message_update"}"#, "message_update"),
        (
            r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","delta":"x"}}"#,
            "message_update",
        ),
        (
            r#"{"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":-1,"delta":"x"}}"#,
            "message_update",
        ),
        (
            r#"{"type":"message_end","message":{"role":"assistant","content":[]}}"#,
            "message_end",
        ),
        (
            r#"{"type":"message_end","message":{"role":"user","role":"system","content":"x"}}"#,
            "message_end",
        ),
        (
            r#"{"type":"tool_execution_end","toolCallId":"c"}"#,
            "tool_execution_end",
        ),
        (
            r#"{"id":"7","type":"response","command":"prompt","success":true}"#,
            "response",
        ),
        (
            r#"{"type":"extension_ui_request","method":"input"}"#,
            "extension_ui_request",
        ),
        (
            &format!(r#"{{"type":"tool_execution_update","toolCallId":"{long_id}"}}"#),
            "tool_execution_update",
        ),
    ] {
        assert_eq!(one(record), Err(Rejected::Malformed(kind)), "{record}");
    }
}

#[test]
fn cp09_unknown_record_is_taken_for_a_known_one() {
    let unknown = |name: &str| Err(Rejected::Unknown(name.to_owned()));
    for (record, name) in [
        (r#"{"type":"agent_begin"}"#, "agent_begin"),
        (
            r#"{"type":"message_update","assistantMessageEvent":{"type":"audio_delta","contentIndex":0}}"#,
            "audio_delta",
        ),
        (
            r#"{"type":"message_start","message":{"role":"narrator"}}"#,
            "narrator",
        ),
        (
            r#"{"type":"message_end","message":{"role":"assistant","stopReason":"bored"}}"#,
            "bored",
        ),
        (
            r#"{"type":"message_end","message":{"role":"assistant","stopReason":"stop","content":[{"type":"video"}]}}"#,
            "video",
        ),
        (
            r#"{"type":"extension_ui_request","id":"1","method":"pay"}"#,
            "pay",
        ),
        (
            r#"{"id":"7","type":"response","command":"prompt","success":true,"data":{"disposition":"lost"}}"#,
            "lost",
        ),
    ] {
        assert_eq!(one(record), unknown(name), "{record}");
    }
    let long = format!(r#"{{"type":"{}"}}"#, "é".repeat(1000));
    assert_eq!(one(&long), unknown(&"é".repeat(64)));
    // A name from pi cannot write to the terminal that shows the log.
    let forged = one("{\"type\":\"\\u001b[2J\"}").unwrap_err();
    assert_eq!(
        forged.to_string(),
        r#"a record of the unknown type "\u{1b}[2J""#
    );
    // Unknown fields do no harm, however deep they are nested.
    let deep = format!(
        r#"{{"new":{}{},"type":"agent_start"}}"#,
        "[".repeat(5000),
        "]".repeat(5000)
    );
    assert_eq!(one(&deep), Ok(Event::RunStarted));
}

#[test]
fn cp09_each_kind_of_record_is_misread() {
    let tool = || Block::Tool {
        call: "c".into(),
        name: "t".into(),
        input: "{\"a\": 1}".into(),
    };
    for (record, event) in [
        (
            r#"{"type":"message_update","assistantMessageEvent":{"type":"thinking_start","contentIndex":0}}"#,
            Event::BlockStarted {
                block: 0,
                content: Block::Thinking(String::new()),
            },
        ),
        (
            r#"{"type":"message_update","assistantMessageEvent":{"type":"thinking_end","contentIndex":2,"content":"hm"}}"#,
            Event::BlockFinished {
                block: 2,
                content: Block::Thinking("hm".into()),
            },
        ),
        (
            r#"{"type":"message_update","assistantMessageEvent":{"type":"toolcall_end","contentIndex":1,"toolCall":{"type":"toolCall","id":"c","name":"t","arguments":{"a": 1}}}}"#,
            Event::BlockFinished {
                block: 1,
                content: tool(),
            },
        ),
        (
            r#"{"type":"message_end","message":{"role":"assistant","stopReason":"error","errorMessage":"529","content":[{"type":"thinking","thinking":"hm"},{"type":"toolCall","id":"c","name":"t","arguments":{"a": 1}}]}}"#,
            Event::MessageFinished {
                blocks: vec![Block::Thinking("hm".into()), tool()],
                end: MessageEnd::Failed("529".into()),
            },
        ),
        (
            r#"{"type":"message_end","message":{"role":"assistant","stopReason":"length","content":[]}}"#,
            Event::MessageFinished {
                blocks: vec![],
                end: MessageEnd::Cut,
            },
        ),
        (
            r#"{"type":"message_end","message":{"role":"user","content":"plain"}}"#,
            Event::UserMessage("plain".into()),
        ),
        (
            r#"{"type":"message_end","message":{"role":"user","content":[{"type":"text","text":"see"},{"type":"image","data":"AAAA","mimeType":"image/png"}]}}"#,
            Event::UserMessage("see\n[image]".into()),
        ),
        (
            // The words of hooks are no words of the user.
            r#"{"type":"message_end","message":{"role":"user","content":[{"type":"text","text":"see"},{"type":"text","text":"[Hook x] add","hook":"x"}]}}"#,
            Event::UserMessage("see".into()),
        ),
        (
            // Of a tool nothing is left out: the model gets it.
            r#"{"type":"tool_execution_end","toolCallId":"c","result":{"content":[{"type":"text","text":"a"},{"type":"text","text":"b","hook":"x"}]},"isError":false}"#,
            Event::ToolFinished {
                call: "c".into(),
                output: "a\nb".into(),
                failed: false,
            },
        ),
        (
            // An extension's tool may return anything. The call has ended all the same.
            r#"{"type":"tool_execution_end","toolCallId":"c","result":{"content":7},"isError":false}"#,
            Event::ToolFinished {
                call: "c".into(),
                output: r#"{"content":7}"#.into(),
                failed: false,
            },
        ),
        (
            r#"{"id":"7","type":"response","command":"prompt","success":true,"data":{"disposition":"queued"}}"#,
            Event::PromptAnswered(7, PromptAnswer::Queued),
        ),
        (
            r#"{"id":"7","type":"response","command":"prompt","success":true,"data":{"disposition":"handled"}}"#,
            Event::PromptAnswered(7, PromptAnswer::Handled),
        ),
        (
            r#"{"id":"7","type":"response","command":"prompt","success":false,"error":"no model"}"#,
            Event::PromptAnswered(7, PromptAnswer::Refused("no model".into())),
        ),
        (
            // Not a confirmation.
            r#"{"type":"response","command":"abort","success":false,"error":"x"}"#,
            Event::Problem("abort: x".into()),
        ),
        (
            r#"{"type":"extension_error","extensionPath":"/e.ts","event":"input","error":"boom"}"#,
            Event::Problem("/e.ts: boom".into()),
        ),
    ] {
        assert_eq!(one(record), Ok(event), "{record}");
    }
    let asked = one(
        r#"{"type":"extension_ui_request","id":"7","method":"select","title":"Which?","options":["a","b"]}"#,
    );
    let question = Event::Asked {
        id: "7".into(),
        question: "Which?".into(),
        choices: vec!["a".into(), "b".into()],
    };
    assert_eq!(asked, Ok(question));
    for method in ["confirm", "input", "editor"] {
        let record = format!(
            r#"{{"type":"extension_ui_request","id":"7","method":"{method}","title":"Sure?"}}"#
        );
        let dialog = Event::DialogOpened {
            id: "7".into(),
            title: "Sure?".into(),
        };
        assert_eq!(one(&record), Ok(dialog));
    }
}

#[test]
fn cp09_status_of_the_harness_is_misread() {
    let sonnet = || Model {
        id: Text::new("claude-sonnet-4-6"),
        name: Text::new("Claude Sonnet 4.6"),
    };
    let models = r#"{"type":"response","command":"get_available_models","success":true,"data":{"models":[{"id":"claude-sonnet-4-6","name":"Claude Sonnet 4.6","provider":"anthropic","cost":{}},{"id":"gpt","name":"G","provider":"openai"}]}}"#;
    let written = |name: &str, about: &str, origin| Command {
        name: Text::new(name),
        about: Text::new(about),
        origin,
    };
    let command = |name: &str, about: &str| written(name, about, CommandOrigin::Harness);
    let retry = || {
        Report::Retrying(Retry {
            attempt: 1,
            most: 3,
            reason: Text::new("529"),
        })
    };
    for (record, report) in [
        (
            r#"{"type":"thinking_level_changed","level":"xhigh"}"#,
            Report::Effort(Effort::XHigh),
        ),
        (
            r#"{"type":"compaction_start","reason":"manual"}"#,
            Report::Compacting(Compacting::Ordered),
        ),
        (
            r#"{"type":"compaction_start","reason":"threshold"}"#,
            Report::Compacting(Compacting::Full),
        ),
        (
            r#"{"type":"compaction_end","reason":"overflow","aborted":false,"willRetry":false,"errorMessage":"too large"}"#,
            Report::Compacted(Compacted::Failed(
                "대화를 압축하지 못했습니다: too large".into(),
            )),
        ),
        (
            r#"{"type":"compaction_end","reason":"manual","aborted":false,"willRetry":false,"errorMessage":"Compaction failed: Already compacted"}"#,
            Report::Compacted(Compacted::Failed("대화를 이미 압축했습니다".into())),
        ),
        (
            r#"{"type":"compaction_end","reason":"manual","result":{"summary":"s","tokensBefore":9,"estimatedTokensAfter":3},"aborted":false,"willRetry":false}"#,
            Report::Compacted(Compacted::Done {
                before: 9,
                after: Some(3),
            }),
        ),
        (
            r#"{"type":"compaction_end","reason":"manual","aborted":true,"willRetry":false}"#,
            Report::Compacted(Compacted::Stopped),
        ),
        (
            // The record above has said why.
            r#"{"type":"response","command":"compact","success":false,"error":"x"}"#,
            Report::Compacted(Compacted::Stopped),
        ),
        (
            r#"{"type":"auto_retry_start","attempt":1,"maxAttempts":3,"delayMs":2000,"errorMessage":"529"}"#,
            retry(),
        ),
        (
            r#"{"type":"summarization_retry_scheduled","attempt":1,"maxAttempts":3,"delayMs":2000,"errorMessage":"529"}"#,
            retry(),
        ),
        (
            r#"{"type":"auto_retry_end","success":false,"attempt":3,"finalError":"529"}"#,
            Report::Retried,
        ),
        (
            r#"{"type":"summarization_retry_finished"}"#,
            Report::Retried,
        ),
        // The other one has no way out of the sandbox.
        (models, Report::Models(vec![sonnet()])),
        (
            r#"{"type":"response","command":"get_state","success":true,"data":{"model":{"id":"claude-sonnet-4-6","name":"Claude Sonnet 4.6","provider":"anthropic"},"thinkingLevel":"off","isStreaming":false}}"#,
            Report::Uses {
                model: Some(sonnet()),
                effort: Effort::Off,
            },
        ),
        (
            r#"{"type":"response","command":"get_available_thinking_levels","success":true,"data":{"levels":["off","minimal","low","medium","high","xhigh","max"]}}"#,
            Report::Efforts(vec![
                Effort::Off,
                Effort::Minimal,
                Effort::Low,
                Effort::Medium,
                Effort::High,
                Effort::XHigh,
                Effort::Max,
            ]),
        ),
        (
            r#"{"type":"response","command":"set_model","success":true,"data":{"id":"m"}}"#,
            Report::Switched,
        ),
        (
            r#"{"type":"response","command":"get_commands","success":true,"data":{"commands":[{"name":"c","source":"extension","sourceInfo":{}},{"name":"skill:s","description":"a","source":"skill"}]}}"#,
            Report::Commands(vec![command("c", ""), command("skill:s", "a")]),
        ),
        (
            r#"{"type":"response","command":"get_commands","success":true,"data":{"commands":[{"name":"a","sourceInfo":{"path":"/r/s/ro/commands/a.md"}},{"name":"skill:b","sourceInfo":{"path":"/r/s/ro/skills/own/b/SKILL.md"}},{"name":"skill:c","sourceInfo":{"path":"/r/s/ro/skills/folder/c/SKILL.md"}}]}}"#,
            Report::Commands(vec![
                written("a", "", CommandOrigin::MyCommand),
                written("skill:b", "", CommandOrigin::MySkill),
                written("skill:c", "", CommandOrigin::FolderSkill),
            ]),
        ),
        (
            r#"{"type":"response","command":"get_session_stats","success":true,"data":{"userMessages":1,"tokens":{"input":1,"output":2,"cacheRead":3,"cacheWrite":4,"total":10},"cost":0.0123456,"contextUsage":{"tokens":null,"contextWindow":200000,"percent":null}}}"#,
            Report::Usage(Usage {
                input: 1,
                output: 2,
                cache_read: 3,
                cache_write: 4,
                context: Some(Context {
                    tokens: None,
                    window: 200_000,
                }),
            }),
        ),
        (
            r#"{"type":"extension_ui_request","id":"1","method":"setStatus","statusKey":"todo","statusText":"1/3"}"#,
            Report::Note {
                key: "todo".into(),
                text: Some("1/3".into()),
            },
        ),
        (
            r#"{"type":"extension_ui_request","id":"1","method":"setStatus","statusKey":"todo"}"#,
            Report::Note {
                key: "todo".into(),
                text: None,
            },
        ),
    ] {
        assert_eq!(one(record), Ok(Event::Reported(report)), "{record}");
    }
    // No number of a hostile extension becomes another one.
    let stats = |input: &str| {
        one(&format!(
            r#"{{"type":"response","command":"get_session_stats","success":true,"data":{{"tokens":{{"input":{input},"output":0,"cacheRead":0,"cacheWrite":0}}}}}}"#
        ))
    };
    assert_eq!(stats("-1"), Err(Rejected::Malformed("response")));
    // Nobody asked for it, or it changes nothing.
    assert_eq!(
        decode("{\"type\":\"response\",\"command\":\"clear_queue\",\"success\":true}\n"),
        []
    );
    let level = r#"{"type":"thinking_level_changed","level":"endless"}"#;
    assert_eq!(
        one(level),
        Err(Rejected::Malformed("thinking_level_changed"))
    );
}

#[test]
fn cp16_order_or_question_is_said_to_pi_in_other_words() {
    let sent = |effect| String::from_utf8(encode(&effect)).unwrap();
    for (effect, line) in [
        (
            Effect::Order(Order::Model("claude-opus-5-5".into())),
            r#"{"type":"set_model","provider":"anthropic","modelId":"claude-opus-5-5"}"#,
        ),
        (
            Effect::Order(Order::Model("MiniMax-M4".into())),
            r#"{"type":"set_model","provider":"minimax","modelId":"MiniMax-M4"}"#,
        ),
        // Of no maker, so pi knows none either.
        (
            Effect::Order(Order::Model("a\"\n".into())),
            r#"{"type":"set_model","modelId":"a\"\n"}"#,
        ),
        (
            Effect::Order(Order::Effort(Effort::XHigh)),
            r#"{"type":"set_thinking_level","level":"xhigh"}"#,
        ),
        (Effect::Order(Order::Compact), r#"{"type":"compact"}"#),
        (
            Effect::Ask(Question::Models),
            r#"{"type":"get_available_models"}"#,
        ),
        (
            Effect::Ask(Question::Uses),
            "{\"type\":\"get_state\"}\n{\"type\":\"get_available_thinking_levels\"}",
        ),
        (
            Effect::Ask(Question::Usage),
            r#"{"type":"get_session_stats"}"#,
        ),
        (
            Effect::Ask(Question::Commands),
            r#"{"type":"get_commands"}"#,
        ),
    ] {
        assert_eq!(sent(effect), format!("{line}\n"));
    }
}

#[test]
fn cp09_half_a_surrogate_pair_loses_the_message() {
    let notice = |json: &str| {
        one(&format!(
            r#"{{"type":"extension_ui_request","id":"1","method":"notify","message":"{json}"}}"#
        ))
    };
    for (json, text) in [
        (r"cut \ud83d", "cut \u{fffd}"),
        (r"\ude00 cut", "\u{fffd} cut"),
        (r"\ud83d\ud83d\ude00", "\u{fffd}\u{1f600}"),
        (r"\uD83D\uDE00", "\u{1f600}"),
        (r"cut \uD83D", "cut \u{fffd}"),
        (r"\ud83d\n\\\ud83d\\", "\u{fffd}\n\\\u{fffd}\\"),
        (r"\ud83d한", "\u{fffd}한"),
        // An escaped backslash, so the rest is text.
        (r"\\ud83d", r"\ud83d"),
    ] {
        assert_eq!(notice(json), Ok(Event::Notice(text.into())), "{json}");
    }
}

#[test]
fn cp09_endless_line_fills_memory_or_hides_the_next_record() {
    let good = b"{\"type\":\"agent_start\"}\n";
    // Exactly the limit is still read.
    let mut line = br#"{"type":"agent_start","x":""#.to_vec();
    line.resize(MAX_LINE - 2, b'x');
    line.extend(b"\"}\n");
    assert_eq!(line.len(), MAX_LINE + 1);
    assert_eq!(decode(&line), [Ok(Event::RunStarted)]);
    line.insert(30, b'x');
    line.extend(good);
    assert_eq!(
        decode(&line),
        [Err(Rejected::TooLong), Ok(Event::RunStarted)]
    );

    // In pieces, and with an end that would be a record of its own.
    let mut decoder = Decoder::default();
    for _ in 0..40 {
        assert_eq!(decoder.feed(&vec![b'x'; 1 << 20]), []);
    }
    assert_eq!(decoder.feed(good), [Err(Rejected::TooLong)]);
    assert_eq!(decoder.feed(good), [Ok(Event::RunStarted)]);

    // pi repeats the whole run here. Losing it is not worth a word.
    let mut summary = br#"{"type":"agent_end","messages":[""#.to_vec();
    summary.resize(MAX_LINE + 100, b'x');
    summary.extend(b"\n");
    summary.extend(good);
    assert_eq!(decode(&summary), [Ok(Event::RunStarted)]);
}

/// Parts take many times the memory of their JSON.
#[test]
fn cp09_message_of_countless_parts_is_taken_apart() {
    let message = |parts: usize| {
        let parts = vec![r#"{"type":"text","text":""}"#; parts].join(",");
        one(&format!(
            r#"{{"type":"message_end","message":{{"role":"assistant","stopReason":"stop","content":[{parts}]}}}}"#
        ))
    };
    let blocks = vec![Block::Answer(String::new()); 4096];
    let end = MessageEnd::Complete;
    assert_eq!(message(4096), Ok(Event::MessageFinished { blocks, end }));
    assert_eq!(message(4097), Err(Rejected::Malformed("message_end")));
}

#[test]
fn cp12_answer_to_a_word_for_the_extension_is_taken_for_one_to_the_user() {
    let word: serde_json::Value = serde_json::from_slice(&to_extension("/word")).unwrap();
    assert_eq!(word["message"], "/word");
    assert_eq!(
        decode(answered(&word["id"].to_string(), "handled") + "\n"),
        []
    );
}

/// A session that hears these lines, and how many of them were refused.
fn hear(session: &mut Session, lines: &[String]) -> usize {
    let mut decoder = Decoder::default();
    let records = lines
        .iter()
        .flat_map(|line| decoder.feed(format!("{line}\n").as_bytes()));
    let (events, refused): (Vec<_>, Vec<_>) = records.partition(Result::is_ok);
    for event in events.into_iter().flatten() {
        step(session, event);
    }
    refused.len()
}

fn answered(id: &str, disposition: &str) -> String {
    format!(
        r#"{{"id":{id},"type":"response","command":"prompt","success":true,"data":{{"disposition":"{disposition}"}}}}"#
    )
}

/// Sends a prompt that is the one with this number, and runs it to its end.
fn whole_run(session: &mut Session, number: usize) {
    assert!(session.takes_prompts(), "{number}");
    step(session, Event::Submit(format!("m{number}")));
    let lines = [
        &answered(&format!("\"{number}\""), "started"),
        r#"{"type":"agent_start"}"#,
        r#"{"type":"agent_settled"}"#,
    ];
    assert_eq!(hear(session, &lines.map(str::to_owned)), 0);
    assert_eq!(session.queue().waiting().count(), 0, "{number}");
}

#[test]
fn issue_127_forged_answers_take_the_place_of_the_true_ones() {
    let mut session = Session::default();
    let forged: Vec<String> = (0..64)
        .map(|number| answered(&format!("\"{number}\""), "handled"))
        .collect();
    assert_eq!(hear(&mut session, &forged), 0);
    (0..20).for_each(|number| whole_run(&mut session, number));
    assert_eq!(session.turn(), Turn::Idle);
    step(&mut session, Event::Abort);
    let confirmed = r#"{"type":"response","command":"abort","success":true}"#;
    hear(&mut session, &[confirmed.to_owned()]);
    assert_eq!(session.turn(), Turn::Idle);
}

#[test]
fn issue_127_answer_that_never_comes_holds_back_the_later_ones() {
    let settled = r#"{"type":"agent_settled"}"#.to_owned();
    let odd = [
        answered("\"0\"", "deferred"),
        // For nobody knows which.
        answered("null", "handled"),
        answered("\"x\"", "handled"),
        answered("\"-1\"", "handled"),
        r#"{"type":"response","command":"prompt","success":false,"error":"no"}"#.to_owned(),
    ];
    for (lines, refused) in [
        (vec![settled.clone()], 0),
        ([&odd[..], &[settled]].concat(), 5),
    ] {
        let mut session = Session::default();
        step(&mut session, Event::Submit("m0".into()));
        assert_eq!(hear(&mut session, &lines), refused);
        (1..21).for_each(|number| whole_run(&mut session, number));
    }
}

#[test]
fn cp09_text_breaks_out_of_the_command_sent_to_pi() {
    let sent = |effect| String::from_utf8(encode(&effect)).unwrap();
    assert_eq!(
        sent(Effect::SendPrompt(
            3,
            "a\nb\"\u{2028}\r{\"type\":\"abort\"}".into()
        )),
        concat!(
            r#"{"type":"prompt","id":"3","message":"a\nb\""#,
            "\u{2028}",
            r#"\r{\"type\":\"abort\"}","streamingBehavior":"followUp"}"#,
            "\n"
        )
    );
    assert_eq!(
        sent(Effect::DismissDialog { id: "x\"\n".into() }),
        "{\"type\":\"extension_ui_response\",\"id\":\"x\\\"\\n\",\"cancelled\":true}\n"
    );
    assert_eq!(
        sent(Effect::SendAbort),
        "{\"type\":\"clear_queue\"}\n{\"type\":\"abort\"}\n"
    );
    assert_eq!(
        sent(Effect::SendShell("echo \"\n".into())),
        "{\"type\":\"bash\",\"id\":\"shell\",\"command\":\"echo \\\"\\n\"}\n"
    );
    assert_eq!(sent(Effect::SendAbortShell), "{\"type\":\"abort_bash\"}\n");
}

/// Real records, broken ones and noise.
fn any_line() -> impl Strategy<Value = Vec<u8>> {
    let recorded: Vec<_> = RECORDED
        .lines()
        .map(|line| line.as_bytes().to_vec())
        .collect();
    prop_oneof![
        3 => select(recorded.clone()),
        1 => (select(recorded), any::<Index>()).prop_map(|(mut line, at)| {
            line.truncate(at.index(line.len()));
            line
        }),
        1 => vec(any::<u8>(), 0..20),
        1 => Just("{\"type\":\"한글\u{2028}\"}".as_bytes().to_vec()),
        1 => "[{}\\[\\]\":,a\\\\u0-9d]{0,20}".prop_map(String::into_bytes),
    ]
}

#[test]
fn cp09_result_of_a_command_of_the_user_is_misread() {
    let result = |data: &str| {
        one(&format!(
            r#"{{"type":"response","command":"bash","id":"shell","success":true,"data":{data}}}"#
        ))
    };
    let done = |output: &str, failed, cancelled| {
        let output = output.to_owned();
        Ok(Event::ShellDone {
            output,
            failed,
            cancelled,
        })
    };
    let plain = r#"{"output":"ok\n","exitCode":0,"cancelled":false,"truncated":false}"#;
    assert_eq!(result(plain), done("ok\n", false, false));
    let failed = r#"{"output":"no","exitCode":2,"cancelled":false,"truncated":true}"#;
    let whole = "[길어서 끝부분만 남았습니다]\nno\n종료 코드 2";
    assert_eq!(result(failed), done(whole, true, false));
    // A command that was stopped has no code.
    let stopped = r#"{"output":"","cancelled":true,"truncated":false}"#;
    assert_eq!(result(stopped), done("", false, true));
    let refused = r#"{"type":"response","command":"bash","success":false,"error":"no shell"}"#;
    assert_eq!(one(refused), done("no shell", true, false));
}

proptest! {
    #![proptest_config(Config { failure_persistence: None, ..Config::default() })]

    #[test]
    fn cp09_result_depends_on_how_the_bytes_were_cut(
        lines in vec(any_line(), 1..8),
        cuts in vec(any::<Index>(), 0..12),
    ) {
        let stream = lines.iter().flat_map(|line| [line.as_slice(), b"\n"]).collect::<Vec<_>>().concat();
        // Line by line, without any cutting, is what the pieces must give as well.
        let expected: Vec<_> = stream
            .split_inclusive(|byte| *byte == b'\n')
            .flat_map(decode)
            .collect();
        let mut cuts: Vec<_> = cuts.iter().map(|cut| cut.index(stream.len())).collect();
        cuts.sort_unstable();
        let mut decoder = Decoder::default();
        let mut results = Vec::new();
        let mut from = 0;
        for to in cuts.into_iter().chain([stream.len()]) {
            results.extend(decoder.feed(&stream[from..to]));
            from = to;
        }
        prop_assert_eq!(results, expected);
    }
}

#[test]
fn issue_207_answer_to_the_reconnect_is_taken_for_one_to_a_prompt() {
    let sent = String::from_utf8(reconnect("notes")).unwrap();
    assert_eq!(
        sent,
        "{\"type\":\"prompt\",\"id\":\"reconnect\",\"message\":\"/mcp reconnect notes\"}\n"
    );
    let mut session = Session::default();
    step(&mut session, Event::Submit("m0".into()));
    let before = session.clone();
    let refused =
        r#"{"id":"reconnect","type":"response","command":"prompt","success":false,"error":"no"}"#;
    let lines = [answered("\"reconnect\"", "handled"), refused.to_owned()];
    assert_eq!(hear(&mut session, &lines), 0);
    assert_eq!(session, before);
}
