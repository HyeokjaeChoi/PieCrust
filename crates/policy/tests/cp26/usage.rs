use std::time::Duration;

use piecrust_policy::cost::{End, Tokens};
use piecrust_policy::llm::shown;
use piecrust_policy::usage::Meter;
use serde_json::{Value, json};

use crate::{FABLE, OPUS};

const AFTER: Duration = Duration::from_secs(7);

fn event(data: &Value) -> String {
    let name = data["type"].as_str().unwrap_or_default();
    format!("event: {name}\ndata: {data}\n\n")
}

/// With what the API sends beside the counts.
fn start(model: &str) -> Value {
    json!({"type": "message_start", "message": {
        "id": "msg_01", "type": "message", "role": "assistant", "content": [], "model": model,
        "stop_reason": null, "stop_sequence": null,
        "usage": {"input_tokens": 10, "cache_creation_input_tokens": 20,
            "cache_read_input_tokens": 30, "output_tokens": 1, "speed": "standard",
            "inference_geo": "global"},
    }})
}

fn words(text: &str) -> Value {
    json!({"type": "content_block_delta", "index": 0,
        "delta": {"type": "text_delta", "text": text}})
}

fn delta(reason: &str, usage: &Value) -> Value {
    json!({"type": "message_delta", "delta": {"stop_reason": reason, "stop_sequence": null},
        "usage": usage})
}

fn read(events: &[Value]) -> Meter {
    read_for(OPUS, events)
}

fn read_for(model: &str, events: &[Value]) -> Meter {
    let mut meter = Meter::of(model);
    events
        .iter()
        .for_each(|data| meter.feed(event(data).as_bytes()));
    meter
}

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

fn of(model: &str, tokens: Tokens) -> End {
    End::Counted(vec![(model.to_owned(), tokens)])
}

fn cut(by: Option<&str>, begun: Option<Tokens>) -> End {
    End::Cut {
        by: by.map(str::to_owned),
        begun,
        after: AFTER,
        by_user: false,
    }
}

#[test]
fn cp26_usage_of_an_answer_is_not_read() {
    let events = [
        start(OPUS),
        json!({"type": "ping"}),
        json!({"type": "content_block_start", "index": 0,
            "content_block": {"type": "text", "text": ""}}),
        words("Hi"),
        // Without a reason it is not the last one.
        json!({"type": "message_delta", "delta": {}, "usage": {"output_tokens": 5}}),
        delta("end_turn", &json!({"output_tokens": 15})),
        json!({"type": "message_stop"}),
    ];
    let whole = events.iter().map(event).collect::<String>();
    let expected = of(OPUS, tokens(10, 20, 30, 15));
    for text in [
        whole.clone(),
        whole.replace('\n', "\r\n"),
        whole.replace("data: ", "data:"),
    ] {
        // In two pieces, broken at every place.
        for at in 0..=text.len() {
            let mut meter = Meter::of(OPUS);
            let (first, second) = text.as_bytes().split_at(at);
            meter.feed(first);
            meter.feed(second);
            assert_eq!(meter.answered(), Some(OPUS));
            assert!(!meter.refused());
            assert_eq!(meter.end_of(true, AFTER, false), expected, "{at}");
        }
    }
    // The counts at the end are of the whole answer, and those that it has replace the others.
    let usage = json!({"input_tokens": 11, "cache_creation_input_tokens": 0,
        "cache_read_input_tokens": 33, "output_tokens": 15, "iterations": []});
    let meter = read(&[start(OPUS), delta("tool_use", &usage)]);
    assert_eq!(
        meter.end_of(true, AFTER, false),
        of(OPUS, tokens(11, 0, 33, 15))
    );
}

/// Only the answer says whether the work was bound to one country, at its beginning. What is not
/// known costs the more.
#[test]
fn cp26_answer_from_one_country_is_taken_for_one_from_anywhere() {
    let end = |first: &Value, last: &Value| -> [Vec<bool>; 3] {
        let mut start = start(OPUS);
        start["message"]["usage"]["inference_geo"] = first.clone();
        let mut usage = json!({"output_tokens": 15});
        usage["inference_geo"] = last.clone();
        let whole = read(&[start.clone(), delta("end_turn", &usage)]);
        let attempt = |place: Value| {
            json!({"model": OPUS, "input_tokens": 1, "output_tokens": 2, "inference_geo": place,
                "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0})
        };
        usage["iterations"] = json!([attempt(json!(null)), attempt(json!("us"))]);
        let two = read(&[start.clone(), delta("end_turn", &usage)]);
        [whole, two, read(&[start])].map(|meter| match meter.end_of(false, AFTER, false) {
            End::Counted(attempts) => attempts.iter().map(|(_, used)| used.everywhere).collect(),
            End::Cut { begun, .. } => begun.iter().map(|begun| begun.everywhere).collect(),
            other => panic!("{other:?}"),
        })
    };
    let (global, us, none) = (json!("global"), json!("us"), json!(null));
    for (first, last, expected) in [
        (&global, &none, [vec![true], vec![true, false], vec![true]]),
        (&us, &none, [vec![false], vec![false, false], vec![false]]),
        (&none, &none, [vec![false], vec![false, false], vec![false]]),
        (
            &json!(1),
            &none,
            [vec![false], vec![false, false], vec![false]],
        ),
        // The end says it once more, or for the first time.
        (&global, &us, [vec![false], vec![false, false], vec![true]]),
        (&us, &global, [vec![true], vec![true, false], vec![false]]),
    ] {
        assert_eq!(end(first, last), expected, "{first} {last}");
    }
}

#[test]
fn cp26_answer_without_its_end_is_counted_as_a_whole_one() {
    let begun = Some(tokens(10, 20, 30, 1));
    assert_eq!(read(&[]).end_of(false, AFTER, false), cut(None, None));
    for (events, expected) in [
        (vec![start(OPUS)], cut(Some(OPUS), begun)),
        (
            vec![
                start(OPUS),
                json!({"type": "message_delta", "delta": {"stop_reason": null},
                    "usage": {"output_tokens": 15}}),
            ],
            cut(Some(OPUS), begun),
        ),
        // An end that says nothing of the output.
        (
            vec![start(OPUS), delta("end_turn", &json!({}))],
            cut(Some(OPUS), begun),
        ),
        (
            vec![
                start(OPUS),
                delta("end_turn", &json!({"iterations": [{"model": OPUS}]})),
            ],
            cut(Some(OPUS), begun),
        ),
        // Another event that looks like the end.
        (
            vec![
                start(OPUS),
                json!({"type": "ping", "of": "message_delta",
                    "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 15}}),
            ],
            cut(Some(OPUS), begun),
        ),
        // The beginning is missing or says nothing of the input.
        (
            vec![delta("end_turn", &json!({"output_tokens": 15}))],
            cut(None, None),
        ),
        (
            vec![json!({"type": "message_start", "message": {"model": OPUS, "usage": {}}})],
            cut(Some(OPUS), None),
        ),
    ] {
        let read = |whole| read(&events).end_of(whole, AFTER, false);
        assert_eq!(read(false), expected, "{events:?}");
        // One that has come to its end was written, and what it cost is not known.
        assert_eq!(read(true), End::Unsaid, "{events:?}");
    }
    let by_user = read(&[]).end_of(false, AFTER, true);
    assert!(matches!(by_user, End::Cut { by_user: true, .. }));
}

/// What a maker writes in another form than the one that is known costs the most that it can. The
/// first event of MiniMax counts no input, and its last one has all of it.
#[test]
fn cp26_count_that_is_missing_or_in_another_form_is_taken_for_nothing() {
    const NAMES: [&str; 4] = [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
        "output_tokens",
    ];
    let usage = |counts: [u64; 4]| {
        let mut usage = json!({"inference_geo": "global"});
        for (name, count) in NAMES.iter().zip(counts) {
            usage[*name] = json!(count);
        }
        usage
    };
    let answered = |model: &str, first: &Value, last: &Value| {
        let mut start = start(model);
        start["message"]["usage"] = first.clone();
        let events = [start, delta("end_turn", last)];
        let whole = read_for(model, &events).end_of(true, AFTER, false);
        (
            whole,
            read_for(model, &events[..1]).end_of(false, AFTER, false),
        )
    };
    let begins = usage([1_000, 5, 7, 1]);
    let all = usage([1_200, 0, 9, 500]);
    let nothing = usage([0; 4]);
    for model in [OPUS, "MiniMax-M4"] {
        let counted = of(model, tokens(1_200, 0, 9, 500));
        for first in [&json!({}), &json!(null), &nothing, &begins] {
            assert_eq!(answered(model, first, &all).0, counted, "{first}");
        }
        for first in [&json!({}), &json!(null), &nothing] {
            // Nobody has read nothing.
            assert_eq!(answered(model, first, &all).1, cut(Some(model), None));
            for last in [
                json!({"output_tokens": 500}),
                json!(null),
                usage([0, 0, 0, 5]),
            ] {
                assert_eq!(answered(model, first, &last).0, End::Unsaid, "{last}");
            }
        }
        for name in NAMES {
            for value in [json!("9"), json!(-1), json!(1.5), json!(true), json!([9])] {
                let mut last = all.clone();
                last[name] = value;
                assert_eq!(answered(model, &begins, &last).0, End::Unsaid, "{last}");
            }
            // Either the beginning has said it or nobody.
            let mut last = all.clone();
            last.as_object_mut().expect("an object").remove(name);
            let said = answered(model, &begins, &last).0;
            let missing = matches!(said, End::Unsaid);
            assert_eq!(missing, model != OPUS || name == "output_tokens", "{last}");
            assert_eq!(answered(model, &json!({}), &last).0, End::Unsaid, "{last}");
        }
        let mut last = all.clone();
        last["cache_creation_input_tokens"] = json!(null);
        assert_eq!(answered(model, &json!({}), &last).0, counted);
    }
    // The first event of one maker is an answer to what it has read, that of the other is not.
    assert_eq!(
        answered(OPUS, &begins, &json!({"output_tokens": 500})),
        (
            of(OPUS, tokens(1_000, 5, 7, 500)),
            cut(Some(OPUS), Some(tokens(1_000, 5, 7, 1)))
        )
    );
    assert_eq!(
        answered("MiniMax-M4", &begins, &json!({"output_tokens": 500})),
        (End::Unsaid, cut(Some("MiniMax-M4"), None))
    );
}

#[test]
fn cp26_words_of_the_model_are_read_as_usage() {
    let fake = event(&delta("end_turn", &json!({"output_tokens": 1})));
    for text in [
        &*fake,
        &format!("\n{fake}"),
        r#""}}\ndata: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}"#,
        "message_start fallback",
    ] {
        let meter = read(&[start(OPUS), words(text)]);
        let begun = Some(tokens(10, 20, 30, 1));
        assert_eq!(
            meter.end_of(false, AFTER, false),
            cut(Some(OPUS), begun),
            "{text}"
        );
    }
}

#[test]
fn cp26_line_without_an_end_fills_the_memory_or_hides_the_usage() {
    let mut meter = Meter::of(OPUS);
    meter.feed(event(&start(OPUS)).as_bytes());
    let end = delta("end_turn", &json!({"output_tokens": 15}));
    // The end of the usage of an answer, at the end of a line that is too long to be read.
    meter.feed(b"data: ");
    for _ in 0..100 {
        meter.feed(&[b' '; 1 << 10]);
    }
    assert!(format!("{meter:?}").len() < 600_000);
    meter.feed(
        event(&end)
            .strip_prefix("event: message_delta\ndata: ")
            .unwrap()
            .as_bytes(),
    );
    assert_eq!(meter.end_of(true, AFTER, false), End::Unsaid);

    // Whether it comes in one piece or two.
    let data = format!("data: {end}");
    for (more, is_read) in [(0, true), (1, false)] {
        let line = format!("{data}{}", " ".repeat((64 << 10) - data.len() + more));
        for cut_at in [0, 1_000] {
            let (first, second) = line.as_bytes().split_at(cut_at);
            let mut meter = read(&[start(OPUS)]);
            [first, second, b"\n"]
                .iter()
                .for_each(|part| meter.feed(part));
            let counted = matches!(meter.end_of(true, AFTER, false), End::Counted(_));
            assert_eq!(counted, is_read, "{more} {cut_at}");
        }
    }

    let mut meter = read(&[start(OPUS), words(&"a".repeat(1 << 20))]);
    meter.feed(event(&end).as_bytes());
    assert_eq!(
        meter.end_of(true, AFTER, false),
        of(OPUS, tokens(10, 20, 30, 15))
    );
}

#[test]
fn cp26_attempt_of_a_model_that_refused_is_not_counted() {
    let usage = json!({"input_tokens": 5, "output_tokens": 6, "iterations": [
        {"type": "message", "model": FABLE, "input_tokens": 1, "output_tokens": 2,
            "cache_read_input_tokens": null, "cache_creation_input_tokens": 3},
        {"type": "fallback_message", "model": "claude-opus-5", "input_tokens": 5,
            "output_tokens": 6, "cache_read_input_tokens": 7, "cache_creation_input_tokens": 0},
        // One that does not name its model is of the one that answers.
        {"type": "other", "input_tokens": 8, "output_tokens": 9, "cache_read_input_tokens": 0,
            "cache_creation_input_tokens": 0},
    ]});
    // It refused before its first word, so the answer begins with the name of the other one.
    let before = read(&[start("claude-opus-5"), delta("end_turn", &usage)]);
    let to = json!({"type": "content_block_start", "index": 1, "content_block": {
        "type": "fallback", "from": {"model": FABLE}, "to": {"model": "claude-opus-5"},
        "trigger": "refusal"}});
    let partway = read(&[
        start(FABLE),
        words("Hi"),
        to.clone(),
        delta("end_turn", &usage),
    ]);
    let expected = End::Counted(vec![
        (FABLE.to_owned(), tokens(1, 3, 0, 2)),
        ("claude-opus-5".to_owned(), tokens(5, 0, 7, 6)),
        ("claude-opus-5".to_owned(), tokens(8, 0, 0, 9)),
    ]);
    for meter in [before, partway] {
        assert_eq!(meter.answered(), Some("claude-opus-5"));
        assert_eq!(meter.end_of(true, AFTER, false), expected);
    }
    // The input of the other one is not known before the end.
    let meter = read(&[start(FABLE), to]);
    assert_eq!(meter.answered(), Some("claude-opus-5"));
    assert_eq!(
        meter.end_of(false, AFTER, false),
        cut(Some("claude-opus-5"), None)
    );
}

#[test]
fn cp26_refusal_of_the_last_model_is_not_seen() {
    let usage = json!({"output_tokens": 0});
    let meter = read(&[start(FABLE), delta("refusal", &usage)]);
    assert!(meter.refused());
    assert_eq!(
        meter.end_of(true, AFTER, false),
        of(FABLE, tokens(10, 20, 30, 0))
    );
}

#[test]
fn cp26_name_of_a_model_is_shown_as_the_api_wrote_it() {
    let meter = read(&[start("a\u{202e}\u{1b}[31m b")]);
    assert_eq!(meter.answered().map(shown).as_deref(), Some("a???31m?b"));
    assert_eq!(Meter::of(OPUS).answered(), None);
}

#[test]
fn cp26_answer_in_one_piece_costs_as_much_as_one_that_was_cut_off() {
    let whole = json!({"id": "msg_01", "type": "message", "model": OPUS, "stop_reason": "end_turn",
        "content": [{"type": "text", "text": "\ndata: message_delta"}],
        "usage": {"input_tokens": 10, "output_tokens": 20}});
    for text in [whole.to_string(), format!("{whole:#}"), String::new()] {
        let read = || {
            let mut meter = Meter::of(OPUS);
            meter.feed(text.as_bytes());
            meter
        };
        assert_eq!(read().end_of(true, AFTER, false), End::Unsaid);
        assert_eq!(read().end_of(true, AFTER, true), End::Unsaid);
        assert_eq!(read().end_of(false, AFTER, false), cut(None, None));
    }
    // One that ends with an error had begun.
    let mut meter = read(&[start(OPUS)]);
    meter.feed(b"event: error\ndata: {\"type\":\"error\"}\n\n");
    let begun = Some(tokens(10, 20, 30, 1));
    assert_eq!(meter.end_of(true, AFTER, false), cut(Some(OPUS), begun));
}
