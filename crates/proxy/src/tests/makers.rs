//! CP-30 where the requests leave: each key goes to its own maker, and the conversation to none
//! that the user has not chosen.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use piecrust_policy::makers::{ANTHROPIC, MINIMAX};
use tokio::sync::mpsc;

use super::{Authority, BODY, KEY, OK, Seen, TARGET, World, llm, outside, render};
use crate::News;

const OTHER_KEY: &str = "sk-api-MARKER-OF-THE-OTHER-KEY";
const OTHER_TARGET: &str = "POST /llm/minimax/v1/messages?beta=true";
/// Of the other maker, public like the one of the first.
const OTHER_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(47, 252, 72, 194));

fn other_body() -> String {
    BODY.replace("claude-opus-5-5", "MiniMax-M4")
}

/// Each maker is a server of its own. Nobody has chosen a model of the second one yet.
async fn two() -> (World, mpsc::Receiver<Seen>, mpsc::Receiver<Seen>) {
    let authority = Authority::new();
    let (first, requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let (second, other_requests) = llm(authority.server("api.minimax.io"), OK).await;
    let mut fake = outside(&authority, first);
    fake.names
        .insert("api.minimax.io.".to_owned(), vec![OTHER_ADDRESS]);
    let address = SocketAddr::new(OTHER_ADDRESS, 443);
    fake.routes.insert(address, second);
    (World::new("", fake).await, requests, other_requests)
}

impl World {
    async fn status(&self, target: &str, body: &str) -> u16 {
        let request = render(target, &self.pi(body.len()), body);
        self.exchange(&request).await.status
    }
}

#[tokio::test]
async fn cp30_key_goes_to_the_host_of_another_maker() {
    let (world, mut requests, mut other_requests) = two().await;
    world.makers.open(&MINIMAX, OTHER_KEY.into()).unwrap();
    assert_eq!(world.status(OTHER_TARGET, &other_body()).await, 200);
    let seen = other_requests.try_recv().unwrap();
    let mut lines: Vec<&str> = seen.head.split("\r\n").collect();
    lines.retain(|line| !line.is_empty());
    assert_eq!(
        lines.remove(0),
        "POST /anthropic/v1/messages?beta=true HTTP/1.1"
    );
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "accept-encoding: identity",
            "accept: application/json",
            "anthropic-version: 2023-06-01",
            "authorization: Bearer sk-api-MARKER-OF-THE-OTHER-KEY",
            &format!("content-length: {}", other_body().len()),
            "content-type: application/json",
            "host: api.minimax.io",
            "user-agent: piecrust",
        ]
    );
    assert_eq!(seen.body, other_body().as_bytes());
    assert!(requests.try_recv().is_err());
    assert_eq!(world.asked(), ["api.minimax.io."]);

    // The first one still gets its own, and nothing of the other.
    assert_eq!(world.status(TARGET, BODY).await, 200);
    let seen = requests.try_recv().unwrap();
    assert!(seen.head.contains(&format!("x-api-key: {KEY}\r\n")));
    assert!(!seen.head.contains("MARKER-OF-THE-OTHER") && !seen.head.contains("authorization"));
    assert!(other_requests.try_recv().is_err());

    // A model of one is not asked for at the other, whose key it would take there.
    assert_eq!(world.status(OTHER_TARGET, BODY).await, 400);
    assert_eq!(world.status(TARGET, &other_body()).await, 400);
    assert!(requests.try_recv().is_err() && other_requests.try_recv().is_err());
}

#[tokio::test]
async fn cp30_code_inside_reaches_a_maker_that_the_user_did_not_choose() {
    let (mut world, mut requests, mut other_requests) = two().await;
    let body = other_body();
    for _ in 0..3 {
        let request = render(OTHER_TARGET, &world.pi(body.len()), &body);
        let reply = world.exchange(&request).await;
        let (status, kind, message) = reply.error();
        assert_eq!((status, kind), (403, "permission_error"));
        assert!(message.contains("no model of MiniMax"), "{message}");
    }
    assert!(world.asked().is_empty() && world.dialed().is_empty());
    assert!(requests.try_recv().is_err() && other_requests.try_recv().is_err());
    // The user hears of it once.
    assert_eq!(world.news(), [News::Closed("MiniMax")]);
    // The first one is open all the time.
    assert_eq!(world.status(TARGET, BODY).await, 200);

    // The user chooses a model of it.
    assert!(!world.makers.is_open(&MINIMAX) && world.makers.is_open(&ANTHROPIC));
    world.makers.open(&MINIMAX, OTHER_KEY.into()).unwrap();
    assert!(world.makers.is_open(&MINIMAX));
    assert_eq!(world.status(OTHER_TARGET, &body).await, 200);
    assert!(other_requests.try_recv().is_ok());
}

/// A key that cannot be sent opens nothing, or each request would fail without a reason.
#[tokio::test]
async fn cp30_key_that_is_none_opens_a_maker() {
    let (world, _requests, _other_requests) = two().await;
    for key in ["sk\r\nx: 1", "sk\n", "\u{1}"] {
        assert!(world.makers.open(&MINIMAX, key.into()).is_err());
        assert!(!world.makers.is_open(&MINIMAX));
    }
}
