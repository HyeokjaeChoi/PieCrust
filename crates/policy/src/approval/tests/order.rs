//! Any event in any order, also reports of what never happened. The traces of the specification
//! hold only what an honest caller can send.

use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any};
use proptest::sample::select;
use proptest::{prop_assert, prop_assert_eq, prop_oneof, proptest};

use super::*;

fn event() -> impl Strategy<Value = Event> {
    let id = (1..3u64, 1..7u64).prop_map(|(process, number)| RequestId { process, number });
    let ui = prop_oneof![Just(TUI), Just(GUI)];
    let answer = prop_oneof![3 => Just(Answer::Approve), 1 => Just(Answer::Deny)];
    let kinds = prop_oneof![
        Just(push("main")),
        Just(push("dev")),
        Just(command("test")),
        Just(host("new.example")),
    ];
    let about = select(vec![
        Event::RequesterGone as fn(RequestId) -> Event,
        Event::TimerFired,
        Event::AbortRequested,
        Event::IntentFailed,
        Event::ResultRecorded,
        Event::ResultFailed,
        |id| finished(id, Outcome::Succeeded),
    ]);
    prop_oneof![
        4 => kinds.prop_map(Event::Submitted),
        2 => ui.clone().prop_map(Event::UiAttached),
        1 => ui.clone().prop_map(Event::UiDetached),
        6 => (ui, id.clone(), answer).prop_map(|(ui, id, answer)| Event::Answered { ui, id, answer }),
        6 => id.clone().prop_map(Event::IntentRecorded),
        4 => (about, id).prop_map(|(event, id)| event(id)),
        2 => Just(Event::RecordingRepaired),
    ]
}

/// What a request has been through, learnt from the events and effects alone.
#[derive(Default)]
struct Seen {
    asked: BTreeMap<RequestId, Action>,
    screens: BTreeMap<UiId, RequestId>,
    approved: Vec<RequestId>,
    started: Vec<RequestId>,
    ended: Vec<RequestId>,
}

proptest! {
    #[test]
    fn cp03_some_order_of_events_starts_an_action_twice_or_unapproved(
        events in vec(event(), 0..60),
        second_life in any::<bool>(),
    ) {
        let first = recovery::read(b"").unwrap().start();
        let mut state = start(if second_life { &first } else { "" });
        let mut seen = Seen::default();
        for event in events {
            let mut submitted = None;
            let mut recorded = None;
            match &event {
                Event::Submitted(action) => submitted = Some(action.clone()),
                Event::Answered { ui, id, answer: Answer::Approve }
                    if seen.screens.get(ui) == Some(id) => seen.approved.push(*id),
                Event::UiDetached(ui) => { seen.screens.remove(ui); }
                Event::IntentRecorded(id) => recorded = Some(*id),
                _ => {}
            }
            for effect in step(&mut state, event) {
                let start = match effect {
                    Effect::Respond(Reply::Waiting(id)) => {
                        let action = submitted.clone();
                        prop_assert_eq!(&action, &Some(seen.asked.entry(id).or_insert(action.clone().unwrap()).clone()));
                        continue;
                    }
                    Effect::Show { ui, id, action, .. } => {
                        prop_assert_eq!(seen.asked.get(&id), Some(&action));
                        seen.screens.insert(ui, id);
                        continue;
                    }
                    Effect::Withdraw(id) => {
                        seen.screens.retain(|_, shown| *shown != id);
                        continue;
                    }
                    Effect::Announce { id, .. } => {
                        prop_assert!(!seen.ended.contains(&id), "ends twice");
                        seen.screens.retain(|_, shown| *shown != id);
                        seen.ended.push(id);
                        continue;
                    }
                    Effect::StartPush(approved) => {
                        let (id, push) = approved.into_parts();
                        (id, Action::Push(push))
                    }
                    Effect::StartHostCommand(approved) => {
                        let (id, command) = approved.into_parts();
                        (id, Action::HostCommand(command))
                    }
                    Effect::AllowHost(approved) => {
                        let (id, host) = approved.into_parts();
                        (id, Action::OpenHost(host))
                    }
                    _ => continue,
                };
                let (id, action) = start;
                prop_assert_eq!(recorded, Some(id), "without its intent on the disk");
                prop_assert_eq!(seen.asked.get(&id), Some(&action));
                prop_assert!(seen.approved.contains(&id), "without an approval");
                prop_assert!(!seen.ended.contains(&id), "after its end");
                prop_assert!(!seen.started.contains(&id), "twice");
                seen.started.push(id);
            }
        }
    }
}
