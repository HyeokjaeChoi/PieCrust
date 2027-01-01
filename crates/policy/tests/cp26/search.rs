use piecrust_policy::cost::{End, Kept, Ledger, NotSent, Tokens};
use piecrust_policy::search::{ANTHROPIC, OPENAI, Query, hold, read};
use serde_json::{Value, json};

use crate::{DOLLAR, NOW, Not, OPUS, bound, limited, request, send};

/// 10 dollars for 1,000.
const SEARCH: u64 = 10_000;
/// The search, 100,000 tokens into the cache for 12.5 cents a million, and ten answers of 2,048 for
/// 50 cents a million.
const MOST: u64 = SEARCH + bound(12_500 + 10_240);
/// Of OpenAI: the search, 130,000 tokens into the cache for 12.5 cents a million, and one answer
/// of 2,048 for 50 cents a million.
const MOST_OF_OPENAI: u64 = SEARCH + 16_250 + 1_024;

fn answer(usage: &Value) -> End {
    let query = Query::parse(br#"{"query":"a"}"#).expect("a query");
    let results = json!([{"type": "web_search_result", "url": "https://a.example", "title": "A"}]);
    let answer = json!({"model": "claude-haiku-5-5", "usage": usage, "content": [
        {"type": "web_search_tool_result", "tool_use_id": "a", "content": results}]});
    read(&ANTHROPIC, &query, answer.to_string().as_bytes()).end
}

#[test]
fn cp26_cost_of_a_search_is_left_out() {
    let searches = |count: u64| json!({"web_search_requests": count});
    // 6,039 tokens at 10 cents a million and 931 at 50: 603.9 and 465.5 millionths.
    let example = json!({"input_tokens": 6_039, "output_tokens": 931,
        "inference_geo": "global", "server_tool_use": searches(1)});
    let mut bound = example.clone();
    bound["inference_geo"] = json!("us");
    let twice = json!({"input_tokens": 0, "output_tokens": 0, "server_tool_use": searches(2)});
    let silent = json!({"input_tokens": 0, "output_tokens": 0});
    // Its results are there, so it was paid.
    let denied = json!({"input_tokens": 0, "output_tokens": 0, "server_tool_use": searches(0)});
    for (usage, expected, guessed) in [
        (&example, SEARCH + 1_070, 0),
        (&bound, SEARCH + 1_177, 0),
        (&twice, 2 * SEARCH, 0),
        (&silent, SEARCH, 0),
        (&denied, SEARCH, 0),
        // Without the tokens nobody knows what it was.
        (&json!({"server_tool_use": searches(1)}), MOST, 1),
        (&json!(null), MOST, 1),
    ] {
        let mut ledger = Ledger::default();
        let held = hold(&ANTHROPIC, &mut ledger).expect("it may be sent");
        assert_eq!((held.amount(), ledger.held()), (MOST, MOST));
        // A process that is killed now has counted too much.
        assert_eq!(ledger.kept().spent, MOST);
        assert!(!ledger.settle(held, answer(usage), NOW));
        assert_eq!((ledger.spent(), ledger.held()), (expected, 0), "{usage}");
        assert_eq!(ledger.kept().guessed, guessed);
    }
}

/// OpenAI does not say in its `usage` how many searches there were.
#[test]
fn cp26_cost_of_a_search_over_openai_is_left_out() {
    let query = Query::parse(br#"{"query":"a"}"#).expect("a query");
    let answer = |usage: &Value, actions: &[&str]| {
        let call = |action: &&str| {
            json!({"type": "web_search_call", "status": "completed",
                "action": {"type": action}})
        };
        let output: Vec<Value> = actions.iter().map(call).collect();
        let answer = json!({"model": "gpt-6-luna", "usage": usage, "output": output});
        read(&OPENAI, &query, answer.to_string().as_bytes()).end
    };
    // Of 1,000 tokens in, all may have been written to the cache, at 12.5 cents a million, and of
    // 100 out each costs 50 cents a million.
    let usage = |cached: u64| {
        json!({"input_tokens": 1_000, "input_tokens_details": {"cached_tokens": cached},
            "output_tokens": 100, "total_tokens": 1_100})
    };
    let silent = json!(null);
    for (usage, actions, expected, guessed) in [
        (&usage(0), &["search"][..], SEARCH + 175, 0),
        (&usage(0), &["search", "search"], 2 * SEARCH + 175, 0),
        // To open a page or to look for words in it is no search.
        (
            &usage(0),
            &["search", "open_page", "find_in_page"],
            SEARCH + 175,
            0,
        ),
        (&usage(0), &["open_page"], 175, 0),
        // 600 from the cache at a cent a million: 6, then 400 at 12.5 and 100 at 50.
        (&usage(600), &["search"], SEARCH + 106, 0),
        (&silent, &["search"], MOST_OF_OPENAI, 1),
    ] {
        let mut ledger = Ledger::default();
        let held = hold(&OPENAI, &mut ledger).expect("it may be sent");
        let amounts = (held.amount(), ledger.held(), ledger.kept().spent);
        assert_eq!(amounts, (MOST_OF_OPENAI, MOST_OF_OPENAI, MOST_OF_OPENAI));
        assert!(!ledger.settle(held, answer(usage, actions), NOW));
        assert_eq!(
            (ledger.spent(), ledger.held()),
            (expected, 0),
            "{actions:?}"
        );
        assert_eq!(ledger.kept().guessed, guessed);
    }
}

#[test]
fn cp26_search_that_may_pass_the_limit_is_sent() {
    let refused = |ledger: &mut Ledger| hold(&ANTHROPIC, ledger).err();
    let left = MOST - 1;
    let refusal = NotSent::Limit { needs: MOST, left };
    assert_eq!(refused(&mut limited(left)), Some(refusal));
    // All that is left is enough, for one and for two.
    for searches in 1..=2 {
        let mut ledger = limited(searches * MOST);
        let sent = (0..searches)
            .filter(|_| hold(&ANTHROPIC, &mut ledger).is_ok())
            .count();
        assert_eq!((sent as u64, ledger.held()), (searches, searches * MOST));
    }
    let mut ledger = limited(2 * MOST - 1);
    let first = hold(&ANTHROPIC, &mut ledger).expect("it fits");
    // It would fit alone.
    assert_eq!(refused(&mut ledger), Some(NotSent::Busy { needs: MOST }));
    ledger.settle(first, End::Free, NOW);
    assert_eq!(ledger.spent(), 0);
    assert!(hold(&ANTHROPIC, &mut ledger).is_ok());
    // What it holds is not there for the model of the conversation, whose request waits.
    let request = request(OPUS, 2_000, &["a"]);
    assert!(send(&mut limited(2 * MOST - 1), &request).is_ok());
    let waits = send(&mut ledger, &request).err();
    assert!(matches!(waits, Some(Not::Sent(NotSent::Busy { .. }))));

    let mut damaged = Ledger::damaged();
    assert_eq!(refused(&mut damaged), Some(NotSent::Damaged));
    let mut spent = Ledger::new(Kept {
        limit: Some(DOLLAR),
        spent: DOLLAR,
        ..Kept::default()
    });
    let refusal = NotSent::Limit {
        needs: MOST,
        left: 0,
    };
    assert_eq!(refused(&mut spent), Some(refusal));
}

/// The results are in the count of the tokens, and the next search has others.
#[test]
fn cp26_short_search_makes_the_next_one_look_cheap() {
    let mut ledger = Ledger::default();
    for _ in 0..3 {
        let held = hold(&ANTHROPIC, &mut ledger).expect("it may be sent");
        assert_eq!(held.amount(), MOST);
        let tokens = Tokens {
            input: 1,
            ..Tokens::default()
        };
        let model = held.asked().to_owned();
        ledger.settle(held, End::Counted(vec![(model, tokens)]), NOW);
    }
}
