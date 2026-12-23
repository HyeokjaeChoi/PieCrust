//! A host that nobody has decided about: held, asked about, and opened only by the policy.

use std::time::Duration;

use piecrust_policy::domain::Host;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio::time::timeout;

use super::tunnel::{ask, connect, host, names};
use super::{Limits, World, approved};
use crate::{HostQuestion, Question};

const PATIENCE: Duration = Duration::from_secs(20);

async fn asked(questions: &mut mpsc::Receiver<Question>) -> HostQuestion {
    let asked = timeout(PATIENCE, questions.recv()).await;
    match asked.expect("nobody is asked") {
        Some(Question::Host(question)) => question,
        other => panic!("{other:?}"),
    }
}

async fn world() -> (World, mpsc::Receiver<Question>) {
    let at = host("").await;
    let address = [93, 184, 215, 14].into();
    let fake = names(
        &[
            ("new.example.", &[address]),
            ("denied.example.", &[address]),
        ],
        at,
    );
    let policy = "domains = ['open.example']\ndenied_domains = ['denied.example']";
    World::asking(policy, fake, Limits::PRODUCT).await
}

#[tokio::test]
async fn cp07_unlisted_host_is_reached_before_the_user_opened_it() {
    let (world, mut questions) = world().await;
    let request = connect(&world, "NEW.example:443");
    let answer = async {
        let question = asked(&mut questions).await;
        let new = Host::parse("new.example").unwrap();
        assert_eq!(question.host(), &new);
        assert!(
            world.asked().is_empty(),
            "the name was looked up before the answer"
        );
        world
            .policy
            .lock()
            .unwrap()
            .approve_host(approved("new.example"));
        question.answer(Ok(()));
    };
    let ((status, _stream), ()) = tokio::join!(ask(&world, &request), answer);
    assert_eq!(status, 200);
    assert_eq!(world.asked(), ["new.example."]);
    // The next one is not asked about.
    assert_eq!(ask(&world, &request).await.0, 200);
    assert!(questions.try_recv().is_err());
}

/// The policy opens a host, not the answer.
#[tokio::test]
async fn cp07_answer_opens_a_host_that_the_policy_does_not() {
    let (world, mut questions) = world().await;
    let request = connect(&world, "new.example:443");
    let answer = async { asked(&mut questions).await.answer(Ok(())) };
    let ((status, _stream), ()) = tokio::join!(ask(&world, &request), answer);
    assert_eq!(status, 403);
    assert!(world.asked().is_empty());
}

#[tokio::test]
async fn cp07_refused_or_unanswered_host_is_opened_or_hangs() {
    let (world, mut questions) = world().await;
    let request = connect(&world, "new.example:443");
    let ask = || async {
        timeout(PATIENCE, world.exchange(&request))
            .await
            .expect("it hangs")
    };
    let no = async { asked(&mut questions).await.answer(Err("you refused it")) };
    let (reply, ()) = tokio::join!(ask(), no);
    let message = "PieCrust refused this host: you refused it";
    assert_eq!(reply.error(), (403, "permission_error", message));
    // Whoever has the question can go too.
    let gone = async { drop(asked(&mut questions).await) };
    let (reply, ()) = tokio::join!(ask(), gone);
    let message = "PieCrust refused this host: nobody can be asked now";
    assert_eq!(reply.error(), (403, "permission_error", message));
    // What the policy decides is not asked about.
    for authority in [
        "denied.example:443",
        "api.anthropic.com:443",
        "new.example:80",
        "10.0.0.1:443",
    ] {
        let reply = world.exchange(&connect(&world, authority)).await;
        assert_eq!(reply.status, 403, "{authority}: {reply:?}");
        assert!(questions.try_recv().is_err(), "{authority}");
    }
    assert!(world.asked().is_empty());
}

/// Tools give up long before a person answers. The question lives on without its connection
/// (rule 6), and the next try goes through.
#[tokio::test]
async fn cp07_answer_is_lost_with_the_connection_that_asked() {
    let (world, mut questions) = world().await;
    let mut client = world.connect().await;
    client
        .write_all(&connect(&world, "new.example:443"))
        .await
        .unwrap();
    let question = asked(&mut questions).await;
    drop(client);
    world
        .policy
        .lock()
        .unwrap()
        .approve_host(approved(&question.host().to_string()));
    question.answer(Ok(()));
    assert_eq!(
        ask(&world, &connect(&world, "new.example:443")).await.0,
        200
    );
}
