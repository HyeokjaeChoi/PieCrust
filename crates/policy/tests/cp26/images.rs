use piecrust_policy::cost::{End, Kept, Ledger, NotSent};
use piecrust_policy::images::{By, GOOGLE, OPENAI, Pictured, XAI, read};
use piecrust_policy::switched::Listed;
use serde_json::{Value, json};

use crate::{DOLLAR, NOW, limited};

/// An image costs four cents, whatever the description is, and a blocked description may cost five.
const OF_XAI: u64 = 50_000;
/// 1,449 tokens of an image for 30 dollars a million.
const OF_OPENAI: u64 = 43_470;
/// 1,120 tokens for 30 dollars a million, without what the model thinks.
const OF_GOOGLE: u64 = 33_600;

fn usage(by: &By, usage: &Value) -> End {
    let answer = json!({"data": [{"b64_json": "iVBORw0KGgoAAAANSUhEUgAA"}], "usage": usage});
    read(by, answer.to_string().as_bytes()).end
}

#[test]
fn cp26_image_without_an_upper_bound_is_sent_under_a_limit() {
    let refused = |by: &By, ledger: &mut Ledger| Pictured::hold(by, ledger).err();
    let rich = 1_000 * DOLLAR;
    assert_eq!(
        refused(&OPENAI, &mut limited(rich)),
        Some(NotSent::Estimated)
    );
    assert_eq!(refused(&OPENAI, &mut Ledger::default()), None);
    assert_eq!(
        refused(&GOOGLE, &mut limited(rich)),
        Some(NotSent::Estimated)
    );
    let hold = Pictured::hold(&GOOGLE, &mut Ledger::default()).expect("it may be sent");
    assert_eq!(hold.amount(), OF_GOOGLE);
    // The agent hears who could do it.
    assert!(NotSent::Estimated.to_string().contains("xAI"));

    let left = OF_XAI - 1;
    let needs = OF_XAI;
    let refusal = NotSent::Limit { needs, left };
    assert_eq!(refused(&XAI, &mut limited(left)), Some(refusal));
    let mut ledger = limited(2 * OF_XAI - 1);
    let first = Pictured::hold(&XAI, &mut ledger).expect("it fits");
    assert_eq!((first.amount(), ledger.held()), (OF_XAI, OF_XAI));
    assert_eq!(refused(&XAI, &mut ledger), Some(NotSent::Busy { needs }));
    ledger.settle(first, End::Free, NOW);
    assert_eq!((ledger.spent(), ledger.held()), (0, 0));
    assert_eq!(refused(&XAI, &mut ledger), None);
    for by in [&XAI, &OPENAI, &GOOGLE] {
        let damaged = refused(by, &mut Ledger::damaged());
        assert_eq!(damaged, Some(NotSent::Damaged));
    }
}

#[test]
fn cp26_cost_of_an_image_is_left_out_or_too_low() {
    let ticks = |ticks: u64| json!({ "cost_in_usd_ticks": ticks });
    let tokens = |input: u64, text: u64, output: u64, total: u64| {
        json!({"input_tokens": input, "input_tokens_details": {"text_tokens": text,
            "image_tokens": 0}, "output_tokens": output, "total_tokens": total})
    };
    let bare = json!({"input_tokens": 20, "output_tokens": 1_449, "total_tokens": 1_469});
    for (by, held, said, spent, guessed, uncounted) in [
        // Ten billion ticks are a dollar.
        (&XAI, OF_XAI, ticks(400_000_000), 40_000, 0, 0),
        (&XAI, OF_XAI, ticks(500_000_001), 50_001, 0, 0),
        (&XAI, OF_XAI, ticks(1), 40_000, 0, 0),
        (&XAI, OF_XAI, json!({}), OF_XAI, 1, 0),
        (
            &XAI,
            OF_XAI,
            json!({"cost_in_usd_ticks": 0.5}),
            OF_XAI,
            1,
            0,
        ),
        // 20 tokens of text at 5 dollars a million, and the image at 30.
        (
            &OPENAI,
            OF_OPENAI,
            tokens(20, 20, 1_449, 1_469),
            43_570,
            0,
            0,
        ),
        // What is not said to be text costs the most.
        (&OPENAI, OF_OPENAI, bare, 44_070, 0, 0),
        (&OPENAI, OF_OPENAI, tokens(20, 20, 10, 2_020), 60_100, 0, 0),
        (
            &OPENAI,
            OF_OPENAI,
            tokens(20, 99, 1_449, 1_469),
            43_570,
            0,
            0,
        ),
        // No number at all is no low one.
        (&OPENAI, OF_OPENAI, json!(null), 0, 0, 1),
        (&OPENAI, OF_OPENAI, tokens(0, 0, 1_449, 1_449), 0, 0, 1),
        (&OPENAI, OF_OPENAI, tokens(20, 20, 0, 20), 0, 0, 1),
        (&OPENAI, OF_OPENAI, tokens(20, 20, 9, 10), 0, 0, 1),
    ] {
        let mut ledger = Ledger::default();
        let hold = Pictured::hold(by, &mut ledger).expect("it may be sent");
        // A process that is killed now has counted it.
        assert_eq!((ledger.held(), ledger.kept().spent), (held, held));
        let end = usage(by, &said);
        let shown = by.cost(&end);
        assert!(!ledger.settle(hold, end, NOW));
        let expected = Kept {
            spent,
            guessed,
            uncounted,
            ..Kept::default()
        };
        assert_eq!(ledger.kept(), expected, "{said}");
        // The list says the same, or that nobody knows.
        assert_eq!(shown, (uncounted == 0).then_some(spent), "{said}");
    }
}

/// A blocked description has no image, and a fee that the answer may not name.
#[test]
fn cp26_answer_without_an_image_counts_less_than_the_fee() {
    for (ticks, cost) in [(0, 50_000), (400_000_000, 50_000), (600_000_000, 60_000)] {
        for data in [json!([]), json!([{"b64_json": "SUdOT1JF"}])] {
            let answer = json!({"data": data, "usage": {"cost_in_usd_ticks": ticks}});
            let made = read(&XAI, answer.to_string().as_bytes());
            assert!(made.image.is_err());
            assert_eq!(made.end, End::Paid(cost), "{answer}");
        }
    }
}

/// Nothing bounds what the model of Google thinks, and that costs more than words do.
#[test]
fn cp26_thinking_of_an_image_is_left_out() {
    let usage = |more: &Value| {
        let mut usage = json!({"promptTokenCount": 20, "candidatesTokenCount": 1_120,
            "totalTokenCount": 1_140});
        let more = more.as_object().into_iter().flatten();
        for (name, value) in more {
            usage[name] = value.clone();
        }
        let answer = json!({"candidates": [], "usageMetadata": usage});
        read(&GOOGLE, answer.to_string().as_bytes()).end
    };
    let text = |count: u64| json!([{"modality": "TEXT", "tokenCount": count}]);
    for (more, cost) in [
        // 20 at 1.5 dollars a million, and the image at 30.
        (json!({}), Some(33_630)),
        // And 400 at 7.5 for what it thought.
        (
            json!({"thoughtsTokenCount": 400, "totalTokenCount": 1_540}),
            Some(36_630),
        ),
        // What only the total has costs as much as an image.
        (json!({"totalTokenCount": 1_540}), Some(45_630)),
        // 100 of them are words.
        (json!({"candidatesTokensDetails": text(100)}), Some(31_380)),
        (json!({"candidatesTokensDetails": text(9_999)}), Some(8_430)),
        // No number, or numbers that do not fit, are no low ones.
        (json!({"thoughtsTokenCount": "400"}), None),
        // The total is not enough for it all, and that is no reason to leave something out.
        (json!({"thoughtsTokenCount": 400}), Some(36_630)),
        (json!({"totalTokenCount": null}), None),
        (
            json!({"promptTokenCount": 0, "totalTokenCount": 1_120}),
            None,
        ),
        (
            json!({"candidatesTokenCount": 0, "totalTokenCount": 20}),
            None,
        ),
    ] {
        let end = cost.map_or(End::Unsaid, End::Paid);
        assert_eq!(usage(&more), end, "{more}");
    }
}
