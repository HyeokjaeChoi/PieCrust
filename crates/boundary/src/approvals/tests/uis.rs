//! Screens that come late, leave early, answer twice or do not listen.

use piecrust_policy::host_command::HostCommand;

use super::*;

/// The question waits without any UI, and the first yes or no counts.
#[tokio::test]
async fn cp11_question_needs_a_ui_that_is_there_or_is_answered_twice() {
    let outer = Outer::new("uis", at_once);
    let session = outer.session().await;
    let mut early = session.approvals.attach().await;
    let git = outer.git(&PUSH);
    let shown = asked(&mut early).await;
    // The first question of another session has the same numbers.
    let elsewhere = RequestId {
        session: SessionId::new(2),
        ..shown.id.clone()
    };
    early.answer(elsewhere, 0, Answer::Approve).await;
    drop(early);
    let mut waiting = session.approvals.waiting();
    assert_eq!(*waiting.borrow(), 1);

    let mut tui = session.approvals.attach().await;
    let mut gui = session.approvals.attach().await;
    let question = asked(&mut tui).await;
    assert_eq!(question, shown);
    assert_eq!(asked(&mut gui).await, question);
    tui.answer(question.id.clone(), 0, Answer::Approve).await;
    assert_eq!(next(&mut gui).await, Event::Approved(question.id.clone()));
    let none = timeout(PATIENCE, waiting.wait_for(|waiting| *waiting == 0)).await;
    none.expect("it counts as waiting after the answer")
        .unwrap();
    gui.answer(question.id.clone(), 0, Answer::Deny).await;
    let (id, ending) = (question.id.clone(), Ending::Done);
    assert_eq!(next(&mut gui).await, Event::Ended { id, ending });
    assert_eq!(ended(&mut tui).await, Ending::Done);
    let (succeeded, said) = git.end().await;
    assert!(succeeded, "{said}");
    assert_eq!(outer.sent(), 1);
}

/// Another question comes in the place of one that nobody answered. The screen has to say so.
#[tokio::test]
async fn cp13_question_takes_the_place_of_another_one_without_a_word() {
    let outer = Outer::new("replaced", at_once);
    let (session, mut relay) = Relay::session(&outer).await;
    let mut ui = session.approvals.attach().await;
    let git = outer.git(&PUSH);
    relay.pass(1).await;
    let first = asked(&mut ui).await;
    let _tool = connect(&session, "new.example");
    relay.pass(1).await;
    git.kill().await;
    let (id, ending) = (first.id, Ending::Left);
    assert_eq!(next(&mut ui).await, Event::Ended { id, ending });
    let second = asked(&mut ui).await;
    assert_eq!(second.what, What::Host("new.example".to_owned()));
    assert_eq!(second.unanswered, Some(Ending::Left));
}

/// A UI that does not read is cut off. The others and the requests go on.
#[tokio::test]
async fn cp11_ui_that_does_not_read_holds_up_the_others() {
    let outer = Outer::new("deaf", at_once);
    let session = outer.session().await;
    let mut deaf = session.approvals.attach().await;
    let mut ui = session.approvals.attach().await;
    for _ in 0..UI_QUEUE {
        let _tool = connect(&session, "new.example");
        asked(&mut ui).await;
        session.approvals.abort().await;
        assert_eq!(ended(&mut ui).await, Ending::Aborted);
    }
    let mut seen = 0;
    while timeout(PATIENCE, deaf.next()).await.unwrap().is_some() {
        seen += 1;
    }
    assert_eq!(seen, UI_QUEUE);
    // It may come back.
    let mut back = session.approvals.attach().await;
    let _tool = connect(&session, "new.example");
    assert_eq!(asked(&mut back).await, asked(&mut ui).await);
}

/// The disk is full for a while. The crash tests have a real one, which stays full.
#[tokio::test]
async fn cp02_nobody_hears_that_nothing_can_be_recorded_or_that_it_works_again() {
    let outer = Outer::new("repair", at_once);
    let policy = Policy::parse(POLICY, PathFlavor::Linux, |_| None).unwrap();
    let (journal, state) = Journal::open(&outer.directory().join("journal"), &policy).unwrap();
    let journal = Arc::new(Mutex::new(journal));
    let hold = hold(&journal);
    let policy = Arc::new(Mutex::new(policy));
    let commands = commands(&outer.directory());
    let mut hands = Hands::new(
        this_session(),
        Arc::clone(&journal),
        policy,
        (there(), mpsc::channel(1).0),
        commands,
        WAIT,
    );
    // One of a repair that nobody waits for any more, and the same one twice.
    let full = "no space\u{202e} left";
    let fail = [(9, "old news"), (0, full), (0, full)].map(|(number, reason)| {
        let (fail, failed) = oneshot::channel();
        hands.tasks.spawn(async move {
            failed.await.unwrap();
            Report::Repair {
                number,
                pause: Duration::ZERO,
                result: Err(io::Error::other(reason)),
            }
        });
        fail
    });
    let (_questions, asked) = mpsc::channel(1);
    let (approvals, _driver) = drive(state, hands, asked);
    let mut ui = approvals.attach().await;
    // Its attachment is through as well, then.
    approvals.abort().await;
    for fail in fail {
        fail.send(()).unwrap();
    }
    let Event::CannotRecord(reason) = next(&mut ui).await else {
        panic!("it did not say so");
    };
    assert!(reason.contains("no space") && !reason.contains('\u{202e}'));
    // One that comes now hears it too.
    let mut late = approvals.attach().await;
    assert_eq!(next(&mut late).await, Event::CannotRecord(reason));
    drop(hold);
    for ui in [&mut ui, &mut late] {
        assert_eq!(next(ui).await, Event::Records);
    }
}

/// Nobody knows what work did that died in a bug. The approvals end, and the next process says
/// what may have run.
#[tokio::test]
async fn cp03_work_that_died_is_waited_for_forever() {
    let outer = Outer::new("died", at_once);
    let policy = Policy::parse(POLICY, PathFlavor::Linux, |_| None).unwrap();
    let (journal, state) = Journal::open(&outer.directory().join("journal"), &policy).unwrap();
    let journal = Arc::new(Mutex::new(journal));
    let mut hands = Hands::new(
        this_session(),
        journal,
        Arc::new(Mutex::new(policy)),
        (there(), mpsc::channel(1).0),
        commands(&outer.directory()),
        WAIT,
    );
    hands.tasks.spawn(async { panic!("a bug") });
    let (_questions, asked) = mpsc::channel(1);
    let (approvals, _driver) = drive(state, hands, asked);
    let mut ui = approvals.attach().await;
    let end = timeout(Duration::from_secs(20), ui.next()).await;
    assert_eq!(end, Ok(None));
    assert!(approvals.are_over());
}

/// What an earlier session ran is told, also by a session that does not start.
#[test]
fn cp03_unknown_command_of_a_session_that_does_not_start_is_kept_back() {
    let fields = ["empty", "/opt/bin/tool", "/opt/lib/tool", "", "two\nlines"];
    let command = HostCommand::from_fields(&fields).unwrap();
    let id = rules::RequestId {
        process: 1,
        number: 2,
    };
    let unknown = [(id, Action::HostCommand(command))].into();
    let what = What::Command {
        program: "/opt/bin/tool".to_owned(),
        real: Some("/opt/lib/tool".to_owned()),
        arguments: vec![String::new(), "two\nlines".to_owned()],
        directory: Directory::Empty,
    };
    let told = super::super::unknown(&this_session(), &OpenError::Full { unknown });
    assert_eq!(told, [(sent(&this_session(), id), what)]);
}
