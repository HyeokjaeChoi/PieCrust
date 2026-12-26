//! CP-30 and CP-26 for the makers with an API of the Chat kind: nothing in a request lets the maker
//! reach out for its caller, and what the request costs is bounded and counted.
//!
//! The forms of the usage are those of the makers' documentation (`docs/evidence/m7-model-makers.md`).
//! `testkit` has pi itself send its requests through the same check. Each name says what is broken
//! when the test fails.
#![expect(clippy::expect_used, reason = "a test may panic")]

use std::time::Duration;

use piecrust_policy::cost::{End, Hold, Kept, Ledger, Model, NotSent, Tokens, known};
use piecrust_policy::llm::{Refusal, Request, Upstream, check};
use piecrust_policy::makers::{MAKERS, Maker, Way, of};
use piecrust_policy::usage::Meter;
use serde_json::{Value, json};

const HEADERS: &[(&str, &[u8])] = &[("content-type", b"application/json")];
const PICTURE: &str = "data:image/png;base64,iVBORw0KGgo+/A==";
const KIMI: &str = "kimi-k3";
const MISTRAL: &str = "mistral-large-4";

#[derive(Debug, PartialEq, Eq)]
enum Not {
    Checked(Refusal),
    Sent(NotSent),
}

fn maker(model: &str) -> &'static Maker {
    of(model).expect("the model is in the table")
}

fn send(ledger: &mut Ledger, body: &Value) -> Result<(Upstream, Hold), Not> {
    let maker = maker(body["model"].as_str().unwrap_or_default());
    let body = body.to_string();
    let request = Request {
        method: "POST",
        target: maker.way.target(),
        headers: HEADERS,
        body: body.as_bytes(),
    };
    let checked = check(maker, &request, ledger.rules()).map_err(Not::Checked)?;
    checked.admit(ledger).map_err(Not::Sent)
}

fn refused(body: &Value) -> Option<Refusal> {
    // Without a limit, each that was checked is sent.
    let not = send(&mut Ledger::default(), body).err()?;
    match not {
        Not::Checked(refusal) => Some(refusal),
        Not::Sent(_) => None,
    }
}

fn limited(limit: u64) -> Ledger {
    Ledger::new(Kept {
        limit: Some(limit),
        ..Kept::default()
    })
}

fn tool(name: &str) -> Value {
    json!({"type": "function", "function": {
        "name": name, "description": "d", "parameters": {"type": "object"}, "strict": false,
    }})
}

/// Every form that pi 1.10.0 gives a request, for a maker of this kind and for Mistral.
fn everything(model: &str) -> Value {
    let mistral = matches!(maker(model).way, Way::Mistral { .. });
    let picture = match mistral {
        true => json!(PICTURE),
        false => json!({"url": PICTURE}),
    };
    let call = json!({"id": "c1", "type": "function", "index": 0,
        "function": {"name": "read", "arguments": "{\"path\":\"a\"}"}});
    let messages = json!([
        {"role": "system", "content": "s"},
        {"role": "user", "content": "https://example.com/?q=mcp_servers"},
        {"role": "assistant", "content": null, "reasoning_content": "t", "tool_calls": [call]},
        {"role": "tool", "content": "r", "tool_call_id": "c1", "name": "read"},
        {"role": "system", "tools": [tool("late")]},
        {"role": "assistant", "prefix": false, "content": [
            {"type": "thinking", "thinking": [{"type": "text", "text": "t"}]},
            {"type": "text", "text": "a"},
        ]},
        {"role": "assistant", "content": "a", "reasoning": "sealed"},
        {"role": "user", "content": [
            {"type": "text", "text": "What is this?"},
            {"type": "image_url", "image_url": picture},
        ]},
    ]);
    json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "store": false,
        maker(model).way.maximum(): 32_000,
        "tools": [tool("read"), tool("mcp__a-b_C9")],
        "tool_stream": true,
        "thinking": {"type": "enabled", "clear_thinking": false},
        "reasoning_effort": "high",
        "enable_thinking": true,
        "prompt_cache_key": "k",
    })
}

fn small(model: &str) -> Value {
    json!({
        "model": model,
        "messages": [{"role": "user", "content": "hi"}],
        maker(model).way.maximum(): 1_000,
        "stream": true,
    })
}

/// The models of the table whose maker has an API of this kind.
fn chatting() -> impl Iterator<Item = &'static Model> {
    let chats = |maker: &&Maker| matches!(maker.way, Way::Chat { .. } | Way::Mistral { .. });
    MAKERS
        .into_iter()
        .filter(chats)
        .flat_map(|maker| maker.models)
}

#[test]
fn cp30_chat_request_that_pi_sends_is_refused() {
    let mut makers = 0;
    // What leaves for a router says more. `router.rs` has that.
    for model in chatting().filter(|model| model.server.is_none()) {
        let mut body = everything(model.id);
        if model.image == Some(0) {
            body["messages"].as_array_mut().expect("a list").pop();
        }
        let expected = body.to_string();
        // pi asks for it itself, and it is not taken from there.
        body["stream_options"] = json!({"include_usage": false});
        let (sent, _) = send(&mut Ledger::default(), &body).expect(model.id);
        let sent = String::from_utf8(sent.body).expect("text");
        let usage = r#","stream_options":{"include_usage":true}}"#;
        let expected = match matches!(maker(model.id).way, Way::Mistral { .. }) {
            true => expected,
            false => expected.trim_end_matches('}').to_owned() + usage,
        };
        assert_eq!(sent, expected, "{}", model.id);
        makers += 1;
    }
    assert!(makers > 10, "{makers}");
    // An answer in one piece says what it costs by itself, and the API would refuse the wish.
    let mut whole = small(KIMI);
    whole["stream"] = json!(false);
    let (sent, _) = send(&mut Ledger::default(), &whole).expect("it is sent");
    assert_eq!(sent.body, whole.to_string().into_bytes());
    let off = json!({"type": "disabled"});
    let mut body = small("deepseek-flash");
    body["thinking"] = off;
    assert_eq!(refused(&body), None);
}

#[test]
fn cp30_chat_request_lets_the_maker_reach_out() {
    let kimi = everything(KIMI);
    let mistral = everything(MISTRAL);
    assert_eq!((refused(&kimi), refused(&mistral)), (None, None));
    let changed = |body: &Value, at: &str, value: &Value| {
        let mut body = body.clone();
        match body.pointer_mut(at) {
            Some(place) => *place = value.clone(),
            None => {
                let (place, name) = at.rsplit_once('/').expect("a path");
                body.pointer_mut(place).expect("a place")[name] = value.clone();
            }
        }
        refused(&body)
    };

    // Tools that the maker runs itself, wherever a tool can be written.
    for kind in [
        "web_search",
        "web_search_premium",
        "retrieval",
        "builtin_function",
        "code_interpreter",
        "document_library",
        "connector",
        "image_generation",
        "mcp",
        "custom",
        "Function",
        "",
    ] {
        for at in ["/tools/1/type", "/messages/4/tools/0/type"] {
            let refusal = changed(&kimi, at, &json!(kind));
            assert_eq!(refusal, Some(Refusal::Type(kind.to_owned())), "{at}");
        }
        let at = "/messages/2/tool_calls/0/type";
        assert!(changed(&kimi, at, &json!(kind)).is_some(), "{kind}");
    }
    for name in ["$web_search", "web search", "a.b", "검색"] {
        for at in [
            "/tools/0/function/name",
            "/messages/4/tools/0/function/name",
        ] {
            let refusal = changed(&kimi, at, &json!(name));
            assert_eq!(refusal, Some(Refusal::Type("name".to_owned())), "{name}");
        }
    }
    let bare = json!({"function": {"name": "read"}});
    let kind = |name: &str| Some(Refusal::Kind(name.to_owned()));
    assert_eq!(changed(&kimi, "/tools/0", &bare), kind("type"));
    for field in ["web_search", "retrieval", "server_url", "cache_control"] {
        let refusal = changed(&kimi, &format!("/tools/0/{field}"), &json!({}));
        assert_eq!(refusal, Some(Refusal::Field(field.to_owned())));
    }

    // An image that the maker would have to fetch.
    let url = "/messages/7/content/1/image_url";
    for address in [
        "https://example.com/a.png",
        "http://127.0.0.1/a.png",
        "//example.com/a.png",
        "file:///etc/passwd",
        "ms://file",
        "file-abc123",
        "",
        "data:text/html;base64,AAAA",
        "data:image/svg+xml;base64,AAAA",
        "data:image/png;charset=utf-8;base64,AAAA",
        "data:image/png,AAAA",
        " data:image/png;base64,AAAA",
        "DATA:image/png;base64,AAAA",
        "data:image/png;base64,AAAA https://example.com",
        "data:image/png;base64,https://example.com",
    ] {
        let refusal = changed(&kimi, &format!("{url}/url"), &json!(address));
        assert_eq!(refusal, Some(Refusal::Type("url".to_owned())), "{address}");
        assert!(
            changed(&mistral, url, &json!(address)).is_some(),
            "{address}"
        );
    }
    for kind in ["png", "jpeg", "gif", "webp"] {
        let picture = json!(format!("data:image/{kind};base64,AAAA"));
        assert_eq!(changed(&mistral, url, &picture), None, "{kind}");
    }
    let detail = changed(&kimi, &format!("{url}/file_id"), &json!("f"));
    assert_eq!(detail, Some(Refusal::Field("file_id".to_owned())));
    for part in [
        "file",
        "video_url",
        "document_url",
        "input_audio",
        "image_file",
    ] {
        let refusal = changed(
            &kimi,
            "/messages/7/content/1",
            &json!({"type": part, part: "a"}),
        );
        assert_eq!(refusal, Some(Refusal::Type(part.to_owned())));
    }

    // Fields that turn something on, or name what somebody has stored.
    for field in [
        "enable_search",
        "search_options",
        "web_search_options",
        "enable_code_interpreter",
        "plugins",
        "models",
        "provider",
        "preset",
        "functions",
        "metadata",
        "previous_response_id",
        "conversation",
        "webhook",
        "n",
        "user",
    ] {
        let refusal = changed(&kimi, &format!("/{field}"), &json!(true));
        assert_eq!(refusal, Some(Refusal::Field(field.to_owned())));
    }
    assert_eq!(changed(&kimi, "/store", &json!(true)), kind("store"));
    assert_eq!(changed(&kimi, "/store", &json!(null)), kind("store"));
    let role = changed(&kimi, "/messages/0/role", &json!("developer"));
    assert_eq!(role, Some(Refusal::Type("developer".to_owned())));
    assert!(changed(&kimi, "/messages/2/content", &json!(1)).is_some());
    let thinking = changed(&kimi, "/thinking/budget_tokens", &json!(1));
    assert_eq!(thinking, Some(Refusal::Field("budget_tokens".to_owned())));
}

/// Each maker reads one of the two fields. In the other one a number may bound nothing.
#[test]
fn cp26_chat_request_without_a_maximum_is_sent() {
    for model in chatting() {
        let field = maker(model.id).way.maximum();
        let other = match field {
            "max_tokens" => "max_completion_tokens",
            _ => "max_tokens",
        };
        let refusal = Some(Refusal::Maximum(field));
        let mut body = small(model.id);
        body[other] = json!(1_000);
        assert_eq!(refused(&body), refusal, "{}", model.id);
        body.as_object_mut().expect("an object").remove(field);
        assert_eq!(refused(&body), refusal, "{}", model.id);
        body.as_object_mut().expect("an object").remove(other);
        assert_eq!(refused(&body), refusal, "{}", model.id);
        body[field] = json!(0);
        assert_eq!(refused(&body), refusal, "{}", model.id);
        for number in [json!(-1), json!(1.5)] {
            body[field] = number;
            assert_eq!(refused(&body), Some(Refusal::Kind(field.to_owned())));
        }
        body[field] = json!(1);
        assert_eq!(refused(&body), None);
    }
    let said = Refusal::Maximum("max_tokens").to_string();
    assert!(said.contains("'max_tokens'"), "{said}");
}

/// DeepSeek, Z.ai, Mistral and StepFun do not say outright that the number bounds what the model
/// thinks.
#[test]
fn cp26_thinking_outside_the_maximum_passes_the_limit() {
    // Dollars for a million tokens of the answer, in thousandths.
    for (model, longest, output) in [
        ("deepseek-flash", 393_216, 1_200),
        ("deepseek-v4-pro", 393_216, 3_960),
        ("glm-5.4", 131_072, 4_400),
        ("glm-5.3-flash", 131_072, 500),
        (MISTRAL, 262_144, 2_100),
        ("step-5", 65_536, 2_700),
        ("step-3.7-flash", 262_144, 1_150),
    ] {
        let answer = u64::div_ceil(longest * output, 1_000);
        let body = small(model);
        let (_, held) = send(&mut Ledger::default(), &body).expect("there is no limit");
        let least = known(model).and_then(Model::least).expect("it says so");
        assert_eq!(least, answer, "{model}");
        assert!(held.amount() > least, "{model}");
        assert!(held.amount() < answer + answer / 5, "{model}");
        // It is all or nothing, because a lower number in the request would save nothing.
        let sent = send(&mut limited(held.amount()), &body).expect(model);
        let sent: Value = serde_json::from_slice(&sent.0.body).expect("JSON");
        assert_eq!(sent["max_tokens"], json!(1_000), "{model}");
        let needs = held.amount();
        let left = needs - 1;
        let why = send(&mut limited(left), &body).err();
        let why = why.expect("it was sent");
        assert_eq!(why, Not::Sent(NotSent::Limit { needs, left }), "{model}");
        // Who asks for more than the longest answer gets no more, but nobody here relies on that.
        let mut more = body.clone();
        more["max_tokens"] = json!(longest + 100_000);
        let (_, more) = send(&mut Ledger::default(), &more).expect("there is no limit");
        assert!(more.amount() > held.amount(), "{model}");
    }
    // For the others the number is lowered, as it is for Claude.
    for model in chatting().filter(|model| model.longest == 0) {
        assert_eq!(model.least(), None);
        let mut body = small(model.id);
        let field = maker(model.id).way.maximum();
        body[field] = json!(100_000);
        let (_, held) = send(&mut Ledger::default(), &body).expect("there is no limit");
        let sent = send(&mut limited(held.amount() / 2), &body).expect(model.id);
        let sent: Value = serde_json::from_slice(&sent.0.body).expect("JSON");
        let number = sent[field].as_u64().expect("a number");
        assert!((1_000..50_000).contains(&number), "{}: {number}", model.id);
    }
}

/// Dollars for a million tokens, in thousandths: input, read from the cache, output. From the
/// documentation of 2026-12-26. Xiaomi's prices for reading are parts of a thousandth, rounded up.
const DOCUMENTED: [(&str, &str, [u64; 3]); 17] = [
    ("deepseek-flash", "DeepSeek Flash", [300, 6, 1_200]),
    ("deepseek-v4-pro", "DeepSeek V4 Pro", [1_320, 44, 3_960]),
    ("kimi-k3.1-pro", "Kimi K3.1 Pro", [2_000, 200, 10_000]),
    ("kimi-k3", "Kimi K3", [3_000, 300, 15_000]),
    ("glm-5.4", "GLM-5.4", [1_400, 260, 4_400]),
    ("glm-5.3-flash", "GLM-5.3 Flash", [150, 30, 500]),
    ("qwen4-max", "Qwen4 Max", [1_500, 1_500, 4_500]),
    ("qwen3.8-flash", "Qwen3.8 Flash", [150, 150, 470]),
    ("mistral-large-4", "Mistral Large 4", [700, 70, 2_100]),
    ("mimo-v2.6-pro", "MiMo V2.6 Pro", [435, 4, 870]),
    ("mimo-v2.6-flash", "MiMo V2.6 Flash", [140, 3, 280]),
    ("step-5", "Step 5", [1_000, 100, 2_700]),
    ("step-3.7-flash", "Step 3.7 Flash", [200, 40, 1_150]),
    ("solar-pro-4", "Solar Pro 4", [300, 60, 1_200]),
    (
        "solar-pro-4-260806",
        "Solar Pro 4 (260806)",
        [300, 60, 1_200],
    ),
    ("subq-savant-1.5", "SubQ Savant 1.5", [100, 10, 500]),
    ("subq-savant-1.4", "SubQ Savant 1.4", [100, 10, 500]),
];

/// The most tokens of one image and of all that the model reads, from the same documentation. `None`
/// is what nobody says, and 0 a model that gets no image.
const READS: [(&str, Option<u64>, u64); 16] = [
    ("deepseek-flash", Some(1_200), 1 << 20),
    ("deepseek-v4-pro", Some(0), 1 << 20),
    ("kimi-k3.1-pro", None, 1 << 20),
    ("kimi-k3", None, 1 << 20),
    ("glm-5.4", None, 1 << 20),
    ("glm-5.3-flash", None, 1 << 20),
    ("qwen4-max", None, 1 << 20),
    ("qwen3.8-flash", Some(17_000), 1 << 20),
    ("mistral-large-4", None, 1 << 20),
    ("mimo-v2.6-pro", None, 1 << 20),
    ("mimo-v2.6-flash", None, 1 << 20),
    ("step-5", None, 1 << 20),
    ("step-3.7-flash", None, 262_144),
    ("solar-pro-4", Some(0), 1 << 19),
    ("subq-savant-1.5", Some(0), 1 << 22),
    ("subq-savant-1.4", Some(0), 1 << 22),
];

#[test]
fn cp26_chat_model_reads_more_than_the_table_says() {
    let models = chatting().filter(|model| model.server.is_none());
    let sizes = models.map(|model| (model.id, model.image, model.window));
    assert_eq!(sizes.collect::<Vec<_>>(), READS);
}

#[test]
fn cp26_price_of_a_chat_maker_is_not_the_documented_one() {
    const MILLION: u64 = 1_000_000;
    let named: Vec<&str> = DOCUMENTED.iter().map(|(model, ..)| *model).collect();
    for model in chatting().filter(|model| model.server.is_none()) {
        assert!(named.contains(&model.id), "{}", model.id);
    }
    let mut ledger = Ledger::default();
    for (model, name, [input, read, output]) in DOCUMENTED {
        assert_eq!(maker(model).name_of(model).as_deref(), Some(name));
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
}

#[test]
fn cp26_picture_costs_more_than_was_held_for_it() {
    let with = |model: &str, pictures: usize| {
        let mut body = small(model);
        let picture = json!({"type": "image_url", "image_url": {"url": PICTURE}});
        body["messages"][0]["content"] = json!(vec![picture; pictures]);
        send(&mut Ledger::default(), &body).map(|(_, hold)| hold.amount())
    };
    let window = 1 << 20;
    // What one picture can cost, and whether two can cost twice as much.
    for (model, tokens, input) in [
        ("deepseek-flash", 1_024, 300),
        ("qwen3.8-flash", 16_384, 150),
        ("mimo-v2.6-pro", window, 435),
        (KIMI, window, 3_000),
        ("qwen4-max", window, 1_500),
        ("glm-5.4", window, 1_400),
        ("step-5", window, 1_000),
    ] {
        let without = with(model, 0).expect(model);
        let one = with(model, 1).expect(model);
        let two = with(model, 2).expect(model);
        // The text around it is counted too, a byte as a token, and the window is never passed.
        let most = tokens * input / 1_000;
        assert!(one >= without.max(most), "{model}: {one}");
        assert!(one <= without + most * 5 / 4 + 1_000, "{model}: {one}");
        match tokens == window {
            true => assert_eq!(two, one, "{model}"),
            false => assert!(two >= one + most, "{model}"),
        }
    }
    // Under a limit only those go whose maker says how much one can cost.
    for (model, bounded) in [
        ("deepseek-flash", true),
        ("qwen3.8-flash", true),
        ("mimo-v2.6-pro", false),
        (KIMI, false),
        ("step-5", false),
    ] {
        let mut ledger = Ledger::default();
        ledger.set_limit(Some(1_000_000_000));
        let mut body = small(model);
        body["messages"][0]["content"] =
            json!([{"type": "image_url", "image_url": {"url": PICTURE}}]);
        let sent = send(&mut ledger, &body).map(|_| ());
        let expected = match bounded {
            true => Ok(()),
            false => Err(Not::Sent(NotSent::Image)),
        };
        assert_eq!(sent, expected, "{model}");
    }
    // It would cost twice as much as text there, or the model cannot see.
    for model in [
        "subq-savant-1.5",
        "subq-savant-1.4",
        "deepseek-v4-pro",
        "solar-pro-4",
    ] {
        assert!(with(model, 0).is_ok());
        let refusal = Refusal::Type("image".to_owned());
        assert_eq!(
            with(model, 1),
            Err(Not::Checked(refusal.clone())),
            "{model}"
        );
        // Also where it is not the first message that has it.
        let mut body = small(model);
        let picture = json!([{"type": "image_url", "image_url": {"url": PICTURE}}]);
        let messages = body["messages"].as_array_mut().unwrap();
        messages.push(json!({"role": "assistant", "content": "ok"}));
        messages.push(json!({"role": "user", "content": picture}));
        let later = send(&mut Ledger::default(), &body).map(|_| ());
        assert_eq!(later, Err(Not::Checked(refusal)), "{model}");
    }
}

/// The API has counted what a request begins with. That is known again only while the settings are
/// the same that go into the count.
#[test]
fn cp26_count_of_another_effort_is_taken_for_this_one() {
    let mut body = small(KIMI);
    body["messages"][0]["content"] = json!("a".repeat(10_000));
    let held = |first: &Value, second: &Value| {
        let mut ledger = Ledger::default();
        let (_, hold) = send(&mut ledger, first).expect("there is no limit");
        let tokens = Tokens {
            write: 100,
            output: 1,
            ..Tokens::default()
        };
        let end = End::Counted(vec![(KIMI.to_owned(), tokens)]);
        ledger.settle(hold, end, Duration::from_secs(1));
        let (_, hold) = send(&mut ledger, second).expect("there is no limit");
        hold.amount()
    };
    let known = held(&body, &body);
    for (field, value) in [
        ("reasoning_effort", json!("max")),
        ("enable_thinking", json!(true)),
        ("thinking", json!({"type": "enabled"})),
        ("reasoning", json!({"effort": "max"})),
        ("tools", json!([tool("read")])),
    ] {
        let mut other = body.clone();
        other[field] = value;
        assert!(held(&body, &other) > known * 2 / 3 + 20_000, "{field}");
    }
}

const AFTER: Duration = Duration::from_secs(7);

fn piece(end: &Value, usage: &Value) -> Value {
    json!({"id": "1", "model": KIMI, "usage": usage,
        "choices": [{"index": 0, "delta": {"content": "\"usage\""}, "finish_reason": end}]})
}

fn stream(pieces: &[Value]) -> String {
    let pieces = pieces.iter().map(|piece| format!("data: {piece}\n\n"));
    pieces.collect::<String>() + "data: [DONE]\n\n"
}

fn read(text: &str) -> End {
    read_to(text, true)
}

/// `whole` if the answer came to its end.
fn read_to(text: &str, whole: bool) -> End {
    let mut meter = Meter::of(KIMI);
    meter.feed(text.as_bytes());
    meter.end_of(whole, AFTER, false)
}

fn counted(write: u64, read: u64, output: u64) -> End {
    let tokens = Tokens {
        write,
        read,
        output,
        ..Tokens::default()
    };
    End::Counted(vec![(KIMI.to_owned(), tokens)])
}

#[test]
fn cp26_usage_of_chat_is_read_wrong() {
    // As OpenAI, Moonshot, Alibaba, Upstage and Subquadratic write it: after the last piece.
    let details = json!({"cached_tokens": 30, "cache_write_tokens": 50});
    let usage = json!({"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120,
        "prompt_tokens_details": details,
        "completion_tokens_details": {"reasoning_tokens": 15}});
    let last = json!({"model": KIMI, "choices": [], "usage": usage});
    let pieces = [
        piece(&json!(null), &json!(null)),
        piece(&json!("stop"), &json!(null)),
        last,
    ];
    let text = stream(&pieces);
    for at in 0..=text.len() {
        let mut meter = Meter::of(KIMI);
        let (first, second) = text.as_bytes().split_at(at);
        meter.feed(first);
        meter.feed(second);
        assert_eq!(meter.answered(), Some(KIMI));
        assert!(!meter.refused());
        assert_eq!(
            meter.end_of(true, AFTER, false),
            counted(70, 30, 20),
            "{at}"
        );
    }

    let at_the_end = |usage: Value| {
        let pieces = [
            piece(&json!(null), &json!(null)),
            piece(&json!("stop"), &usage),
        ];
        read(&stream(&pieces))
    };
    // DeepSeek, StepFun, and nothing about the cache.
    for (name, more) in [
        ("prompt_cache_hit_tokens", json!(30)),
        ("cached_tokens", json!(30)),
        ("prompt_tokens_details", json!({"cached_tokens": 30})),
    ] {
        let mut usage = json!({"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120});
        assert_eq!(at_the_end(usage.clone()), counted(100, 0, 20));
        usage[name] = more;
        assert_eq!(at_the_end(usage), counted(70, 30, 20), "{name}");
    }
    // Thinking that is counted beside the answer is still in the total.
    let usage = json!({"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 500});
    assert_eq!(at_the_end(usage), counted(100, 0, 400));

    // Only Anthropic is trusted before the end of an answer; none of the untried makers is.
    for maker in MAKERS {
        assert_eq!(maker.way.begins(), maker.id == "anthropic", "{}", maker.id);
    }
    // StepFun says it with every piece, and an empty reason means that it goes on.
    let so_far = |tokens: u64| json!({"prompt_tokens": 100, "completion_tokens": tokens, "total_tokens": 100 + tokens});
    let begun = [piece(&json!(""), &so_far(1)), piece(&json!(""), &so_far(7))];
    assert_eq!(read(&stream(&begun)), End::Unsaid);
    let end = read_to(&stream(&begun), false);
    let End::Cut {
        by,
        begun: seen,
        after,
        by_user,
    } = end
    else {
        panic!("a part was taken for the whole: {end:?}");
    };
    assert_eq!((by.as_deref(), seen), (Some(KIMI), None));
    assert_eq!((after, by_user), (AFTER, false));
    // Also if it says it after the pieces, and the answer has not ended yet.
    let early = json!({"model": KIMI, "choices": [], "usage": so_far(7)});
    let end = read_to(&stream(&[early]), false);
    assert!(matches!(end, End::Cut { begun: None, .. }), "{end:?}");
    // Even if `End::Cut` carries a count, the ledger does not cache it when `begins` is false.
    let mut ledger = Ledger::default();
    let mut body = small(KIMI);
    body["messages"][0]["content"] = json!("a".repeat(10_000));
    let (_, hold) = send(&mut ledger, &body).expect("there is no limit");
    let before = hold.amount();
    let cut = End::Cut {
        by: Some(KIMI.to_owned()),
        begun: Some(Tokens {
            write: 100,
            output: 7,
            ..Tokens::default()
        }),
        after: AFTER,
        by_user: false,
    };
    ledger.settle(hold, cut, Duration::from_secs(1));
    let (_, next_hold) = send(&mut ledger, &body).expect("there is no limit");
    assert_eq!(next_hold.amount(), before);
    // When `begins` is true (Anthropic), `End::Cut` prefix counts are cached.
    let mut ledger = Ledger::default();
    let opus = "claude-opus-5-5";
    let body = json!({
        "model": opus,
        "max_tokens": 1_000,
        "stream": true,
        "messages": [{"role": "user", "content": [{"type": "text", "text": "a".repeat(10_000)}]}],
    })
    .to_string();
    let headers = [
        ("content-type", &b"application/json"[..]),
        ("anthropic-version", &b"2023-06-01"[..]),
    ];
    let anthropic = maker(opus);
    let ask = |ledger: &mut Ledger| {
        let request = Request {
            method: "POST",
            target: anthropic.way.target(),
            headers: &headers,
            body: body.as_bytes(),
        };
        check(anthropic, &request, ledger.rules())
            .expect("valid")
            .admit(ledger)
            .expect("there is no limit")
            .1
    };
    let hold = ask(&mut ledger);
    let before = hold.amount();
    let cut = End::Cut {
        by: Some(opus.to_owned()),
        begun: Some(Tokens {
            write: 100,
            output: 7,
            ..Tokens::default()
        }),
        after: AFTER,
        by_user: false,
    };
    ledger.settle(hold, cut, Duration::from_secs(1));
    let next_hold = ask(&mut ledger);
    assert!(
        next_hold.amount() < before,
        "{before} -> {}",
        next_hold.amount()
    );
    let [first, second] = begun;
    let whole = stream(&[first, second, piece(&json!("tool_calls"), &so_far(9))]);
    assert_eq!(read(&whole), counted(100, 0, 9));
    // A malformed trailing usage after a valid one clears the earlier count.
    let malformed_after = stream(&[
        piece(&json!("stop"), &so_far(9)),
        json!({"model": KIMI, "choices": [], "usage": {"prompt_tokens": "bad"}}),
    ]);
    assert_eq!(read(&malformed_after), End::Unsaid);
    // And a valid one after a malformed trailing usage does not undo the poison.
    let valid_after_bad = stream(&[
        piece(&json!("stop"), &so_far(9)),
        json!({"model": KIMI, "choices": [], "usage": {"prompt_tokens": "bad"}}),
        json!({"model": KIMI, "choices": [], "usage": so_far(12)}),
    ]);
    assert_eq!(read(&valid_after_bad), End::Unsaid);
    let mut bad_choice = piece(&json!("stop"), &json!(null));
    bad_choice["choices"][0]["usage"] = json!({"prompt_tokens": "bad"});
    assert_eq!(
        read(&stream(&[piece(&json!("stop"), &so_far(9)), bad_choice])),
        End::Unsaid
    );
    // Some write it into the choice.
    let mut inside = piece(&json!("stop"), &json!(null));
    inside["choices"][0]["usage"] = so_far(9);
    assert_eq!(read(&stream(&[inside])), counted(100, 0, 9));

    // With an input of a tool that came in one piece.
    let mut long = piece(&json!("tool_calls"), &so_far(9));
    long["choices"][0]["delta"]["content"] = json!("a".repeat(200_000));
    assert_eq!(read(&stream(&[long])), counted(100, 0, 9));
    // It gave up in the middle.
    for error in [json!({"message": "overloaded"}), json!("overloaded")] {
        let end = read(&stream(&[json!({"error": error})]));
        assert!(matches!(end, End::Cut { begun: None, .. }), "{end:?}");
    }
    let whole = json!({"model": KIMI, "choices": [], "usage": so_far(9)}).to_string();
    assert_eq!(read(&whole), End::Unsaid);
    assert_eq!(
        read(&stream(&[piece(&json!("stop"), &json!(null))])),
        End::Unsaid
    );
    // The events of the other kind of API say nothing here, and these say nothing there.
    let mut meter = Meter::of("claude-opus-5-5");
    meter.feed(text.as_bytes());
    assert_eq!(meter.answered(), None);
}

/// One number that is missing or in another form, and the answer costs all that was held.
#[test]
fn cp26_count_of_chat_that_is_missing_or_in_another_form_is_taken_for_nothing() {
    let whole = json!({"prompt_tokens": 100, "completion_tokens": 20, "total_tokens": 120,
        "prompt_tokens_details": {"cached_tokens": 30}});
    let ends = |usage: &Value| read(&stream(&[piece(&json!("stop"), usage)]));
    assert_eq!(ends(&whole), counted(70, 30, 20));
    for name in ["prompt_tokens", "completion_tokens", "total_tokens"] {
        let mut without = whole.clone();
        without.as_object_mut().expect("an object").remove(name);
        assert_eq!(ends(&without), End::Unsaid, "without {name}");
        for form in [
            json!(null),
            json!("100"),
            json!(-1),
            json!(1.5),
            json!([100]),
        ] {
            let mut other = whole.clone();
            other[name] = form;
            assert_eq!(ends(&other), End::Unsaid, "{name}: {other}");
        }
    }
    // Nobody has asked for nothing.
    let nothing = json!({"prompt_tokens": 0, "completion_tokens": 20, "total_tokens": 20});
    assert_eq!(ends(&nothing), End::Unsaid);
    for (name, value) in [
        ("prompt_tokens", json!(0)),
        // Less in all than was read, and more from the cache than there was.
        ("total_tokens", json!(99)),
        ("prompt_tokens_details", json!({"cached_tokens": 101})),
        ("prompt_tokens_details", json!({"cached_tokens": "30"})),
        ("prompt_tokens_details", json!("bad")),
        ("prompt_tokens_details", json!([30])),
        ("prompt_tokens_details", json!(30)),
        ("prompt_tokens_details", json!(true)),
        ("prompt_cache_hit_tokens", json!(101)),
        ("cached_tokens", json!("30")),
    ] {
        let mut other = whole.clone();
        other[name] = value;
        assert_eq!(ends(&other), End::Unsaid, "{name}: {other}");
    }
    for usage in [json!(null), json!({}), json!("120"), json!([whole])] {
        assert_eq!(ends(&usage), End::Unsaid, "{usage}");
    }
}
