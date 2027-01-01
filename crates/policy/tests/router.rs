//! CP-30 and CP-26 for OpenRouter, which serves no model itself: each request says which one company
//! may, at no more than the price of the table, and turns off what the account may have turned on.
//!
//! The forms are those of OpenRouter's documentation (`docs/evidence/m7-model-makers.md`). The rest
//! of what such a request may hold is that of the Chat kind, which `chat.rs` has. Each name says what
//! is broken when the test fails.
#![expect(clippy::expect_used, reason = "a test may panic")]

use std::time::Duration;

use piecrust_policy::cost::{End, Hold, Ledger, NotSent, Tokens};
use piecrust_policy::llm::{Refusal, Request, TARGET, Upstream, check};
use piecrust_policy::makers::{MAKERS, Maker, OPENAI, OPENROUTER, Way};
use piecrust_policy::usage::Meter;
use serde_json::{Value, json};

const HEADERS: &[(&str, &[u8])] = &[
    ("content-type", b"application/json"),
    ("anthropic-version", b"2023-06-01"),
];
const HY: &str = "tencent/hy4";

/// The id, the name, who may serve it, the most for a million tokens of input and of output as a
/// request says it, the price of input, of what is read from the cache and of output in thousandths
/// of a dollar, and the longest answer. From OpenRouter's lists of 2026-12-26, without a discount.
type Row = (
    &'static str,
    &'static str,
    &'static str,
    [&'static str; 2],
    [u64; 3],
    u64,
);

const DOCUMENTED: [Row; 8] = [
    (
        "amazon/ergo-1.0",
        "Amazon Ergo 1.0",
        "amazon-bedrock/global",
        ["1.000", "3.000"],
        [1_000, 30, 3_000],
        131_072,
    ),
    (
        "baidu/ernie-5.5-flash-preview",
        "Baidu ERNIE 5.5 Flash Preview",
        "baidu",
        ["0.280", "1.130"],
        [280, 28, 1_130],
        921_600,
    ),
    (
        "cohere/command-a-plus",
        "Cohere Command A+",
        "cohere/fp8",
        ["0.300", "1.500"],
        [300, 150, 1_500],
        64_000,
    ),
    (
        "inclusionai/ling-3.2-flash",
        "InclusionAI Ling 3.2 Flash (DeepInfra)",
        "deepinfra/fp4",
        ["0.300", "0.900"],
        [300, 60, 900],
        235_929,
    ),
    (
        "nvidia/nemotron-3.5-super-vl",
        "NVIDIA Nemotron 3.5 Super VL (CoreWeave)",
        "coreweave/nvfp4",
        ["0.150", "0.470"],
        [150, 20, 470],
        943_718,
    ),
    (
        "reflection/beam-1.0-501b-a23b",
        "Reflection Beam 1.0",
        "reflection",
        ["0.125", "0.400"],
        [125, 15, 400],
        131_072,
    ),
    (
        HY,
        "Tencent Hy4",
        "tencent/fp4",
        ["0.834", "2.501"],
        [834, 42, 2_501],
        65_536,
    ),
    (
        "thinkingmachines/inkling-2-small",
        "Thinking Machines Inkling 2 Small (Fireworks)",
        "fireworks",
        ["0.300", "1.000"],
        [300, 30, 1_000],
        943_718,
    ),
];

#[derive(Debug, PartialEq, Eq)]
enum Not {
    Checked(Refusal),
    Sent(NotSent),
}

fn send_to(
    maker: &Maker,
    target: &str,
    ledger: &mut Ledger,
    body: &str,
) -> Result<(Upstream, Hold), Not> {
    let request = Request {
        method: "POST",
        target,
        headers: HEADERS,
        body: body.as_bytes(),
    };
    let checked = check(maker, &request, ledger.rules()).map_err(Not::Checked)?;
    checked.admit(ledger).map_err(Not::Sent)
}

fn send(ledger: &mut Ledger, body: &Value) -> Result<(Upstream, Hold), Not> {
    send_to(&OPENROUTER, "/chat/completions", ledger, &body.to_string())
}

fn sent(body: &Value) -> Value {
    let (sent, _) = send(&mut Ledger::default(), body).expect("it is sent");
    serde_json::from_slice(&sent.body).expect("JSON")
}

fn refused(body: &Value) -> Option<Refusal> {
    // Without a limit, each that was checked is sent.
    let not = send(&mut Ledger::default(), body).err()?;
    match not {
        Not::Checked(refusal) => Some(refusal),
        Not::Sent(_) => None,
    }
}

fn small(model: &str) -> Value {
    json!({
        "model": model,
        "messages": [{"role": "user", "content": "hi"}],
        "max_completion_tokens": 1_000,
        "stream": true,
    })
}

/// A request in the form of the API of this maker, and where pi asks for it.
fn in_its_way(maker: &Maker, model: &str) -> (String, Value) {
    let hi = json!([{"role": "user", "content": "hi"}]);
    let body = match maker.way {
        Way::Messages { .. } => json!({"model": model, "max_tokens": 1, "messages":
            [{"role": "user", "content": [{"type": "text", "text": "hi"}]}]}),
        Way::Chat { .. } | Way::Mistral { .. } => {
            json!({"model": model, "messages": hi, maker.way.maximum(): 1, "stream": true})
        }
        Way::Responses => {
            json!({"model": model, "input": hi, "max_output_tokens": 1, "stream": true})
        }
        Way::Google => json!({
            "contents": [{"role": "user", "parts": [{"text": "hi"}]}],
            "generationConfig": {"maxOutputTokens": 1},
        }),
    };
    let target = match maker.way {
        Way::Messages { .. } => TARGET.to_owned(),
        Way::Google => format!("/models/{model}:streamGenerateContent?alt=sse"),
        Way::Chat { .. } | Way::Mistral { .. } | Way::Responses => maker.way.target().to_owned(),
    };
    (target, body)
}

#[test]
fn cp30_router_sends_the_conversation_to_another_company() {
    for (model, _, server, [prompt, completion], ..) in DOCUMENTED {
        let body = format!(
            r#"{{"model":"{model}","messages":[{{"role":"user","content":"hi"}}],"max_completion_tokens":1000,"stream":true,"reasoning":{{"effort":"high"}}"#
        );
        let (upstream, _) = send_to(
            &OPENROUTER,
            "/chat/completions",
            &mut Ledger::default(),
            &format!("{body}}}"),
        )
        .expect(model);
        assert_eq!(upstream.target, "/api/v1/chat/completions");
        let expected = format!(
            r#"{body},"stream_options":{{"include_usage":true}},"provider":{{"only":["{server}"],"allow_fallbacks":false,"data_collection":"deny","max_price":{{"prompt":"{prompt}","completion":"{completion}"}}}},"service_tier":"default","plugins":[{{"id":"web","enabled":false}},{{"id":"armor","enabled":false}},{{"id":"context-compression","enabled":false}}]}}"#
        );
        assert_eq!(String::from_utf8_lossy(&upstream.body), expected, "{model}");
    }

    // Who serves it, and as what, is not the request's to say.
    for field in [
        "provider",
        "models",
        "route",
        "preset",
        "service_tier",
        "session_id",
        "plugins",
        "transforms",
        "trace",
        "debug",
        "metadata",
        "user",
    ] {
        let mut body = small(HY);
        body[field] = json!({"only": ["other"]});
        let refusal = Refusal::Field(field.to_owned());
        assert_eq!(refused(&body), Some(refusal), "{field}");
    }
    // Nor is it what is behind the name of a model.
    let ends = [
        ":online",
        ":free",
        ":nitro",
        ":floor",
        ":batch",
        "@preset/x",
    ];
    let variants = DOCUMENTED
        .iter()
        .flat_map(|row| ends.map(|end| format!("{}{end}", row.0)));
    let unlisted = [
        "@preset/x",
        "openrouter/auto",
        "openrouter/fusion",
        "openai/gpt-6-luna",
        "tencent/hy3",
        "Tencent/Hy4",
        "hy4",
    ];
    for model in variants.chain(unlisted.map(str::to_owned)) {
        let refusal = refused(&small(&model));
        assert!(
            matches!(refusal, Some(Refusal::Model(_))),
            "{model}: {refusal:?}"
        );
    }

    // The others serve their models themselves.
    for maker in MAKERS.into_iter().filter(|maker| **maker != OPENROUTER) {
        for model in maker.models {
            let (target, body) = in_its_way(maker, model.id);
            let (upstream, _) =
                send_to(maker, &target, &mut Ledger::default(), &body.to_string()).expect(model.id);
            let body: Value = serde_json::from_slice(&upstream.body).expect("JSON");
            for field in ["provider", "plugins"] {
                assert_eq!(body.get(field), None, "{}", model.id);
            }
            // What else is written there is for the prices of the maker itself.
            let tier = (*maker == OPENAI).then(|| json!("default"));
            assert_eq!(body.get("service_tier"), tier.as_ref(), "{}", model.id);
        }
    }
}

#[test]
fn cp30_router_searches_because_the_account_does() {
    // What the account turns on for every request stays off, where a request can say so.
    let off = json!([
        {"id": "web", "enabled": false},
        {"id": "armor", "enabled": false},
        {"id": "context-compression", "enabled": false},
    ]);
    let tool = json!({"type": "function", "function": {"name": "read"}});
    for (model, ..) in DOCUMENTED {
        for stream in [true, false] {
            let mut body = small(model);
            body["stream"] = json!(stream);
            body["tools"] = json!([tool]);
            assert_eq!(sent(&body)["plugins"], off, "{model}");
        }
    }

    // Tools that OpenRouter runs itself.
    for kind in [
        "openrouter:web_search",
        "openrouter:web_fetch",
        "openrouter:fusion",
        "web_search",
    ] {
        let refusal = Some(Refusal::Type(kind.replace(':', "?")));
        let mut body = small(HY);
        body["tools"] = json!([{"type": kind}]);
        assert_eq!(refused(&body), refusal, "{kind}");
        let mut body = small(HY);
        body["messages"] = json!([{"role": "system", "tools": [{"type": kind}]}]);
        assert_eq!(refused(&body), refusal, "{kind} in a message");
    }

    // What the model has thought goes back as pi got it, with what OpenRouter leaves empty.
    let with = |detail: &Value| {
        let mut body = small(HY);
        body["messages"] =
            json!([{"role": "assistant", "content": "a", "reasoning_details": [detail]}]);
        body
    };
    for detail in [
        json!({"type": "reasoning.text", "text": "t", "signature": null, "id": null,
            "format": null, "index": 0}),
        json!({"type": "reasoning.text", "text": "t", "signature": "s", "id": "i",
            "format": "f", "index": 0}),
        json!({"type": "reasoning.summary", "summary": "s", "id": null, "format": null,
            "index": 0}),
        json!({"type": "reasoning.encrypted", "data": "ZA==", "id": null, "format": null,
            "index": 1}),
    ] {
        let body = with(&detail);
        assert_eq!(sent(&body)["messages"], body["messages"], "{detail}");
    }
    // What a tool of OpenRouter's own has done stands among the thoughts there.
    let done = json!({"type": "reasoning.server_tool_call", "index": 0});
    let refusal = Refusal::Type("reasoning.server_tool_call".to_owned());
    assert_eq!(refused(&with(&done)), Some(refusal));
}

/// pi asks some models for more than the one company that may serve them gives, and the router
/// leaves out who cannot give as much.
#[test]
fn cp30_router_finds_nobody_for_an_answer_of_that_length() {
    for (model, .., longest) in DOCUMENTED {
        for (asked, gets) in [
            (1_000, 1_000),
            (longest, longest),
            (longest + 1, longest),
            (1 << 40, longest),
        ] {
            let mut body = small(model);
            body["max_completion_tokens"] = json!(asked);
            let gets = json!(gets);
            assert_eq!(sent(&body)["max_completion_tokens"], gets, "{model}");
        }
    }
}

/// The most tokens of one image and of all that the model reads, from the same documentation. `None`
/// is what nobody says, and 0 a model that gets no image.
const READS: [(&str, Option<u64>, u64); 8] = [
    ("amazon/ergo-1.0", Some(0), 1 << 20),
    ("baidu/ernie-5.5-flash-preview", Some(0), 1 << 20),
    ("cohere/command-a-plus", None, 192_000),
    ("inclusionai/ling-3.2-flash", None, 262_144),
    ("nvidia/nemotron-3.5-super-vl", None, 1 << 20),
    ("reflection/beam-1.0-501b-a23b", Some(0), 1 << 20),
    ("tencent/hy4", None, 1 << 20),
    ("thinkingmachines/inkling-2-small", None, 1 << 20),
];

#[test]
fn cp26_routed_model_reads_more_than_the_table_says() {
    let models = OPENROUTER.models.iter();
    let sizes = models.map(|model| (model.id, model.image, model.window));
    assert_eq!(sizes.collect::<Vec<_>>(), READS);
}

#[test]
fn cp26_router_costs_more_than_the_table() {
    const MILLION: u64 = 1_000_000;
    let listed: Vec<&str> = DOCUMENTED.iter().map(|row| row.0).collect();
    let known: Vec<&str> = OPENROUTER.models.iter().map(|model| model.id).collect();
    assert_eq!(known, listed);
    let mut ledger = Ledger::default();
    for (model, name, server, [prompt, completion], [input, read, output], longest) in DOCUMENTED {
        assert_eq!(OPENROUTER.name_of(model).as_deref(), Some(name));
        let provider = &sent(&small(model))["provider"];
        assert_eq!(provider["only"], json!([server]), "{model}");
        let most = json!({"prompt": prompt, "completion": completion});
        assert_eq!(provider["max_price"], most, "{model}");
        // OpenRouter does not say of all that the number in the request bounds the thinking too.
        let (_, held) = send(&mut Ledger::default(), &small(model)).expect(model);
        let least = longest * output / 1_000;
        assert!(held.amount() >= least, "{model}: {}", held.amount());
        for (tokens, thousandths) in [
            ([MILLION, 0, 0], input),
            ([0, MILLION, 0], read),
            ([0, 0, MILLION], output),
        ] {
            let [write, read, output] = tokens;
            let tokens = Tokens {
                write,
                read,
                output,
                ..Tokens::default()
            };
            let before = ledger.spent();
            let (_, hold) = send(&mut ledger, &small(model)).expect("there is no limit");
            let end = End::Counted(vec![(model.to_owned(), tokens)]);
            ledger.settle(hold, end, Duration::from_secs(1));
            assert_eq!(ledger.spent() - before, thousandths * 1_000, "{model}");
        }
    }

    // OpenRouter says more in the usage, sends comment lines while the model works, and names the
    // model with the date of a snapshot.
    let dated = "amazon/ergo-1.0-20261201";
    let usage = json!({"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120,
        "prompt_tokens_details": {"cached_tokens": 30},
        "cost": 0.5, "cost_details": {"upstream_inference_cost": 0.5}, "is_byok": false});
    let piece = json!({"model": dated,
        "choices": [{"index": 0, "delta": {"content": "a"}, "finish_reason": "stop"}]});
    let last = json!({"model": dated, "choices": [], "usage": usage});
    let waits = ": OPENROUTER PROCESSING\n\n";
    let text = format!("{waits}data: {piece}\n\n{waits}data: {last}\n\ndata: [DONE]\n\n");
    let mut meter = Meter::of("amazon/ergo-1.0");
    meter.feed(text.as_bytes());
    let end = meter.end_of(true, Duration::from_secs(1), false);
    let tokens = Tokens {
        write: 70,
        read: 30,
        output: 20,
        ..Tokens::default()
    };
    assert_eq!(end, End::Counted(vec![(dated.to_owned(), tokens)]));
    let mut ledger = Ledger::default();
    let (_, hold) = send(&mut ledger, &small("amazon/ergo-1.0")).expect("there is no limit");
    ledger.settle(hold, end, Duration::from_secs(1));
    // 70 at $1.00, 30 at $0.03 and 20 at $3.00 for a million, rounded up.
    assert_eq!((ledger.spent(), ledger.kept().guessed), (131, 0));
}
