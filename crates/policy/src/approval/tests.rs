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
use crate::host_command::HostCommand;
use crate::path::PathFlavor;
use crate::recovery;

/// An event about a request.
type About = fn(RequestId) -> Event;

const TUI: UiId = UiId(1);
const GUI: UiId = UiId(2);

/// All effects of a step at once, to compare them.
fn step(state: &mut Approvals, event: Event) -> Vec<Effect> {
    super::step(state, event).collect()
}

/// The policy of the specification.
fn policy() -> Policy {
    let text = "domains = ['allowed.example']\ndenied_domains = ['denied.example']";
    Policy::parse(text, PathFlavor::Linux, |path| Some(path.to_owned())).unwrap()
}

fn start(journal: &str) -> Approvals {
    recovery::recover(recovery::read(journal.as_bytes()).unwrap(), &policy())
}

fn push(branch: &str) -> Action {
    let ids = ["0a".repeat(20), "0b".repeat(20)];
    let [old, new] = &ids;
    let fields = ["github.com/owner/name", branch, old, new, "32"];
    Action::Push(Push::from_fields(fields).unwrap())
}

fn command(argument: &str) -> Action {
    run("workspace", &[argument])
}

fn run(directory: &str, arguments: &[&str]) -> Action {
    let mut fields = vec![directory, "/opt/bin/make", "/usr/bin/make"];
    fields.extend(arguments);
    Action::HostCommand(HostCommand::from_fields(&fields).unwrap())
}

fn host(name: &str) -> Action {
    Action::OpenHost(Host::parse(name).unwrap())
}

fn call(tool: &str) -> Action {
    let address = "https://mcp.example.com/mcp";
    let fields = ["linear", address, tool, r#"{"title":"a"}"#];
    Action::McpCall(McpCall::from_fields(fields).unwrap())
}

fn four_kinds() -> [Action; 4] {
    [
        push("main"),
        command("test"),
        host("new.example"),
        call("create_issue"),
    ]
}

fn answered(ui: UiId, id: RequestId, unknown: usize, answer: Answer) -> Event {
    Event::Answered {
        ui,
        id,
        unknown,
        answer,
    }
}

/// From a screen that says nothing about unknown results.
fn yes(ui: UiId, id: RequestId) -> Event {
    answered(ui, id, 0, Answer::Approve)
}

fn no(ui: UiId, id: RequestId) -> Event {
    answered(ui, id, 0, Answer::Deny)
}

fn finished(id: RequestId, outcome: impl Into<Option<Outcome>>) -> Event {
    let outcome = outcome.into();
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
    fn used<T: Clone>(approved: Approved<T>, kind: fn(T) -> Action) -> Option<(RequestId, Action)> {
        let seen = (approved.id(), kind(approved.value().clone()));
        let (id, value) = approved.into_parts();
        let used = (id, kind(value));
        assert_eq!(seen, used, "it shows something else than it permits");
        Some(used)
    }
    match effect {
        Effect::StartPush(approved) => used(approved, Action::Push),
        Effect::StartMcpCall(approved) => used(approved, Action::McpCall),
        Effect::StartHostCommand(approved) => used(approved, Action::HostCommand),
        Effect::AllowHost(approved) => used(approved, Action::OpenHost),
        Effect::Respond(_)
        | Effect::StartTimer(_)
        | Effect::Show { .. }
        | Effect::Withdraw(_)
        | Effect::Record(_)
        | Effect::Announce { .. }
        | Effect::CannotApprove { .. }
        | Effect::EndCommand { .. }
        | Effect::AbortTooLate(_)
        | Effect::RepairRecording(_) => None,
    }
}

fn starts(effects: &[Effect]) -> bool {
    effects.iter().any(|effect| {
        matches!(
            effect,
            Effect::StartPush(_)
                | Effect::StartHostCommand(_)
                | Effect::StartMcpCall(_)
                | Effect::AllowHost(_)
        )
    })
}

fn announce(id: RequestId, settlement: Settlement) -> Effect {
    Effect::Announce { id, settlement }
}

fn record_intent(id: RequestId, action: Action) -> Effect {
    Effect::Record(Record::Intent { id, action })
}

fn record_result(id: RequestId, conclusion: Conclusion) -> Effect {
    Effect::Record(Record::Result { id, conclusion })
}

fn show(ui: UiId, id: RequestId, action: Action, unknown: usize) -> Effect {
    Effect::Show {
        ui,
        id,
        action,
        unknown,
        unanswered: None,
    }
}

/// Like `show`, after a question that ended like this and that nobody answered.
fn show_after(before: Settlement, ui: UiId, id: RequestId, action: Action) -> Effect {
    Effect::Show {
        ui,
        id,
        action,
        unknown: 0,
        unanswered: Some(before),
    }
}

// ------------------------------------------------------------------ CP-01

/// Every pair differs in one field, so a mix-up of any field shows.
#[test]
fn cp01_approval_starts_another_action_than_the_one_stored() {
    for (first, second) in [
        (push("main"), push("dev")),
        (run("empty", &["a", "b"]), run("empty", &["a b"])),
        (run("empty", &["a"]), run("workspace", &["a"])),
        (host("a.example"), host("b.example")),
        (push("main"), command("main")),
        (call("create_issue"), call("get_issue")),
    ] {
        let (mut state, one) = asked(first.clone());
        let two = ask(&mut state, second.clone());
        for (id, action) in [(one, first), (two, second)] {
            let intent = record_intent(id, action.clone());
            assert!(step(&mut state, yes(TUI, id)).contains(&intent));
            let effects = step(&mut state, Event::IntentRecorded(id));
            let started = effects.into_iter().find_map(carried_out);
            assert_eq!(started, Some((id, action)));
        }
    }
}

#[test]
fn cp01_question_shows_another_action_than_the_one_stored() {
    for action in four_kinds() {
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
                show(TUI, id, action, 0),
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
            show(TUI, queued, command("test"), 0),
        ]
    );
}

/// The user said yes to a question that did not mention an unknown result.
#[test]
fn cp01_approval_counts_for_more_than_its_screen_said() {
    let (mut state, first) = running(push("main"));
    let id = ask(&mut state, command("test"));
    assert_eq!(
        step(&mut state, finished(first, None)),
        vec![
            announce(first, Settlement::Unknown),
            show(TUI, id, command("test"), 1)
        ]
    );
    for unknown in [0, 2] {
        let old = answered(TUI, id, unknown, Answer::Approve);
        assert_eq!(step(&mut state, old), vec![]);
    }
    let as_drawn = answered(TUI, id, 1, Answer::Approve);
    assert_ne!(step(&mut state, as_drawn), vec![]);

    // A no is a no, whatever was on the screen.
    let id = ask(&mut state, command("test"));
    assert_eq!(
        step(&mut state, no(TUI, id)),
        vec![announce(id, Settlement::Refused)]
    );
}

// ------------------------------------------------------------------ CP-02

#[test]
fn cp02_expired_refused_or_abandoned_request_starts() {
    for action in four_kinds() {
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
    for action in [push("main"), command("test"), call("create_issue")] {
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
            vec![record_result(id, conclusion)]
        );
        assert_eq!(step(&mut state, Event::ResultRecorded(id)), vec![]);
    }
}

#[test]
fn cp02_request_without_a_ui_is_approved_or_dropped_before_expiry() {
    for action in four_kinds() {
        let mut state = start("");
        let id = ask(&mut state, action.clone());
        assert_eq!(step(&mut state, yes(TUI, id)), vec![], "nobody is attached");
        // Whoever comes before the expiry finds the question.
        assert_eq!(
            step(&mut state, Event::UiAttached(TUI)),
            vec![show(TUI, id, action, 0)]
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
    for action in four_kinds() {
        let (mut state, id) = asked(action.clone());
        assert_eq!(
            step(&mut state, yes(TUI, id)),
            vec![Effect::Withdraw(id), record_intent(id, action)]
        );
        // Everything but the report of the disk.
        for event in [
            yes(TUI, id),
            Event::TimerFired(id),
            finished(id, Outcome::Succeeded),
            Event::ResultRecorded(id),
            Event::RecordingRepaired(0),
            Event::UiAttached(GUI),
        ] {
            assert_eq!(step(&mut state, event), vec![]);
        }
        assert!(starts(&step(&mut state, Event::IntentRecorded(id))));
    }
}

#[test]
fn cp02_failed_journal_write_starts_an_action() {
    for action in four_kinds() {
        let (mut state, id) = asked(action.clone());
        assert_ne!(step(&mut state, yes(TUI, id)), vec![]);
        assert_eq!(
            step(&mut state, Event::IntentFailed(id)),
            vec![
                announce(id, Settlement::NotRecorded),
                Effect::RepairRecording(1)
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
        assert!(step(&mut state, fail(id)).contains(&Effect::RepairRecording(1)));
        state
    };
    // The unknown results after it: only the failed result is one.
    let failures: [(About, usize); 2] = [(Event::ResultFailed, 1), (Event::IntentFailed, 0)];
    for (fail, unknown) in failures {
        for (action, unknown) in [(command("test"), unknown), (host("new.example"), 0)] {
            let mut state = broken(fail);
            let id = ask(&mut state, action.clone());
            // Also the one that came after the failure is told.
            assert_ne!(step(&mut state, Event::UiAttached(GUI)), vec![]);
            for ui in [TUI, GUI] {
                assert_eq!(
                    step(&mut state, answered(ui, id, unknown, Answer::Approve)),
                    vec![Effect::CannotApprove { ui, id }]
                );
            }
            assert_eq!(step(&mut state, Event::RecordingRepaired(1)), vec![]);
            assert_eq!(
                step(&mut state, answered(GUI, id, unknown, Answer::Approve)),
                vec![Effect::Withdraw(id), record_intent(id, action)]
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

/// The disk failed again before anybody heard that it had been repaired.
#[test]
fn cp02_report_of_an_older_repair_lets_an_approval_through() {
    let (mut state, id) = asked(command("test"));
    let nobody = RequestId {
        process: 1,
        number: 9,
    };
    for number in 1..=3 {
        assert_eq!(
            step(&mut state, Event::ResultFailed(nobody)),
            vec![Effect::RepairRecording(number)]
        );
    }
    let not_now = || vec![Effect::CannotApprove { ui: TUI, id }];
    for number in [0, 1, 2, 4] {
        assert_eq!(step(&mut state, Event::RecordingRepaired(number)), vec![]);
        assert_eq!(step(&mut state, yes(TUI, id)), not_now(), "{number}");
    }
    assert_eq!(step(&mut state, Event::RecordingRepaired(3)), vec![]);
    // It fails again, and a report that counted before comes twice.
    assert_eq!(
        step(&mut state, Event::IntentFailed(nobody)),
        vec![Effect::RepairRecording(4)]
    );
    assert_eq!(step(&mut state, Event::RecordingRepaired(3)), vec![]);
    assert_eq!(step(&mut state, yes(TUI, id)), not_now());
}

#[test]
fn cp02_submission_beyond_the_size_limit_is_stored() {
    // 64 KiB, less a byte for each field: the kind, the directory, the two paths and this one.
    let words = ["command", "workspace", "/opt/bin/make", "/usr/bin/make"];
    let room = 65_536 - 5 - words.concat().len();
    // No line of an argument is that long.
    let long = |length| "\n".repeat(length);
    let (mut state, id) = asked(command(&long(room)));
    assert_eq!((id.process, id.number), (1, 1));
    // An empty field takes room too.
    for action in [
        command(&long(room + 1)),
        run("workspace", &[&long(room), ""]),
    ] {
        let too_large = vec![Effect::Respond(Reply::TooLarge)];
        assert_eq!(step(&mut state, Event::Submitted(action)), too_large);
    }
    assert_eq!(state.requests.len(), 1);
}

#[test]
fn cp02_submission_beyond_the_queue_limit_is_stored() {
    let (mut state, first) = asked(push("main"));
    for _ in 1..16 {
        ask(&mut state, push("main"));
    }
    let full = || vec![Effect::Respond(Reply::QueueFull)];
    for action in four_kinds() {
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
    for action in four_kinds() {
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

/// The number is on every question, since the requester chooses how to spell an action.
#[test]
fn cp03_unknown_result_is_not_shown_when_the_action_is_asked_again() {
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
        (push("main"), push("main"), 1),
        (push("main"), push("dev"), 1),
        (command("a"), command("a "), 1),
        (command("a"), push("main"), 1),
        (call("a"), push("main"), 1),
        (push("main"), call("a"), 1),
        // The list of hosts is empty again. A host that is opened twice is open.
        (command("a"), host("new.example"), 0),
        (host("new.example"), host("new.example"), 0),
        (host("new.example"), push("main"), 0),
    ];
    for (before, now, unknown) in cases {
        let mut state = start(&intent(&before));
        let id = ask(&mut state, now.clone());
        let shown = vec![show(TUI, id, now, unknown)];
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
            Effect::RepairRecording(1),
            show(TUI, second, push("main"), 1),
        ]
    );
    assert_eq!(state.unknown(), &BTreeMap::from([(first, push("main"))]));
}

/// The connection broke off after the push was sent, or the command was killed.
#[test]
fn cp03_result_the_executor_cannot_tell_is_forgotten() {
    for action in [push("main"), command("test"), call("create_issue")] {
        let (mut state, first) = running(action.clone());
        assert_eq!(
            step(&mut state, finished(first, None)),
            vec![announce(first, Settlement::Unknown)]
        );
        assert_eq!(state.unknown(), &BTreeMap::from([(first, action.clone())]));
        // A better answer comes too late, and the next one is marked twice.
        let better = finished(first, Outcome::Succeeded);
        assert_eq!(step(&mut state, better), vec![]);
        let second = ask(&mut state, action.clone());
        let approve = answered(TUI, second, 1, Answer::Approve);
        assert_ne!(step(&mut state, approve), vec![]);
        assert!(starts(&step(&mut state, Event::IntentRecorded(second))));
        assert_ne!(step(&mut state, finished(second, None)), vec![]);
        let third = ask(&mut state, action.clone());
        assert_eq!(
            step(&mut state, Event::UiAttached(GUI)),
            vec![show(GUI, third, action, 2)]
        );
    }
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
    for action in four_kinds() {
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
            vec![record_result(id, conclusion)]
        );
        assert_eq!(step(&mut state, Event::IntentRecorded(id)), vec![]);
    }
}

#[test]
fn cp08_abort_of_a_running_action_is_confirmed() {
    for action in [push("main"), command("test"), call("create_issue")] {
        let end = |id, why| vec![Effect::EndCommand { id, why }];
        let is_sent = matches!(action, Action::Push(_) | Action::McpCall(_));
        let (mut state, id) = running(action);
        let too_late = vec![Effect::AbortTooLate(id)];
        let (aborted, left) = if is_sent {
            (vec![Effect::AbortTooLate(id)], vec![])
        } else {
            (end(id, Stop::Aborted), end(id, Stop::Abandoned))
        };
        assert_eq!(step(&mut state, Event::AbortRequested(id)), aborted);
        assert_eq!(step(&mut state, Event::RequesterGone(id)), left);
        // It was done before it heard of that.
        assert_ne!(step(&mut state, finished(id, Outcome::Failed)), vec![]);
        assert_eq!(step(&mut state, Event::AbortRequested(id)), too_late);
        assert_eq!(step(&mut state, Event::RequesterGone(id)), vec![]);
        assert_eq!(
            step(&mut state, Event::ResultRecorded(id)),
            vec![announce(id, Settlement::Completed(Outcome::Failed))]
        );
    }
}

// ------------------------------------------------------------------ CP-11

#[test]
fn cp11_second_answer_changes_the_outcome() {
    for action in four_kinds() {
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
    let (mut state, first) = asked(push("main"));
    let second = ask(&mut state, command("test"));
    assert_eq!(
        step(&mut state, Event::UiAttached(GUI)),
        vec![show(GUI, first, push("main"), 0)]
    );
    assert_eq!(
        step(&mut state, Event::TimerFired(first)),
        vec![
            announce(first, Settlement::Expired),
            show_after(Settlement::Expired, TUI, second, command("test")),
            show_after(Settlement::Expired, GUI, second, command("test")),
        ]
    );
    // One that comes back gets what it would have if it had stayed.
    assert_eq!(step(&mut state, Event::UiDetached(TUI)), vec![]);
    assert_eq!(
        step(&mut state, Event::UiAttached(TUI)),
        vec![show_after(
            Settlement::Expired,
            TUI,
            second,
            command("test")
        )]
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

// ------------------------------------------------------------------ CP-13

/// The requester takes back what the user reads, and the next question comes under the key.
#[test]
fn cp13_question_does_not_say_that_nobody_answered_the_one_before() {
    let abandoned = Settlement::Stopped(Stop::Abandoned);
    let aborted = Settlement::Stopped(Stop::Aborted);
    let ends: [(About, Settlement); 3] = [
        (Event::RequesterGone, abandoned),
        (Event::AbortRequested, aborted),
        (Event::TimerFired, Settlement::Expired),
    ];
    for (end, settlement) in ends {
        let (mut state, first) = asked(push("main"));
        let second = ask(&mut state, command("test"));
        assert_eq!(
            step(&mut state, end(first)),
            vec![
                announce(first, settlement),
                show_after(settlement, TUI, second, command("test")),
            ]
        );
        // Also if the screen was empty in between, and for whoever comes later.
        assert_ne!(step(&mut state, end(second)), vec![]);
        let third = ask(&mut state, push("dev"));
        assert_eq!(
            step(&mut state, Event::UiAttached(GUI)),
            vec![show_after(settlement, GUI, third, push("dev"))]
        );
        // One that ended behind the screen was nobody's question.
        let fourth = ask(&mut state, push("a"));
        let fifth = ask(&mut state, push("b"));
        assert_eq!(step(&mut state, end(fourth)).len(), 1);
        // After an answer there is nothing to say.
        assert_eq!(
            step(&mut state, no(TUI, third)),
            vec![
                announce(third, Settlement::Refused),
                show(TUI, fifth, push("b"), 0),
                show(GUI, fifth, push("b"), 0),
            ]
        );
        let sixth = ask(&mut state, push("c"));
        assert!(step(&mut state, yes(TUI, fifth)).contains(&show(GUI, sixth, push("c"), 0)));
    }
}

/// The times that were agreed. Whoever shortens one has to say so here.
#[test]
fn cp13_question_takes_an_approval_too_early() {
    let hold = four_kinds().map(|action| action.hold().as_millis());
    assert_eq!(hold, [1000, 2000, 1000, 1000]);
}
