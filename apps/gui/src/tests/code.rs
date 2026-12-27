//! That the code on the screen is asked for its colours, from the thread beside the window. Which
//! colours it gets is tested where they are.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use piecrust_core::{Block, Event, Session, step};
use piecrust_testkit::fixtures;

use super::{Ui, WIDE};

/// From now on colours come from a thread, which says when it has some.
fn colours() -> Receiver<()> {
    let (came, coming) = channel();
    piecrust_colour::work_beside(move || drop(came.send(())));
    coming
}

fn came(coming: &Receiver<()>) -> bool {
    coming.recv_timeout(Duration::from_secs(30)).is_ok()
}

fn told(events: impl IntoIterator<Item = Event>) -> Ui {
    let (mut session, mut answers) = (Session::default(), 0);
    for event in events {
        step(&mut session, fixtures::numbered(&mut answers, event));
    }
    Ui::with(WIDE, false, session)
}

fn answer(text: &str) -> Vec<Event> {
    let mut events = fixtures::prompt("보여 줘");
    events.extend(fixtures::message(&[Block::Answer(text.into())]));
    events
}

#[test]
fn cp12_gui_code_of_a_diff_is_never_coloured() {
    let coming = colours();
    let mut ui = Ui::new(WIDE);
    ui.click("button", "바뀐 내용");
    ui.changes(
        "diff --git a/a.rs b/a.rs\nindex 1111111..2222222 100644\n--- a/a.rs\n+++ b/a.rs\n\
         @@ -1 +1 @@\n-let a = 1;\n+let a = 2;\n",
    );
    assert!(came(&coming));
}

#[test]
fn cp12_gui_code_of_an_answer_is_never_coloured_or_flickers_while_it_grows() {
    let coming = colours();
    let mut events = answer("```rust\nlet a = 1;\n```\n");
    let finished = events.pop();
    let mut ui = told(events);
    assert!(ui.shows("let a = 1;"));
    let early = coming.recv_timeout(Duration::from_secs(1));
    assert!(early.is_err(), "colours while it grows");
    ui.events(finished);
    assert!(came(&coming));
}
