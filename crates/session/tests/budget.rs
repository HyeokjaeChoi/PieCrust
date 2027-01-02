//! What the session process and a UI do with one line of pi before a frame is drawn (plan, 7.4).
//! The frames are measured with each UI. The socket between the processes is in neither.

use std::time::Instant;

use piecrust_core::{Session, Text, step};
use piecrust_pi::Decoder;
use piecrust_protocol::{Attached, Incoming, MAX_TO_UI, SessionId, ToUi, encode};
use piecrust_testkit::{fixtures, report_times};

#[test]
fn budget_report_line_of_pi_to_an_event_in_a_ui() {
    let record = include_str!("../../pi/tests/fixtures/cycle.jsonl");
    let mut times = Vec::new();
    for _ in 0..5 {
        let (mut session, mut copy) = (Session::default(), Session::default());
        for event in fixtures::long_session(500) {
            step(&mut session, event.clone());
            step(&mut copy, event);
        }
        let mut decoder = Decoder::default();
        let mut incoming = Incoming::<ToUi>::new(MAX_TO_UI);
        for line in record.split_inclusive('\n') {
            let before = Instant::now();
            let events: Vec<_> = decoder
                .feed(line.as_bytes())
                .into_iter()
                // The record has answers to ids that no number names.
                .filter_map(Result::ok)
                .collect();
            if events.is_empty() {
                continue;
            }
            for event in &events {
                step(&mut session, event.clone());
            }
            let sent = encode(&ToUi::Events { first: 0, events }).unwrap();
            let Some(ToUi::Events { events, .. }) = incoming.next(&mut &*sent).unwrap() else {
                panic!("not the events that were sent");
            };
            for event in events {
                step(&mut copy, event);
            }
            times.push(before.elapsed());
        }
    }
    assert!(times.len() > 100, "{}", times.len());
    report_times("line of pi to an event in a UI, 500 turns", times);
}

/// What the two processes do with the whole session when a UI comes to it. The last of these is
/// more than a transcript keeps, which is 16 MiB.
#[test]
fn budget_report_ui_comes_to_a_long_session() {
    for turns in [333, 3333, 20_000] {
        let mut session = Session::default();
        for event in fixtures::long_session(turns) {
            step(&mut session, event);
        }
        let (mut sends, mut reads, mut bytes) = (Vec::new(), Vec::new(), 0);
        for _ in 0..10 {
            let attached = Attached {
                id: SessionId::new(1),
                workspace: Text::new("~/work"),
                next: 0,
                session: session.clone(),
            };
            let begun = Instant::now();
            let sent = encode(&ToUi::Attached(Box::new(attached))).unwrap();
            sends.push(begun.elapsed());
            bytes = sent.len();
            let begun = Instant::now();
            let read = Incoming::<ToUi>::new(MAX_TO_UI).next(&mut &*sent);
            reads.push(begun.elapsed());
            assert!(matches!(read, Ok(Some(ToUi::Attached(_)))));
        }
        let what = format!("session of {turns} turns, {bytes} bytes");
        report_times(&format!("{what}: written for a UI"), sends);
        report_times(&format!("{what}: read by it"), reads);
    }
}
