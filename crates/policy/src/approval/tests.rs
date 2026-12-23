//! CP-01, 02, 03, 07, 08 and 11, as far as the state machine and the recovery decide them.
//!
//! Expected values are constants, stated properties or the traces of the specification, never
//! output of the crate. Each name says what is broken when the test fails.

mod journal;
mod order;
mod replay;
mod table;

use super::*;
use crate::Policy;
use crate::path::PathFlavor;
use crate::recovery::{self, Record};

const TUI: UiId = UiId(1);
const GUI: UiId = UiId(2);

/// The policy of the specification.
fn policy() -> Policy {
    let text = "domains = ['allowed.example']\ndenied_domains = ['denied.example']";
    Policy::parse(text, PathFlavor::Linux, |path| Some(path.to_owned())).unwrap()
}

fn start(journal: &str) -> Approvals {
    recovery::recover(recovery::read(journal.as_bytes()).unwrap(), &policy())
}

fn push(branch: &str) -> Action {
    Action::Push(Push {
        repository: "owner/name".into(),
        branch: branch.into(),
        old: "0a".into(),
        new: "0b".into(),
    })
}

fn command(argument: &str) -> Action {
    Action::HostCommand(HostCommand {
        program: "/usr/bin/make".into(),
        arguments: vec![argument.into()],
        directory: Directory::Workspace,
    })
}

fn host(name: &str) -> Action {
    Action::OpenHost(Host::parse(name).unwrap())
}

fn three_kinds() -> [Action; 3] {
    [push("main"), command("test"), host("new.example")]
}

fn yes(ui: UiId, id: RequestId) -> Event {
    let answer = Answer::Approve;
    Event::Answered { ui, id, answer }
}

fn no(ui: UiId, id: RequestId) -> Event {
    let answer = Answer::Deny;
    Event::Answered { ui, id, answer }
}

fn finished(id: RequestId, outcome: Outcome) -> Event {
    Event::ActionFinished { id, outcome }
}

/// Submits, and expects to wait.
fn ask(state: &mut Approvals, action: Action) -> RequestId {
    match step(state, Event::Submitted(action)).first() {
        Some(Effect::Respond(Reply::Waiting(id))) => *id,
        other => panic!("not waiting: {other:?}"),
    }
}

/// A new session process with one UI and one question.
fn asked(action: Action) -> (Approvals, RequestId) {
    let mut state = start("");
    assert_eq!(step(&mut state, Event::UiAttached(TUI)), vec![]);
    let id = ask(&mut state, action);
    (state, id)
}

/// The same, approved and with its intent on the disk.
fn running(action: Action) -> (Approvals, RequestId) {
    let (mut state, id) = asked(action);
    assert_ne!(step(&mut state, yes(TUI, id)), vec![]);
    assert!(starts(&step(&mut state, Event::IntentRecorded(id))));
    (state, id)
}

/// What this effect carries out, taken from the value it was granted for.
fn carried_out(effect: Effect) -> Option<(RequestId, Action)> {
    match effect {
        Effect::StartPush(approved) => {
            let (id, push) = approved.into_parts();
            Some((id, Action::Push(push)))
        }
        Effect::StartHostCommand(approved) => {
            let (id, command) = approved.into_parts();
            Some((id, Action::HostCommand(command)))
        }
        Effect::AllowHost(approved) => {
            let (id, host) = approved.into_parts();
            Some((id, Action::OpenHost(host)))
        }
        Effect::Respond(_)
        | Effect::StartTimer(_)
        | Effect::Show { .. }
        | Effect::Withdraw(_)
        | Effect::RecordIntent { .. }
        | Effect::RecordResult { .. }
        | Effect::Announce { .. }
        | Effect::AbortTooLate(_)
        | Effect::RepairRecording => None,
    }
}

fn starts(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| {
        matches!(
            effect,
            Effect::StartPush(_) | Effect::StartHostCommand(_) | Effect::AllowHost(_)
        )
    })
}

fn announce(id: RequestId, settlement: Settlement) -> Effect {
    Effect::Announce { id, settlement }
}

fn show(ui: UiId, id: RequestId, action: Action, earlier: Earlier) -> Effect {
    Effect::Show {
        ui,
        id,
        action,
        earlier,
    }
}

// ------------------------------------------------------------------ CP-01

/// Every pair differs in one field, so a mix-up of any field shows.
#[test]
fn cp01_approval_starts_another_action_than_the_one_stored() {
    let run = |arguments: &[&str], directory| {
        Action::HostCommand(HostCommand {
            program: "/opt/bin/docker".into(),
            arguments: arguments.iter().map(|&a| a.to_owned()).collect(),
            directory,
        })
    };
    for (first, second) in [
        (push("main"), push("dev")),
        (
            run(&["a", "b"], Directory::Empty),
            run(&["a b"], Directory::Empty),
        ),
        (
            run(&["a"], Directory::Empty),
            run(&["a"], Directory::Workspace),
        ),
        (host("a.example"), host("b.example")),
        (push("main"), command("main")),
    ] {
        let (mut state, one) = asked(first.clone());
        let two = ask(&mut state, second.clone());
        for (id, action) in [(one, first), (two, second)] {
            let intent = Effect::RecordIntent {
                id,
                action: action.clone(),
            };
            assert!(step(&mut state, yes(TUI, id)).contains(&intent));
            let effects = step(&mut state, Event::IntentRecorded(id));
            let started = effects.into_iter().find_map(carried_out);
            assert_eq!(started, Some((id, action)));
        }
    }
}

#[test]
fn cp01_question_shows_another_action_than_the_one_stored() {
    for action in three_kinds() {
        let mut state = start("");
        assert_eq!(step(&mut state, Event::UiAttached(TUI)), vec![]);
        let id = RequestId {
            process: 1,
            number: 1,
        };
        assert_eq!(
            step(&mut state, Event::Submitted(action.clone())),
            vec![
                Effect::Respond(Reply::Waiting(id)),
                Effect::StartTimer(id),
                show(TUI, id, action, Earlier::NothingUnknown),
            ]
        );
    }
}

#[test]
fn cp01_answer_reaches_a_request_it_does_not_name() {
    let (mut state, on_screen) = asked(push("main"));
    let queued = ask(&mut state, command("test"));
    let never_asked = RequestId {
        process: 1,
        number: 3,
    };
    for id in [queued, never_asked] {
        assert_eq!(step(&mut state, yes(TUI, id)), vec![]);
        assert_eq!(step(&mut state, no(TUI, id)), vec![]);
    }
    assert_eq!(
        step(&mut state, no(TUI, on_screen)),
        vec![
            announce(on_screen, Settlement::Refused),
            show(TUI, queued, command("test"), Earlier::NothingUnknown),
        ]
    );
}

// ------------------------------------------------------------------ CP-02

#[test]
fn cp02_expired_refused_or_abandoned_request_starts() {
    for action in three_kinds() {
        let by_the_requester = matches!(action, Action::OpenHost(_)).then_some("host");
        for end in [
            Event::TimerFired as fn(RequestId) -> Event,
            |id| no(TUI, id),
            Event::AbortRequested,
            Event::RequesterGone,
        ] {
            let (mut state, id) = asked(action.clone());
            let ended = step(&mut state, end(id));
            if ended.is_empty() {
                // Only a host outlives its requester.
                assert_eq!(by_the_requester, Some("host"));
                continue;
            }
            for event in [yes(TUI, id), Event::IntentRecorded(id), yes(TUI, id)] {
                assert_eq!(step(&mut state, event), vec![], "{action:?}");
            }
        }
    }
}

/// The requester left between the approval and the disk. The person's yes no longer counts.
#[test]
fn cp02_requester_left_after_the_approval_and_the_action_starts() {
    for action in [push("main"), command("test")] {
        let (mut state, id) = asked(action);
        assert_ne!(step(&mut state, yes(TUI, id)), vec![]);
        let abandoned = Settlement::Stopped(Stop::Abandoned);
        assert_eq!(
            step(&mut state, Event::RequesterGone(id)),
            vec![announce(id, abandoned)]
        );
        let conclusion = Conclusion::DidNotRun(Stop::Abandoned);
        assert_eq!(
            step(&mut state, Event::IntentRecorded(id)),
            vec![Effect::RecordResult { id, conclusion }]
        );
        assert_eq!(step(&mut state, Event::ResultRecorded(id)), vec![]);
    }
}

#[test]
fn cp02_request_without_a_ui_is_approved_or_dropped_before_expiry() {
    for action in three_kinds() {
        let mut state = start("");
        let id = ask(&mut state, action.clone());
        assert_eq!(step(&mut state, yes(TUI, id)), vec![], "nobody is attached");
        // Whoever comes before the expiry finds the question.
        assert_eq!(
            step(&mut state, Event::UiAttached(TUI)),
            vec![show(TUI, id, action, Earlier::NothingUnknown)]
        );
        assert_eq!(step(&mut state, Event::UiDetached(TUI)), vec![]);
        assert_eq!(
            step(&mut state, Event::TimerFired(id)),
            vec![announce(id, Settlement::Expired)]
        );
        assert_eq!(step(&mut state, Event::UiAttached(TUI)), vec![]);
    }
}

#[test]
fn cp02_action_starts_before_its_intent_is_on_disk() {
    for action in three_kinds() {
        let (mut state, id) = asked(action.clone());
        assert_eq!(
            step(&mut state, yes(TUI, id)),
            vec![Effect::Withdraw(id), Effect::RecordIntent { id, action }]
        );
        // Everything but the report of the disk.
        for event in [
            yes(TUI, id),
            Event::TimerFired(id),
            finished(id, Outcome::Succeeded),
            Event::ResultRecorded(id),
            Event::RecordingRepaired,
            Event::UiAttached(GUI),
        ] {
            assert_eq!(step(&mut state, event), vec![]);
        }
        assert!(starts(&step(&mut state, Event::IntentRecorded(id))));
    }
}

#[test]
fn cp02_failed_journal_write_starts_an_action() {
    for action in three_kinds() {
        let (mut state, id) = asked(action.clone());
        assert_ne!(step(&mut state, yes(TUI, id)), vec![]);
        assert_eq!(
            step(&mut state, Event::IntentFailed(id)),
            vec![
                announce(id, Settlement::NotRecorded),
                Effect::RepairRecording
            ]
        );
        // A report that contradicts the first one comes too late.
        assert_eq!(step(&mut state, Event::IntentRecorded(id)), vec![]);
        // Also not a host: it is asked about anew.
        assert_ne!(ask(&mut state, action), id);
    }
}

#[test]
fn cp02_approval_is_taken_while_the_journal_cannot_be_written() {
    let broken = |fail: fn(RequestId) -> Event| {
        let (mut state, id) = running(push("main"));
        assert_ne!(step(&mut state, finished(id, Outcome::Failed)), vec![]);
        assert!(step(&mut state, fail(id)).contains(&Effect::RepairRecording));
        state
    };
    for fail in [Event::ResultFailed, Event::IntentFailed] {
        for action in [command("test"), host("new.example")] {
            let mut state = broken(fail);
            let id = ask(&mut state, action.clone());
            assert_eq!(step(&mut state, yes(TUI, id)), vec![]);
            // A second failure asks for no second repair.
            assert_eq!(step(&mut state, fail(id)), vec![]);
            assert_eq!(step(&mut state, Event::RecordingRepaired), vec![]);
            assert_eq!(
                step(&mut state, yes(TUI, id)),
                vec![Effect::Withdraw(id), Effect::RecordIntent { id, action }]
            );
        }
        // No and the end of time need no journal.
        for end in [
            |id| no(TUI, id),
            Event::TimerFired as fn(RequestId) -> Event,
        ] {
            let mut state = broken(fail);
            let id = ask(&mut state, command("test"));
            assert_ne!(step(&mut state, end(id)), vec![]);
        }
    }
}

#[test]
fn cp02_submission_beyond_the_queue_limit_is_stored() {
    let (mut state, first) = asked(push("main"));
    for _ in 1..16 {
        ask(&mut state, push("main"));
    }
    let full = || vec![Effect::Respond(Reply::QueueFull)];
    for action in three_kinds() {
        assert_eq!(step(&mut state, Event::Submitted(action)), full());
    }
    // One that is approved no longer waits for an answer, and one more fits.
    assert_ne!(step(&mut state, yes(TUI, first)), vec![]);
    let last = ask(&mut state, host("new.example"));
    assert_eq!((last.process, last.number), (1, 17));
    assert_eq!(step(&mut state, Event::Submitted(push("main"))), full());
    // Joining a question adds none.
    assert_eq!(
        step(&mut state, Event::Submitted(host("new.example"))),
        vec![Effect::Respond(Reply::Waiting(last))]
    );
}

/// The sandbox can do this as fast as it likes, without anybody answering.
#[test]
fn cp02_requests_that_ended_fill_the_memory() {
    let mut state = start("");
    for _ in 0..100 {
        let id = ask(&mut state, command("test"));
        assert_ne!(step(&mut state, Event::RequesterGone(id)), vec![]);
    }
    assert!(state.requests.is_empty() && state.unknown.is_empty());
}

// ------------------------------------------------------------------ CP-03

#[test]
fn cp03_approval_starts_its_action_twice() {
    for action in three_kinds() {
        let (mut state, id) = running(action);
        for event in [
            Event::IntentRecorded(id),
            yes(TUI, id),
            Event::IntentRecorded(id),
        ] {
            assert_eq!(step(&mut state, event), vec![]);
        }
        drop(step(&mut state, finished(id, Outcome::Succeeded)));
        drop(step(&mut state, Event::ResultRecorded(id)));
        for event in [yes(TUI, id), Event::IntentRecorded(id)] {
            assert_eq!(step(&mut state, event), vec![]);
        }
    }
}

#[test]
fn cp03_unknown_result_is_not_shown_when_the_action_is_asked_again() {
    use Earlier::{NothingUnknown, ResultUnknown};
    let intent = |action: &Action| {
        let id = RequestId {
            process: 1,
            number: 1,
        };
        let action = action.clone();
        let start = recovery::read(b"").unwrap().start();
        start + &Record::Intent { id, action }.to_text()
    };
    let cases = [
        (push("main"), push("main"), ResultUnknown),
        (push("main"), push("dev"), NothingUnknown),
        (command("a"), command("a"), ResultUnknown),
        (command("a"), command("b"), NothingUnknown),
        // The host was closed by the end of the process. Nothing about it is unknown.
        (host("new.example"), host("new.example"), NothingUnknown),
    ];
    for (before, now, earlier) in cases {
        let mut state = start(&intent(&before));
        let id = ask(&mut state, now.clone());
        let shown = vec![show(TUI, id, now, earlier)];
        assert_eq!(step(&mut state, Event::UiAttached(TUI)), shown);
    }

    // Without a restart: the result cannot be written while the question is on the screen.
    let (mut state, first) = running(push("main"));
    let second = ask(&mut state, push("main"));
    assert_ne!(
        step(&mut state, finished(first, Outcome::Succeeded)),
        vec![]
    );
    assert_eq!(
        step(&mut state, Event::ResultFailed(first)),
        vec![
            announce(first, Settlement::Unknown),
            Effect::RepairRecording,
            show(TUI, second, push("main"), ResultUnknown),
        ]
    );
    assert_eq!(state.unknown(), &BTreeMap::from([(first, push("main"))]));
}

// ------------------------------------------------------------------ CP-07

#[test]
fn cp07_host_the_policy_or_the_user_decided_is_asked_about_again() {
    let submit = |state: &mut Approvals, name| step(state, Event::Submitted(host(name)));
    let (mut state, id) = asked(host("new.example"));
    let reply = |reply| vec![Effect::Respond(reply)];
    assert_eq!(
        submit(&mut state, "allowed.example"),
        reply(Reply::HostAllowed)
    );
    assert_eq!(
        submit(&mut state, "denied.example"),
        reply(Reply::HostDenied)
    );
    assert_ne!(step(&mut state, no(TUI, id)), vec![]);
    assert_eq!(submit(&mut state, "new.example"), reply(Reply::HostDenied));

    let (mut state, _) = running(host("new.example"));
    assert_eq!(submit(&mut state, "new.example"), reply(Reply::HostAllowed));
    let other = ask(&mut state, host("other.example"));
    assert_eq!(
        (other.process, other.number),
        (1, 2),
        "only that host opened"
    );
}

#[test]
fn cp07_connections_to_one_host_are_asked_about_twice() {
    let (mut state, id) = asked(host("new.example"));
    let again = |state: &mut Approvals| step(state, Event::Submitted(host("new.example")));
    let join = vec![Effect::Respond(Reply::Waiting(id))];
    assert_eq!(again(&mut state), join);
    // The question belongs to the host. It stays when the connection goes.
    assert_eq!(step(&mut state, Event::RequesterGone(id)), vec![]);
    assert_ne!(step(&mut state, yes(TUI, id)), vec![]);
    assert_eq!(step(&mut state, Event::RequesterGone(id)), vec![]);
    assert_eq!(again(&mut state), join);
    // Once it was aborted, its end has been told. A later connection must not wait for it.
    assert_ne!(step(&mut state, Event::AbortRequested(id)), vec![]);
    assert_ne!(ask(&mut state, host("new.example")), id);
    // Equal pushes are two requests.
    let (mut state, id) = asked(push("main"));
    assert_ne!(ask(&mut state, push("main")), id);
}

// ------------------------------------------------------------------ CP-08

#[test]
fn cp08_action_starts_after_its_abort_was_confirmed() {
    let aborted = Settlement::Stopped(Stop::Aborted);
    for action in three_kinds() {
        let (mut state, id) = asked(action.clone());
        let abort = || Event::AbortRequested(id);
        assert_eq!(step(&mut state, abort()), vec![announce(id, aborted)]);
        assert_eq!(step(&mut state, yes(TUI, id)), vec![]);

        // In the race the intent is already on its way to the disk.
        let (mut state, id) = asked(action.clone());
        assert_ne!(step(&mut state, yes(TUI, id)), vec![]);
        assert_eq!(step(&mut state, abort()), vec![announce(id, aborted)]);
        assert_eq!(step(&mut state, abort()), vec![]);
        let conclusion = Conclusion::DidNotRun(Stop::Aborted);
        assert_eq!(
            step(&mut state, Event::IntentRecorded(id)),
            vec![Effect::RecordResult { id, conclusion }]
        );
        assert_eq!(step(&mut state, Event::IntentRecorded(id)), vec![]);
    }
}

#[test]
fn cp08_abort_of_a_running_action_is_confirmed() {
    for action in [push("main"), command("test")] {
        let (mut state, id) = running(action);
        let too_late = vec![Effect::AbortTooLate(id)];
        assert_eq!(step(&mut state, Event::AbortRequested(id)), too_late);
        assert_ne!(step(&mut state, finished(id, Outcome::Failed)), vec![]);
        assert_eq!(step(&mut state, Event::AbortRequested(id)), too_late);
        assert_eq!(
            step(&mut state, Event::ResultRecorded(id)),
            vec![announce(id, Settlement::Completed(Outcome::Failed))]
        );
    }
}

// ------------------------------------------------------------------ CP-11

#[test]
fn cp11_second_answer_changes_the_outcome() {
    for action in three_kinds() {
        let two_uis = || {
            let (mut state, id) = asked(action.clone());
            assert_ne!(step(&mut state, Event::UiAttached(GUI)), vec![]);
            (state, id)
        };
        let (mut state, id) = two_uis();
        assert_eq!(
            step(&mut state, no(TUI, id)),
            vec![announce(id, Settlement::Refused)]
        );
        assert_eq!(step(&mut state, yes(GUI, id)), vec![]);

        let (mut state, id) = two_uis();
        assert_ne!(step(&mut state, yes(GUI, id)), vec![]);
        assert_eq!(step(&mut state, no(TUI, id)), vec![]);
        assert!(starts(&step(&mut state, Event::IntentRecorded(id))));
    }
}

#[test]
fn cp11_attached_uis_show_different_questions() {
    let nothing = Earlier::NothingUnknown;
    let (mut state, first) = asked(push("main"));
    let second = ask(&mut state, command("test"));
    assert_eq!(
        step(&mut state, Event::UiAttached(GUI)),
        vec![show(GUI, first, push("main"), nothing)]
    );
    assert_eq!(
        step(&mut state, Event::TimerFired(first)),
        vec![
            announce(first, Settlement::Expired),
            show(TUI, second, command("test"), nothing),
            show(GUI, second, command("test"), nothing),
        ]
    );
    // One that comes back gets what it would have if it had stayed.
    assert_eq!(step(&mut state, Event::UiDetached(TUI)), vec![]);
    assert_eq!(
        step(&mut state, Event::UiAttached(TUI)),
        vec![show(TUI, second, command("test"), nothing)]
    );
}

#[test]
fn cp11_detached_ui_answers() {
    let (mut state, id) = asked(push("main"));
    assert_eq!(step(&mut state, yes(GUI, id)), vec![]);
    assert_eq!(step(&mut state, no(GUI, id)), vec![]);
    assert_ne!(step(&mut state, Event::UiAttached(GUI)), vec![]);
    assert_eq!(step(&mut state, Event::UiDetached(TUI)), vec![]);
    assert_eq!(step(&mut state, yes(TUI, id)), vec![]);
    assert_ne!(step(&mut state, yes(GUI, id)), vec![]);
}

#[test]
fn cp11_answer_from_before_a_restart_approves_a_new_request() {
    let (_, old) = asked(push("main"));
    // The first process took its number. That is all it left.
    let mut state = start(&recovery::read(b"").unwrap().start());
    assert_eq!(step(&mut state, Event::UiAttached(TUI)), vec![]);
    let new = ask(&mut state, push("main"));
    assert_eq!(step(&mut state, yes(TUI, old)), vec![]);
    assert_eq!((old.number, new.number), (1, 1));
    assert_ne!(step(&mut state, yes(TUI, new)), vec![]);
}
