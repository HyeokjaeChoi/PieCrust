//! Replays traces of `spec/approval_replay.qnt` on the real `step`.
//!
//! The types of this module read themselves from a trace, so a name that differs
//! from the spec fails here. The checked-in traces need no Quint. Set TRACE_DIR
//! to replay others.

use super::*;
use serde::Deserialize;
use std::{env, fs, path::PathBuf};

#[derive(Deserialize)]
#[serde(tag = "tag", content = "value")]
enum Input {
    Boot,
    Deliver(Event),
    /// The lost writes. What the disk still has is in `journal`.
    CrashLosing(BTreeSet<Effect>),
}

#[derive(Deserialize)]
struct Stored {
    #[serde(rename = "act")]
    action: Action,
    entry: JournalEntry,
}

#[derive(Deserialize)]
struct Recorded {
    #[serde(rename = "approval_replay::approval::input")]
    input: Input,
    #[serde(rename = "approval_replay::approval::manager")]
    manager: Approvals,
    #[serde(rename = "approval_replay::approval::effects")]
    effects: BTreeSet<Effect>,
    #[serde(rename = "approval_replay::approval::journal")]
    journal: BTreeMap<RequestId, Stored>,
}

// The spec's short names, as values of the real types.

#[derive(Deserialize)]
#[serde(tag = "tag", content = "value")]
pub(super) enum SpecAction {
    Push,
    HostCommand,
    OpenHost(String),
}

impl From<SpecAction> for Action {
    fn from(action: SpecAction) -> Self {
        match action {
            SpecAction::Push => Action::Push {
                repository: "owner/repo".into(),
                branch: "main".into(),
                old: "0a".into(),
                new: "0b".into(),
            },
            SpecAction::HostCommand => Action::HostCommand {
                program: "/usr/bin/make".into(),
                arguments: vec!["test".into()],
                directory: Directory::WorkspaceRoot,
            },
            SpecAction::OpenHost(host) => Action::OpenHost(Host(host)),
        }
    }
}

impl From<u64> for ProcessId {
    fn from(process: u64) -> Self {
        ProcessId(process.into())
    }
}

impl From<String> for UiId {
    fn from(ui: String) -> Self {
        UiId(["tui", "gui"].iter().position(|name| *name == ui).expect("a UI of the spec") as u32)
    }
}

pub(super) fn queue_limit() -> usize {
    2
}

pub(super) fn policy() -> Policy {
    let hosts = [("allowed.example", Verdict::Allowed), ("denied.example", Verdict::Denied)];
    Policy {
        hosts: hosts.map(|(host, verdict)| (Host(host.into()), verdict)).into(),
        queue_limit: queue_limit(),
    }
}

#[test]
fn traces_of_the_spec_replay_on_step() {
    replay_all(|_, _, _, _, _| {});
}

/// `seen` gets the file, the state before, the event, the state after and the effects.
pub(super) fn replay_all(mut seen: impl FnMut(&str, &Approvals, &Event, &Approvals, &[Effect])) {
    let dir = env::var_os("TRACE_DIR").map_or_else(|| "traces".into(), PathBuf::from);
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no traces in {}", dir.display());

    for file in files {
        let name = file.display().to_string();
        let trace: itf::Trace<Recorded> = itf::trace_from_str(&fs::read_to_string(&file).unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut state = recover(ProcessId(0), policy(), []);
        for (i, recorded) in trace.states.into_iter().enumerate() {
            let Recorded { input, manager, effects: expected, journal } = recorded.value;
            let mut effects = vec![];
            let mut what = "boot".to_string();
            match input {
                Input::Boot => {}
                Input::Deliver(event) => {
                    what = format!("{event:?}");
                    let before = state.clone();
                    effects = step(&mut state, event.clone());
                    seen(&name, &before, &event, &state, &effects);
                }
                Input::CrashLosing(lost) => {
                    what = format!("restart without {lost:?}");
                    let journal = journal.into_iter().map(|(id, s)| (id, s.action, s.entry));
                    state = recover(manager.process, policy(), journal);
                }
            }
            assert_eq!(manager, state, "{name} step {i}: {what}\n left: spec, right: Rust");
            // The spec has a set. What a set hides is a repeat and the order.
            assert!(
                effects.is_sorted_by_key(|e| matches!(e, Effect::Show { .. })),
                "{name} step {i}: {what}\n a question is shown before the last one is taken down",
            );
            let count = effects.len();
            let effects = BTreeSet::from_iter(effects);
            assert_eq!(count, effects.len(), "{name} step {i}: {what}\n repeated effect");
            assert_eq!(expected, effects, "{name} step {i}: {what}\n left: spec, right: Rust");
        }
    }
}
