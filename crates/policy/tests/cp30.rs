//! CP-30: the conversation of a session goes only to a maker whose model the user has chosen, and
//! a key goes to no other host than that of its own maker.
//!
//! Hosts and names are those of the makers' documentation (`docs/evidence/m7-model-makers.md`),
//! written here once more by hand. Each name says what is broken when the test fails.

use std::collections::BTreeSet;

use piecrust_policy::Policy;
use piecrust_policy::cost::Ledger;
use piecrust_policy::llm::{Refusal, Request, TARGET, Upstream, check};
use piecrust_policy::makers::{ANTHROPIC, MAKERS, MINIMAX, Maker, advisor, named, of};
use piecrust_policy::path::PathFlavor;
use piecrust_policy::tunnel::{Denial, target};

const HEADERS: &[(&str, &[u8])] = &[
    ("content-type", b"application/json"),
    ("anthropic-version", b"2023-06-01"),
];

#[expect(clippy::expect_used, reason = "a test may panic")]
fn send(maker: &Maker, headers: &[(&str, &[u8])], body: &str) -> Result<Upstream, Refusal> {
    let mut ledger = Ledger::default();
    let request = Request {
        method: "POST",
        target: TARGET,
        headers,
        body: body.as_bytes(),
    };
    let checked = check(maker, &request, ledger.rules())?;
    let (upstream, _hold) = checked.admit(&mut ledger).expect("there is no limit");
    Ok(upstream)
}

fn asks(model: &str) -> String {
    format!(
        r#"{{"model":"{model}","max_tokens":1,"messages":[{{"role":"user","content":[{{"type":"text","text":"hi"}}]}}],"stream":true}}"#
    )
}

#[test]
fn cp30_key_of_a_maker_goes_to_a_host_that_is_not_its_own() {
    let anthropic = (
        "anthropic",
        "api.anthropic.com",
        "/v1/messages?beta=true",
        ("x-api-key", ""),
        "anthropic-api-key",
    );
    let minimax = (
        "minimax",
        "api.minimax.io",
        "/anthropic/v1/messages?beta=true",
        ("authorization", "Bearer "),
        "minimax-api-key",
    );
    let row = |maker: &'static Maker| (maker.id, maker.host, maker.target, maker.key);
    let rows = MAKERS.map(|maker| (row(maker), maker.account()));
    let expected = [anthropic, minimax]
        .map(|(id, host, target, key, account)| ((id, host, target, key), account.to_owned()));
    assert_eq!(rows, expected);
    // No name leads to two of them.
    let ids: BTreeSet<&str> = MAKERS.iter().map(|maker| maker.id).collect();
    let hosts: BTreeSet<&str> = MAKERS.iter().map(|maker| maker.host).collect();
    let models: Vec<&str> = MAKERS
        .iter()
        .flat_map(|maker| maker.models.iter().map(|model| model.id))
        .collect();
    let different: BTreeSet<&str> = models.iter().copied().collect();
    assert_eq!((ids.len(), hosts.len()), (MAKERS.len(), MAKERS.len()));
    assert_eq!(different.len(), models.len());
    for maker in MAKERS {
        assert_eq!(named(maker.id), Some(maker));
        for model in maker.models {
            assert_eq!(of(model.id), Some(maker), "{}", model.id);
        }
    }
    for name in [
        "",
        "Anthropic",
        "ANTHROPIC",
        "anthropic ",
        "anthropic/",
        "anthropi",
        "anthropicx",
        "api.anthropic.com",
        "openai",
        "MiniMax",
    ] {
        assert_eq!(named(name), None, "{name}");
    }
}

#[test]
fn cp30_model_from_outside_the_table_is_sent() {
    for (maker, model) in [
        (&ANTHROPIC, "claude-opus-5-5"),
        (&ANTHROPIC, "claude-opus-5-5-20260101"),
        (&MINIMAX, "MiniMax-M4"),
        (&MINIMAX, "MiniMax-M3.1-Flash"),
    ] {
        let sent = send(maker, HEADERS, &asks(model)).map(|sent| sent.model);
        assert_eq!(sent, Ok(model.to_owned()));
    }
    for (maker, models) in [
        (
            &ANTHROPIC,
            [
                "MiniMax-M4",
                "claude-opus-9",
                "claude-opus",
                "Claude-Opus-5-5",
                "claude-opus-5-5-latest",
                "",
            ],
        ),
        (
            &MINIMAX,
            [
                "claude-opus-5-5",
                // It is served by the same API and is a model of somebody else.
                "DeepSeek-Flash",
                "MiniMax-M2.7",
                "minimax-m4",
                "MiniMax-M4-Highspeed",
                "MiniMax",
            ],
        ),
    ] {
        for model in models {
            let refused = send(maker, HEADERS, &asks(model));
            assert_eq!(refused, Err(Refusal::Model(model.to_owned())), "{model}");
        }
    }
    let without = asks("m").replacen(r#""model":"m","#, "", 1);
    let refused = send(&ANTHROPIC, HEADERS, &without);
    assert_eq!(refused, Err(Refusal::Model(String::new())));
    let said = Refusal::Model("claude-opus-9".to_owned()).to_string();
    assert!(said.contains("'claude-opus-9'"), "{said}");
}

/// What a maker is asked for beside the model.
#[test]
fn cp30_feature_of_another_maker_is_asked_for() {
    for beta in ANTHROPIC.betas {
        let mut headers = HEADERS.to_vec();
        headers.push(("anthropic-beta", beta.as_bytes()));
        let sent = send(&ANTHROPIC, &headers, &asks("claude-opus-5-5"));
        assert!(sent.is_ok(), "{beta}: {sent:?}");
        let refused = send(&MINIMAX, &headers, &asks("MiniMax-M4"));
        assert!(
            matches!(refused, Err(Refusal::Beta(_))),
            "{beta}: {refused:?}"
        );
    }
}

#[test]
fn cp30_tunnel_to_a_maker_is_opened() {
    let hosts = ["api.anthropic.com", "api.minimax.io", "api-us.minimax.io"];
    let listed = format!("domains = {hosts:?}");
    let wild = "domains = ['*.anthropic.com', '*.minimax.io']";
    // What the policy file can say, or as much of that as it takes.
    let policies: Vec<Policy> = [&*listed, wild, ""]
        .into_iter()
        .filter_map(|text| Policy::parse(text, PathFlavor::Linux, |_| None).ok())
        .collect();
    assert!(policies.len() > 1, "no policy opens one of them");
    for policy in &policies {
        for host in hosts {
            for spelled in [host.to_owned(), host.to_uppercase(), format!("{host}.")] {
                let decided = target(policy, &format!("{spelled}:443"));
                assert_eq!(decided, Err(Denial::LlmHost), "{spelled}");
            }
        }
        // The rest of a maker's names are like any other.
        for host in ["platform.minimax.io", "docs.anthropic.com", "minimax.io"] {
            let decided = target(policy, &format!("{host}:443"));
            assert_ne!(decided, Err(Denial::LlmHost), "{host}");
        }
    }
}

/// What goes with a question goes to the maker that the user has chosen, and to a model that is
/// above the one that asks.
#[test]
fn cp30_advice_comes_from_another_maker_or_from_a_weaker_model() {
    for (asks, asked) in [
        ("claude-haiku-4-5", Some("claude-opus-5-5")),
        ("claude-haiku-5-5", Some("claude-opus-5-5")),
        // It costs more than the newer Sonnet, and is still below.
        ("claude-sonnet-4-6", Some("claude-opus-5-5")),
        ("claude-sonnet-5-5", Some("claude-opus-5-5")),
        ("claude-sonnet-5-5-20260101", Some("claude-opus-5-5")),
        ("claude-sonnet-5-6", Some("claude-opus-5-5")),
        // Older ones cost more than Opus 5.5.
        ("claude-opus-4-5", Some("claude-fable-5-2")),
        ("claude-opus-5", Some("claude-fable-5-2")),
        ("claude-opus-5-5", Some("claude-fable-5-2")),
        ("claude-opus-5-6", Some("claude-fable-5-2")),
        ("claude-fable-5", None),
        ("claude-fable-5-2", None),
        ("claude-mythos-5-2", None),
        ("MiniMax-M3.1-Flash", Some("MiniMax-M4")),
        ("MiniMax-M4", None),
        ("claude-opus-9", None),
        ("", None),
    ] {
        assert_eq!(advisor(asks).map(|model| model.id), asked, "{asks}");
    }
    for maker in MAKERS {
        for model in maker.models {
            let Some(asked) = advisor(model.id) else {
                continue;
            };
            assert_eq!(of(asked.id), Some(maker), "{}", model.id);
            assert!(asked.price.output > model.price.output, "{}", model.id);
        }
    }
}

/// By this name the user chooses where the conversation goes.
#[test]
fn cp30_model_goes_by_the_name_of_another_one() {
    for (maker, model, name) in [
        (&ANTHROPIC, "claude-opus-5-5", Some("Claude Opus 5.5")),
        (
            &ANTHROPIC,
            "claude-haiku-4-5-20251001",
            Some("Claude Haiku 4.5 (20251001)"),
        ),
        (&MINIMAX, "MiniMax-M4", Some("MiniMax M4")),
        (&MINIMAX, "claude-opus-5-5", None),
        (&ANTHROPIC, "MiniMax-M4", None),
        (&ANTHROPIC, "claude-opus-9", None),
    ] {
        assert_eq!(maker.name_of(model).as_deref(), name, "{model}");
    }
    let names: Vec<String> = MAKERS
        .iter()
        .flat_map(|maker| maker.models.iter().map(|model| maker.name_of(model.id)))
        .flatten()
        .collect();
    let different: BTreeSet<&String> = names.iter().collect();
    assert_eq!(different.len(), names.len());
}
