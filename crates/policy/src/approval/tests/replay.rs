//! Replays runs of `specs/approval_replay.qnt` on the real `step`.
//!
//! After every event the whole state and all effects are compared, and after every crash what
//! `recovery` makes of the journal. The state is written out in the terms of the specification,
//! so a name that differs from it fails here too. `scripts/spec-traces.mjs` makes the traces;
//! those in `specs/traces` need no Quint. Set `TRACE_DIR` to replay others.

#![expect(
    clippy::indexing_slicing,
    reason = "a trace without the expected fields has to fail the test"
)]

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::*;

/// Of the specification. The product allows more.
const SPEC_QUEUE_LIMIT: usize = 2;

#[test]
fn cp02_step_differs_from_the_specification_on_a_recorded_run() {
    replay(0);
}

#[test]
fn cp03_mcp_call_moves_unlike_a_push() {
    replay(1);
}

fn replay(turn: u64) {
    let traces = traces();
    assert!(!traces.is_empty(), "no traces");
    for (name, trace) in &traces {
        let mut state = started("");
        for (i, recorded) in trace.as_array().unwrap().iter().enumerate() {
            let input = &recorded["input"];
            let at = format!("{name} step {i}: {}", text(input));
            let effects = match tag(input) {
                "Boot" => vec![],
                "Deliver" => {
                    let event = event(&input["value"], next(&state), turn);
                    step(&mut state, event)
                }
                "CrashLosing" => {
                    let process = number(&recorded["manager"]["process"]);
                    state = started(&journal(process - 1, &recorded["disk"], turn));
                    vec![]
                }
                other => panic!("{at}: unknown input {other}"),
            };
            assert_eq!(
                text(&spec_state(&state, turn)),
                text(&recorded["manager"]),
                "{at}\n left: Rust, right: the specification"
            );
            // The specification has a set. What a set hides is a repeat and the order.
            assert!(
                effects.is_sorted_by_key(|e| matches!(e, Effect::Show { .. })),
                "{at}\n a question is shown before the last one is taken down"
            );
            let effects: Vec<Value> = effects
                .into_iter()
                .map(|effect| spec_effect(effect, turn))
                .collect();
            assert_eq!(
                text(&json!({ "#set": effects })),
                text(&recorded["effects"]),
                "{at}\n left: Rust, right: the specification"
            );
        }
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "reads the recorded runs of the specification"
)]
fn traces() -> Vec<(String, Value)> {
    let checked_in = || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../specs/traces");
    let dir = std::env::var_os("TRACE_DIR").map_or_else(checked_in, PathBuf::from);
    let entries = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    let mut files: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
    files.sort();
    let read = |file: &PathBuf| {
        let trace = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        (file.display().to_string(), trace)
    };
    files.iter().map(read).collect()
}

fn started(journal: &str) -> Approvals {
    let mut state = start(journal);
    state.queue_limit = SPEC_QUEUE_LIMIT;
    state
}

/// The journal that has these entries, after this many starts.
fn journal(processes: u64, disk: &Value, turn: u64) -> String {
    let mut text = String::new();
    for process in 1..=processes {
        text += &recovery::read(text.as_bytes()).unwrap().start();
        for entry in disk["#map"].as_array().unwrap() {
            let (id, entry) = (id(&entry[0]), &entry[1]);
            if id.process != process {
                continue;
            }
            let action = action(&entry["act"], id, turn);
            text += &Record::Intent { id, action }.to_text();
            if tag(&entry["entry"]) == "Concluded" {
                let conclusion = conclusion(&entry["entry"]["value"]);
                text += &Record::Result { id, conclusion }.to_text();
            }
        }
    }
    text
}

// From the specification to Rust.

fn tag(value: &Value) -> &str {
    value["tag"].as_str().unwrap()
}

fn number(value: &Value) -> u64 {
    value["#bigint"].as_str().unwrap().parse().unwrap()
}

fn id(value: &Value) -> RequestId {
    RequestId {
        process: number(&value["process"]),
        number: number(&value["n"]),
    }
}

fn ui(value: &Value) -> UiId {
    match value.as_str() {
        Some("tui") => TUI,
        Some("gui") => GUI,
        _ => panic!("unknown UI {value}"),
    }
}

fn next(state: &Approvals) -> RequestId {
    RequestId {
        process: state.process,
        number: state.next,
    }
}

/// `Push` of the specification is whatever cannot be taken back once it was sent. Every second
/// request is a call of an MCP tool instead, and with the other `turn` it is the others. So the
/// two kinds also meet, and one that moves unlike the other differs from the specification.
fn sent_for_good(id: RequestId, turn: u64) -> Action {
    if (id.number + turn).is_multiple_of(2) {
        push("main")
    } else {
        call("create_issue")
    }
}

fn action(value: &Value, id: RequestId, turn: u64) -> Action {
    match tag(value) {
        "Push" => sent_for_good(id, turn),
        "HostCommand" => command("test"),
        "OpenHost" => host(value["value"].as_str().unwrap()),
        "Oversized" => command(&"\n".repeat(SIZE_LIMIT)),
        other => panic!("unknown action {other}"),
    }
}

fn stop(value: &Value) -> Stop {
    match tag(value) {
        "Aborted" => Stop::Aborted,
        "Abandoned" => Stop::Abandoned,
        other => panic!("unknown reason {other}"),
    }
}

fn outcome(value: &Value) -> Outcome {
    match tag(value) {
        "Succeeded" => Outcome::Succeeded,
        "Failed" => Outcome::Failed,
        "Cut" => Outcome::Cut(stop(&value["value"])),
        other => panic!("unknown outcome {other}"),
    }
}

fn report(value: &Value) -> Option<Outcome> {
    match tag(value) {
        "Known" => Some(outcome(&value["value"])),
        "NotKnown" => None,
        other => panic!("unknown report {other}"),
    }
}

fn conclusion(value: &Value) -> Conclusion {
    match tag(value) {
        "Ran" => Conclusion::Ran(outcome(&value["value"])),
        "DidNotRun" => Conclusion::DidNotRun(stop(&value["value"])),
        other => panic!("unknown conclusion {other}"),
    }
}

/// `next` is the ID that a new request gets.
fn event(event: &Value, next: RequestId, turn: u64) -> Event {
    let value = &event["value"];
    match tag(event) {
        "Submitted" => Event::Submitted(action(value, next, turn)),
        "RequesterGone" => Event::RequesterGone(id(value)),
        "UiAttached" => Event::UiAttached(ui(value)),
        "UiDetached" => Event::UiDetached(ui(value)),
        "Answered" => {
            let answer = match tag(&value["answer"]) {
                "Approve" => Answer::Approve,
                "Deny" => Answer::Deny,
                other => panic!("unknown answer {other}"),
            };
            let unknown = usize::try_from(number(&value["unknown"])).unwrap();
            answered(ui(&value["ui"]), id(&value["id"]), unknown, answer)
        }
        "TimerFired" => Event::TimerFired(id(value)),
        "AbortRequested" => Event::AbortRequested(id(value)),
        "IntentRecorded" => Event::IntentRecorded(id(value)),
        "IntentFailed" => Event::IntentFailed(id(value)),
        "ActionFinished" => finished(id(&value["id"]), report(&value["outcome"])),
        "ResultRecorded" => Event::ResultRecorded(id(value)),
        "ResultFailed" => Event::ResultFailed(id(value)),
        "RecordingRepaired" => Event::RecordingRepaired(number(value)),
        other => panic!("unknown event {other}"),
    }
}

// From Rust to the specification.

fn variant(name: &str, value: Value) -> Value {
    json!({ "tag": name, "value": value })
}

/// A variant without fields, which Rust and the specification call the same.
fn unit(value: impl std::fmt::Debug) -> Value {
    variant(&format!("{value:?}"), json!({ "#tup": [] }))
}

fn spec_id(id: RequestId) -> Value {
    json!({ "process": id.process, "n": id.number })
}

fn spec_ui(ui: UiId) -> &'static str {
    match ui {
        TUI => "tui",
        GUI => "gui",
        UiId(_) => panic!("unknown {ui:?}"),
    }
}

/// Also checks that the payload is the one that was submitted.
fn spec_action(id: RequestId, stored: &Action, turn: u64) -> Value {
    match stored {
        Action::OpenHost(host) => variant("OpenHost", json!(host.to_string())),
        _ if *stored == sent_for_good(id, turn) => variant("Push", json!({ "#tup": [] })),
        _ if *stored == command("test") => variant("HostCommand", json!({ "#tup": [] })),
        Action::Push(_) | Action::HostCommand(_) | Action::McpCall(_) => {
            panic!("changed: {stored:?}")
        }
    }
}

fn spec_outcome(outcome: Outcome) -> Value {
    match outcome {
        Outcome::Cut(stop) => variant("Cut", unit(stop)),
        Outcome::Succeeded | Outcome::Failed => unit(outcome),
    }
}

fn spec_conclusion(conclusion: Conclusion) -> Value {
    match conclusion {
        Conclusion::Ran(outcome) => variant("Ran", spec_outcome(outcome)),
        Conclusion::DidNotRun(stop) => variant("DidNotRun", unit(stop)),
    }
}

fn spec_settlement(settlement: Settlement) -> Value {
    match settlement {
        Settlement::Stopped(stop) => variant("Stopped", unit(stop)),
        Settlement::Completed(outcome) => variant("Completed", spec_outcome(outcome)),
        Settlement::Refused
        | Settlement::Expired
        | Settlement::NotRecorded
        | Settlement::Unknown => unit(settlement),
    }
}

/// The specification has a set of at most one.
fn spec_unanswered(settlement: Option<Settlement>) -> Value {
    json!({ "#set": settlement.into_iter().map(spec_settlement).collect::<Vec<_>>() })
}

fn spec_effect(effect: Effect, turn: u64) -> Value {
    let started = |id, action| {
        variant(
            "Start",
            json!({ "id": spec_id(id), "act": spec_action(id, &action, turn) }),
        )
    };
    match effect {
        Effect::Respond(Reply::Waiting(id)) => variant("Respond", variant("Waiting", spec_id(id))),
        Effect::Respond(reply) => variant("Respond", unit(reply)),
        Effect::StartTimer(id) => variant("StartTimer", spec_id(id)),
        Effect::Show {
            ui,
            id,
            action,
            unknown,
            unanswered,
        } => {
            let question = json!({
                "id": spec_id(id),
                "act": spec_action(id, &action, turn),
                "unknown": unknown,
                "unanswered": spec_unanswered(unanswered),
            });
            variant("Show", json!({ "ui": spec_ui(ui), "question": question }))
        }
        Effect::Withdraw(id) => variant("Withdraw", spec_id(id)),
        Effect::Record(Record::Intent { id, action }) => variant(
            "RecordIntent",
            json!({ "id": spec_id(id), "act": spec_action(id, &action, turn) }),
        ),
        Effect::StartPush(approved) => {
            let (id, push) = approved.into_parts();
            started(id, Action::Push(push))
        }
        Effect::StartHostCommand(approved) => {
            let (id, command) = approved.into_parts();
            started(id, Action::HostCommand(command))
        }
        Effect::StartMcpCall(approved) => {
            let (id, call) = approved.into_parts();
            started(id, Action::McpCall(call))
        }
        Effect::AllowHost(approved) => {
            let (id, host) = approved.into_parts();
            variant(
                "AllowHost",
                json!({ "id": spec_id(id), "host": host.to_string() }),
            )
        }
        Effect::Record(Record::Result { id, conclusion }) => {
            let conclusion = spec_conclusion(conclusion);
            variant(
                "RecordResult",
                json!({ "id": spec_id(id), "conclusion": conclusion }),
            )
        }
        Effect::Announce { id, settlement } => {
            let settlement = spec_settlement(settlement);
            variant(
                "Announce",
                json!({ "id": spec_id(id), "settlement": settlement }),
            )
        }
        Effect::CannotApprove { ui, id } => variant(
            "CannotApprove",
            json!({ "ui": spec_ui(ui), "id": spec_id(id) }),
        ),
        Effect::EndCommand { id, why } => {
            variant("EndCommand", json!({ "id": spec_id(id), "why": unit(why) }))
        }
        Effect::AbortTooLate(id) => variant("AbortTooLate", spec_id(id)),
        Effect::RepairRecording(number) => variant("RepairRecording", json!(number)),
    }
}

fn spec_state(state: &Approvals, turn: u64) -> Value {
    // Named one by one, so that a new field cannot be left out here.
    let Approvals {
        process,
        next,
        queue_limit,
        uis,
        hosts,
        recording,
        failures,
        requests,
        unknown,
        unanswered,
    } = state;
    assert_eq!(*queue_limit, SPEC_QUEUE_LIMIT);
    let verdict = |name: &&str| {
        let verdict = match hosts.check(&Host::parse(name).unwrap()) {
            Ok(()) => "Allowed",
            Err(HostDenial::DeniedByPolicy | HostDenial::RefusedThisSession) => "Denied",
            Err(HostDenial::NotListed) => return None,
        };
        Some(json!([name, variant(verdict, json!({ "#tup": [] }))]))
    };
    let phase = |phase: &Phase| match phase {
        Phase::RecordingIntent(_) => variant("RecordingIntent", json!({ "#tup": [] })),
        Phase::Closing(stop) => variant("Closing", unit(stop)),
        Phase::RecordingResult(outcome) => variant("RecordingResult", spec_outcome(*outcome)),
        Phase::Pending | Phase::Running => unit(phase),
    };
    let request = |(id, r): (&RequestId, &Request)| json!([spec_id(*id), { "act": spec_action(*id, &r.action, turn), "phase": phase(&r.phase) }]);
    let names = ["allowed.example", "denied.example", "new.example"];
    json!({
        "process": process,
        "next": next,
        "uis": { "#set": uis.iter().map(|ui| spec_ui(*ui)).collect::<Vec<_>>() },
        "hosts": { "#map": names.iter().filter_map(verdict).collect::<Vec<_>>() },
        "recording": unit(recording),
        "failures": failures,
        "requests": { "#map": requests.iter().map(request).collect::<Vec<_>>() },
        "unknown": {
            "#map": unknown.iter().map(|(id, a)| json!([spec_id(*id), spec_action(*id, a, turn)])).collect::<Vec<_>>()
        },
        "unanswered": spec_unanswered(*unanswered),
    })
}

/// A value of the specification in one spelling, for comparing and reading. A repeated member
/// of a set stays visible.
fn text(value: &Value) -> String {
    let list = |values: &Value| {
        values
            .as_array()
            .unwrap()
            .iter()
            .map(text)
            .collect::<Vec<_>>()
    };
    let sorted = |mut parts: Vec<String>| {
        parts.sort();
        parts.join(", ")
    };
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Array(_) => list(value).join(" -> "),
        Value::Object(fields) => {
            if let Some(number) = fields.get("#bigint") {
                text(number)
            } else if let Some(members) = fields.get("#set") {
                format!("{{{}}}", sorted(list(members)))
            } else if let Some(entries) = fields.get("#map") {
                format!("[{}]", sorted(list(entries)))
            } else if let Some(members) = fields.get("#tup") {
                list(members).join(", ")
            } else if let (Some(tag), Some(value)) = (fields.get("tag"), fields.get("value")) {
                format!("{}({})", text(tag), text(value))
            } else {
                let field = |(name, value): (&String, &Value)| format!("{name}: {}", text(value));
                format!("{{{}}}", sorted(fields.iter().map(field).collect()))
            }
        }
        Value::Null | Value::Bool(_) => panic!("not of the specification: {value}"),
    }
}
