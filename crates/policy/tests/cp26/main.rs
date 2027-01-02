//! CP-26: what a session costs is counted outside, from what the API says, and no request that
//! could pass the user's limit is sent.
//!
//! The prices are those of the documentation, written here once more by hand. Each name says what
//! is broken when the test fails.
#![expect(clippy::expect_used, reason = "a test may panic")]

mod choices;
mod images;
mod ledger;
mod prices;
mod search;
mod usage;

use std::time::Duration;

use piecrust_policy::cost::{Choices, End, Hold, Kept, Ledger, MODELS, Model, NotSent, Tokens};
use piecrust_policy::llm::{Refusal, Request, TARGET, Upstream, check};
use piecrust_policy::makers::{ANTHROPIC, Maker, of};
use serde_json::{Value, json};

const HEADERS: &[(&str, &[u8])] = &[
    ("content-type", b"application/json"),
    ("anthropic-version", b"2023-06-01"),
];
const NOW: Duration = Duration::from_secs(1_000);
const DOLLAR: u64 = 1_000_000;
const OPUS: &str = "claude-opus-5-5";
const FABLE: &str = "claude-fable-5-2";

/// What so much costs where the user's account binds the work to one country. That much is held.
const fn bound(usual: u64) -> u64 {
    (usual * 11).div_ceil(10)
}

/// Has a model that no table has a price for.
static UNPRICED: Maker = Maker {
    models: &[Model {
        id: "claude-opus-9",
        ..MODELS[0]
    }],
    ..ANTHROPIC
};

/// A ledger of a session with this limit in which nothing was spent.
fn limited(limit: u64) -> Ledger {
    Ledger::new(Kept {
        limit: Some(limit),
        ..Kept::default()
    })
}

fn choosing(limit: Option<u64>, fast: &[&str], fallbacks: &[&str]) -> Ledger {
    Ledger::new(Kept {
        limit,
        choices: Choices::of(fast.iter().copied(), fallbacks.iter().copied()),
        ..Kept::default()
    })
}

/// A request with messages of one text each, the first one from the user.
fn request(model: &str, max_tokens: u64, texts: &[&str]) -> Value {
    let roles = ["user", "assistant"].iter().cycle();
    let messages = texts
        .iter()
        .zip(roles)
        .map(|(text, role)| json!({"role": role, "content": [{"type": "text", "text": text}]}));
    json!({
        "model": model,
        "messages": messages.collect::<Vec<_>>(),
        "max_tokens": max_tokens,
        "stream": true,
    })
}

/// Which kind of refusal is not the matter of these tests: `cp06` has them.
#[derive(Debug, PartialEq, Eq)]
enum Not {
    Checked(Refusal),
    Sent(NotSent),
}

fn send(ledger: &mut Ledger, body: &Value) -> Result<(Upstream, Hold), Not> {
    send_with(ledger, body, HEADERS)
}

fn send_with(
    ledger: &mut Ledger,
    body: &Value,
    headers: &[(&str, &[u8])],
) -> Result<(Upstream, Hold), Not> {
    let maker = body["model"].as_str().and_then(of);
    let body = body.to_string();
    let request = Request {
        method: "POST",
        target: TARGET,
        headers,
        body: body.as_bytes(),
    };
    let checked = check(maker.unwrap_or(&UNPRICED), &request, ledger.rules());
    let checked = checked.map_err(Not::Checked)?;
    checked.admit(ledger).map_err(Not::Sent)
}

/// What went upstream, read again.
fn body(sent: &Result<(Upstream, Hold), Not>) -> Value {
    let (upstream, _) = sent.as_ref().expect("the request was not sent");
    serde_json::from_slice(&upstream.body).expect("no JSON went upstream")
}

/// The API has answered with this usage of the model that was asked.
fn counted(hold: &Hold, tokens: Tokens) -> End {
    End::Counted(vec![(hold.asked().to_owned(), tokens)])
}

fn cut(after: Duration, by_user: bool) -> End {
    End::Cut {
        by: None,
        begun: None,
        after,
        by_user,
    }
}
