//! CP-08, CP-09 and CP-10 in the session state. Each name says what is broken when it fails.

use std::collections::{BTreeMap, BTreeSet};

use piecrust_core::makers::MAKERS;
use piecrust_core::status::{
    Command, CommandOrigin, Compacted, Compacting, Context, Effort, Model, Order, Question, Report,
    Retry, Step, Usage, tokens,
};
use piecrust_core::{
    Block, Effect, Event, Item, MessageEnd, PromptAnswer, Session, Source, Text, Turn, search, step,
};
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
        Event::PromptAnswered(0, PromptAnswer::Started),
        Event::RunStarted,
    ]
}

/// The same, and the harness has reported the message.
fn taken() -> impl Iterator<Item = Event> {
    running()
        .into_iter()
        .chain([Event::UserMessage("go".into())])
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
    let late = Event::PromptAnswered(0, PromptAnswer::Started);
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
    let late = Event::PromptAnswered(1, PromptAnswer::Queued);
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
    step(
        &mut session,
        Event::PromptAnswered(0, PromptAnswer::Handled),
    );
    assert_eq!(session.turn(), Turn::Waiting);
    let refused = PromptAnswer::Refused("no model".into());
    step(&mut session, Event::PromptAnswered(1, refused));
    assert_eq!(session.turn(), Turn::Idle);
    assert_eq!(lines(&session), ["problem no model"]);

    // The second prompt is still on its way when the first run ends.
    let mut session = after(running());
    step(&mut session, Event::Submit("b".into()));
    step(&mut session, Event::RunSettled);
    assert_eq!(session.turn(), Turn::Waiting);
    step(
        &mut session,
        Event::PromptAnswered(1, PromptAnswer::Started),
    );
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
    let mut session = after(taken());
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
            "user go",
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
    let mut session = after(taken());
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
    let before = ["user go", "answer Cut half", "tool Cut bash {} -> "];
    assert_eq!(lines(&session), before);

    // Neither the prompt nor the abort from before counts, and nothing reopens the items.
    let prompt = Effect::SendPrompt(0, "next".into());
    assert_eq!(step(&mut session, Event::Submit("next".into())), [prompt]);
    step(
        &mut session,
        Event::PromptAnswered(0, PromptAnswer::Handled),
    );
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

fn asked(id: &str, question: &str, choices: &[&str]) -> Event {
    Event::Asked {
        id: id.into(),
        question: question.into(),
        choices: choices.iter().map(|&choice| choice.into()).collect(),
    }
}

fn reply(id: &str, answer: Option<&str>) -> Event {
    Event::Reply {
        id: id.into(),
        answer: answer.map(str::to_owned),
    }
}

fn question(session: &Session) -> Option<&str> {
    session.question().map(|asked| asked.id.as_str())
}

#[test]
fn cp09_question_outlives_its_run_or_takes_two_answers() {
    let dismissed = |id: &str| [Effect::DismissDialog { id: id.into() }];
    // Without a run there is nothing that waits for an answer.
    let mut idle = Session::default();
    assert_eq!(step(&mut idle, asked("q", "Now?", &[])), dismissed("q"));
    assert_eq!(lines(&idle), ["dismissed Now?"]);
    assert_eq!(question(&idle), None);

    // A command of an extension asks before any run, and waits for nobody.
    let mut command = after([Event::Submit("/ask".into())]);
    assert_eq!(step(&mut command, asked("q", "Sure?", &[])), dismissed("q"));

    let mut session = after(running());
    assert_eq!(step(&mut session, asked("q1", "Which?", &["a"])), []);
    assert_eq!(question(&session), Some("q1"));
    // One at a time, or an answer could go to a question that was not seen.
    assert_eq!(step(&mut session, asked("q2", "Or?", &[])), dismissed("q2"));
    assert_eq!(step(&mut session, reply("q2", Some("a"))), []);
    assert_eq!(question(&session), Some("q1"));
    let value = "a".into();
    let answered = Effect::AnswerDialog {
        id: "q1".into(),
        value,
    };
    assert_eq!(step(&mut session, reply("q1", Some("a"))), [answered]);
    assert_eq!(step(&mut session, reply("q1", Some("a"))), []);
    step(&mut session, asked("q3", "Again?", &[]));
    assert_eq!(step(&mut session, reply("q3", None)), dismissed("q3"));

    for end in [Event::Abort, Event::RunSettled, Event::HarnessExited] {
        let mut session = after(running());
        step(&mut session, asked("q", "Which?", &[]));
        step(&mut session, end.clone());
        assert_eq!(question(&session), None, "{end:?}");
        assert_eq!(step(&mut session, reply("q", Some("a"))), [], "{end:?}");
    }
}

#[test]
fn cp09_question_of_any_size_or_shape_is_kept() {
    let mut session = after(running());
    let long = "가".repeat(10_000);
    let choices = ["1\n2\r3", &long, "\u{202e}c", "4", "5"];
    step(&mut session, asked("q", &long, &choices));
    let kept = session.question().unwrap();
    assert!((1 << 10..=2 << 10).contains(&kept.text.as_str().len()));
    let choices: Vec<_> = kept.choices.iter().map(Text::as_str).collect();
    let [first, second, third, fourth] = choices[..] else {
        panic!("{choices:?}");
    };
    // Each choice stays on its own line, and nothing turns the reading direction.
    assert_eq!((first, fourth), ("1 2 3", "4"));
    assert!(second.len() <= 400 && second.starts_with('가'));
    assert!(!third.contains('\u{202e}'), "{third:?}");
}

#[test]
fn cp08_command_of_the_user_cannot_be_stopped_or_is_never_closed() {
    let shell = || Event::Shell("make".into());
    let done = |failed, cancelled| Event::ShellDone {
        output: "out".into(),
        failed,
        cancelled,
    };
    let mut session = Session::default();
    assert!(!session.works());
    assert_eq!(
        step(&mut session, shell()),
        [Effect::SendShell("make".into())]
    );
    assert_eq!(lines(&session), ["tool Running ! make -> "]);
    // It is no run, and it can be stopped like one. One at a time.
    assert!(session.works() && session.shell_runs() && !session.takes_shell());
    assert_eq!(session.turn(), Turn::Idle);
    assert_eq!(step(&mut session, shell()), []);
    // A run that ends meanwhile leaves it open.
    step(&mut session, Event::RunSettled);
    assert!(session.shell_runs());
    let stopped = step(&mut session, Event::Abort);
    assert_eq!(stopped, [Effect::SendAbort, Effect::SendAbortShell]);
    // pi may have dropped the first one, when it came before the command had started.
    assert_eq!(
        step(&mut session, Event::AbortConfirmed),
        [Effect::SendAbortShell]
    );
    step(&mut session, done(false, true));
    assert_eq!((session.turn(), session.works()), (Turn::Idle, false));
    assert_eq!(lines(&session), ["tool Cut ! make -> out"]);

    for (failed, state) in [(false, "Succeeded"), (true, "Failed")] {
        let mut session = after([shell(), done(failed, false)]);
        assert_eq!(lines(&session), [format!("tool {state} ! make -> out")]);
        assert!(session.takes_shell(), "{state}");
        // What comes late changes nothing.
        step(&mut session, done(!failed, true));
        assert_eq!(lines(&session), [format!("tool {state} ! make -> out")]);
    }

    // With the harness it goes, also for the one that starts next.
    let exited = after([shell(), Event::HarnessExited]);
    assert_eq!(lines(&exited), ["tool Cut ! make -> "]);
    assert!(!exited.shell_runs());
    let resumed = after([shell()]).resumed();
    assert_eq!(lines(&resumed), ["tool Cut ! make -> "]);
    assert!(!resumed.shell_runs());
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
    let mut seen = Vec::new();
    for n in 0..40_u32 {
        step(
            &mut session,
            Event::Notice(format!("{n} {}", "x".repeat(MIB / 2))),
        );
        seen.extend(session.transcript().iter().next_back().map(|(id, _)| id));
    }
    let (last, _) = session.transcript().iter().next_back().unwrap();
    let kept: usize = session.transcript().iter().count();
    assert!((28..=32).contains(&kept), "{kept}");
    assert_eq!(session.transcript().forgotten(), 41 - kept as u64);
    // Both ways from any item, also one that is forgotten or not there yet.
    let transcript = session.transcript();
    let all: Vec<_> = transcript.iter().map(|(id, _)| id).collect();
    for at in seen.into_iter().chain([transcript.next_id()]) {
        let (mut before, after): (Vec<_>, Vec<_>) = all.iter().partition(|id| **id < at);
        before.reverse();
        let from: Vec<_> = transcript.from(at).map(|(id, _)| id).collect();
        let earlier: Vec<_> = transcript.before(at).map(|(id, _)| id).collect();
        assert_eq!((from, earlier), (after, before), "{at:?}");
    }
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
        Event::Submit("go".into()),
        Event::PromptAnswered(0, PromptAnswer::Refused(raw.into())),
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

fn report(session: &mut Session, report: Report) -> Vec<Effect> {
    step(session, Event::Reported(report))
}

fn order(session: &mut Session, order: Order) -> Vec<Effect> {
    step(session, Event::Ordered(order))
}

fn model(id: &str) -> Model {
    Model {
        id: Text::new(id),
        name: Text::new("M"),
    }
}

#[test]
fn cp16_order_reaches_the_harness_that_it_does_not_offer() {
    let mut session = Session::default();
    let to = |id: &str| Order::Model(id.into());
    let high = Order::Effort(Effort::High);
    // Nothing is known yet.
    assert_eq!(order(&mut session, to("a")), []);
    assert_eq!(order(&mut session, high.clone()), []);
    report(&mut session, Report::Models(vec![model("a"), model("b")]));
    report(
        &mut session,
        Report::Efforts(vec![Effort::Off, Effort::High]),
    );
    assert_eq!(order(&mut session, to("c")), []);
    assert_eq!(order(&mut session, Order::Effort(Effort::Max)), []);
    assert_eq!(order(&mut session, to("b")), [Effect::Order(to("b"))]);
    // It takes them during a run too, and from then on.
    step(&mut session, Event::RunStarted);
    assert_eq!(
        order(&mut session, high.clone()),
        [Effect::Order(high.clone())]
    );
    // The order itself changes nothing on the screen: the harness may refuse it.
    assert_eq!(
        (session.status().effort, &session.status().model),
        (None, &None)
    );
    // Only then can it tell which efforts the new model has.
    assert_eq!(
        report(&mut session, Report::Switched),
        [Effect::Ask(Question::Uses), Effect::Ask(Question::Usage)]
    );
    let uses = Report::Uses {
        model: Some(model("b")),
        effort: Effort::Low,
    };
    report(&mut session, uses);
    report(&mut session, Report::Effort(Effort::High));
    assert_eq!(session.status().model, Some(model("b")));
    assert_eq!(session.status().effort, Some(Effort::High));
    step(&mut session, Event::HarnessExited);
    assert_eq!(order(&mut session, high), []);
    // The next harness says all of it anew.
    assert_eq!(session.resumed().status(), Session::default().status());
}

#[test]
fn cp16_prompt_is_lost_in_a_compaction_or_the_compaction_cannot_be_stopped() {
    let mut session = after(taken());
    // It would end the run.
    assert_eq!(order(&mut session, Order::Compact), []);
    step(&mut session, Event::RunSettled);
    let compact = [Effect::Order(Order::Compact)];
    assert_eq!(order(&mut session, Order::Compact), compact);
    // Before the harness has said a word of it.
    assert!(!session.takes_prompts() && session.works());
    assert_eq!(
        session.status().work().as_deref(),
        Some("앞의 대화를 요약하는 중")
    );
    assert_eq!(step(&mut session, Event::Submit("p".into())), []);
    assert_eq!(order(&mut session, Order::Compact), []);
    report(&mut session, Report::Compacting(Compacting::Ordered));
    let done = Report::Compacted(Compacted::Done {
        before: 48_200,
        after: Some(6_100),
    });
    assert_eq!(
        report(&mut session, done),
        [Effect::Ask(Question::Usage)],
        "the old use of the context stays on the screen"
    );
    assert_eq!(
        lines(&session),
        [
            "user go",
            "notice 앞의 대화를 요약해 줄였습니다. 전 48.2k 토큰, 지금 약 6.1k"
        ]
    );
    assert!(session.takes_prompts() && !session.works());
    assert_eq!(session.status().work(), None);

    let failed = Report::Compacted(Compacted::Failed("too small".into()));
    order(&mut session, Order::Compact);
    report(&mut session, failed);
    // The answer to the command says it again.
    report(&mut session, Report::Compacted(Compacted::Stopped));
    assert_eq!(lines(&session)[2..], ["problem too small"]);
    assert!(session.takes_prompts());

    // The harness never says that it is over.
    order(&mut session, Order::Compact);
    assert_eq!(step(&mut session, Event::Abort), [Effect::SendAbort]);
    assert!(!session.works(), "it is being stopped");
    step(&mut session, Event::AbortConfirmed);
    assert_eq!(session.turn(), Turn::Idle);
    assert!(session.takes_prompts());

    // One that the harness begins by itself belongs to a run, and prompts wait for that.
    step(&mut session, Event::RunStarted);
    report(&mut session, Report::Compacting(Compacting::Full));
    assert!(session.takes_prompts() && session.works());
    step(&mut session, Event::HarnessExited);
    assert!(!session.works());
    assert_eq!(session.status().compacting, None);
}

#[test]
fn cp16_status_stays_after_what_it_tells_of() {
    let mut session = after(running());
    let retry = Retry {
        attempt: 1,
        most: 3,
        reason: Text::new("529"),
    };
    for ends in [
        Event::Reported(Report::Retried),
        Event::RunSettled,
        Event::HarnessExited,
    ] {
        report(&mut session, Report::Retrying(retry.clone()));
        assert_eq!(session.status().retry, Some(retry.clone()));
        let work = session.status().work();
        assert_eq!(work.as_deref(), Some("모델에 다시 묻는 중 1/3"));
        step(&mut session, ends);
        assert_eq!(session.status().retry, None);
    }
    // The harness counts for each message and again at the end, when nothing changes any more.
    let mut session = after(running());
    let message = Event::MessageFinished {
        blocks: Vec::new(),
        end: MessageEnd::Complete,
    };
    let usage = [Effect::Ask(Question::Usage)];
    assert_eq!(step(&mut session, message), usage);
    assert_eq!(step(&mut session, Event::RunSettled), usage);
}

#[test]
fn cp16_number_of_tokens_is_misread() {
    let words = [0, 999, 1_000, 12_345, 999_999, 1_250_000].map(tokens);
    assert_eq!(words, ["0", "999", "1.0k", "12.3k", "999.9k", "1.2M"]);
    let percent = |tokens, window| Context { tokens, window }.percent();
    assert_eq!(percent(Some(50_100), 200_000), Some(25));
    assert_eq!(percent(Some(1), 0), None);
    assert_eq!(percent(None, 200_000), None);
    let mut usage = Usage {
        input: 1_000,
        output: 2,
        cache_read: 3,
        cache_write: 4,
        context: Some(Context {
            tokens: Some(50_100),
            window: 200_000,
        }),
    };
    assert_eq!(
        usage.lines(),
        [
            "컨텍스트 25%, 200.0k 토큰 중 50.1k",
            "입력 1.0k, 출력 2",
            "캐시 읽기 3, 쓰기 4",
        ]
    );
    // After a compaction.
    let window = 200_000;
    let tokens = None;
    usage.context = Some(Context { tokens, window });
    assert!(usage.lines()[0].contains("다음 답이 오면"));
    assert!(!usage.lines()[0].contains('%'));
    usage.context = None;
    assert_eq!(usage.lines().len(), 2);
}

#[test]
fn cp10_what_comes_from_inside_looks_checked() {
    let (outside, inside) = (Source::Outside, Source::Inside);
    assert!(outside.label().contains("샌드박스 밖에서 확인"));
    assert!(outside.words().contains("밖에서 확인한"));
    assert!(inside.label().contains("샌드박스 안의"));
    assert!(inside.words().contains("안에서 온") && inside.words().contains("믿지 마세요"));
}

#[test]
fn cp16_two_efforts_have_the_same_name() {
    let efforts = [
        Effort::Off,
        Effort::Minimal,
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ];
    let names = efforts.map(Effort::words);
    assert_eq!(BTreeSet::from(names).len(), names.len());
}

#[test]
fn cp09_status_from_inside_grows_without_end() {
    let mut session = Session::default();
    let note = |key: &str, text: Option<String>| Report::Note {
        key: key.into(),
        text,
    };
    for n in 0..100 {
        report(
            &mut session,
            note(&n.to_string(), Some("가".repeat(1 << 20))),
        );
    }
    let status = session.status();
    assert_eq!(status.notes().count(), 32);
    let long = |(_, text): (_, &Text)| text.as_str().len();
    let longest = status.notes().map(long).max();
    assert!(longest.is_some_and(|longest| (16_000..17_000).contains(&longest)));
    // What is there can still change and go, and then there is room again.
    report(&mut session, note("0", Some("\u{1b}[2J".into())));
    report(&mut session, note("1", None));
    report(&mut session, note("new", Some("n".into())));
    report(&mut session, note("newer", Some("n".into())));
    report(&mut session, note(&"k".repeat(65), None));
    let status = session.status();
    assert_eq!(status.note("0").map(Text::as_str), Some("␛[2J"));
    assert_eq!(status.note("new").map(Text::as_str), Some("n"));
    assert_eq!((status.note("1"), status.note("newer")), (None, None));
    let mut other = Session::default();
    report(&mut other, note(&"k".repeat(65), Some("n".into())));
    assert_eq!(other.status().notes().count(), 0);
    report(&mut other, note(&"k".repeat(64), Some("n".into())));
    assert_eq!(other.status().notes().count(), 1);

    let long = "m".repeat(201);
    let models: Vec<Model> = (0..100).map(|n| model(&n.to_string())).collect();
    report(
        &mut session,
        Report::Models([vec![model(&long), model("")], models].concat()),
    );
    assert_eq!(session.status().models.len(), 96);
    assert_eq!(session.status().models[0], model("0"));
    let uses = Report::Uses {
        model: Some(model(&long)),
        effort: Effort::Off,
    };
    report(&mut session, uses);
    assert_eq!(session.status().model, None);
    report(&mut session, Report::Efforts(vec![Effort::Max; 1000]));
    assert_eq!(session.status().efforts.len(), 7);
    let retry = Retry {
        attempt: 1,
        most: 1,
        reason: Text::new(&"r".repeat(1 << 20)),
    };
    report(&mut session, Report::Retrying(retry));
    let retry = session.status().retry.as_ref().unwrap();
    assert!(retry.reason.as_str().len() < 17_000);

    let command = |name: &str| Command {
        origin: CommandOrigin::Harness,
        name: Text::new(name),
        about: Text::new(&"a".repeat(1_000)),
    };
    // It could not be told from a path or from what follows it.
    let mut commands = ["", "a/b", "a b", &long].map(command).to_vec();
    commands.extend((0..1000).map(|n| command(&n.to_string())));
    report(&mut session, Report::Commands(commands));
    let commands = &session.status().commands;
    assert_eq!((commands.len(), commands[0].name.as_str()), (128, "0"));
    assert!(commands[0].about.as_str().len() <= 200);
}

fn note(session: &mut Session, key: &str, text: &str) {
    let note = Report::Note {
        key: key.into(),
        text: Some(text.into()),
    };
    assert_eq!(report(session, note), []);
}

#[test]
fn cp19_session_plans_or_stops_planning_without_the_user() {
    let mut session = Session::default();
    // The word of the harness alone neither begins it nor shows a plan.
    note(&mut session, "plan", "1. forged");
    assert!(!session.plans() && session.proposal().is_none() && session.aim().is_none());
    assert!(!session.takes(&Order::RefusePlan) && !session.takes(&Order::Plan(false)));

    // The harness is not told. What it had put there before is gone.
    assert_eq!(order(&mut session, Order::Plan(true)), []);
    assert!(session.plans() && session.proposal().is_none());
    assert_eq!(session.aim().as_deref(), Some("계획 모드"));
    assert!(!session.takes(&Order::Plan(true)) && !session.takes(&Order::RefusePlan));
    note(&mut session, "plan", "1. x");
    assert_eq!(session.proposal().map(Text::as_str), Some("1. x"));
    assert!(session.aim().unwrap().contains("기다립니다"));
    // The stop of a job is no answer to the plan.
    let mut stopped = session.clone();
    step(&mut stopped, Event::Submit("/piecrust-job-stop 1".into()));
    assert_eq!(stopped.proposal().map(Text::as_str), Some("1. x"));

    // It goes on in the next process, with the plan that waits.
    for event in running().into_iter().chain([Event::HarnessExited]) {
        step(&mut session, event);
    }
    assert!(!session.takes(&Order::Plan(false)));
    let mut session = session.resumed();
    assert!(session.plans());
    // The prompt of the run was an answer to the first plan.
    assert_eq!(session.proposal(), None);
    note(&mut session, "plan", "2. y");
    let mut session = session.resumed();
    assert_eq!(session.proposal().map(Text::as_str), Some("2. y"));

    assert_eq!(order(&mut session, Order::RefusePlan), []);
    assert!(session.plans() && session.proposal().is_none());
    note(&mut session, "plan", "3. z");
    assert_eq!(order(&mut session, Order::Plan(false)), []);
    assert!(!session.plans() && !session.resumed().plans());
}

#[test]
fn cp27_state_searches_without_the_user_or_in_the_next_process() {
    let order = |by: Option<&str>| Order::Search(by.map(str::to_owned));
    let mut session = Session::default();
    // Until the harness has listed models, nobody is known to search, and no key to be missing.
    assert_eq!(
        (search::switch(&session), search::missing(&session)),
        (None, None)
    );
    assert!(!session.takes(&order(Some("anthropic"))));
    report(
        &mut session,
        Report::Models(vec![model("claude-sonnet-5-5")]),
    );
    let off = search::switch(&session).unwrap();
    // Who gets the words is what the user reads, and no other maker does.
    assert!(!off.on && off.about.contains("Anthropic") && off.about.contains("Brave Search"));
    assert_eq!(off.order, order(Some("anthropic")));
    assert!(session.takes(&off.order) && session.takes(&order(None)));
    assert!(!session.takes(&order(Some("minimax"))) && !session.takes(&order(Some(""))));

    // Nothing goes to the harness, and it is not on before the session process says so.
    assert_eq!(step(&mut session, Event::Ordered(off.order)), []);
    assert_eq!((session.searches(), session.aim()), (None, None));
    assert_eq!(
        step(&mut session, Event::Searches(Some("Anthropic".into()))),
        []
    );
    assert_eq!(session.searches().map(Text::as_str), Some("Anthropic"));
    let on = search::switch(&session).unwrap();
    assert_eq!((on.on, on.order), (true, order(None)));
    note(&mut session, "todo", "- a");
    let line = "웹 검색 켜짐 (Anthropic) · 에이전트의 할 일 0/1";
    assert_eq!(session.aim().as_deref(), Some(line));

    assert_eq!(session.clone().resumed().searches(), None);
    let mut ended = session.clone();
    step(&mut ended, Event::HarnessExited);
    assert!(ended.searches().is_none() && !ended.takes(&order(None)));
    step(&mut session, Event::Searches(None));
    assert_eq!(session.searches(), None);

    // While the key is read it is not on yet, and the user can take it back.
    let mut waits = Session::default();
    step(&mut waits, Event::SearchAwaits("Anthropic".into()));
    assert!(waits.search_waits() && waits.searches().is_some());
    assert_eq!(waits.aim().as_deref(), Some("웹 검색 켜는 중 (Anthropic)"));
    for ends in [Event::Searches(None), Event::HarnessExited] {
        let mut waits = waits.clone();
        step(&mut waits, ends);
        assert!(!waits.search_waits() && waits.searches().is_none());
    }
    step(&mut waits, Event::Searches(Some("Anthropic".into())));
    assert!(!waits.search_waits() && waits.searches().is_some());
}

/// The user has read one name. By now the words would go to another company.
#[test]
fn cp27_order_for_another_company_than_the_one_that_would_search_is_taken() {
    let order = |by: &str| Order::Search(Some(by.to_owned()));
    let uses = |id: &str| Report::Uses {
        model: Some(model(id)),
        effort: Effort::Off,
    };
    let listed = |ids: &[&str]| Report::Models(ids.iter().map(|id| model(id)).collect());
    let mut session = Session::default();
    report(
        &mut session,
        listed(&["claude-sonnet-5-5", "gpt-6-luna", "MiniMax-M4"]),
    );
    // (the model in use, who searches beside it, by id and name, and who does not)
    for (used, id, name, other, others_name) in [
        (
            "claude-sonnet-5-5",
            "anthropic",
            "Anthropic",
            "openai",
            "OpenAI",
        ),
        ("gpt-6-luna", "openai", "OpenAI", "anthropic", "Anthropic"),
        ("MiniMax-M4", "anthropic", "Anthropic", "openai", "OpenAI"),
    ] {
        report(&mut session, uses(used));
        let taken = (session.takes(&order(id)), session.takes(&order(other)));
        assert_eq!(taken, (true, false), "{used}");
        let switch = search::switch(&session).unwrap();
        assert_eq!(switch.order, order(id), "{used}");
        let about = &switch.about;
        assert!(
            about.contains(name) && !about.contains(others_name),
            "{about}"
        );
        assert_eq!(search::missing(&session), None);
    }
    // Without a key of the one of the conversation, the other one does it.
    report(&mut session, listed(&["gpt-6-luna", "MiniMax-M4"]));
    assert!(session.takes(&order("openai")) && !session.takes(&order("anthropic")));

    report(&mut session, listed(&["MiniMax-M4"]));
    assert!(!session.takes(&order("openai")) && !session.takes(&order("anthropic")));
    assert_eq!(search::switch(&session), None);
    let why = "웹 검색에는 Anthropic이나 OpenAI의 API key가 있어야 합니다.";
    assert_eq!(search::missing(&session).as_deref(), Some(why));
    // A search that is on can be turned off all the same.
    step(&mut session, Event::Searches(Some("OpenAI".into())));
    let on = search::switch(&session).unwrap();
    assert_eq!((on.on, on.order), (true, Order::Search(None)));
    assert_eq!(search::missing(&session), None);
}

/// The harness lists them all to a user who has every key, and the menu takes only so many.
#[test]
fn cp30_model_of_the_table_is_missing_in_the_list() {
    let table = MAKERS.into_iter().flat_map(|maker| maker.models);
    let table: Vec<Model> = table
        .map(|known| Model {
            id: Text::new(known.id),
            name: Text::new(known.name),
        })
        .collect();
    let mut session = Session::default();
    report(&mut session, Report::Models(table.clone()));
    assert_eq!(session.status().models, table);
}

#[test]
fn cp12_list_of_what_is_to_do_is_misread() {
    let mut session = Session::default();
    note(
        &mut session,
        "todo",
        "x read\n> write a\n- test\n? odd\n가\n",
    );
    let steps = [
        (Step::Done, "read"),
        (Step::Doing, "write a"),
        (Step::Open, "test"),
    ];
    assert_eq!(session.status().todo(), steps);
    let line = "에이전트의 할 일 1/3 · 지금: write a";
    assert_eq!(session.aim().as_deref(), Some(line));
    order(&mut session, Order::Plan(true));
    assert_eq!(session.aim(), Some(format!("계획 모드 · {line}")));
    order(&mut session, Order::Plan(false));
    note(&mut session, "todo", "x read\n- test");
    assert_eq!(session.aim().as_deref(), Some("에이전트의 할 일 1/2"));
    // Nothing is left, so nothing is said beside the conversation.
    note(&mut session, "todo", "x read");
    assert_eq!((session.aim(), session.status().todo().len()), (None, 1));
    note(&mut session, "todo", &"- a\n".repeat(1000));
    assert_eq!(session.status().todo().len(), 50);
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
        Just(Event::Ordered(Order::Compact)),
        Just(Event::Reported(Report::Compacting(Compacting::Ordered))),
        Just(Event::Reported(Report::Compacted(Compacted::Stopped))),
        Just(Event::RunStarted),
        Just(Event::RunSettled),
        Just(Event::MessageStarted),
        (
            0..8_u64,
            prop_oneof![
                Just(PromptAnswer::Started),
                Just(PromptAnswer::Queued),
                Just(PromptAnswer::Handled),
                Just(PromptAnswer::Refused("no".into())),
            ]
        )
            .prop_map(|(number, answer)| Event::PromptAnswered(number, answer)),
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
            let before = (session.takes_prompts(), session.turn());
            let effects = step(&mut session, event.clone());
            let sent = effects.iter().any(|effect| matches!(effect, Effect::SendPrompt(..)));
            prop_assert_eq!(sent, event == Event::Submit("p".into()) && before.0);
            prop_assert!(!(sent && before.1 == Turn::Stopping));
        }
    }
}

#[test]
fn cp21_branch_keeps_what_came_after_the_message() {
    let mut session = after([
        Event::UserMessage("one".into()),
        Event::Notice("kept".into()),
        Event::Ordered(Order::Plan(true)),
        Event::UserMessage("two".into()),
        Event::Notice("cut".into()),
    ]);
    note(&mut session, "plan", "1. x");
    assert!(session.proposal().is_some());
    let ids = |session: &Session| -> Vec<_> {
        let items = session.transcript().iter();
        items.map(|(id, _)| id).collect()
    };
    let [one, notice, two, cut] = ids(&session)[..] else {
        panic!("{:?}", lines(&session));
    };
    // Only a message of the user can be branched before.
    assert_eq!(session.before(notice), None);
    let before = session.before(two).unwrap();
    assert_eq!(lines(&before), ["user one", "notice kept"]);
    assert_eq!(ids(&before), [one, notice]);
    assert_eq!(before.before(cut), None);
    assert!(before.plans() && before.proposal().is_none());
    assert_eq!(lines(&session.before(one).unwrap()), [""; 0]);
    // The session itself is as it was.
    assert_eq!(lines(&session).len(), 4);
}

#[test]
fn cp21_branch_keeps_the_ids_after_a_forgotten_beginning() {
    // More than the transcript holds.
    let long = "x".repeat(1 << 20);
    let said = (0..20).map(|at| Event::UserMessage(format!("{at} {long}")));
    let session = after(said);
    assert!(session.transcript().forgotten() > 0);
    let (last, _) = session.transcript().iter().next_back().unwrap();
    let before = session.before(last).unwrap();
    assert_eq!(
        before.transcript().forgotten(),
        session.transcript().forgotten()
    );
    assert!(
        before.transcript().iter().eq(session
            .transcript()
            .iter()
            .take_while(|(id, _)| *id != last))
    );
}

#[test]
fn issue_206_words_that_the_harness_never_took_are_lost_or_look_sent() {
    let sent = || after([Event::Submit("고쳐 줘".into())]);
    let marked = "announcement 에이전트가 이 메시지를 받았는지 알 수 없습니다. 다시 보내지 않았습니다.\n고쳐 줘";
    let started = || Event::PromptAnswered(0, PromptAnswer::Started);
    // The harness dies, before or after its answer. The user stops it first or not. It comes to
    // rest without the message. It refuses.
    let ends = [
        vec![Event::HarnessExited],
        vec![Event::Abort, Event::HarnessExited],
        vec![
            Event::Abort,
            started(),
            Event::AbortConfirmed,
            Event::AbortConfirmed,
        ],
        vec![started(), Event::HarnessExited],
        vec![started(), Event::RunStarted, Event::RunSettled],
        vec![Event::PromptAnswered(0, PromptAnswer::Refused("no".into()))],
    ];
    for end in ends {
        let mut session = sent();
        assert!(session.is_unsure());
        for event in end.clone() {
            // They stand in one place: a UI has nothing to take out of the queue too.
            assert!(session.queue().returned_by(&event).is_empty(), "{end:?}");
            assert_eq!(session.untaken(), [""; 0], "{end:?}");
            step(&mut session, event);
        }
        for session in [&session, &session.clone().resumed()] {
            assert_eq!(session.untaken(), ["고쳐 줘"], "{end:?}");
            assert!(!session.is_unsure(), "{end:?}");
            let marks = lines(session).iter().filter(|line| *line == marked).count();
            assert_eq!(marks, 1, "{end:?}");
        }
    }
    // The session process was killed.
    let mut again = sent().resumed();
    assert_eq!(
        (again.untaken(), lines(&again)),
        (&["고쳐 줘".to_owned()][..], vec![marked.to_owned()])
    );
    // What the user sends then takes its place, and nothing sends it again.
    let sends = step(&mut again, Event::Submit("다시".into()));
    assert_eq!(sends, [Effect::SendPrompt(0, "다시".into())]);
    assert_eq!(again.untaken(), [""; 0]);
}

#[test]
fn issue_206_words_that_the_harness_took_look_unsent() {
    let said = |text: &str| Event::UserMessage(text.into());
    let heard = || {
        let mut session = after([Event::Submit("고쳐 줘".into())]);
        // Its message came, and the answer to the prompt did not.
        for event in [Event::RunStarted, said("고쳐 줘")] {
            step(&mut session, event);
        }
        session
    };
    for end in [None, Some(Event::HarnessExited)] {
        let mut session = heard();
        assert!(!session.is_unsure());
        if let Some(event) = end.clone() {
            step(&mut session, event);
        }
        let session = session.resumed();
        assert_eq!(session.untaken(), [""; 0], "{end:?}");
        assert_eq!(lines(&session), ["user 고쳐 줘"], "{end:?}");
    }
    // A command of the harness is done when it is answered, and so is the stop of a job, which are
    // no words of the user.
    let mut session = after([Event::Submit("/name x".into())]);
    step(
        &mut session,
        Event::PromptAnswered(0, PromptAnswer::Handled),
    );
    assert_eq!((session.turn(), session.untaken()), (Turn::Idle, &[][..]));
    let mut session = after([Event::Submit("/piecrust-job-stop 1".into())]);
    step(&mut session, Event::HarnessExited);
    assert_eq!((session.untaken(), lines(&session)), (&[][..], vec![]));
}

#[test]
fn issue_206_words_that_waited_are_lost_when_the_session_ends() {
    let mut session = after(running());
    step(&mut session, Event::UserMessage("go".into()));
    step(&mut session, Event::Submit("테스트도".into()));
    step(&mut session, Event::PromptAnswered(1, PromptAnswer::Queued));
    // The session process was killed, or pi.
    assert_eq!(session.clone().resumed().untaken(), ["테스트도"]);
    step(&mut session, Event::HarnessExited);
    assert_eq!(session.untaken(), ["테스트도"]);
    assert_eq!(session.queue().waiting().count(), 0);
}
