use std::time::Duration;

use piecrust_policy::cost::{End, Hold, Kept, Ledger, NotSent, Tokens};
use piecrust_policy::makers::MINIMAX;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use serde_json::{Value, json};

use crate::{
    DOLLAR, FABLE, NOW, Not, OPUS, body, bound, choosing, counted, cut, limited, request, send,
};

/// For what the API adds by itself.
const MARGIN: u64 = 1_000;

/// The most tokens that the input of the request can be, without an image. The last bracket is
/// not counted.
fn most(body: &Value) -> u64 {
    body.to_string().len() as u64 - 1 + MARGIN
}

fn refused(ledger: &mut Ledger, body: &Value) -> Option<Not> {
    send(ledger, body).err()
}

/// Sends the request, which the API answers with this many tokens of input and one of output.
fn answered(ledger: &mut Ledger, body: &Value, input: u64) {
    let (_, hold) = send(ledger, body).expect("the request was not sent");
    let tokens = Tokens {
        read: input,
        output: 1,
        ..Tokens::default()
    };
    let end = counted(&hold, tokens);
    ledger.settle(hold, end, NOW);
}

/// What is held for the request that was sent last, if nothing else runs. It counts as spent for a
/// process that is killed now.
fn held(ledger: &Ledger) -> u64 {
    assert_eq!(ledger.kept().spent, ledger.spent() + ledger.held());
    ledger.held()
}

#[test]
fn cp26_request_that_may_pass_the_limit_is_sent() {
    // 10,000 tokens into the cache for 5 cents, and 8,192 of an answer for 16.384.
    let text = "a".repeat(9_000);
    let asks = request(OPUS, 128_000, &[&text]);
    let needs = bound(most(&asks) * 5 + 8_192 * 20);
    let (_, hold) = send(&mut limited(needs), &asks).expect("it fits");
    drop(hold);
    let left = needs - 1;
    let refusal = NotSent::Limit { needs, left };
    assert_eq!(refused(&mut limited(left), &asks), Some(Not::Sent(refusal)));

    // What was spent before is of the same limit.
    let mut ledger = Ledger::new(Kept {
        limit: Some(DOLLAR),
        spent: DOLLAR - left,
        ..Kept::default()
    });
    assert_eq!(refused(&mut ledger, &asks), Some(Not::Sent(refusal)));
    // Nothing is held for it, and the user can go on.
    assert_eq!(held(&ledger), 0);
    ledger.set_limit(Some(DOLLAR + 1));
    assert!(send(&mut ledger, &asks).is_ok());

    // A limit below what was spent is no way around it.
    let mut ledger = Ledger::new(Kept {
        limit: Some(1),
        spent: DOLLAR,
        ..Kept::default()
    });
    let small = request("claude-haiku-5-5", 1, &["a"]);
    assert!(matches!(
        refused(&mut ledger, &small),
        Some(Not::Sent(NotSent::Limit { left: 0, .. }))
    ));
}

#[test]
fn cp26_answer_may_get_longer_than_the_limit_pays() {
    let asks = request(OPUS, 128_000, &["a"]);
    let input = most(&asks);
    let mut ledger = limited(DOLLAR);
    let sent = send(&mut ledger, &asks);
    // Half of what is left after the input, at 2.2 cents for 1,000 tokens.
    let pays = (DOLLAR - bound(input * 5)) / 2 / 22;
    let mut expected = asks.clone();
    expected["max_tokens"] = json!(pays);
    assert_eq!(body(&sent), expected);
    assert_eq!(held(&ledger), bound(input * 5 + pays * 20));

    // Without a limit, or one that is far away, the request is not changed.
    for mut ledger in [Ledger::default(), limited(100 * DOLLAR)] {
        assert_eq!(body(&send(&mut ledger, &asks)), asks);
        assert_eq!(held(&ledger), bound(input * 5 + 128_000 * 20));
    }
    // One that asks for less gets no more.
    let little = request(OPUS, 5, &["a"]);
    assert_eq!(body(&send(&mut limited(DOLLAR), &little)), little);
}

#[test]
fn cp26_answer_is_begun_that_ends_before_the_model_has_thought() {
    let mut asks = request("claude-haiku-4-5", 64_000, &["a"]);
    asks["thinking"] = json!({"type": "enabled", "budget_tokens": 32_000});
    let input = most(&asks);
    // `max_tokens` has to be more than the budget, or the API refuses the request.
    let needs = (input * 5).div_ceil(4) + (32_000 + 1_024) * 5;
    let sent = send(&mut limited(needs + 1), &asks);
    assert_eq!(body(&sent)["max_tokens"], json!(33_024));
    let refusal = refused(&mut limited(needs - 2), &asks);
    assert!(matches!(refusal, Some(Not::Sent(NotSent::Limit { .. }))));
}

#[test]
fn cp26_requests_beside_each_other_pass_the_limit_together() {
    let mut ledger = limited(DOLLAR);
    let asks = request(OPUS, 128_000, &["a"]);
    let mut holds = Vec::new();
    let why = loop {
        match send(&mut ledger, &asks) {
            Ok((_, hold)) => holds.push(hold),
            Err(why) => break why,
        }
        assert!(holds.len() < 1_000, "they cost nothing");
        assert_eq!(holds.iter().map(Hold::amount).sum::<u64>(), held(&ledger));
        assert!(ledger.kept().spent <= DOLLAR);
    };
    // One after the other could still be sent, so whoever asks may ask again.
    assert!(matches!(why, Not::Sent(NotSent::Busy { needs: 1.. })));
    assert!(holds.len() > 1, "no request can run beside another one");
    for hold in holds {
        ledger.settle(hold, End::Free, NOW);
    }
    assert_eq!(ledger.kept().spent, 0);
    assert!(send(&mut ledger, &asks).is_ok());
}

#[test]
fn cp26_beginning_that_the_api_has_counted_is_counted_by_its_bytes() {
    let long = "a".repeat(300_000);
    let first = request(OPUS, 1, &[&long]);
    let mut ledger = Ledger::default();
    answered(&mut ledger, &first, 80_000);
    let hold = |ledger: &mut Ledger, body: &Value| {
        let before = ledger.kept().spent;
        let (_, hold) = send(ledger, body).expect("not sent");
        let held = ledger.kept().spent - before;
        ledger.settle(hold, End::Free, NOW);
        held
    };
    assert_eq!(hold(&mut ledger, &first), bound((80_000 + MARGIN) * 5 + 20));

    // The conversation goes on, and the mark for the cache moves.
    let mut next = request(OPUS, 1, &[&long, "Hello", "more"]);
    let new: u64 = [1, 2]
        .map(|at| next["messages"][at].to_string().len() as u64)
        .iter()
        .sum();
    assert_eq!(
        hold(&mut ledger, &next),
        bound((80_000 + new + MARGIN) * 5 + 20)
    );
    let marked = json!({"type": "ephemeral"});
    next["messages"][0]["content"][0]["cache_control"] = marked.clone();
    assert_eq!(
        hold(&mut ledger, &next),
        bound((80_000 + new + MARGIN) * 5 + 20)
    );
    // Other effort and another length of the answer change nothing in what was counted.
    next["output_config"] = json!({"effort": "low"});
    assert_eq!(
        hold(&mut ledger, &next),
        bound((80_000 + new + MARGIN) * 5 + 20)
    );

    // The last 64 conversations are remembered beside each other, and each of them once.
    let other = |at: u64| request(OPUS, 1, &[&at.to_string()]);
    for at in (1..64).chain([1]) {
        answered(&mut ledger, &other(at), 1);
    }
    assert_eq!(hold(&mut ledger, &first), bound((80_000 + MARGIN) * 5 + 20));
    answered(&mut ledger, &other(64), 1);
    assert!(hold(&mut ledger, &first) > 300_000 * 5);
}

#[test]
fn cp26_other_beginning_is_taken_for_one_that_the_api_has_counted() {
    let long = "a".repeat(300_000);
    let call = json!({"type": "tool_use", "id": "t", "name": "bash",
        "input": {"cache_control": "a", "of": [1]}});
    let mut first = request(OPUS, 1, &[&long, "b", "c"]);
    first["system"] = json!([{"type": "text", "text": "d"}]);
    first["tools"] = json!([{"name": "bash", "input_schema": {"cache_control": "a"}}]);
    first["thinking"] = json!({"type": "disabled"});
    first["messages"][1]["content"][0] = call;
    let mut changes: Vec<(&str, Value)> = vec![
        ("/messages/0/content/0/text", json!(format!("{long}a"))),
        ("/messages/0/role", json!("system")),
        ("/messages/1/content/0/name", json!("basi")),
        ("/messages/1/content/0/input/of", json!([1, 1])),
        // Nothing but the marks of pi's own is left out.
        ("/messages/1/content/0/input/cache_control", json!("b")),
        ("/tools/0/input_schema/cache_control", json!("b")),
        ("/tools/0/name", json!("sh")),
        ("/system/0/text", json!("e")),
        ("/thinking", json!({"type": "adaptive"})),
        ("/model", json!("claude-opus-5")),
        (
            "/messages",
            json!([first["messages"][0], first["messages"][1]]),
        ),
    ];
    // What is in one message may be in two.
    let block = first["messages"][0]["content"][0].clone();
    let twice = json!([first["messages"][0], {"role": "user", "content": [block]}]);
    changes.push(("/messages", twice));

    for (place, value) in changes {
        let mut ledger = Ledger::default();
        answered(&mut ledger, &first, 80_000);
        let mut other = first.clone();
        *other.pointer_mut(place).expect(place) = value;
        let before = ledger.kept().spent;
        let (_, hold) = send(&mut ledger, &other).expect("not sent");
        drop(hold);
        let held = ledger.kept().spent - before;
        assert!(held > 300_000 * 5, "{place}: {held}");
    }
}

#[test]
fn cp26_input_that_looks_like_an_image_is_counted_as_one() {
    let bytes = 100_000;
    let image = json!({"type": "image", "source": {
        "type": "base64", "media_type": "image/png", "data": "a".repeat(bytes)}});
    let input = |block: Value| {
        let mut asks = request(OPUS, 1, &["a"]);
        asks["messages"][0]["content"][0] = block;
        let mut ledger = Ledger::default();
        let (_, hold) = send(&mut ledger, &asks).expect("not sent");
        drop(hold);
        ((held(&ledger) * 10 / 11 - 20) / 5) as usize
    };
    let result = json!({"type": "tool_result", "tool_use_id": "t", "content": [image, image]});
    let seen = input(image.clone());
    assert!((5_000..8_000).contains(&seen), "{seen}");
    let seen = input(result);
    assert!((10_000..13_000).contains(&seen), "{seen}");
    // These are read as text, a token for each byte at the worst.
    for block in [
        json!({"type": "tool_use", "id": "t", "name": "n", "input": image}),
        json!({"type": "tool_use", "id": "t", "name": "n", "input": {"content": [image]}}),
        json!({"type": "text", "text": image.to_string()}),
        json!({"type": "redacted_thinking", "data": "a".repeat(bytes)}),
    ] {
        let seen = input(block);
        assert!(seen > bytes, "{seen}");
    }
    // Nothing else with a source gets through, or it would be counted as an image.
    for tag in ["text", "document", "search_result"] {
        let mut asks = request(OPUS, 1, &["a"]);
        let block = json!({"type": tag, "text": "a", "source": image["source"]});
        asks["messages"][0]["content"][0] = block;
        let refusal = refused(&mut Ledger::default(), &asks);
        assert!(matches!(refusal, Some(Not::Checked(_))), "{refusal:?}");
    }
}

/// Its maker says only roughly how many tokens an image has.
#[test]
fn cp26_image_of_a_size_that_nobody_knows_is_sent_under_a_limit() {
    let image = json!({"type": "image", "source": {
        "type": "base64", "media_type": "image/png", "data": "a"}});
    let result = json!({"type": "tool_result", "tool_use_id": "t", "content": [image]});
    let refusal = Some(Not::Sent(NotSent::Image));
    for model in MINIMAX.models {
        let mut asks = request(model.id, 1, &["a", "b", "c"]);
        let without = asks.clone();
        let mut limited = limited(1_000 * DOLLAR);
        for block in [&result, &image] {
            asks["messages"][0]["content"][0] = block.clone();
            assert_eq!(refused(&mut limited, &asks), refusal, "{}", model.id);
            assert_eq!(limited.held(), 0);
        }
        // A second one takes nothing back.
        let mut two = asks.clone();
        two["messages"][2]["content"][0] = image.clone();
        assert_eq!(refused(&mut limited, &two), refusal);
        assert_eq!(refused(&mut limited, &without), None);
        // That of Claude is known.
        let mut of_claude = asks.clone();
        of_claude["model"] = json!(OPUS);
        assert_eq!(refused(&mut limited, &of_claude), None);

        // Without a limit it goes, and all that the model can read is held for it.
        let mut ledger = Ledger::default();
        let (_, hold) = send(&mut ledger, &asks).expect("not sent");
        let price = model.price.expect("a price");
        let most = (1 << 20) * price.write + price.output;
        assert_eq!(held(&ledger), most.div_ceil(1_000), "{}", model.id);
        ledger.settle(hold, End::Free, NOW);
        // Once the API has counted it, nobody has to know more. Of the next one they do.
        answered(&mut ledger, &asks, 3_000);
        ledger.set_limit(Some(1_000 * DOLLAR));
        asks["messages"][1]["content"][0]["text"] = json!("other words");
        assert_eq!(refused(&mut ledger, &asks), refusal);
        asks["messages"][1]["content"][0]["text"] = json!("b");
        let more = json!({"role": "user", "content": [{"type": "text", "text": "d"}]});
        let messages = asks["messages"].as_array_mut().expect("a list");
        messages.push(more.clone());
        assert_eq!(refused(&mut ledger, &asks), None);
        let messages = asks["messages"].as_array_mut().expect("a list");
        messages.push(json!({"role": "user", "content": [image]}));
        assert_eq!(refused(&mut ledger, &asks), refusal);
    }
}

#[test]
fn cp26_model_without_a_price_runs_under_a_limit() {
    let asks = request("claude-opus-9", 1, &["a"]);
    let refusal = Some(Not::Sent(NotSent::Unpriced));
    assert_eq!(refused(&mut limited(1_000 * DOLLAR), &asks), refusal);
    // Without a limit it runs, and the user can see that it was not counted.
    let mut ledger = Ledger::default();
    for _ in 0..2 {
        answered(&mut ledger, &asks, 5);
    }
    let kept = ledger.kept();
    assert_eq!((kept.spent, kept.uncounted), (0, 2));
    // One that runs when the process is killed was sent too.
    let (_, hold) = send(&mut ledger, &asks).expect("not sent");
    assert_eq!(ledger.kept().uncounted, 3);
    ledger.settle(hold, End::Free, NOW);
    assert_eq!(ledger.kept().uncounted, 2);
}

#[test]
fn cp26_other_models_are_waited_for_when_only_the_first_can_be_paid() {
    let instead = ["claude-opus-5", "claude-opus-4-8"];
    let asks = request(OPUS, 8_192, &["a"]);
    let fallbacks = |limit| {
        let sent = send(&mut choosing(Some(limit), &[], &instead), &asks);
        let instead = body(&sent)["fallbacks"].as_array().map(Vec::len);
        instead.unwrap_or_default()
    };
    // Each of them may read all of it and what those before it have written, and answer too.
    let input = most(&asks);
    let first = bound(input * 5 + 8_192 * 20);
    let other = |answers: u64| {
        let reads = (input * 3).div_ceil(2) + answers * 8_192 * 3 / 2;
        // 6.25 and 25 dollars for a million, and a tenth more.
        ((reads * 25 + 8_192 * 100) * 11).div_ceil(40)
    };
    let (second, third) = (other(1), other(2));
    assert_eq!(fallbacks(first + second + third), 2);
    assert_eq!(fallbacks(first + second + third - 1), 1);
    assert_eq!(fallbacks(first + second), 1);
    assert_eq!(fallbacks(first + second - 1), 0);
    assert_eq!(fallbacks(first), 0);
}

#[test]
fn cp26_fast_answer_is_held_for_as_a_slow_one() {
    let asks = request(OPUS, 1_000, &["a"]);
    let hold = |mut ledger: Ledger| {
        let (_, hold) = send(&mut ledger, &asks).expect("not sent");
        drop(hold);
        held(&ledger)
    };
    let slow = most(&asks) * 5 + 1_000 * 20;
    assert_eq!(hold(Ledger::default()), bound(slow));
    assert_eq!(hold(choosing(None, &[OPUS], &[])), bound(2 * slow));
    assert_eq!(hold(choosing(Some(DOLLAR), &[OPUS], &[])), bound(2 * slow));
}

/// What an answer costs that was cut off.
fn cost_of(ledger: &mut Ledger, end: impl Fn(&Hold) -> End, now: Duration) -> (u64, u64) {
    let before = ledger.spent();
    let (_, hold) = send(ledger, &request(OPUS, 100_000, &["a"])).expect("not sent");
    let held = held(ledger);
    let end = end(&hold);
    ledger.settle(hold, end, now);
    (ledger.spent() - before, held)
}

#[test]
fn cp26_answer_that_the_user_stopped_costs_nothing_or_all() {
    let input = most(&request(OPUS, 100_000, &["a"]));
    let seconds = Duration::from_secs;
    // The input as it was held for, and 250 tokens for each second.
    let mut ledger = limited(100 * DOLLAR);
    for _ in 0..20 {
        let (cost, _) = cost_of(&mut ledger, |_| cut(seconds(10), true), NOW);
        assert_eq!(cost, bound(input * 5 + 2_500 * 20));
    }
    // No more than it could ever write.
    let (cost, held) = cost_of(&mut ledger, |_| cut(seconds(10_000), true), NOW);
    assert_eq!(cost, held);
    // As much input as the API said.
    let begun = Tokens {
        input: 1,
        write: 1_000,
        read: 1_000,
        output: 3,
        searches: 0,
        everywhere: true,
    };
    let of = |by: &str, after| End::Cut {
        by: Some(by.to_owned()),
        begun: Some(begun),
        after,
        by_user: true,
    };
    let (cost, _) = cost_of(&mut ledger, |_| of(OPUS, seconds(1)), NOW);
    assert_eq!(cost, 4 + 5_000 + 200 + 250 * 20);
    let (cost, _) = cost_of(&mut ledger, |_| of(OPUS, seconds(0)), NOW);
    assert_eq!(cost, 4 + 5_000 + 200 + 3 * 20);

    // Fast mode writes 2.5 times as much, and costs twice as much.
    let mut ledger = choosing(None, &[OPUS], &[]);
    let (cost, _) = cost_of(&mut ledger, |_| of(OPUS, seconds(2)), NOW);
    assert_eq!(cost, 2 * (4 + 5_000 + 200 + 1_250 * 20));

    // The first model has read all of it before the other one answered.
    let mut ledger = choosing(None, &[], &["claude-opus-5"]);
    let (cost, _) = cost_of(&mut ledger, |_| of("claude-opus-5", seconds(1)), NOW);
    let answered = (5 * 4 + 6_250 * 4 + 500 * 4 + 250 * 25 * 4_u64).div_ceil(4);
    assert_eq!(cost, bound(input * 5) + answered);
}

#[test]
fn cp26_answers_that_code_inside_cuts_off_run_on_unnoticed() {
    // Also when each of them is of another process of the session.
    cut_off(|_| ());
    cut_off(|ledger| *ledger = Ledger::new(ledger.kept()));
}

fn cut_off(goes_on: impl Fn(&mut Ledger)) {
    let mut ledger = limited(100 * DOLLAR);
    let hour = Duration::from_secs(60 * 60);
    let mut cost = |now, by_user| {
        goes_on(&mut ledger);
        let (cost, held) = cost_of(&mut ledger, |_| cut(Duration::ZERO, by_user), now);
        assert!(cost == held || cost < held / 10, "{cost} of {held}");
        cost == held
    };
    // A few may be a bad connection. Whether the API writes on for nobody is not documented, so
    // the next ones count as if it did.
    assert!(!cost(NOW, false));
    assert!(!cost(NOW + hour / 2, false));
    assert!(!cost(NOW + hour / 2, false));
    assert!(cost(NOW + hour / 2, false));
    assert!(cost(NOW + hour - Duration::from_millis(1), false));
    // What the user stops is not counted among them.
    assert!(!cost(NOW + hour / 2, true));
    assert!(!cost(NOW + hour, false));
    assert!(cost(NOW + hour, false));
    // A clock that goes back is no way out.
    assert!(cost(Duration::ZERO, false));

    // Without a limit nothing has to hold, and a guess is nearer to what it costs.
    ledger.set_limit(None);
    for _ in 0..10 {
        let (cost, held) = cost_of(&mut ledger, |_| cut(Duration::ZERO, false), NOW);
        assert!(cost < held);
    }
}

#[test]
fn cp26_session_with_a_damaged_record_goes_on_by_itself() {
    let asks = request(OPUS, 1, &["a"]);
    let mut ledger = Ledger::damaged();
    ledger.choices().switch_fast(OPUS, true);
    assert!(ledger.is_damaged());
    assert_eq!(
        refused(&mut ledger, &asks),
        Some(Not::Sent(NotSent::Damaged))
    );
    for limit in [None, Some(DOLLAR)] {
        let mut ledger = Ledger::damaged();
        ledger.set_limit(limit);
        assert!(!ledger.is_damaged());
        assert_eq!(ledger.kept().limit, limit);
        assert!(send(&mut ledger, &asks).is_ok());
    }
    assert!(!Ledger::new(Kept::default()).is_damaged());
}

#[test]
fn cp26_answer_that_nobody_could_read_is_free() {
    for limit in [None, Some(100 * DOLLAR)] {
        let mut ledger = choosing(limit, &[], &["claude-opus-5"]);
        for _ in 0..5 {
            let (cost, held) = cost_of(&mut ledger, |_| End::Unsaid, NOW);
            assert_eq!(cost, held);
        }
        let (cost, _) = cost_of(&mut ledger, |_| End::Free, NOW);
        assert_eq!(cost, 0);
    }
}

/// pi asks again by itself after an error with some words, and never after some others. These are
/// the words of pi 1.10.0 that matter here.
#[test]
fn cp26_pi_asks_again_though_only_the_user_can_help() {
    let again = ["rate limit", "overloaded", "too many requests"];
    let (needs, left) = (500, 429);
    for (why, waits) in [
        (NotSent::Limit { needs, left }, false),
        (NotSent::Busy { needs }, true),
        (NotSent::Unpriced, false),
        (NotSent::Image, false),
        (NotSent::Damaged, false),
        (NotSent::NotKept, false),
    ] {
        let text = why.to_string();
        let asks_again = again.iter().any(|word| text.contains(word));
        let gives_up = text.contains("out of budget");
        assert_eq!((asks_again, gives_up), (waits, !waits), "{text}");
        assert!(!text.contains(|c: char| c.is_ascii_digit()), "{text}");
    }
}

/// What the model gets that is asked after so many others, if each of them has written this much
/// before it refused. It may count half as many tokens more for the same text.
fn read(used: Tokens, after: u64) -> Tokens {
    let write = used.write + after * used.output;
    Tokens {
        write: if after == 0 { write } else { write * 3 / 2 },
        ..used
    }
}

/// A model may refuse in the middle of its answer. Then it is paid for, and the next model reads
/// it.
#[test]
fn cp26_model_that_answers_instead_reads_for_free_what_the_first_one_wrote() {
    let instead = ["claude-fable-5-1", "claude-opus-5", "claude-opus-4-8"];
    let asks = request(FABLE, 128_000, &["a"]);
    for limit in [DOLLAR, 5 * DOLLAR, 20 * DOLLAR] {
        let mut ledger = choosing(Some(limit), &[], &instead);
        let mut running = Vec::new();
        while let Ok((sent, hold)) = send(&mut ledger, &asks) {
            running.push((serde_json::from_slice::<Value>(&sent.body).unwrap(), hold));
            assert!(running.len() < 1_000, "they cost nothing");
        }
        assert!(running.len() > 1 || limit == DOLLAR, "{}", running.len());
        for (sent, hold) in running {
            let used = Tokens {
                write: 500,
                output: sent["max_tokens"].as_u64().unwrap(),
                ..Tokens::default()
            };
            let chain: Vec<_> = std::iter::once(hold.asked())
                .chain(hold.instead())
                .collect();
            let attempts = chain.into_iter().zip(0..);
            let attempts = attempts.map(|(name, at)| (name.to_owned(), read(used, at)));
            let end = End::Counted(attempts.collect());
            ledger.settle(hold, end, NOW);
        }
        assert!(ledger.spent() <= limit, "{} of {limit}", ledger.spent());
    }
}

#[derive(Debug, Clone)]
enum Act {
    Send {
        model: usize,
        max_tokens: u64,
        /// How long the last message is, how many tokens that is in percent, and which
        /// conversation it goes on.
        text: usize,
        tokens: usize,
        conversation: usize,
    },
    End {
        which: usize,
        /// In percent of what it could have written.
        output: u64,
        models: usize,
        cut: Option<(u64, bool)>,
    },
}

fn acts() -> impl Strategy<Value = Vec<Act>> {
    let text = (0_usize..5_000, 0_usize..=100);
    let send = (0_usize..4, 1_u64..200_000, text, 0_usize..3).prop_map(
        |(model, max_tokens, (text, tokens), conversation)| Act::Send {
            model,
            max_tokens,
            text,
            tokens,
            conversation,
        },
    );
    let cut = prop::option::of((0_u64..2_000, any::<bool>()));
    let end =
        (any::<usize>(), 0_u64..=100, 0_usize..3, cut).prop_map(|(which, output, models, cut)| {
            Act::End {
                which,
                output,
                models,
                cut,
            }
        });
    prop::collection::vec(prop_oneof![send, end], 1..60)
}

/// The API counts a token for each byte at the most and the same text always alike, answers no
/// longer than `max_tokens`, and lets any of the models of the request answer. Then no order of
/// requests and answers costs more than the limit, as long as each answer ends or the user stops
/// it.
#[test]
fn cp26_some_order_of_requests_and_answers_passes_the_limit() {
    let mut runner = TestRunner::new(Config {
        cases: 400,
        max_shrink_iters: 400,
        failure_persistence: None,
        ..Config::default()
    });
    let world = (acts(), 1_u64..20 * DOLLAR, any::<bool>());
    let run = |(acts, limit, chooses): (Vec<Act>, u64, bool)| {
        let instead: &[&str] = if chooses {
            &["claude-opus-5", "claude-opus-4-8", "claude-fable-5-1"]
        } else {
            &[]
        };
        let mut ledger = choosing(Some(limit), &[OPUS], instead);
        let models = [OPUS, FABLE, "claude-sonnet-5-5", "claude-haiku-5-5"];
        let mut conversations: [(Vec<String>, usize); 3] = Default::default();
        let mut running: Vec<(Value, u64, Hold)> = Vec::new();
        let mut now = Duration::ZERO;
        for act in acts {
            now += Duration::from_secs(30);
            match act {
                Act::Send {
                    model,
                    max_tokens,
                    text,
                    tokens,
                    conversation,
                } => {
                    let (texts, input) = &mut conversations[conversation];
                    texts.push("a".repeat(text));
                    *input += (text + 10) * tokens / 100;
                    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
                    let asks = request(models[model], max_tokens, &texts);
                    if let Ok((upstream, hold)) = send(&mut ledger, &asks) {
                        let sent: Value = serde_json::from_slice(&upstream.body).unwrap();
                        running.push((sent, *input as u64, hold));
                    }
                }
                Act::End {
                    which,
                    output,
                    models,
                    cut,
                } => {
                    if running.is_empty() {
                        continue;
                    }
                    let (sent, input, hold) = running.swap_remove(which % running.len());
                    let used = Tokens {
                        write: input,
                        output: sent["max_tokens"].as_u64().unwrap() * output / 100,
                        ..Tokens::default()
                    };
                    let fallbacks = sent["fallbacks"].as_array().cloned().unwrap_or_default();
                    let names = [
                        &[sent["model"].clone()],
                        &*fallbacks
                            .iter()
                            .map(|entry| entry["model"].clone())
                            .collect::<Vec<_>>(),
                    ]
                    .concat();
                    let names = names.iter().take(models + 1);
                    let names = names.map(|name| name.as_str().unwrap().to_owned());
                    let attempts = names.zip(0..).map(|(name, at)| (name, read(used, at)));
                    let attempts: Vec<_> = attempts.collect();
                    let end = match cut {
                        None => End::Counted(attempts),
                        Some((seconds, begun)) => End::Cut {
                            by: attempts.last().map(|(name, _)| name.clone()),
                            begun: begun.then_some(Tokens { output: 1, ..used }),
                            after: Duration::from_secs(seconds),
                            by_user: seconds % 2 == 0,
                        },
                    };
                    ledger.settle(hold, end, now);
                }
            }
            prop_assert!(
                ledger.kept().spent <= limit,
                "{:?} of {limit}",
                ledger.kept()
            );
        }
        for (_, _, hold) in running {
            ledger.settle(hold, End::Free, now);
        }
        prop_assert_eq!(ledger.kept().spent, ledger.spent());
        Ok(())
    };
    runner.run(&world, run).unwrap();
}
