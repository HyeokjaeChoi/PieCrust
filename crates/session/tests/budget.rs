//! What the session process and a UI do with one line of pi before a frame is drawn (plan, 7.4).
//! The frames are measured with each UI. The socket between the processes is in neither.

use std::time::Instant;

use piecrust_core::{Session, step};
use piecrust_pi::Decoder;
use piecrust_protocol::{Incoming, MAX_TO_UI, ToUi, encode};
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
