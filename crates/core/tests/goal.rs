//! CP-31 in the session state. Each name says what is broken when it fails.

use piecrust_core::cost::Cost;
use piecrust_core::goal::{self, Goal, MAX_GOAL, MOST_RUNS, Next, Over};
use piecrust_core::status::{Order, Report};
use piecrust_core::{Effect, Event, Item, MessageEnd, PromptAnswer, Session, Turn, step};
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::test_runner::Config;
use proptest::{prop_assert, prop_oneof, proptest};

fn order(text: &str, runs: u32) -> Event {
    let text = text.to_owned();
    Event::Ordered(Order::Goal { text, runs })
}

fn says(said: &str) -> Event {
    Event::Reported(Report::Note {
        key: "goal".into(),
        text: Some(said.into()),
    })
}

fn ends(end: MessageEnd) -> Event {
    let blocks = Vec::new();
    Event::MessageFinished { blocks, end }
}

fn failed() -> Event {
    ends(MessageEnd::Failed("529".into()))
}

fn after(events: impl IntoIterator<Item = Event>) -> Session {
    let mut session = Session::default();
    for event in events {
        step(&mut session, event);
    }
    session
}

/// What the harness is sent for the next run. `None` if none begins.
fn goes_on(session: &mut Session) -> Option<(u64, String)> {
    let effects = step(session, Event::GoalNext);
    effects.into_iter().find_map(|effect| match effect {
        Effect::SendPrompt(number, text) => Some((number, text)),
        _ => None,
    })
}

/// Begins the next run and goes through it with these events.
fn run(session: &mut Session, events: impl IntoIterator<Item = Event>) {
    let next = goes_on(session);
    assert!(next.is_some(), "no run begins");
    let Some((number, text)) = next else {
        return;
    };
    let started = Event::PromptAnswered(number, PromptAnswer::Started);
    for event in [started, Event::RunStarted, Event::UserMessage(text)] {
        step(session, event);
    }
    for event in events {
        step(session, event);
    }
    step(session, Event::RunSettled);
    assert_eq!(session.turn(), Turn::Idle);
}

/// How the goal ends when the session rests.
fn over(session: &mut Session) -> Option<Over> {
    assert_eq!(goes_on(session), None);
    session.goal().and_then(Goal::over)
}

fn users(session: &Session) -> Vec<&str> {
    let items = session.transcript().iter();
    let users = items.filter_map(|(_, item)| match item {
        Item::User(text) => Some(text.as_str()),
        _ => None,
    });
    users.collect()
}

#[test]
fn cp31_goal_goes_on_past_the_runs_of_the_user() {
    let mut session = after([order(" make it pass ", 2)]);
    assert!(session.works());
    run(&mut session, [ends(MessageEnd::Complete)]);
    run(&mut session, [ends(MessageEnd::Cut)]);
    assert_eq!(over(&mut session), Some(Over::Runs));
    assert!(!session.works());
    // Only the first one is a word of the user.
    assert_eq!(users(&session), ["make it pass"]);

    for (text, runs) in [("x", 0), ("x", MOST_RUNS + 1), (" \n", 5)] {
        assert_eq!(after([order(text, runs)]).goal(), None, "{text:?} {runs}");
    }
    assert_eq!(after([order(&"x".repeat(MAX_GOAL + 1), 5)]).goal(), None);
    assert!(after([order(&"x".repeat(MAX_GOAL), MOST_RUNS)]).works());
}

#[test]
fn cp31_message_of_a_run_lacks_the_goal() {
    // Otherwise a compaction could take it away.
    let mut session = after([order("make\nit pass", 3)]);
    for number in 1..=3 {
        let (sent, text) = goes_on(&mut session).unwrap();
        assert_eq!(goal::read(&text), Some((number, "make\nit pass")));
        assert!(text.contains(&format!("run {number} of 3")), "{text}");
        step(
            &mut session,
            Event::PromptAnswered(sent, PromptAnswer::Started),
        );
        step(&mut session, Event::RunSettled);
    }
    for other in [
        "",
        "make it",
        "[PieCrust goal, run x of 3]\n",
        "[PieCrust goal, run 1 of 3]",
    ] {
        assert_eq!(goal::read(other), None, "{other}");
    }
}

/// All that somebody writes, pastes or proposes goes in one of these ways. What the extension
/// makes of it is in its own tests and in the one with the real pi.
#[test]
fn cp31_written_prompt_passes_for_a_run_of_a_goal() {
    let mut writer = after([order("x", 9)]);
    let (_, run) = goes_on(&mut writer).unwrap();
    let later = run.replace("run 1 of", "run 2 of");
    let aside = "[PieCrust side question] what?".to_owned();
    for words in [run, later, aside] {
        let first = |event: Event| step(&mut Session::default(), event);
        let sent = format!("\n{words}");
        let prompt = Effect::SendPrompt(0, sent.clone());
        assert_eq!(first(Event::Submit(words.clone())), [prompt]);
        let mut session = after([
            Event::Submit("first".into()),
            Event::PromptAnswered(0, PromptAnswer::Started),
        ]);
        let later = step(&mut session, Event::Submit(words.clone()));
        assert_eq!(later, [Effect::SendPrompt(1, sent.clone())]);
        let steer = step(&mut session, Event::Steer(words));
        assert_eq!(steer, [Effect::SendSteer(2, sent.clone())]);
        // They are the words of the user wherever they stand, and once back they do not grow.
        let back = session.queue().returned_by(&Event::Abort);
        assert_eq!(back, [sent.clone(), sent.clone()]);
        let again = first(Event::Submit(sent.clone()));
        assert_eq!(again, [Effect::SendPrompt(0, sent.clone())]);
        step(&mut session, Event::UserMessage(sent.clone()));
        assert_eq!(users(&session), [sent]);
    }
}

#[test]
fn cp31_stop_leaves_the_goal_going() {
    // In a run, before its answer, and between two runs.
    let mut in_run = after([order("x", 9)]);
    let (number, _) = goes_on(&mut in_run).unwrap();
    let mut unanswered = in_run.clone();
    step(
        &mut in_run,
        Event::PromptAnswered(number, PromptAnswer::Started),
    );
    let mut between = after([order("x", 9)]);
    run(&mut between, []);
    let mut before = after([order("x", 9)]);
    for session in [&mut in_run, &mut unanswered, &mut between, &mut before] {
        assert_eq!(step(session, Event::Abort), [Effect::SendAbort]);
        step(
            session,
            Event::PromptAnswered(number, PromptAnswer::Handled),
        );
        step(session, Event::RunSettled);
        step(session, Event::AbortConfirmed);
        assert_eq!(session.turn(), Turn::Idle);
        assert_eq!(over(session), Some(Over::Stopped));
    }
}

#[test]
fn cp31_ending_the_goal_stops_the_run_or_starts_another() {
    let mut session = after([order("x", 9)]);
    let (number, _) = goes_on(&mut session).unwrap();
    step(
        &mut session,
        Event::PromptAnswered(number, PromptAnswer::Started),
    );
    assert_eq!(step(&mut session, Event::Ordered(Order::EndGoal)), []);
    assert_eq!(session.turn(), Turn::Running);
    step(&mut session, Event::RunSettled);
    assert_eq!(over(&mut session), Some(Over::Ended));
    // The second one takes it out of sight.
    step(&mut session, Event::Ordered(Order::EndGoal));
    assert_eq!((session.goal(), session.aim()), (None, None));
    assert!(!session.takes(&Order::EndGoal));
}

#[test]
fn cp31_word_of_the_agent_passes_for_a_fact_or_makes_the_goal_longer() {
    let mut session = after([order("x", 9)]);
    // Before a run nobody can have worked at it.
    step(&mut session, says("reached\nnothing"));
    run(&mut session, [says("reached\nall tests pass")]);
    assert_eq!(over(&mut session), Some(Over::Claimed));
    let line = session.aim().unwrap();
    assert!(line.contains("말했습니다") && line.contains("확인한 것은 아닙니다"));
    let claim = session.goal().unwrap().claim().unwrap();
    assert_eq!(
        (claim.reached, claim.why.as_str()),
        (true, "all tests pass")
    );
    // Nothing that it says later wakes it.
    for said in ["stuck\nno", "", "going", "reached"] {
        step(&mut session, says(said));
        assert_eq!(over(&mut session), Some(Over::Claimed), "{said}");
        assert!(session.goal().unwrap().claim().unwrap().reached);
    }

    let mut session = after([order("x", 9)]);
    run(&mut session, [says("going\non")]);
    run(&mut session, [says("stuck\nwhich key?")]);
    assert_eq!(over(&mut session), Some(Over::Claimed));
    assert!(session.aim().unwrap().contains("더 못 한다고 말했습니다"));

    // Without a goal it is nothing.
    let mut session = after([says("reached\nx")]);
    assert_eq!((goes_on(&mut session), session.goal()), (None, None));
}

#[test]
fn cp31_claim_from_before_the_users_message_ends_the_goal() {
    let mut session = after([order("x", 9)]);
    let queue = |steering| Event::QueueHeld {
        steering,
        follow_up: 0,
    };
    let word = [
        Event::Steer("not yet".into()),
        Event::PromptAnswered(1, PromptAnswer::Queued),
        queue(1),
        queue(0),
    ];
    run(&mut session, [says("reached\nx")].into_iter().chain(word));
    assert!(session.goal().unwrap().goes());
    assert!(goes_on(&mut session).is_some());
}

#[test]
fn cp31_run_goes_before_a_waiting_message_of_the_user() {
    let mut session = after([order("x", 9)]);
    run(&mut session, []);
    step(&mut session, Event::Submit("first this".into()));
    assert_eq!(goes_on(&mut session), None);
    step(
        &mut session,
        Event::PromptAnswered(1, PromptAnswer::Started),
    );
    assert_eq!(goes_on(&mut session), None);
    step(&mut session, Event::RunSettled);
    // It was no run of the goal.
    assert_eq!(session.goal().unwrap().runs(), 1);
    assert!(goes_on(&mut session).is_some());

    // Set in a run, it waits for the end of that.
    let mut session = after([Event::Submit("a".into()), order("x", 9)]);
    assert_eq!(goes_on(&mut session), None);
    // A command of the user goes first too.
    let mut session = after([order("x", 9), Event::Shell("make".into())]);
    assert_eq!(goes_on(&mut session), None);
}

#[test]
fn cp31_message_of_a_run_lands_in_the_input_of_the_user() {
    let mut session = after([order("x", 9)]);
    // The harness still had something to do, so it holds both.
    let (number, _) = goes_on(&mut session).unwrap();
    step(&mut session, Event::Submit("mine".into()));
    for number in [number, number + 1] {
        step(
            &mut session,
            Event::PromptAnswered(number, PromptAnswer::Queued),
        );
    }
    let (steering, follow_up) = (0, 2);
    step(
        &mut session,
        Event::QueueHeld {
            steering,
            follow_up,
        },
    );
    assert_eq!(session.queue().returned_by(&Event::Abort), ["mine"]);
}

#[test]
fn cp31_goal_goes_on_after_an_error() {
    let mut session = after([order("x", 9)]);
    // What the harness tried again by itself is no error.
    run(&mut session, [failed(), ends(MessageEnd::Complete)]);
    run(&mut session, [failed()]);
    assert_eq!(over(&mut session), Some(Over::Failed));
    assert_eq!(session.goal().unwrap().failed().unwrap().as_str(), "529");

    // A message without a run would otherwise be sent again at once.
    for answer in [PromptAnswer::Handled, PromptAnswer::Refused("no".into())] {
        let mut session = after([order("x", 9)]);
        let (number, _) = goes_on(&mut session).unwrap();
        let answered = Event::PromptAnswered(number, answer);
        // A message that a hook hands back is ours, so it does not land in the input of the user.
        assert_eq!(session.queue().returned_by(&answered), [""; 0]);
        step(&mut session, answered);
        assert_eq!(session.turn(), Turn::Idle);
        assert_eq!(over(&mut session), Some(Over::Failed));
    }
}

#[test]
fn cp31_goal_goes_on_against_the_limit_of_the_costs() {
    let limit = Some(100);
    let costs = |cost: Cost| Event::Costs(cost);
    let free = Cost {
        limit,
        ..Cost::default()
    };
    for (cost, ends) in [
        (
            Cost {
                over: true,
                ..free.clone()
            },
            true,
        ),
        (
            Cost {
                damaged: true,
                ..free.clone()
            },
            true,
        ),
        (
            Cost {
                unkept: true,
                ..free.clone()
            },
            true,
        ),
        (
            Cost {
                unkept: true,
                limit: None,
                ..free.clone()
            },
            false,
        ),
        (free.clone(), false),
    ] {
        let mut session = after([order("x", 9), costs(cost.clone())]);
        let begun = goes_on(&mut session).is_some();
        assert_eq!(begun, !ends, "{cost:?}");
        let over = session.goal().unwrap().over();
        assert_eq!(over, ends.then_some(Over::Cost), "{cost:?}");
        // More room does not wake it.
        step(&mut session, costs(free.clone()));
        assert_eq!(session.goal().unwrap().goes(), !ends);
    }
}

#[test]
fn cp31_side_question_holds_the_money_and_ends_the_goal() {
    let costs = |held, busy| {
        let limit = Some(100);
        Event::Costs(Cost {
            limit,
            held,
            busy,
            ..Cost::default()
        })
    };
    let mut session = after([order("x", 9)]);
    run(&mut session, [costs(40, true), failed()]);
    // It waits, says so, and can be stopped.
    assert_eq!((goes_on(&mut session), session.goal_next()), (None, None));
    assert!(session.goal_waits() && session.works());
    assert!(session.aim().unwrap().contains("기다립니다"));
    // Another question takes back what was said of the last one, and still holds money.
    step(&mut session, costs(30, false));
    assert!(session.goal_waits());
    step(&mut session, costs(0, false));
    assert!(!session.goal_waits());
    // Once more, and that counts.
    run(&mut session, [costs(20, true), failed()]);
    assert_eq!(session.goal().unwrap().runs(), 2);
    assert!(session.goal_waits());
    // Nobody is in the way any more, and it does not work all the same.
    step(&mut session, costs(0, true));
    assert_eq!(over(&mut session), Some(Over::Cost));

    // One that brought an answer in between has another try.
    let mut session = after([order("x", 9)]);
    run(&mut session, [costs(0, true), failed()]);
    run(&mut session, [ends(MessageEnd::Complete)]);
    run(&mut session, [costs(0, true), failed()]);
    run(&mut session, [costs(0, false), failed()]);
    assert_eq!(over(&mut session), Some(Over::Failed));

    // No run is left for it.
    let mut session = after([order("x", 1)]);
    run(&mut session, [costs(40, true), failed()]);
    assert_eq!(over(&mut session), Some(Over::Cost));
}

#[test]
fn cp31_run_that_failed_after_its_wait_waits_or_goes_again() {
    let costs = |held, busy| {
        Event::Costs(Cost {
            held,
            busy,
            ..Cost::default()
        })
    };
    let mut session = after([order("x", 9)]);
    run(&mut session, [costs(40, true), costs(20, false), failed()]);
    assert!(!session.goal_waits());
    assert_eq!(over(&mut session), Some(Over::Failed));
}

/// A turn that stands still says what for, in front of everything else, and that ends by itself.
#[test]
fn cp26_request_that_waits_for_money_is_not_seen() {
    let costs = |busy| {
        Event::Costs(Cost {
            busy,
            ..Cost::default()
        })
    };
    let mut session = after([order("x", 9), Event::GoalNext, costs(true)]);
    let aim = session.aim().unwrap();
    assert!(
        aim.starts_with("다른 요청이 남은 금액을 잡고 있어 끝나기를 기다립니다 · 목표:"),
        "{aim}"
    );
    assert!(session.works());
    step(&mut session, costs(false));
    assert!(!session.aim().unwrap().contains("기다립니다"));
    let mut session = after([costs(true)]);
    assert!(session.aim().unwrap().contains("기다립니다"));
    step(&mut session, costs(false));
    assert_eq!(session.aim(), None);
}

#[test]
fn cp31_goal_goes_on_in_plan_mode() {
    let plan = |on| Event::Ordered(Order::Plan(on));
    let mut session = after([plan(true), order("x", 9)]);
    assert_eq!((goes_on(&mut session), session.goal()), (None, None));
    let mut session = after([order("x", 9), plan(true)]);
    assert_eq!(over(&mut session), Some(Over::Plans));
    step(&mut session, plan(false));
    assert_eq!(over(&mut session), Some(Over::Plans));
}

#[test]
fn cp31_reopened_or_branched_session_goes_on_by_itself() {
    let mut session = after([order("x", 9)]);
    run(&mut session, []);
    let (first, _) = session.transcript().iter().next().unwrap();
    assert_eq!(session.before(first).unwrap().goal(), None);

    // Killed, and ended in order.
    let killed = session.clone().resumed();
    step(&mut session, Event::HarnessExited);
    for mut session in [killed, session.resumed()] {
        assert_eq!(over(&mut session), Some(Over::Closed));
        assert!(!session.works());
        // The user may.
        step(&mut session, order("x", 3));
        assert_eq!(session.goal().unwrap().runs(), 0);
        assert!(goes_on(&mut session).is_some());
    }
}

#[test]
fn cp31_second_goal_takes_the_place_of_one_that_goes() {
    let session = after([order("one", 9), order("two", 100)]);
    let goal = session.goal().unwrap();
    assert_eq!((goal.text().as_str(), goal.most()), ("one", 9));
}

/// All that the user, the session process, the harness and code inside can send.
fn any_event() -> impl Strategy<Value = Event> {
    let cost = (any::<bool>(), any::<bool>(), 0..2_u64);
    prop_oneof![
        4 => Just(Event::GoalNext),
        1 => (0..4_u32).prop_map(|runs| order("g", runs)),
        1 => prop_oneof![
            Just(Event::Ordered(Order::EndGoal)),
            Just(Event::Ordered(Order::Plan(true))),
            Just(Event::Ordered(Order::Plan(false))),
            Just(Event::Abort),
            Just(Event::HarnessExited),
        ],
        1 => Just(Event::Submit("p".into())),
        1 => cost.prop_map(|(over, busy, held)| {
            Event::Costs(Cost { over, busy, held, ..Cost::default() })
        }),
        2 => prop_oneof![Just(Event::AbortConfirmed), Just(Event::RunStarted), Just(failed()),
            Just(ends(MessageEnd::Complete)), Just(says("reached\nx")), Just(says("stuck"))],
        3 => Just(Event::RunSettled),
        // The next one that is open is answered, so that runs come to an end.
        4 => prop_oneof![Just(PromptAnswer::Started), Just(PromptAnswer::Queued),
            Just(PromptAnswer::Handled)].prop_map(|answer| Event::PromptAnswered(u64::MAX, answer)),
    ]
}

proptest! {
    #![proptest_config(Config { failure_persistence: None, cases: 2_000, ..Config::default() })]

    /// The rules of the goal, told without its code: what may begin a run, and how many.
    #[test]
    fn cp31_run_begins_without_leave(events in vec(any_event(), 0..80)) {
        let mut session = Session::default();
        // The runs that the user has granted and that have not begun.
        let mut left = 0;
        let (mut plans, mut claimed, mut held, mut begun) = (false, false, false, false);
        let (mut next, mut open) = (0, Vec::new());
        for event in events {
            let event = match event {
                Event::PromptAnswered(_, answer) if !open.is_empty() => {
                    Event::PromptAnswered(open.remove(0), answer)
                }
                event => event,
            };
            let rested = session.turn() == Turn::Idle;
            let goes = session.goal().is_some_and(Goal::goes);
            let effects = step(&mut session, event.clone());
            let sent = effects.iter().filter(|effect| matches!(effect, Effect::SendPrompt(..)));
            let sent = sent.count();
            for _ in 0..sent {
                open.push(next);
                next += 1;
            }
            match event {
                Event::GoalNext => {
                    prop_assert!(sent <= 1);
                    if sent == 1 {
                        prop_assert!(left > 0 && rested && !plans && !claimed && !held);
                        left -= 1;
                        begun = true;
                    }
                }
                Event::Ordered(Order::Goal { runs, .. }) if !plans && !goes => {
                    (left, claimed, begun) = (runs, false, false);
                }
                Event::Ordered(Order::Plan(on)) => {
                    plans = on;
                    left = if on { 0 } else { left };
                }
                Event::Ordered(Order::EndGoal) | Event::Abort | Event::HarnessExited => left = 0,
                Event::Submit(_) => claimed &= sent == 0,
                Event::Reported(_) => claimed |= begun,
                Event::Costs(cost) => held = cost.over,
                _ => prop_assert!(sent == 0),
            }
            if !session.goal().is_some_and(Goal::goes) {
                // Whatever ended it, only the user brings it back.
                left = 0;
            }
            let next = session.goal_next();
            prop_assert!(next != Some(Next::Run) || session.works());
        }
    }
}
