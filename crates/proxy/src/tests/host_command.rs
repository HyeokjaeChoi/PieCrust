//! A host command as the sandbox sends it, up to the question and back to the answer.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};

use super::tunnel::{host, names};
use super::{Limits, Reply, World, render, with};
use crate::{CommandQuestion, Question};

const PATIENCE: Duration = Duration::from_secs(20);
const FIRST: &str = "POST /host-command";
const BODY: &str = r#"{"program":"docker","arguments":["version"],"directory":"workspace"}"#;
const QUICK: Limits = Limits {
    question_pause: Duration::ZERO,
    ..Limits::PRODUCT
};

async fn world(limits: Limits) -> (World, mpsc::Receiver<Question>) {
    let fake = names(&[], host("").await);
    World::asking("", fake, limits).await
}

impl World {
    fn command(&self, body: &str) -> Vec<u8> {
        render(FIRST, &self.pi(body.len()), body)
    }

    async fn start_command(&self) -> TcpStream {
        let mut client = self.connect().await;
        client.write_all(&self.command(BODY)).await.unwrap();
        client
    }
}

async fn asked(questions: &mut mpsc::Receiver<Question>) -> CommandQuestion {
    match timeout(PATIENCE, questions.recv())
        .await
        .expect("nobody is asked")
    {
        Some(Question::Command(question)) => question,
        other => panic!("{other:?}"),
    }
}

#[derive(Debug, PartialEq)]
struct Told<'a> {
    failed: bool,
    text: &'a str,
}

/// The answer in the two forms that it can have. This crate has no JSON parser of its own.
fn told(body: &str) -> Told<'_> {
    let body = body.trim_start_matches(' ');
    for failed in [true, false] {
        let start = format!("{{\"failed\":{failed},\"text\":\"");
        let text = body.strip_prefix(&start);
        if let Some(text) = text.and_then(|text| text.strip_suffix("\"}")) {
            return Told { failed, text };
        }
    }
    panic!("{body}");
}

#[tokio::test]
async fn cp02_command_without_the_token_is_asked_about() {
    let (world, mut questions) = world(QUICK).await;
    let headers = || world.pi(BODY.len());
    let page = [headers(), vec![("origin", "http://127.0.0.1".to_owned())]].concat();
    for (first, headers, status) in [
        (FIRST, with(headers(), "x-api-key", &[]), 401),
        (FIRST, with(headers(), "x-api-key", &["0123"]), 401),
        (FIRST, with(headers(), "host", &["localhost"]), 403),
        (FIRST, page, 403),
        ("GET /host-command", headers(), 405),
        ("POST /host-command?a=b", headers(), 404),
        ("POST /host-command/", headers(), 404),
    ] {
        let reply = world.exchange(&render(first, &headers, BODY)).await;
        assert_eq!(reply.status, status, "{first} {headers:?} {reply:?}");
        assert!(questions.try_recv().is_err());
    }
}

#[tokio::test]
async fn cp14_command_that_is_refused_is_asked_about() {
    let (world, mut questions) = world(QUICK).await;
    let long = format!("{BODY}{}", " ".repeat(65_537 - BODY.len()));
    let longer = format!("{BODY}{}", " ".repeat(1 << 20));
    for (body, word) in [
        ("make all", "one JSON object"),
        (&*BODY.replace("docker", "git"), "inside the sandbox"),
        (&BODY.replace("docker", "/bin/sh"), "plain name"),
        (&long, "65536 bytes"),
        (&longer, "65536 bytes"),
    ] {
        let reply = world.exchange(&world.command(body)).await;
        let Told { failed, text } = told(&reply.body);
        assert!(
            failed && text.contains(word) && text.contains("not run"),
            "{text}"
        );
        assert!(questions.try_recv().is_err());
    }
    // A body that ends too early is not half a request.
    let mut cut = world.connect().await;
    let head = render(FIRST, &world.pi(BODY.len() + 1), BODY);
    cut.write_all(&head).await.unwrap();
    cut.shutdown().await.unwrap();
    drop(Reply::read(&mut cut).await);
    assert!(questions.try_recv().is_err());
}

/// Node gives up on an answer that says nothing for five minutes.
#[tokio::test]
async fn cp02_waiting_command_is_given_up_by_its_client() {
    let limits = Limits {
        breath: Duration::from_millis(20),
        ..QUICK
    };
    let (world, mut questions) = world(limits).await;
    let mut client = world.start_command().await;
    let question = asked(&mut questions).await;
    let mut got = Vec::new();
    // The head comes at once, and then signs of life.
    let reading = async {
        while !String::from_utf8_lossy(&got).ends_with("1\r\n \r\n1\r\n \r\n1\r\n \r\n") {
            assert!(client.read_buf(&mut got).await.unwrap() > 0, "closed");
        }
    };
    timeout(PATIENCE, reading).await.expect("it is silent");
    assert!(got.starts_with(b"HTTP/1.1 200 OK\r\n"));
    question.requester().tell(false, "it \"ran\"");
    // Only the first word counts.
    question.requester().tell(true, "or not");
    let Ok(_) = timeout(PATIENCE, client.read_to_end(&mut got)).await else {
        panic!("it hangs");
    };
    let reply = Reply::parse(&got);
    let text = r#"it \"ran\""#;
    assert_eq!(
        told(&reply.body),
        Told {
            failed: false,
            text
        }
    );
    assert!(reply.head.contains("content-type: application/json"));
}

/// Whoever carries it out has to hear of it at any time, also while the command runs.
#[tokio::test]
async fn cp02_client_leaves_and_nobody_hears_of_it() {
    let (world, mut questions) = world(QUICK).await;
    let client = world.start_command().await;
    let requester = asked(&mut questions).await.requester();
    let gone = requester.gone();
    let mut gone = std::pin::pin!(gone);
    assert!(timeout(Duration::from_millis(50), &mut gone).await.is_err());
    drop(client);
    timeout(PATIENCE, gone).await.expect("nobody hears of it");
}

#[tokio::test]
async fn cp03_lost_command_is_told_as_done_or_not_run() {
    let (world, mut questions) = world(QUICK).await;
    let request = world.command(BODY);
    let lost = async { drop(asked(&mut questions).await) };
    let (reply, ()) = tokio::join!(world.exchange(&request), lost);
    let Told { failed, text } = told(&reply.body);
    assert!(failed && text.contains("Nobody knows"), "{text}");
    // Once nobody can be asked, it certainly did not run.
    drop(questions);
    let reply = world.exchange(&request).await;
    let Told { failed, text } = told(&reply.body);
    assert!(failed && text.contains("was not run"), "{text}");
}

/// Commands wait for half an hour, and may run for longer.
#[tokio::test]
async fn cp02_waiting_commands_keep_pi_from_its_model() {
    let limits = Limits {
        commands: 1,
        requests: 1,
        head_time: Duration::from_millis(300),
        ..QUICK
    };
    let (world, mut questions) = world(limits).await;
    let _client = world.start_command().await;
    let _first = asked(&mut questions).await;
    let second = world.exchange(&world.command(BODY)).await;
    assert_eq!(second.status, 503);
    let model = world.exchange(&world.request("x")).await;
    assert_eq!(model.status, 400, "{model:?}");
}

#[tokio::test]
async fn cp02_inside_floods_the_user_with_commands() {
    let limits = Limits {
        question_pause: Duration::from_millis(300),
        ..QUICK
    };
    let (world, mut questions) = world(limits).await;
    let began = Instant::now();
    for _ in 0..3 {
        let _client = world.start_command().await;
        drop(asked(&mut questions).await);
    }
    assert!(began.elapsed() >= limits.question_pause * 2);
}
