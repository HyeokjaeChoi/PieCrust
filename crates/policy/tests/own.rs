//! CP-30 and CP-26 for the servers that the user has written down: they are in the table of this
//! process, and nothing that is known of the makers is taken to be true of them. Each name says what
//! is broken when the test fails.
#![expect(clippy::expect_used, reason = "a test may panic")]

use std::sync::Once;
use std::time::Duration;

use piecrust_policy::Policy;
use piecrust_policy::cost::{End, Hold, Kept, Ledger, NotSent, Tokens, known, same};
use piecrust_policy::llm::{Refusal, Request, check};
use piecrust_policy::makers::{self, Maker, own};
use piecrust_policy::path::PathFlavor;
use piecrust_policy::tunnel::{Denial, target};
use serde_json::json;

const FILE: &str = "
    [servers.local]
    url = 'http://127.0.0.1:11434/v1'
    [servers.local.models.'qwen3:32b']
    context = 131072
    answer = 32768
    input = 0
    output = 0
    [servers.team]
    url = 'https://llm.example.com/v1'
    key = true
    [servers.team.models.unknown]
    context = 131072
    answer = 32768
    [servers.team.models.priced]
    context = 131072
    answer = 32768
    input = 1
    output = 4
";

/// The table of a process whose user has this file. Every test here has the same.
fn named(id: &str) -> &'static Maker {
    static ADDED: Once = Once::new();
    ADDED.call_once(|| own::add(FILE).expect("the file is right"));
    makers::named(id).expect("it is in the table")
}

fn limited() -> Ledger {
    Ledger::new(Kept {
        limit: Some(1_000_000),
        ..Kept::default()
    })
}

fn send(ledger: &mut Ledger, model: &str) -> Result<Hold, NotSent> {
    let maker = makers::of(model).expect("it is in the table");
    let body = json!({
        "model": model,
        "messages": [{"role": "user", "content": "hi"}],
        "max_tokens": 1_000,
        "stream": true,
    });
    let body = body.to_string();
    let request = Request {
        method: "POST",
        target: "/chat/completions",
        headers: &[("content-type", b"application/json")],
        body: body.as_bytes(),
    };
    let checked = check(maker, &request, ledger.rules()).expect("pi sends this");
    let (upstream, hold) = checked.admit(ledger)?;
    assert_eq!(upstream.target, "/v1/chat/completions");
    Ok(hold)
}

fn answered(ledger: &mut Ledger, hold: Hold) {
    let tokens = Tokens {
        write: 1_000,
        output: 100,
        ..Tokens::default()
    };
    let end = End::Counted(vec![(hold.asked().to_owned(), tokens)]);
    ledger.settle(hold, end, Duration::ZERO);
}

#[test]
fn cp26_own_model_without_a_price_counts_as_free() {
    let team = named("own-team");
    assert_eq!(team.models.len(), 2);
    let mut ledger = limited();
    assert_eq!(send(&mut ledger, "unknown"), Err(NotSent::Unpriced));
    assert_eq!(ledger.held(), 0);
    // The user has said of these what they cost.
    let hold = send(&mut ledger, "qwen3:32b").expect("it is free");
    assert_eq!(hold.amount(), 0);
    answered(&mut ledger, hold);
    assert_eq!((ledger.spent(), ledger.kept().uncounted), (0, 0));
    let hold = send(&mut ledger, "priced").expect("the limit pays it");
    // The longest answer, because nobody knows whether the number in the request bounds it.
    assert!(hold.amount() > 32_768 * 4, "{hold:?}");
    answered(&mut ledger, hold);
    assert_eq!(ledger.spent(), 1_000 + 400);
    assert_eq!(
        known("priced").and_then(|model| model.least()),
        Some(131_072)
    );
    assert_eq!(known("unknown").and_then(|model| model.least()), None);

    // Without a limit it goes, and the user reads that it is not counted.
    let mut ledger = Ledger::default();
    let hold = send(&mut ledger, "unknown").expect("there is no limit");
    answered(&mut ledger, hold);
    assert_eq!((ledger.spent(), ledger.kept().uncounted), (0, 1));
}

#[test]
fn cp30_own_server_answers_for_another_maker() {
    let [local, team] = ["own-local", "own-team"].map(named);
    assert_eq!(makers::all().count(), makers::MAKERS.len() + 2);
    assert_eq!(makers::of("qwen3:32b"), Some(local));
    assert_eq!(makers::of("claude-opus-5-5"), Some(&makers::ANTHROPIC));
    assert!(same("priced", "priced") && !same("priced", "unknown"));
    let asked = |target| makers::at(target).map(|maker| maker.id);
    assert_eq!(asked("own-team/chat/completions"), Some("own-team"));
    for wrong in [
        "own-team/v1/chat/completions",
        "own-team/v1/messages?beta=true",
        "own-other/chat/completions",
        "own-/chat/completions",
    ] {
        assert_eq!(asked(wrong), None, "{wrong}");
    }
    // A model that it has not, though the server may have it.
    let ledger = Ledger::default();
    for (maker, model) in [
        (local, "priced"),
        (team, "qwen3:32b"),
        (team, "claude-opus-5-5"),
        (team, "priced-20260101"),
    ] {
        let body = json!({"model": model, "max_tokens": 1, "messages": []}).to_string();
        let request = Request {
            method: "POST",
            target: "/chat/completions",
            headers: &[("content-type", b"application/json")],
            body: body.as_bytes(),
        };
        let refused = check(maker, &request, ledger.rules()).map(drop);
        assert!(
            matches!(refused, Err(Refusal::Model(_))),
            "{model}: {refused:?}"
        );
    }
    // A later file is for the next process.
    own::add("").expect("nothing is wrong with it");
    assert_eq!(makers::all().count(), makers::MAKERS.len() + 2);
}

/// Whoever is inside would reach it with a key of their own, past every check.
#[test]
fn cp30_tunnel_to_an_own_server_is_opened() {
    named("own-team");
    let policy = "domains = ['llm.example.com', 'www.example.com']";
    let policy = Policy::parse(policy, PathFlavor::Linux, |_| None).expect("the policy is right");
    for spelled in ["llm.example.com", "LLM.example.com.", "eu.llm.example.com"] {
        let decided = target(&policy, &format!("{spelled}:443"));
        assert_eq!(decided, Err(Denial::LlmHost), "{spelled}");
    }
    assert!(target(&policy, "www.example.com:443").is_ok());
}

/// A key that was written as the name of a setting is not said again.
#[test]
fn cp30_unknown_name_in_the_file_of_own_servers_is_repeated_in_the_error() {
    for table in [
        "",
        "[servers]",
        "[servers.a]",
        "[servers.a.models]",
        "[servers.a.models.m]",
    ] {
        let file = format!("{table}\nsk-SECRET = 1\n");
        let said = piecrust_policy::makers::own::parse(&file)
            .expect_err("no such setting")
            .to_string();
        assert!(
            said.contains("2번째 줄") && !said.contains("SECRET"),
            "{table}: {said}"
        );
    }
}

/// What is wrong is said without the line, which may hold a key that the user put there.
#[test]
fn cp30_key_that_was_written_into_the_file_is_repeated_in_the_error() {
    let file = "\n[servers.home]\nkey = sk-SECRET\n";
    let said = piecrust_policy::makers::own::parse(file)
        .expect_err("not TOML")
        .to_string();
    assert!(
        said.contains("3번째 줄") && !said.contains("SECRET"),
        "{said}"
    );
}
