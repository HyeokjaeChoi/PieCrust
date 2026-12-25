//! Every event in every phase, for one request that is alone.

use super::*;

/// Where the request is, how to get there from a question on the screen, and what each event
/// then does. The columns are the events of `EVENTS`. Written from the rules at the top of
/// `specs/approval.qnt`.
type Row = (
    &'static str,
    &'static [fn(RequestId) -> Event],
    [&'static str; 11],
);

const EVENTS: [fn(RequestId) -> Event; 11] = [
    Event::RequesterGone,
    |id| yes(TUI, id),
    |id| no(TUI, id),
    Event::TimerFired,
    Event::AbortRequested,
    Event::IntentRecorded,
    Event::IntentFailed,
    |id| finished(id, Outcome::Succeeded),
    Event::ResultRecorded,
    Event::ResultFailed,
    |id| finished(id, None),
];

const APPROVE: fn(RequestId) -> Event = |id| yes(TUI, id);
const FAIL: fn(RequestId) -> Event = |id| finished(id, Outcome::Failed);
const BROKEN: &str = "repair";

/// A push, an MCP call and a host command, apart from the one that runs.
#[rustfmt::skip]
const RUN_ONCE: &[Row] = &[
    ("pending", &[],
     ["abandoned", "approved", "refused", "expired", "aborted", "", BROKEN, "", "", BROKEN, ""]),
    ("recording the intent", &[APPROVE],
     ["abandoned", "", "", "", "aborted", "START", "not recorded, repair", "", "", BROKEN, ""]),
    ("aborted while recording", &[APPROVE, Event::AbortRequested],
     ["", "", "", "", "", "write DidNotRun(Aborted)", BROKEN, "", "", BROKEN, ""]),
    ("abandoned while recording", &[APPROVE, Event::RequesterGone],
     ["", "", "", "", "", "write DidNotRun(Abandoned)", BROKEN, "", "", BROKEN, ""]),
    ("recording the result", &[APPROVE, Event::IntentRecorded, FAIL],
     ["", "", "", "", "too late", "", BROKEN, "", "completed Failed", "unknown, repair", ""]),
    ("completed", &[APPROVE, Event::IntentRecorded, FAIL, Event::ResultRecorded],
     ["", "", "", "", "", "", BROKEN, "", "", BROKEN, ""]),
    ("refused", &[|id| no(TUI, id)],
     ["", "", "", "", "", "", BROKEN, "", "", BROKEN, ""]),
];

#[rustfmt::skip]
const PUSH_RUNS: &[Row] = &[
    ("running", &[APPROVE, Event::IntentRecorded],
     ["", "", "", "", "too late", "", BROKEN, "write Ran(Succeeded)", "", BROKEN, "unknown"]),
];

#[rustfmt::skip]
const COMMAND_RUNS: &[Row] = &[
    ("running", &[APPROVE, Event::IntentRecorded],
     ["end it (Abandoned)", "", "", "", "end it (Aborted)", "", BROKEN, "write Ran(Succeeded)", "", BROKEN, "unknown"]),
];

#[rustfmt::skip]
const HOST: &[Row] = &[
    ("pending", &[],
     ["", "approved", "refused", "expired", "aborted", "", BROKEN, "", "", BROKEN, ""]),
    ("recording the intent", &[APPROVE],
     ["", "", "", "", "aborted", "START, completed Succeeded", "not recorded, repair", "", "", BROKEN, ""]),
    ("aborted while recording", &[APPROVE, Event::AbortRequested],
     ["", "", "", "", "", "write DidNotRun(Aborted)", BROKEN, "", "", BROKEN, ""]),
    ("open", &[APPROVE, Event::IntentRecorded],
     ["", "", "", "", "", "", BROKEN, "", "", BROKEN, ""]),
];

fn said(effects: &[Effect]) -> String {
    let words = effects.iter().map(|effect| match effect {
        Effect::StartPush(_)
        | Effect::StartHostCommand(_)
        | Effect::StartMcpCall(_)
        | Effect::AllowHost(_) => "START".into(),
        Effect::Withdraw(_) => "approved".into(),
        // Always together with `Withdraw`.
        Effect::Record(Record::Intent { .. }) => String::new(),
        Effect::Record(Record::Result { conclusion, .. }) => format!("write {conclusion:?}"),
        Effect::EndCommand { why, .. } => format!("end it ({why:?})"),
        Effect::AbortTooLate(_) => "too late".into(),
        Effect::RepairRecording(1) => "repair".into(),
        Effect::Announce { settlement, .. } => match settlement {
            Settlement::Refused => "refused".into(),
            Settlement::Expired => "expired".into(),
            Settlement::Stopped(Stop::Aborted) => "aborted".into(),
            Settlement::Stopped(Stop::Abandoned) => "abandoned".into(),
            Settlement::NotRecorded => "not recorded".into(),
            Settlement::Completed(outcome) => format!("completed {outcome:?}"),
            Settlement::Unknown => "unknown".into(),
        },
        Effect::Respond(_)
        | Effect::StartTimer(_)
        | Effect::Show { .. }
        | Effect::CannotApprove { .. }
        | Effect::RepairRecording(_) => format!("unexpected {effect:?}"),
    });
    let words: Vec<String> = words.filter(|word| !word.is_empty()).collect();
    words.join(", ")
}

/// Calls `check` with the state, the request, the event and what the table says.
fn each_cell(mut check: impl FnMut(&str, Approvals, RequestId, Event, &str)) {
    let kinds = [
        (push("main"), RUN_ONCE),
        (push("main"), PUSH_RUNS),
        (call("create_issue"), RUN_ONCE),
        (call("create_issue"), PUSH_RUNS),
        (command("test"), RUN_ONCE),
        (command("test"), COMMAND_RUNS),
        (host("new.example"), HOST),
    ];
    for (action, rows) in kinds {
        for (phase, way, expected) in rows {
            for (event, expected) in EVENTS.iter().zip(expected) {
                let (mut state, id) = asked(action.clone());
                for event in *way {
                    assert_ne!(step(&mut state, event(id)), vec![], "{action:?} {phase}");
                }
                let event = event(id);
                let cell = format!("{action:?}, {phase}, {event:?}");
                check(&cell, state, id, event, expected);
            }
        }
    }
}

#[test]
fn cp02_action_starts_without_an_approval() {
    let mut started = 0;
    each_cell(|cell, mut state, _, event, expected| {
        let effects = step(&mut state, event);
        assert_eq!(said(&effects), *expected, "{cell}");
        started += u32::from(starts(&effects));
    });
    assert_eq!(started, 4, "one cell for each kind of action");
}

/// Where the table says nothing, nothing changes either. Nor does it when an abort is too late or
/// a command is told to end.
#[test]
fn cp02_report_nobody_asked_for_moves_a_request() {
    let mut silent = 0;
    each_cell(|cell, mut state, _, event, expected| {
        let before = format!("{state:?}");
        let effects = step(&mut state, event);
        let stays = ["", "too late"].contains(&expected) || expected.starts_with("end it");
        assert_eq!(format!("{state:?}") == before, stays, "{cell}: {effects:?}");
        silent += u32::from(stays);
    });
    assert!(silent > 100, "only {silent} cells say nothing");
}
