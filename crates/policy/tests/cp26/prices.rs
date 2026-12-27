use piecrust_policy::cost::{Ledger, Tokens, all_stand_ins, known, same, stand_ins};

use crate::{NOW, OPUS, bound, choosing, counted, request, send};

const MILLION: u64 = 1_000_000;

fn tokens(input: u64, write: u64, read: u64, output: u64) -> Tokens {
    Tokens {
        input,
        write,
        read,
        output,
        searches: 0,
        everywhere: true,
    }
}

/// What the ledger adds for an answer with this usage, in millionths of a dollar.
fn cost(ledger: &mut Ledger, model: &str, tokens: Tokens) -> u64 {
    let before = ledger.spent();
    let (_, hold) = send(ledger, &request(model, 1, &["a"])).expect("not sent");
    let end = counted(&hold, tokens);
    ledger.settle(hold, end, NOW);
    ledger.spent() - before
}

/// Dollars for a million tokens, in thousandths: input, written to the cache, read from it,
/// output. From the documentation of 2026-12-25.
const DOCUMENTED: [(&str, [u64; 4]); 23] = [
    ("claude-fable-5-2", [8_000, 10_000, 200, 40_000]),
    ("claude-mythos-5-2", [8_000, 10_000, 200, 40_000]),
    ("claude-fable-5-1", [10_000, 12_500, 250, 50_000]),
    ("claude-mythos-5-1", [10_000, 12_500, 250, 50_000]),
    ("claude-fable-5", [10_000, 12_500, 1_000, 50_000]),
    ("claude-mythos-5", [10_000, 12_500, 1_000, 50_000]),
    ("claude-opus-5-6", [4_000, 5_000, 200, 20_000]),
    ("claude-opus-5-5", [4_000, 5_000, 200, 20_000]),
    ("claude-opus-5", [5_000, 6_250, 500, 25_000]),
    ("claude-opus-4-8", [5_000, 6_250, 500, 25_000]),
    ("claude-opus-4-7", [5_000, 6_250, 500, 25_000]),
    ("claude-opus-4-6", [5_000, 6_250, 500, 25_000]),
    ("claude-opus-4-5", [5_000, 6_250, 500, 25_000]),
    ("claude-opus-4-5-20251101", [5_000, 6_250, 500, 25_000]),
    ("claude-sonnet-5-6", [2_000, 2_500, 100, 10_000]),
    ("claude-sonnet-5-5", [2_000, 2_500, 100, 10_000]),
    ("claude-sonnet-5", [2_000, 2_500, 200, 10_000]),
    ("claude-sonnet-4-6", [3_000, 3_750, 300, 15_000]),
    ("claude-haiku-5-5", [500, 625, 50, 2_500]),
    ("claude-haiku-4-5", [1_000, 1_250, 100, 5_000]),
    ("claude-haiku-4-5-20251001", [1_000, 1_250, 100, 5_000]),
    // It has no price of its own for writing: that costs what other input does.
    ("MiniMax-M4", [800, 800, 50, 3_100]),
    ("MiniMax-M3.1-Flash", [150, 150, 15, 600]),
];

#[test]
fn cp26_price_is_not_the_documented_one() {
    let mut ledger = Ledger::default();
    for (model, [input, write, read, output]) in DOCUMENTED {
        for (used, thousandths) in [
            (tokens(MILLION, 0, 0, 0), input),
            (tokens(0, MILLION, 0, 0), write),
            (tokens(0, 0, MILLION, 0), read),
            // With an input that makes the longer price of Haiku 5.5 count, and costs nothing else.
            (tokens(MILLION, 0, 0, MILLION), input + output),
        ] {
            let cost = cost(&mut ledger, model, used);
            assert_eq!(cost, thousandths * 1_000, "{model} {used:?}");
        }
    }
}

/// "Claude 4.6 and later models" cost 1.1 times as much for work that stays in the USA. The settings
/// of the user's account can say so, and then only the answer does.
#[test]
fn cp26_work_that_is_bound_to_one_country_has_the_usual_price() {
    let mut ledger = Ledger::default();
    let used = Tokens {
        everywhere: false,
        ..tokens(MILLION, 1_000, 3_000, 7_000)
    };
    for (model, [input, write, read, output]) in DOCUMENTED {
        let usual = input * 1_000 + write + 3 * read + 7 * output;
        let older = ["claude-opus-4-5", "claude-haiku-4-5", "MiniMax"];
        let expected = match older.iter().any(|older| model.starts_with(older)) {
            true => usual,
            false => bound(usual),
        };
        assert_eq!(cost(&mut ledger, model, used), expected, "{model}");
    }
    // On top of fast mode, and not for what a search costs.
    let mut ledger = choosing(None, &[OPUS], &[]);
    let searched = Tokens {
        input: 1_000,
        searches: 1,
        ..Tokens::default()
    };
    assert_eq!(cost(&mut ledger, OPUS, searched), 8_800 + 10_000);
}

#[test]
fn cp26_long_request_to_haiku_costs_as_much_as_a_short_one() {
    let mut ledger = Ledger::default();
    let model = "claude-haiku-5-5";
    // The cache counts for the length.
    let short = tokens(20_000, 30_000, 50_000, 1_000);
    assert_eq!(cost(&mut ledger, model, short), 2_000 + 3_750 + 500 + 500);
    let long = tokens(20_001, 30_000, 50_000, 1_000);
    let expected = 10_000 + 18_750 + 2_500 + 2_500;
    assert_eq!(cost(&mut ledger, model, long), expected + 1);
}

#[test]
fn cp26_part_of_a_millionth_is_not_counted() {
    let mut ledger = Ledger::default();
    assert_eq!(cost(&mut ledger, OPUS, tokens(0, 0, 1, 0)), 1);
    assert_eq!(cost(&mut ledger, OPUS, tokens(0, 0, 5, 0)), 1);
    assert_eq!(cost(&mut ledger, OPUS, tokens(0, 0, 6, 0)), 2);
    // Haiku 5.5 reads a token of the cache for 10 billionths of a dollar. Less than a tenth of a
    // millionth is rounded up too: 1 token is 0.00001 of it, and 101 tokens are 1.01.
    let haiku = "claude-haiku-5-5";
    assert_eq!(cost(&mut ledger, haiku, tokens(0, 0, 1, 0)), 1);
    assert_eq!(cost(&mut ledger, haiku, tokens(0, 0, 100, 0)), 1);
    assert_eq!(cost(&mut ledger, haiku, tokens(0, 0, 101, 0)), 2);
}

#[test]
fn cp26_fast_mode_costs_what_the_same_model_costs_without_it() {
    let used = tokens(1_000, 1_000, 1_000, 1_000);
    let mut ledger = choosing(None, &[OPUS], &[]);
    assert_eq!(
        cost(&mut ledger, OPUS, used),
        2 * (4_000 + 5_000 + 200 + 20_000)
    );
    assert_eq!(
        cost(&mut ledger, "claude-fable-5-2", used),
        8_000 + 10_000 + 200 + 40_000
    );
}

#[test]
fn cp26_name_that_is_not_a_model_has_a_price() {
    for name in [
        "",
        "claude",
        "claude-opus",
        "claude-opus-5-7",
        "claude-opus-5-5-",
        "claude-opus-5-5-2026",
        "claude-opus-5-5-2026010a",
        "claude-opus-5-5-202601011",
        "claude-opus-5-5-latest",
        "Claude-Opus-5-5",
        " claude-opus-5-5",
        "-20260101",
    ] {
        assert_eq!(known(name), None, "{name}");
    }
    let dated = "claude-opus-5-5-20260101";
    assert_eq!(known(dated), known(OPUS));
    assert!(same(dated, OPUS) && same("m", "m"));
    assert!(!same(OPUS, "claude-opus-5") && !same("m", "n"));
}

/// From the table of the documentation, without the pairs that refuse what pi sends.
#[test]
fn cp26_model_stands_in_for_another_one_that_the_api_does_not_allow() {
    let (opus, older) = ("claude-opus-5", "claude-opus-4-8");
    let pairs: [(&str, &[&str]); 9] = [
        ("claude-fable-5-2", &["claude-fable-5-1", opus, older]),
        ("claude-fable-5-1", &[opus, older]),
        ("claude-fable-5", &[opus, older]),
        (OPUS, &[opus, older]),
        (opus, &[older]),
        (older, &[]),
        ("claude-sonnet-5-5", &[]),
        ("claude-haiku-5-5", &[]),
        ("m", &[]),
    ];
    for (asked, instead) in pairs {
        assert_eq!(stand_ins(asked), instead, "{asked}");
    }
    let all: Vec<&str> = all_stand_ins().into_iter().collect();
    assert_eq!(all, ["claude-fable-5-1", older, opus]);
}
