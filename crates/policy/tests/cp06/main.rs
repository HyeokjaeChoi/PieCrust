//! CP-06, the LLM part: a request from the sandbox makes the API reach no other host, and
//! what goes upstream is what was checked.
//!
//! Expected values are constants, the recorded fixture or stated properties, never output
//! of the crate. Each name says what is broken when the test fails.

mod fixture;
mod json;
mod properties;
mod request;

use piecrust_policy::cost::Ledger;
use piecrust_policy::llm::{Refusal, Request, TARGET, Upstream};
use piecrust_policy::makers::ANTHROPIC;

/// A broken fixture fails the test through `?`.
type Fixture = Result<(), String>;

const HEADERS: &[(&str, &[u8])] = &[
    ("content-type", b"application/json"),
    ("anthropic-version", b"2023-06-01"),
];

/// The decision for a user who has set no limit and chosen nothing. `cp26` has the others.
#[expect(clippy::expect_used, reason = "a test may panic")]
fn check(request: &Request<'_>) -> Result<Upstream, Refusal> {
    let mut ledger = Ledger::default();
    let checked = piecrust_policy::llm::check(&ANTHROPIC, request, ledger.rules())?;
    let (upstream, _hold) = checked.admit(&mut ledger).expect("there is no limit");
    Ok(upstream)
}

/// The decision on a request that is pi's in everything but its body.
fn decide(body: &[u8]) -> Result<Upstream, Refusal> {
    check(&Request {
        method: "POST",
        target: TARGET,
        headers: HEADERS,
        body,
    })
}

/// The body that would go upstream.
fn forwarded(body: &str) -> Result<String, Refusal> {
    decide(body.as_bytes()).map(|upstream| String::from_utf8_lossy(&upstream.body).into_owned())
}

fn refused(body: &str) -> Option<Refusal> {
    decide(body.as_bytes()).err()
}

fn field(name: &str) -> Option<Refusal> {
    Some(Refusal::Field(name.to_owned()))
}

fn kind(name: &str) -> Option<Refusal> {
    Some(Refusal::Kind(name.to_owned()))
}

fn type_(name: &str) -> Option<Refusal> {
    Some(Refusal::Type(name.to_owned()))
}
