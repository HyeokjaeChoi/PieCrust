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
        |id| finished(id, Outcome::Cut(Stop::Aborted)),
        |id| finished(id, None),
    ]);
    let unknown = prop_oneof![3 => Just(0), 1 => 1..4usize];
    prop_oneof![
        4 => kinds.prop_map(Event::Submitted),
        2 => ui.clone().prop_map(Event::UiAttached),
        1 => ui.clone().prop_map(Event::UiDetached),
        6 => (ui, id.clone(), unknown, answer).prop_map(|(ui, id, n, answer)| answered(ui, id, n, answer)),
        6 => id.clone().prop_map(Event::IntentRecorded),
        4 => (about, id).prop_map(|(event, id)| event(id)),
        2 => (1..5u64).prop_map(Event::RecordingRepaired),
    ]
}

/// What a request has been through, learnt from the events and effects alone.
#[derive(Default)]
struct Seen {
    asked: BTreeMap<RequestId, Action>,
    screens: BTreeMap<UiId, (RequestId, usize)>,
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
            if let Event::Submitted(action) = &event {
                submitted = Some(action.clone());
            } else if let Event::Answered { ui, id, unknown, answer: Answer::Approve } = &event {
                if seen.screens.get(ui) == Some(&(*id, *unknown)) {
                    seen.approved.push(*id);
                }
            } else if let Event::UiDetached(ui) = &event {
                seen.screens.remove(ui);
            } else if let Event::IntentRecorded(id) = &event {
                recorded = Some(*id);
            }
            for effect in step(&mut state, event) {
                if let Effect::Respond(Reply::Waiting(id)) = &effect {
                    let action = submitted.clone().unwrap();
                    let first = seen.asked.entry(*id).or_insert_with(|| action.clone());
                    prop_assert_eq!(&*first, &action, "an ID for two actions");
                } else if let Effect::Show { ui, id, action, unknown, .. } = &effect {
                    prop_assert_eq!(seen.asked.get(id), Some(action));
                    seen.screens.insert(*ui, (*id, *unknown));
                } else if let Effect::Withdraw(id) = &effect {
                    seen.screens.retain(|_, (shown, _)| shown != id);
                } else if let Effect::Record(Record::Result { id, conclusion }) = &effect {
                    let ran = matches!(conclusion, Conclusion::Ran(_));
                    prop_assert_eq!(ran, seen.started.contains(id), "a false record");
                } else if let Effect::Announce { id, settlement } = &effect {
                    prop_assert!(!seen.ended.contains(id), "ends twice");
                    let ran = matches!(settlement, Settlement::Completed(_) | Settlement::Unknown);
                    prop_assert_eq!(ran, seen.started.contains(id), "a false {:?}", settlement);
                    seen.screens.retain(|_, (shown, _)| shown != id);
                    seen.ended.push(*id);
                }
                if let Some((id, action)) = carried_out(effect) {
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
}
