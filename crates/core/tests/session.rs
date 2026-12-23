//! CP-08, CP-09 and CP-10 in the session state. Each name says what is broken when it fails.

use std::collections::BTreeMap;

use piecrust_core::{Block, Effect, Event, Item, MessageEnd, PromptAnswer, Session, Turn, step};
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::test_runner::Config;
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};

fn after(events: impl IntoIterator<Item = Event>) -> Session {
    let mut session = Session::default();
    for event in events {
        step(&mut session, event);
    }
    session
}

fn answer(text: &str) -> Block {
    Block::Answer(text.into())
}

fn call(id: &str, input: &str) -> Block {
    Block::Tool {
        call: id.into(),
        name: "bash".into(),
        input: input.into(),
    }
}

fn running() -> Vec<Event> {
    vec![
        Event::Submit("go".into()),
        Event::PromptAnswered(PromptAnswer::Started),
        Event::RunStarted,
    ]
}

/// The items as text, one per line, so that a test can state all of them.
fn lines(session: &Session) -> Vec<String> {
    let line = |item: &Item| match item {
        Item::User(text) => format!("user {}", text.as_str()),
        Item::Answer(text, progress) => format!("answer {progress:?} {}", text.as_str()),
        Item::Thinking(text, progress) => format!("thinking {progress:?} {}", text.as_str()),
        Item::Tool(tool) => format!(
            "tool {:?} {} {} -> {}",
            tool.state,
            tool.name.as_str(),
            tool.input.as_str(),
            tool.output.as_str()
        ),
        Item::Dismissed(text) => format!("dismissed {}", text.as_str()),
        Item::Notice(text) => format!("notice {}", text.as_str()),
        Item::Problem(text) => format!("problem {}", text.as_str()),
        Item::HarnessStderr(text) => format!("stderr {}", text.as_str()),
        Item::Announcement(text) => format!("announcement {}", text.as_str()),
    };
    session
        .transcript()
        .iter()
        .map(|(_, item)| line(item))
        .collect()
}

#[test]
fn cp08_prompt_sent_before_an_abort_still_runs() {
    let mut session = after([Event::Submit("go".into())]);
    assert_eq!(step(&mut session, Event::Abort), [Effect::SendAbort]);
    // The harness confirms the abort first and starts the prompt afterwards.
    assert_eq!(step(&mut session, Event::AbortConfirmed), []);
    assert_eq!(session.turn(), Turn::Stopping);
    let late = Event::PromptAnswered(PromptAnswer::Started);
    assert_eq!(step(&mut session, late), [Effect::SendAbort]);
    step(&mut session, Event::RunStarted);
    step(&mut session, Event::RunSettled);
    assert_eq!(session.turn(), Turn::Stopping);
    step(&mut session, Event::AbortConfirmed);
    assert_eq!(session.turn(), Turn::Idle);
}

#[test]
fn cp08_queued_prompt_runs_after_an_abort() {
    let mut session = after(running());
    step(&mut session, Event::Submit("next".into()));
    assert_eq!(step(&mut session, Event::Abort), [Effect::SendAbort]);
    let late = Event::PromptAnswered(PromptAnswer::Queued);
    assert_eq!(step(&mut session, late), [Effect::SendAbort]);
    step(&mut session, Event::RunSettled);
    step(&mut session, Event::AbortConfirmed);
    assert_eq!(session.turn(), Turn::Stopping);
    step(&mut session, Event::AbortConfirmed);
    assert_eq!(session.turn(), Turn::Idle);
}

#[test]
fn cp08_abort_is_dropped_while_the_harness_claims_to_rest() {
    let mut session = after(running());
    step(&mut session, Event::RunSettled);
    assert_eq!(session.turn(), Turn::Idle);
    assert_eq!(step(&mut session, Event::Abort), [Effect::SendAbort]);
    // So the time limit of an abort counts here too.
    assert_eq!(session.turn(), Turn::Stopping);
    step(&mut session, Event::AbortConfirmed);
    assert_eq!(session.turn(), Turn::Idle);
}

#[test]
fn cp08_prompt_leaves_while_stopping_or_ended() {
    let mut session = after(running());
    step(&mut session, Event::Abort);
    assert_eq!(step(&mut session, Event::Submit("more".into())), []);
    step(&mut session, Event::HarnessExited);
    assert_eq!(step(&mut session, Event::Submit("more".into())), []);
    assert_eq!(step(&mut session, Event::Abort), []);
    step(&mut session, Event::RunStarted);
    assert_eq!(session.turn(), Turn::Ended);
}

#[test]
fn cp09_session_looks_busy_when_nothing_runs_or_idle_when_something_does() {
    let mut session = after([Event::Submit("a".into()), Event::Submit("b".into())]);
    step(&mut session, Event::PromptAnswered(PromptAnswer::Handled));
    assert_eq!(session.turn(), Turn::Waiting);
    let refused = PromptAnswer::Refused("no model".into());
    step(&mut session, Event::PromptAnswered(refused));
    assert_eq!(session.turn(), Turn::Idle);
    assert_eq!(lines(&session), ["problem no model"]);

    // The second prompt is still on its way when the first run ends.
    let mut session = after(running());
    step(&mut session, Event::Submit("b".into()));
    step(&mut session, Event::RunSettled);
    assert_eq!(session.turn(), Turn::Waiting);
    step(&mut session, Event::PromptAnswered(PromptAnswer::Started));
    assert_eq!(session.turn(), Turn::Running);
    step(&mut session, Event::RunSettled);
    assert_eq!(session.turn(), Turn::Idle);

    // An extension can start a run without a prompt.
    step(&mut session, Event::RunStarted);
    assert_eq!(session.turn(), Turn::Running);
    assert_eq!(step(&mut session, Event::Abort), [Effect::SendAbort]);
}

#[test]
fn cp09_turn_with_a_tool_is_misread() {
    let mut session = after(running());
    for event in [
        Event::UserMessage("go".into()),
        Event::MessageStarted,
        Event::BlockStarted {
            block: 0,
            content: Block::Thinking(String::new()),
        },
        Event::BlockGrew {
            block: 0,
            text: "hm".into(),
        },
        Event::BlockFinished {
            block: 0,
            content: Block::Thinking("hmm".into()),
        },
        Event::BlockStarted {
            block: 1,
            content: call("c1", ""),
        },
        Event::BlockGrew {
            block: 1,
            text: "{\"command\"".into(),
        },
    ] {
        step(&mut session, event);
    }
    assert_eq!(
        lines(&session),
        [
            "user go",
            "thinking Streaming hmm",
            "tool Requested bash {\"command\" -> "
        ]
    );
    for event in [
        Event::MessageFinished {
            blocks: vec![Block::Thinking("hmm".into()), call("c1", "{}")],
            end: MessageEnd::Complete,
        },
        Event::ToolStarted {
            call: "c1".into(),
            name: "bash".into(),
            input: "{}".into(),
        },
        Event::ToolOutput {
            call: "c1".into(),
            output: "1\n".into(),
        },
        Event::ToolOutput {
            call: "c1".into(),
            output: "1\n2\n".into(),
        },
    ] {
        step(&mut session, event);
    }
    assert_eq!(
        lines(&session),
        [
            "user go",
            "thinking Complete hmm",
            "tool Running bash {} -> 1\n2\n"
        ]
    );
    let failed = Event::ToolFinished {
        call: "c1".into(),
        output: "exit 3".into(),
        failed: true,
    };
    step(&mut session, failed);
    assert_eq!(lines(&session)[2], "tool Failed bash {} -> exit 3");
}

#[test]
fn cp09_interrupted_message_looks_complete_or_stays_open() {
    let mut session = after(running());
    let blocks = || vec![answer("one"), answer("tw")];
    for event in [
        Event::MessageStarted,
        Event::BlockStarted {
            block: 0,
            content: answer(""),
        },
        Event::BlockStarted {
            block: 1,
            content: answer(""),
        },
        Event::BlockGrew {
            block: 1,
            text: "two and more".into(),
        },
        Event::MessageFinished {
            blocks: blocks(),
            end: MessageEnd::Cut,
        },
        // Never streamed, as after a provider error.
        Event::MessageStarted,
        Event::MessageFinished {
            blocks: vec![answer(""), answer("x")],
            end: MessageEnd::Failed("529 overloaded".into()),
        },
        // Neither of these is ever finished.
        Event::MessageStarted,
        Event::BlockStarted {
            block: 0,
            content: answer("half"),
        },
        Event::BlockStarted {
            block: 1,
            content: call("c1", "{"),
        },
        Event::RunSettled,
    ] {
        step(&mut session, event);
    }
    assert_eq!(
        lines(&session),
        [
            "answer Complete one",
            "answer Cut tw",
            "answer Cut x",
            "problem 529 overloaded",
            "answer Cut half",
            "tool Cut bash { -> ",
        ]
    );
}

#[test]
fn cp09_session_that_continues_waits_for_the_harness_before_it() {
    let mut session = after(running());
    for event in [
        Event::MessageStarted,
        Event::BlockStarted {
            block: 0,
            content: answer("half"),
        },
        Event::BlockStarted {
            block: 1,
            content: call("c1", "{}"),
        },
        Event::Abort,
    ] {
        step(&mut session, event);
    }
    let mut session = session.resumed();
    assert_eq!(session.turn(), Turn::Idle);
    let before = ["answer Cut half", "tool Cut bash {} -> "];
    assert_eq!(lines(&session), before);

    // Neither the prompt nor the abort from before counts, and nothing reopens the items.
    let prompt = Effect::SendPrompt("next".into());
    assert_eq!(step(&mut session, Event::Submit("next".into())), [prompt]);
    step(&mut session, Event::PromptAnswered(PromptAnswer::Handled));
    assert_eq!(session.turn(), Turn::Idle);
    assert_eq!(lines(&session), before);
}

#[test]
fn cp09_unanswered_dialog_holds_the_harness() {
    let mut session = Session::default();
    let dialog = Event::DialogOpened {
        id: "d1".into(),
        title: "Sure?".into(),
    };
    assert_eq!(
        step(&mut session, dialog),
        [Effect::DismissDialog { id: "d1".into() }]
    );
    assert_eq!(lines(&session), ["dismissed Sure?"]);
}

#[test]
fn cp09_endless_output_fills_memory() {
    const MIB: usize = 1 << 20;
    let mut session = after([
        Event::MessageStarted,
        Event::BlockStarted {
            block: 0,
            content: answer(""),
        },
    ]);
    for _ in 0..3 {
        // Three bytes each, so that the limit falls inside a character.
        step(
            &mut session,
            Event::BlockGrew {
                block: 0,
                text: "가".repeat(MIB / 4),
            },
        );
    }
    let (_, item) = session.transcript().iter().next().unwrap();
    let Item::Answer(text, _) = item else {
        panic!("{item:?}")
    };
    assert!(
        text.as_str().len() <= MIB + MIB / 100,
        "{}",
        text.as_str().len()
    );
    assert!(text.as_str().len() > MIB - 100);
    // Broken lines are inserted, so count the letters.
    let letters = text.as_str().matches('가').count() * 3;
    assert_eq!(letters + text.dropped(), 3 * 3 * (MIB / 4));

    // Many items: the oldest go, and what is left keeps its name.
    for n in 0..40_u32 {
        step(
            &mut session,
            Event::Notice(format!("{n} {}", "x".repeat(MIB / 2))),
        );
    }
    let (last, _) = session.transcript().iter().next_back().unwrap();
    let kept: usize = session.transcript().iter().count();
    assert!((28..=32).contains(&kept), "{kept}");
    assert_eq!(session.transcript().forgotten(), 41 - kept as u64);
    let Some(Item::Notice(text)) = session.transcript().get(last) else {
        panic!("the last notice is gone")
    };
    assert!(text.as_str().starts_with("39 x"));

    // Empty items and calls that never end cost memory too.
    let mut session = Session::default();
    for n in 0..100_000_u32 {
        if n == 2000 {
            // Still all there, and only so many of them open.
            let open = |(_, item): &(_, &Item)| item.is_open();
            assert_eq!(session.transcript().iter().count(), 2000);
            assert_eq!(session.transcript().iter().filter(open).count(), 1024);
        }
        let started = Event::ToolStarted {
            call: n.to_string(),
            name: String::new(),
            input: String::new(),
        };
        step(&mut session, started);
    }
    assert!(session.transcript().iter().count() < 80_000);

    // The name of a call is kept beside the transcript while the call is open.
    let mut session = Session::default();
    let started = Event::ToolStarted {
        call: "x".repeat(MIB),
        name: "bash".into(),
        input: String::new(),
    };
    step(&mut session, started);
    assert_eq!(lines(&session), ["tool Cut bash  -> "]);
}

#[test]
fn cp10_raw_text_gets_into_the_session() {
    let raw = "\u{1b}[31m";
    let mut session = Session::default();
    for event in [
        Event::UserMessage(raw.into()),
        Event::Notice(raw.into()),
        Event::Problem(raw.into()),
        Event::DialogOpened {
            id: "d".into(),
            title: raw.into(),
        },
        Event::PromptAnswered(PromptAnswer::Refused(raw.into())),
        Event::BlockStarted {
            block: 0,
            content: Block::Thinking(raw.into()),
        },
        Event::BlockGrew {
            block: 0,
            text: raw.into(),
        },
        Event::ToolStarted {
            call: "c".into(),
            name: raw.into(),
            input: raw.into(),
        },
        Event::ToolOutput {
            call: "c".into(),
            output: raw.into(),
        },
        Event::MessageFinished {
            blocks: Vec::new(),
            end: MessageEnd::Failed(raw.into()),
        },
    ] {
        step(&mut session, event);
    }
    let all = lines(&session).join("\n");
    assert!(!all.contains('\u{1b}'));
    assert_eq!(all.matches('␛').count(), 11, "{all}");
}

fn any_block() -> impl Strategy<Value = Block> {
    prop_oneof![
        "[a-c]{0,3}".prop_map(Block::Answer),
        "[a-c]{0,3}".prop_map(Block::Thinking),
        "[x-z]".prop_map(|id| call(&id, "{}")),
    ]
}

/// Any event in any order, as code inside the sandbox can forge them.
fn any_event() -> impl Strategy<Value = Event> {
    let id = || "[x-z]";
    let block = 0..3_u32;
    prop_oneof![
        Just(Event::Submit("p".into())),
        Just(Event::Abort),
        Just(Event::AbortConfirmed),
        Just(Event::RunStarted),
        Just(Event::RunSettled),
        Just(Event::MessageStarted),
        prop_oneof![
            Just(PromptAnswer::Started),
            Just(PromptAnswer::Queued),
            Just(PromptAnswer::Handled),
            Just(PromptAnswer::Refused("no".into())),
        ]
        .prop_map(Event::PromptAnswered),
        (block.clone(), any_block())
            .prop_map(|(block, content)| Event::BlockStarted { block, content }),
        (block.clone(), "[a-c]{0,3}").prop_map(|(block, text)| Event::BlockGrew { block, text }),
        (block, any_block()).prop_map(|(block, content)| Event::BlockFinished { block, content }),
        (vec(any_block(), 0..4), any::<bool>()).prop_map(|(blocks, whole)| {
            let end = if whole {
                MessageEnd::Complete
            } else {
                MessageEnd::Cut
            };
            Event::MessageFinished { blocks, end }
        }),
        id().prop_map(|call| Event::ToolStarted {
            call,
            name: "t".into(),
            input: "{}".into()
        }),
        id().prop_map(|call| Event::ToolOutput {
            call,
            output: "o".into()
        }),
        (id(), any::<bool>()).prop_map(|(call, failed)| Event::ToolFinished {
            call,
            output: "done".into(),
            failed
        }),
    ]
}

proptest! {
    #![proptest_config(Config { failure_persistence: None, ..Config::default() })]

    #[test]
    fn cp09_closed_item_changes_or_open_item_outlives_its_run(events in vec(any_event(), 0..60)) {
        let mut session = Session::default();
        let mut closed = BTreeMap::new();
        for event in events {
            let settled = event == Event::RunSettled;
            step(&mut session, event.clone());
            for (id, item) in session.transcript().iter() {
                if let Some(before) = closed.get(&id) {
                    prop_assert_eq!(before, item, "after {:?}", event);
                } else if !item.is_open() {
                    closed.insert(id, item.clone());
                }
                prop_assert!(!(settled && item.is_open()), "{:?}", item);
            }
        }
    }

    #[test]
    fn cp08_forged_events_bring_a_prompt_out_while_stopping(events in vec(any_event(), 0..60)) {
        let mut session = Session::default();
        for event in events {
            let before = session.turn();
            let effects = step(&mut session, event.clone());
            let sent = effects.iter().any(|effect| matches!(effect, Effect::SendPrompt(_)));
            prop_assert_eq!(sent, event == Event::Submit("p".into()) && before != Turn::Stopping);
        }
    }
}
