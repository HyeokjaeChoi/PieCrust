//! Fast mode and the models that may answer instead are written by what the user chose. Nothing
//! that a request says about them is sent on.

use std::collections::BTreeSet;

use piecrust_policy::cost::{Choices, End, Kept, Ledger, Tokens};
use piecrust_policy::llm::Refusal;
use serde_json::{Value, json};

use crate::{DOLLAR, FABLE, HEADERS, NOW, Not, OPUS, body, choosing, request, send, send_with};

const FALLBACK: &str = "server-side-fallback-2026-07-01";

#[test]
fn cp26_code_inside_turns_fast_mode_on() {
    for speed in [json!("fast"), json!("standard"), Value::Null] {
        let mut body = request(OPUS, 1, &["a"]);
        body["speed"] = speed.clone();
        for mut ledger in [Ledger::default(), choosing(None, &[OPUS], &[])] {
            let refused = send(&mut ledger, &body).map(drop);
            let field = Refusal::Field("speed".to_owned());
            assert_eq!(refused, Err(Not::Checked(field)), "{speed}");
        }
    }
}

#[test]
fn cp26_fast_mode_is_not_sent_or_is_sent_for_another_model() {
    let mut ledger = choosing(None, &[OPUS], &[]);
    let mut speed = |model| body(&send(&mut ledger, &request(model, 1, &["a"])))["speed"].clone();
    assert_eq!(speed(OPUS), json!("fast"));
    assert_eq!(speed(FABLE), Value::Null);
    assert_eq!(speed("claude-opus-5"), Value::Null);
    // The API knows this name too, and the user has not chosen it.
    assert_eq!(speed("claude-opus-5-5-20260101"), Value::Null);
}

#[test]
fn cp26_request_names_the_models_that_may_answer_instead() {
    let mut wish = request(FABLE, 1, &["a"]);
    wish["fallbacks"] = json!([{"model": "claude-opus-5"}, {"model": "claude-opus-4-8"}]);
    let beta: (&str, &[u8]) = ("anthropic-beta", FALLBACK.as_bytes());
    let headers = [HEADERS, &[beta]].concat();

    // As pi does it by itself, and nobody has chosen it.
    let mut ledger = Ledger::default();
    let sent = send_with(&mut ledger, &wish, &headers);
    assert_eq!(body(&sent), request(FABLE, 1, &["a"]));
    assert_eq!(sent.expect("not sent").0.betas, BTreeSet::new());

    let mut ledger = choosing(None, &[FABLE], &["claude-opus-4-8", "claude-fable-5-1"]);
    let sent = send_with(&mut ledger, &wish, &headers);
    // Never at the speed of the request: nobody chose that it costs twice as much.
    let instead = json!([
        {"model": "claude-fable-5-1", "speed": null},
        {"model": "claude-opus-4-8", "speed": null},
    ]);
    assert_eq!(body(&sent)["fallbacks"], instead);
    let (upstream, hold) = sent.expect("not sent");
    assert_eq!(upstream.betas, BTreeSet::from([FALLBACK]));
    let shown: Vec<&str> = hold.instead().collect();
    assert_eq!(shown, ["claude-fable-5-1", "claude-opus-4-8"]);

    // The API would refuse a request that names a model that cannot stand in for it.
    let sent = send_with(&mut ledger, &request(OPUS, 1, &["a"]), &headers);
    assert_eq!(
        body(&sent)["fallbacks"],
        json!([{"model": "claude-opus-4-8", "speed": null}])
    );
    let sent = send_with(
        &mut ledger,
        &request("claude-haiku-5-5", 1, &["a"]),
        &headers,
    );
    assert_eq!(body(&sent)["fallbacks"], Value::Null);
    assert_eq!(sent.expect("not sent").0.betas, BTreeSet::new());
}

#[test]
fn cp26_name_that_is_not_offered_is_chosen() {
    let mut choices = Choices::of(
        [OPUS, "claude-opus-5", "claude-opus-5-6", "x\"}"],
        ["claude-opus-5", OPUS, "claude-sonnet-5", ""],
    );
    assert_eq!(choices, Choices::of([OPUS], ["claude-opus-5"]));
    choices.switch_fast(FABLE, true);
    choices.switch_fast(OPUS, false);
    choices.switch_fallback("claude-opus-5", false);
    choices.switch_fallback("claude-opus-4-8", true);
    assert_eq!(choices, Choices::of([FABLE], ["claude-opus-4-8"]));
}

#[test]
fn cp26_answer_of_another_model_is_counted_as_one_of_the_model_that_was_asked() {
    let tokens = Tokens {
        input: 1_000,
        output: 1_000,
        everywhere: true,
        ..Tokens::default()
    };
    let mut ledger = choosing(None, &[OPUS], &["claude-opus-5"]);
    let (_, hold) = send(&mut ledger, &request(OPUS, 1, &["a"])).expect("not sent");
    // The first one has refused after some words, and the second one is not fast.
    let attempts = [(OPUS, tokens), ("claude-opus-5", tokens)];
    let attempts = attempts.map(|(model, tokens)| (model.to_owned(), tokens));
    ledger.settle(hold, End::Counted(attempts.to_vec()), NOW);
    assert_eq!(ledger.spent(), 2 * (4_000 + 20_000) + 5_000 + 25_000);
}

#[test]
fn cp26_answer_of_a_model_that_nobody_asked_costs_nothing() {
    let tokens = Tokens {
        output: 1_000,
        everywhere: true,
        ..Tokens::default()
    };
    let mut ledger = choosing(None, &[], &["claude-opus-5"]);
    let (_, hold) = send(&mut ledger, &request(OPUS, 1, &["a"])).expect("not sent");
    let end = End::Counted(vec![("claude-opus-9".to_owned(), tokens)]);
    ledger.settle(hold, end, NOW);
    // As the dearest of those that could answer.
    assert_eq!((ledger.spent(), ledger.kept().uncounted), (25_000, 0));
}

#[test]
fn cp26_choice_of_the_user_is_not_kept() {
    let kept = Kept {
        limit: Some(5 * DOLLAR),
        spent: 3,
        uncounted: 4,
        guessed: 5,
        choices: Choices::of([OPUS], ["claude-opus-5"]),
        cuts: vec![NOW],
        given: 6,
    };
    let mut ledger = Ledger::new(kept.clone());
    assert_eq!(ledger.kept(), kept);
    ledger.choices().switch_fast(OPUS, false);
    ledger.set_limit(None);
    let expected = Kept {
        limit: None,
        choices: Choices::of([], ["claude-opus-5"]),
        ..kept
    };
    assert_eq!(ledger.kept(), expected);
}
