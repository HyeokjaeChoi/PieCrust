//! Hosts that nobody has decided about, asked for by a tool in the sandbox.

use std::time::{SystemTime, UNIX_EPOCH};

use super::*;

fn opens(host: &str) -> What {
    What::Host(host.to_owned())
}

/// Rule 6 of the specification: connections to one host share a question and its answer, and
/// the answer is about the host. It outlives whoever asked first.
#[tokio::test]
async fn cp07_host_is_asked_about_twice_or_opened_without_a_yes() {
    let outer = Outer::new("host", at_once);
    let (session, mut relay) = Relay::session(&outer).await;
    let mut ui = session.approvals.attach().await;
    let first = connect(&session, "new.example");
    relay.pass(1).await;
    let question = asked(&mut ui).await;
    let expected = Question {
        id: question.id.clone(),
        what: opens("new.example"),
        warnings: Vec::new(),
        unknown: 0,
        unanswered: None,
        expires: question.expires,
        hold: question.hold,
    };
    assert_eq!(question, expected);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let left = Duration::from_secs(question.expires).checked_sub(now);
    assert!(left.is_some_and(|left| left <= WAIT), "{left:?}");
    drop(first);
    let second = connect(&session, "NEW.example");
    relay.pass(1).await;

    ui.answer(question.id.clone(), 0, Answer::Approve).await;
    let (id, ending) = (question.id.clone(), Ending::Done);
    let events = [next(&mut ui).await, next(&mut ui).await];
    assert_eq!(
        events,
        [Event::Approved(id.clone()), Event::Ended { id, ending }]
    );
    assert_eq!(refusal(second).await, None);
    // It stays open, and nothing else is.
    assert_eq!(refusal(connect(&session, "new.example")).await, None);
    assert!(relay.is_empty());
    let other = connect(&session, "sub.new.example");
    relay.pass(1).await;
    assert_eq!(asked(&mut ui).await.what, opens("sub.new.example"));
    session.approvals.abort().await;
    assert!(refusal(other).await.unwrap().contains(STOPPED));
}

/// A no counts for every connection that waits and for the rest of the session.
#[tokio::test]
async fn cp07_refused_host_is_asked_about_again_or_opened() {
    let outer = Outer::new("host-refused", at_once);
    let (session, mut relay) = Relay::session(&outer).await;
    let mut ui = session.approvals.attach().await;
    let waiting = [(); 3].map(|()| connect(&session, "new.example"));
    relay.pass(3).await;
    let question = asked(&mut ui).await;
    ui.answer(question.id.clone(), 0, Answer::Deny).await;
    let (id, ending) = (question.id.clone(), Ending::Refused);
    assert_eq!(next(&mut ui).await, Event::Ended { id, ending });
    for tool in waiting {
        assert!(refusal(tool).await.unwrap().contains(REFUSED));
    }
    let later = refusal(connect(&session, "new.example")).await.unwrap();
    assert!(later.contains("refused earlier in this session"), "{later}");
    assert!(relay.is_empty());
    assert_eq!(heard(&mut ui, &session.approvals).await, []);
}

/// Nobody has decided anything then, so it may be asked again.
#[tokio::test]
async fn cp07_expired_or_stopped_question_about_a_host_decides_about_it() {
    for (expected, reason) in [(Ending::Expired, EXPIRED), (Ending::Aborted, STOPPED)] {
        let outer = Outer::new(&format!("host-{expected:?}"), at_once);
        let wait = match expected {
            Ending::Expired => Duration::from_millis(200),
            _ => WAIT,
        };
        let session = outer.expiring(wait).await;
        let mut ui = session.approvals.attach().await;
        for _ in 0..2 {
            let tool = connect(&session, "new.example");
            assert_eq!(asked(&mut ui).await.what, opens("new.example"));
            if expected == Ending::Aborted {
                session.approvals.abort().await;
            }
            assert_eq!(ended(&mut ui).await, expected);
            assert!(refusal(tool).await.unwrap().contains(reason));
        }
    }
}

/// Behind an open host PieCrust sees nothing, also no push with a token from elsewhere.
#[tokio::test]
async fn cp07_host_that_takes_pushes_is_asked_about_without_the_warning() {
    let outer = Outer::new("host-pushes", at_once);
    let session = outer.session().await;
    let mut ui = session.approvals.attach().await;
    for (host, warnings) in [
        ("github.com", vec![TAKES_PUSHES.to_owned()]),
        ("api.github.com", vec![TAKES_PUSHES.to_owned()]),
        ("github.com.example", vec![]),
    ] {
        let _tool = connect(&session, host);
        let question = asked(&mut ui).await;
        assert_eq!((question.what, question.warnings), (opens(host), warnings));
        session.approvals.abort().await;
        assert_eq!(ended(&mut ui).await, Ending::Aborted);
    }
}

/// Sixteen wait at most, of whatever kind. The next one hears why it does not.
#[tokio::test]
async fn cp07_request_beyond_the_queue_waits_or_hears_nothing() {
    let outer = Outer::new("queue", at_once);
    let (session, mut relay) = Relay::session(&outer).await;
    let ui = session.approvals.attach().await;
    let waiting: Vec<_> = (0..16)
        .map(|number| connect(&session, &format!("{number}.example")))
        .collect();
    relay.pass(16).await;
    let tool = connect(&session, "new.example");
    relay.pass(1).await;
    assert!(refusal(tool).await.unwrap().contains(QUEUE_FULL));
    let git = outer.git(&PUSH);
    relay.pass(1).await;
    let (succeeded, said) = git.end().await;
    assert!(!succeeded && said.contains(QUEUE_FULL), "{said}");
    assert_eq!((outer.sent(), packs()), (0, 0));
    drop((ui, waiting));
}
