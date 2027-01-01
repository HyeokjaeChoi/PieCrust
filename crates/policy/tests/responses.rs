//! CP-30 and CP-26 for the makers with an API of the Responses kind: nothing in a request lets the
//! maker reach out for its caller or keep the conversation, and what the request costs is bounded
//! and counted.
//!
//! The forms are those of the makers' documentation (`docs/evidence/m7-model-makers.md`). `testkit`
//! has pi itself send its requests through the same check. Each name says what is broken when the
//! test fails.
#![expect(clippy::expect_used, reason = "a test may panic")]

use std::time::Duration;

use piecrust_policy::cost::{End, Hold, Kept, Ledger, Model, NotSent, Tokens, known};
use piecrust_policy::llm::{Refusal, Request, Upstream, check};
use piecrust_policy::makers::{MAKERS, Maker, Way, of};
use piecrust_policy::usage::Meter;
use serde_json::{Value, json};

const HEADERS: &[(&str, &[u8])] = &[("content-type", b"application/json")];
const PICTURE: &str = "data:image/png;base64,iVBORw0KGgo+/A==";
const SOL: &str = "gpt-6.2-sol";
const GROK: &str = "grok-4.7";
const SPARK: &str = "muse-spark-1.3";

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

fn limited(limit: u64) -> Ledger {
    Ledger::new(Kept {
        limit: Some(limit),
        ..Kept::default()
    })
}

/// The models of the table whose maker has an API of this kind.
fn responding() -> impl Iterator<Item = &'static Model> {
    MAKERS
        .into_iter()
        .filter(|maker| maker.way == Way::Responses)
        .flat_map(|maker| maker.models)
}

fn function(name: &str) -> Value {
    json!({"type": "function", "name": name, "description": "d",
        "parameters": {"type": "object"}, "strict": false, "defer_loading": true})
}

/// Every form that pi 1.10.0 gives a request.
fn everything(model: &str) -> Value {
    let custom = json!({"type": "custom", "name": "patch", "description": "d", "defer_loading": true,
        "format": {"type": "grammar", "syntax": "lark", "definition": "start: \"a\""}});
    let seen = json!([
        {"type": "input_text", "text": "a.png"},
        {"type": "input_image", "detail": "auto", "image_url": PICTURE},
    ]);
    let said = json!([{"type": "output_text", "text": "a", "annotations": []}]);
    json!({
        "model": model,
        "input": [
            {"role": "developer", "content": "s"},
            {"type": "additional_tools", "role": "developer", "tools": [function("read"), custom]},
            {"role": "user", "content": [
                {"type": "input_text", "text": "https://example.com/?q=web_search"},
            ]},
            {"type": "configuration_update", "reasoning": {"effort": "high"}},
            {"type": "reasoning", "id": "rs_1", "encrypted_content": "c2ln", "status": "completed",
                "summary": [{"type": "summary_text", "text": "t"}],
                "content": [{"type": "reasoning_text", "text": "t"}]},
            {"type": "reasoning", "id": "rs_2", "summary": [], "content": null,
                "encrypted_content": null, "status": null},
            {"type": "message", "role": "assistant", "content": said, "status": "completed",
                "id": "msg_1", "phase": "commentary"},
            {"type": "function_call", "id": "fc_1", "call_id": "c1", "name": "read",
                "status": "completed", "arguments": "{\"path\":\"a.png\"}"},
            {"type": "function_call_output", "call_id": "c1", "output": seen},
            {"type": "custom_tool_call", "id": "ctc_1", "call_id": "c2", "name": "patch",
                "status": "completed", "input": "a"},
            {"type": "custom_tool_call_output", "call_id": "c2", "output": "done"},
            {"type": "tool_search_call", "call_id": "c3", "execution": "client",
                "status": "completed", "arguments": {"query": "late", "limit": 1}},
            {"type": "tool_search_output", "call_id": "c3", "execution": "client",
                "status": "completed", "tools": [function("late")]},
            {"role": "system", "content": "s"},
            {"role": "user", "content": [
                {"type": "input_image", "detail": "auto", "image_url": PICTURE},
            ]},
        ],
        "stream": true,
        "prompt_cache_key": "k",
        "store": false,
        "max_output_tokens": 32_000,
        "tools": [function("mcp__a-b_C9")],
        "reasoning": {"effort": "medium", "summary": "auto"},
        "include": ["reasoning.encrypted_content"],
    })
}

fn small(model: &str) -> Value {
    json!({
        "model": model,
        "input": [{"role": "user", "content": "hi"}],
        "max_output_tokens": 1_000,
        "stream": true,
        "store": false,
    })
}

/// The request with another value there, or with one more field.
fn changed(body: &Value, at: &str, value: &Value) -> Option<Refusal> {
    let mut body = body.clone();
    match body.pointer_mut(at) {
        Some(place) => *place = value.clone(),
        None => {
            let (place, name) = at.rsplit_once('/').expect("a path");
            body.pointer_mut(place).expect("a place")[name] = value.clone();
        }
    }
    refused(&body)
}

#[test]
fn cp30_responses_request_that_pi_sends_is_refused() {
    let mut models = 0;
    for model in responding() {
        let body = everything(model.id);
        assert!(!maker(model.id).way.begins(), "{}", model.id);
        let (sent, _) = send(&mut Ledger::default(), &body).expect(model.id);
        // The same, but for what is written here.
        let mut expected = body;
        expected.as_object_mut().expect("an object").remove("store");
        let expected = expected.to_string();
        let expected = expected.trim_end_matches('}').to_owned();
        // What ends the object before it belongs to it.
        let sent = String::from_utf8(sent.body).expect("text");
        let written = match model.id.starts_with("gpt-") {
            true => r#","store":false,"service_tier":"default"}"#,
            false => r#","store":false}"#,
        };
        let start = sent.strip_suffix(written);
        let start = start.map(|start| start.trim_end_matches('}'));
        assert_eq!(start, Some(expected.as_str()), "{}", model.id);
        models += 1;
    }
    assert!(models > 5, "{models}");
}

/// OpenAI takes the speed and its price from the settings of the user's project, if a request does not
/// say them. The others do so only where a request asks for it.
#[test]
fn cp26_setting_of_the_project_makes_an_answer_dearer_than_was_held() {
    for (model, tier) in [
        (SOL, json!("default")),
        (GROK, json!(null)),
        (SPARK, json!(null)),
    ] {
        assert_eq!(sent(&small(model))["service_tier"], tier, "{model}");
    }
}

/// Each of these companies keeps the answers, and what was asked, unless it is told not to.
#[test]
fn cp30_answer_is_stored_at_the_maker() {
    for model in [SOL, GROK, SPARK] {
        let mut body = small(model);
        assert_eq!(sent(&body)["store"], json!(false), "{model}");
        for other in [json!(true), json!(null), json!("false")] {
            let refusal = changed(&body, "/store", &other);
            assert_eq!(refusal, Some(Refusal::Kind("store".to_owned())), "{other}");
        }
        body.as_object_mut().expect("an object").remove("store");
        assert_eq!(sent(&body)["store"], json!(false), "{model}");
    }
    // What the company has kept from elsewhere is not read either, and nothing works on alone.
    for field in [
        "previous_response_id",
        "conversation",
        "prompt",
        "background",
        "metadata",
        "service_tier",
        "prompt_cache_retention",
        "instructions",
        "truncation",
        "text",
        "tool_choice",
        "user",
        "safety_identifier",
    ] {
        let refusal = changed(&small(SOL), &format!("/{field}"), &json!("a"));
        assert_eq!(refusal, Some(Refusal::Field(field.to_owned())));
    }
    // Of the cache, only that nothing goes into it. It lives longer where one asks for that.
    let options = |value: &Value| changed(&small(SOL), "/prompt_cache_options", value);
    let none = json!({"mode": "explicit"});
    assert_eq!(options(&none), None);
    for (value, refusal) in [
        (
            json!({"mode": "implicit"}),
            Refusal::Type("implicit".to_owned()),
        ),
        (
            json!({"mode": "explicit", "ttl": "24h"}),
            Refusal::Field("ttl".to_owned()),
        ),
        (json!({"ttl": "30m"}), Refusal::Field("ttl".to_owned())),
        (
            json!("explicit"),
            Refusal::Kind("prompt_cache_options".to_owned()),
        ),
    ] {
        assert_eq!(options(&value), Some(refusal), "{value}");
    }
    let mut marked = small(SOL);
    marked["prompt_cache_options"] = none.clone();
    marked["input"][0]["content"] =
        json!([{"type": "input_text", "text": "a", "prompt_cache_breakpoint": none}]);
    assert!(refused(&marked).is_some());
    let reference = json!({"type": "item_reference", "id": "msg_1"});
    let refusal = changed(&small(SOL), "/input/0", &reference);
    assert_eq!(refusal, Some(Refusal::Type("item_reference".to_owned())));
}

const RUN_BY_THE_MAKER: [&str; 15] = [
    "web_search",
    "web_search_preview",
    "x_search",
    "file_search",
    "collections_search",
    "mcp",
    "code_interpreter",
    "code_execution",
    "computer",
    "computer_use_preview",
    "image_generation",
    "shell",
    "local_shell",
    "namespace",
    "",
];

#[test]
fn cp30_responses_request_lets_the_maker_reach_out() {
    for model in [SOL, GROK, SPARK] {
        let body = everything(model);
        assert_eq!(refused(&body), None);
        for kind in RUN_BY_THE_MAKER {
            let refusal = changed(&body, "/tools/0", &json!({"type": kind}));
            assert_eq!(refusal, Some(Refusal::Type(kind.to_owned())), "{model}");
        }
    }
    let body = everything(SOL);
    let type_ = |name: &str| Some(Refusal::Type(name.to_owned()));
    let field = |name: &str| Some(Refusal::Field(name.to_owned()));
    let bare = json!({"name": "read"});
    let refusal = changed(&body, "/tools/0", &bare);
    assert_eq!(refusal, Some(Refusal::Kind("type".to_owned())));
    assert_eq!(
        changed(&body, "/tools/0/name", &json!("$web_search")),
        type_("name")
    );
    assert_eq!(
        changed(&body, "/tools/0/server_url", &json!("a")),
        field("server_url")
    );

    // An image or a file that the maker would have to fetch, in a message and in what a tool said.
    // A message has no type, and only of an item with one is it told what was wrong with it.
    for (part, told) in [("/input/14/content/0", false), ("/input/8/output/1", true)] {
        let same = |refusal: Option<Refusal>, expected: Option<Refusal>| {
            assert!(refusal.is_some(), "{part}: {expected:?}");
            assert!(!told || refusal == expected, "{refusal:?}");
        };
        for address in [
            "https://example.com/a.png",
            "http://127.0.0.1/a.png",
            "file-abc123",
            "",
            "data:text/html;base64,AAAA",
            "data:image/png;base64,https://example.com",
        ] {
            let refusal = changed(&body, &format!("{part}/image_url"), &json!(address));
            same(refusal, type_("image_url"));
        }
        let file = changed(&body, &format!("{part}/file_id"), &json!("file-abc123"));
        same(file, field("file_id"));
        for kind in ["input_file", "input_audio", "computer_screenshot"] {
            let file = json!({"type": kind, "file_url": "https://example.com/a.pdf"});
            same(changed(&body, part, &file), type_(kind));
        }
        // With more detail an image costs more than is held for it.
        let detail = changed(&body, &format!("{part}/detail"), &json!("original"));
        same(detail, type_("original"));
    }

    // More of an answer than the thinking that goes back to the company.
    for wish in [
        "web_search_call.action.sources",
        "code_interpreter_call.outputs",
        "message.input_image.image_url",
    ] {
        assert_eq!(
            changed(&body, "/include/0", &json!(wish)),
            type_(wish.get(..40).unwrap_or(wish))
        );
    }
}

/// These APIs read tools out of the conversation too, and calls of their own tools.
#[test]
fn cp30_tool_inside_the_conversation_is_not_read() {
    let body = everything(SOL);
    let type_ = |name: &str| Some(Refusal::Type(name.to_owned()));
    for kind in RUN_BY_THE_MAKER {
        for at in ["/input/1/tools/0", "/input/12/tools/0"] {
            let refusal = changed(&body, at, &json!({"type": kind}));
            assert_eq!(refusal, type_(kind), "{at}");
        }
    }
    for name in ["/input/1/tools/1/name", "/input/12/tools/0/name"] {
        assert_eq!(changed(&body, name, &json!("$web_search")), type_("name"));
    }
    // Found by the company among all that it has.
    for at in ["/input/11/execution", "/input/12/execution"] {
        assert_eq!(changed(&body, at, &json!("server")), type_("server"));
    }
    for item in [
        "web_search_call",
        "file_search_call",
        "computer_call",
        "computer_call_output",
        "code_interpreter_call",
        "image_generation_call",
        "local_shell_call",
        "shell_call",
        "mcp_list_tools",
        "mcp_approval_request",
        "mcp_approval_response",
        "mcp_call",
        "compaction",
        "reasoning_deadline",
        "",
    ] {
        let refusal = changed(&body, "/input/2", &json!({"type": item, "approve": true}));
        assert_eq!(refusal, type_(item));
    }
    // The settings that a message may change are not those of the tools.
    let update = json!({"type": "configuration_update", "tools": []});
    let refusal = changed(&body, "/input/3", &update);
    assert_eq!(refusal, Some(Refusal::Field("tools".to_owned())));
    for (at, role) in [
        ("/input/0/role", "assistant"),
        ("/input/1/role", "user"),
        ("/input/6/role", "user"),
    ] {
        assert!(changed(&body, at, &json!(role)).is_some(), "{at}");
    }
    let noted = json!([{"type": "url_citation", "url": "https://example.com"}]);
    assert!(changed(&body, "/input/6/content/0/annotations", &noted).is_some());
}

#[test]
fn cp26_responses_request_without_a_maximum_is_sent() {
    let refusal = Some(Refusal::Maximum("max_output_tokens"));
    for model in responding() {
        let mut body = small(model.id);
        body["max_output_tokens"] = json!(0);
        assert_eq!(refused(&body), refusal, "{}", model.id);
        body.as_object_mut()
            .expect("an object")
            .remove("max_output_tokens");
        assert_eq!(refused(&body), refusal, "{}", model.id);
        // The fields of the other kinds of API.
        for other in ["max_tokens", "max_completion_tokens"] {
            let refusal = changed(&small(model.id), &format!("/{other}"), &json!(1));
            assert_eq!(refusal, Some(Refusal::Field(other.to_owned())));
        }
    }
    // Where the number bounds the thinking too, it is lowered to what the limit pays.
    for model in [SOL, SPARK] {
        let mut body = small(model);
        body["max_output_tokens"] = json!(100_000);
        let (_, held) = send(&mut Ledger::default(), &body).expect("there is no limit");
        let sent = send(&mut limited(held.amount() / 2), &body).expect(model);
        let sent: Value = serde_json::from_slice(&sent.0.body).expect("JSON");
        let number = sent["max_output_tokens"].as_u64().expect("a number");
        assert!((1_000..50_000).contains(&number), "{model}: {number}");
    }
    // xAI writes that it bounds only what one sees of the answer, and that nothing else does.
    let body = small(GROK);
    let (_, held) = send(&mut Ledger::default(), &body).expect("there is no limit");
    let needs = held.amount();
    assert!((3_145_728..3_250_000).contains(&needs), "{needs}");
    assert_eq!(known(GROK).and_then(Model::least), Some(3_145_728));
    let left = needs - 1;
    let why = send(&mut limited(left), &body).expect_err("it was sent");
    assert_eq!(why, Not::Sent(NotSent::Limit { needs, left }));
}

/// What one million tokens of input, of reading from the cache, of writing to it and of output cost,
/// in thousandths of a dollar.
type Prices = [u64; 4];

type Documented = (&'static str, &'static str, Prices, Option<(u64, Prices)>);

/// From the documentation of 2026-12-26, with those for a long input and the most tokens that a
/// short one has.
const DOCUMENTED: [Documented; 7] = [
    (
        "gpt-6.3-astra",
        "GPT-6.3 Astra",
        [8_000, 400, 10_000, 40_000],
        Some((272_000, [16_000, 800, 20_000, 60_000])),
    ),
    (
        SOL,
        "GPT-6.2 Sol",
        [2_000, 100, 2_500, 10_000],
        Some((272_000, [4_000, 200, 5_000, 15_000])),
    ),
    (
        "gpt-6.1-terra",
        "GPT-6.1 Terra",
        [1_000, 50, 1_250, 5_000],
        Some((272_000, [2_000, 100, 2_500, 7_500])),
    ),
    (
        "gpt-6-luna",
        "GPT-6 Luna",
        [100, 10, 125, 500],
        Some((272_000, [200, 20, 250, 750])),
    ),
    // "≥ 200k prompt tokens".
    (
        GROK,
        "Grok 4.7",
        [2_000, 500, 2_000, 6_000],
        Some((199_999, [4_000, 1_000, 4_000, 12_000])),
    ),
    (SPARK, "Muse Spark 1.3", [1_250, 150, 1_250, 4_250], None),
    ("muse-ember-1.1", "Muse Ember 1.1", [70, 2, 70, 350], None),
];

/// The most tokens of one image and of all that the model reads, from the same documentation. `None`
/// is what nobody says, and 0 a model that gets no image.
const READS: [(&str, Option<u64>, u64); 7] = [
    ("gpt-6.3-astra", None, 1_050_000),
    ("gpt-6.2-sol", None, 1_050_000),
    ("gpt-6.1-terra", None, 1_050_000),
    ("gpt-6-luna", None, 1_050_000),
    ("grok-4.7", None, 1 << 19),
    ("muse-spark-1.3", None, 1 << 20),
    ("muse-ember-1.1", None, 1 << 20),
];

#[test]
fn cp26_responses_model_reads_more_than_the_table_says() {
    let models = responding();
    let sizes = models.map(|model| (model.id, model.image, model.window));
    assert_eq!(sizes.collect::<Vec<_>>(), READS);
}

#[test]
fn cp26_price_of_a_responses_maker_is_not_the_documented_one() {
    let named: Vec<&str> = DOCUMENTED.iter().map(|(model, ..)| *model).collect();
    let known: Vec<&str> = responding().map(|model| model.id).collect();
    assert_eq!(named, known);
    let cost = |model: &str, tokens: Tokens| {
        let mut ledger = Ledger::default();
        let (_, hold) = send(&mut ledger, &small(model)).expect("there is no limit");
        let end = End::Counted(vec![(model.to_owned(), tokens)]);
        ledger.settle(hold, end, Duration::from_secs(1));
        ledger.spent()
    };
    for (model, name, short, long) in DOCUMENTED {
        assert_eq!(maker(model).name_of(model).as_deref(), Some(name));
        let most = long.map_or(1_000_000, |(most, _)| most);
        let whole = |input: u64, [ordinary, read, write, output]: Prices| {
            let tokens = |place: usize| {
                let mut tokens = [0; 3];
                tokens[place] = input;
                let [input, read, write] = tokens;
                Tokens {
                    input,
                    read,
                    write,
                    output: 1_000,
                    ..Tokens::default()
                }
            };
            for (place, price) in [ordinary, read, write].into_iter().enumerate() {
                let expected = (input * price + 1_000 * output).div_ceil(1_000);
                assert_eq!(cost(model, tokens(place)), expected, "{model}: {input}");
            }
        };
        whole(most, short);
        if let Some((_, long)) = long {
            whole(most + 1, long);
        }
    }
}

/// What code inside sends may be longer than what pi does, and then all of it costs more.
#[test]
fn cp26_long_input_is_held_at_the_price_of_a_short_one() {
    let held = |model: &str, bytes: usize| {
        let mut body = small(model);
        body["input"][0]["content"] = json!("a".repeat(bytes));
        let (_, hold) = send(&mut Ledger::default(), &body).expect("there is no limit");
        hold.amount()
    };
    // A byte counts as a token, and what is around the text as some hundred.
    let (short, long) = (held(SOL, 270_000), held(SOL, 272_000));
    assert!((676_000..700_000).contains(&short), "{short}");
    assert!((1_360_000..1_400_000).contains(&long), "{long}");
}

#[test]
fn cp26_picture_costs_more_than_was_held_for_it_at_a_responses_maker() {
    let picture = json!({"type": "input_image", "detail": "auto", "image_url": PICTURE});
    let said = |pictures: usize| json!({"role": "user", "content": vec![&picture; pictures]});
    let shown = |pictures: usize| json!({"type": "function_call_output", "call_id": "c1", "output": vec![&picture; pictures]});
    let with = |model: &str, item: Value| {
        let mut body = small(model);
        body["input"][0] = item;
        let (_, hold) = send(&mut Ledger::default(), &body).expect(model);
        hold.amount()
    };
    // Nobody says how much one can be, so it may be all that the model can read.
    for (model, tokens, input) in [
        (SOL, 1_050_000, 5_000),
        (GROK, 1 << 19, 4_000),
        (SPARK, 1 << 20, 1_250),
    ] {
        let most = tokens * input / 1_000;
        let without = with(model, said(0));
        for one in [with(model, said(1)), with(model, shown(1))] {
            assert!(one >= without.max(most), "{model}: {one}");
        }
        // Under a limit that is no number to keep it with.
        for item in [said(1), shown(1)] {
            let mut body = small(model);
            body["input"][0] = item;
            let sent = send(&mut limited(1_000_000_000), &body).map(|_| ());
            assert_eq!(sent, Err(Not::Sent(NotSent::Image)), "{model}");
        }
    }
}

/// The API has counted what a request begins with. That is known again only while the settings are
/// the same that go into the count.
#[test]
fn cp26_count_of_another_conversation_is_taken_for_this_one() {
    let mut body = small(SOL);
    body["input"][0]["content"] = json!("a".repeat(10_000));
    let held = |first: &Value, second: &Value| {
        let mut ledger = Ledger::default();
        let (_, hold) = send(&mut ledger, first).expect("there is no limit");
        let tokens = Tokens {
            write: 100,
            output: 1,
            ..Tokens::default()
        };
        let end = End::Counted(vec![(SOL.to_owned(), tokens)]);
        ledger.settle(hold, end, Duration::from_secs(1));
        let (_, hold) = send(&mut ledger, second).expect("there is no limit");
        hold.amount()
    };
    let known = held(&body, &body);
    for (field, value) in [
        ("reasoning", json!({"effort": "max"})),
        ("tools", json!([function("read")])),
        (
            "input",
            json!([{"role": "user", "content": "b".repeat(10_000)}]),
        ),
    ] {
        let mut other = body.clone();
        other[field] = value;
        assert!(held(&body, &other) > known + 20_000, "{field}");
    }
    // What goes on from there is known up to there.
    let mut longer = body.clone();
    let input = longer["input"].as_array_mut().expect("a list");
    input.push(json!({"role": "user", "content": "b"}));
    assert!(held(&body, &longer) < known + 1_000);
}

const AFTER: Duration = Duration::from_secs(7);

fn event(kind: &str, response: &Value) -> String {
    let data = json!({"type": kind, "sequence_number": 1, "response": response});
    format!("event: {kind}\ndata: {data}\n\n")
}

/// The words of an event may be in the answer too.
fn stream(last: &str, response: &Value) -> String {
    let created = json!({"id": "r", "status": "in_progress", "model": SOL, "usage": null});
    let delta =
        json!({"type": "response.output_text.delta", "delta": "response.completed \"usage\""});
    event("response.created", &created)
        + &format!("event: response.output_text.delta\ndata: {delta}\n\n")
        + &event(last, response)
}

fn read(text: &str) -> End {
    read_to(text, true)
}

/// `whole` if the answer came to its end.
fn read_to(text: &str, whole: bool) -> End {
    let mut meter = Meter::of(SOL);
    meter.feed(text.as_bytes());
    meter.end_of(whole, AFTER, false)
}

fn counted(input: u64, write: u64, read: u64, output: u64) -> End {
    let tokens = Tokens {
        input,
        write,
        read,
        output,
        ..Tokens::default()
    };
    End::Counted(vec![(SOL.to_owned(), tokens)])
}

#[test]
fn cp26_usage_of_responses_is_read_wrong() {
    let whole = |usage: &Value| json!({"id": "r", "model": SOL, "output": [], "usage": usage});
    let usage = json!({"input_tokens": 100, "output_tokens": 20, "total_tokens": 120,
        "input_tokens_details": {"cached_tokens": 30, "cache_write_tokens": 50},
        "output_tokens_details": {"reasoning_tokens": 15}});
    let expected = || counted(20, 50, 30, 20);
    let text = stream("response.completed", &whole(&usage));
    for at in 0..=text.len() {
        let mut meter = Meter::of(SOL);
        let (first, second) = text.as_bytes().split_at(at);
        meter.feed(first);
        meter.feed(second);
        assert_eq!(meter.answered(), Some(SOL));
        assert!(!meter.refused());
        assert_eq!(meter.end_of(true, AFTER, false), expected(), "{at}");
    }
    // An answer that is not whole costs what it says all the same.
    for last in ["response.incomplete", "response.failed"] {
        assert_eq!(read(&stream(last, &whole(&usage))), expected(), "{last}");
    }

    let at_the_end = |usage: Value| read(&stream("response.completed", &whole(&usage)));
    // xAI and Meta say nothing of writing into the cache, and what is not said may have been.
    let mut other = json!({"input_tokens": 100, "output_tokens": 20, "total_tokens": 120});
    assert_eq!(at_the_end(other.clone()), counted(0, 100, 0, 20));
    other["input_tokens_details"] = json!({"cached_tokens": 30});
    assert_eq!(at_the_end(other.clone()), counted(0, 70, 30, 20));
    // Thinking that is counted beside the answer is still in the total.
    other["total_tokens"] = json!(500);
    assert_eq!(at_the_end(other), counted(0, 70, 30, 400));

    // The last event has all that was said before it, and can be long.
    let mut long = whole(&usage);
    long["output"] = json!([{"type": "message", "content": "a".repeat(4 << 20)}]);
    assert_eq!(read(&stream("response.completed", &long)), expected());
    long["output"] = json!([{"type": "message", "content": "a".repeat(8 << 20)}]);
    let end = read(&stream("response.completed", &long));
    assert_eq!(end, End::Unsaid, "it is kept without an end");

    // Nobody has said what it cost.
    for text in [
        stream("response.completed", &whole(&json!(null))),
        stream("response.in_progress", &whole(&usage)),
        event(
            "response.in_progress",
            &json!({"id": "response.completed", "model": SOL, "usage": usage}),
        ),
        stream("response.completed", &json!(null)),
    ] {
        assert_eq!(read(&text), End::Unsaid, "{text}");
        let end = read_to(&text, false);
        let End::Cut {
            by,
            begun,
            after,
            by_user,
        } = end
        else {
            panic!("it was counted: {end:?}");
        };
        assert_eq!((by.as_deref(), begun), (Some(SOL), None));
        assert_eq!((after, by_user), (AFTER, false));
    }
    // Incomplete terminal usage poisons the meter even if the stream is cut off.
    for text in [
        stream("response.completed", &whole(&json!({"input_tokens": 1}))),
        stream("response.completed", &whole(&json!({"output_tokens": 1}))),
    ] {
        assert_eq!(read(&text), End::Unsaid, "{text}");
        assert_eq!(read_to(&text, false), End::Unsaid, "{text}");
    }
    // It gave up in the middle.
    let created = json!({"model": SOL, "usage": null, "error": null});
    let begun = event("response.created", &created);
    assert_eq!(read(&begun), End::Unsaid);
    let error = format!("data: {}\n\n", json!({"type": "error", "message": "m"}));
    let failed = json!({"model": SOL, "usage": null, "error": {"message": "m"}});
    for last in [error, event("response.failed", &failed)] {
        let end = read(&(begun.clone() + &last));
        assert!(matches!(end, End::Cut { begun: None, .. }), "{end:?}");
    }
    let piece = whole(&usage).to_string();
    assert_eq!(read(&piece), End::Unsaid);

    // Another model has answered than the one that was asked.
    let mut other = whole(&usage);
    other["model"] = json!("gpt-6-luna");
    let mut meter = Meter::of(SOL);
    meter.feed(stream("response.completed", &other).as_bytes());
    assert_eq!(meter.answered(), Some("gpt-6-luna"));
    // The events of the other kinds of API say nothing here, and these say nothing there.
    for model in ["claude-opus-5-5", "kimi-k3"] {
        let mut meter = Meter::of(model);
        meter.feed(text.as_bytes());
        assert_eq!(meter.answered(), None, "{model}");
    }
}

/// One number that is missing or in another form, and the answer costs all that was held.
#[test]
fn cp26_count_of_responses_that_is_missing_or_in_another_form_is_taken_for_nothing() {
    let whole = json!({"input_tokens": 100, "output_tokens": 20, "total_tokens": 120,
        "input_tokens_details": {"cached_tokens": 30, "cache_write_tokens": 50}});
    let ends = |usage: &Value| {
        let response = json!({"id": "r", "model": SOL, "output": [], "usage": usage});
        read(&stream("response.completed", &response))
    };
    assert_eq!(ends(&whole), counted(20, 50, 30, 20));
    for name in ["input_tokens", "output_tokens", "total_tokens"] {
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
    for (name, value) in [
        // Less in all than was read. The API has counted, and read nothing.
        ("total_tokens", json!(99)),
        ("input_tokens", json!(0)),
        // More from the cache, or into it, than there was.
        ("input_tokens_details", json!({"cached_tokens": 101})),
        (
            "input_tokens_details",
            json!({"cached_tokens": 30, "cache_write_tokens": 71}),
        ),
        ("input_tokens_details", json!({"cached_tokens": "30"})),
        ("input_tokens_details", json!({"cache_write_tokens": "50"})),
        ("input_tokens_details", json!("bad")),
        ("input_tokens_details", json!([30])),
        ("input_tokens_details", json!(30)),
        ("input_tokens_details", json!(true)),
    ] {
        let mut other = whole.clone();
        other[name] = value;
        assert_eq!(ends(&other), End::Unsaid, "{name}: {other}");
    }
    let mut nothing = json!({"input_tokens": 0, "output_tokens": 0, "total_tokens": 0});
    assert_eq!(ends(&nothing), End::Unsaid);
    nothing["input_tokens"] = json!(1);
    nothing["total_tokens"] = json!(1);
    assert_eq!(ends(&nothing), counted(0, 1, 0, 0));

    // A malformed terminal usage poisons both earlier and later valid counts, including when the
    // event name is JSON-escaped or a subsequent `response.failed` drops `response`.
    let good = json!({"id": "r", "model": SOL, "output": [], "usage": whole});
    let bad = json!({"id": "r", "model": SOL, "output": [], "usage": {"input_tokens": "bad"}});
    let escaped_bad = format!(
        "event: response.completed\ndata: {{\"type\":\"response.\\u0063ompleted\",\"response\":{bad}}}\n\n"
    );
    let good_ev = event("response.completed", &good);
    let bad_ev = event("response.completed", &bad);
    for (label, text) in [
        ("bad after good", good_ev.clone() + &bad_ev),
        ("good after bad", bad_ev + &good_ev),
        (
            "bad incomplete after good",
            good_ev.clone() + &event("response.incomplete", &bad),
        ),
        (
            "bad failed after good",
            good_ev.clone() + &event("response.failed", &bad),
        ),
        ("escaped bad after good", good_ev.clone() + &escaped_bad),
        (
            "failed without response after good",
            good_ev.clone() + &event("response.failed", &json!(null)),
        ),
        (
            "failed with missing response after good",
            good_ev.clone() + "event: response.failed\ndata: {\"type\":\"response.failed\"}\n\n",
        ),
    ] {
        assert_eq!(read(&text), End::Unsaid, "{label}");
    }
    // A non-failure event without a `response` object does not discard a valid count.
    let keepalive = good_ev + "event: keepalive\ndata: {\"type\":\"keepalive\"}\n\n";
    assert_eq!(read(&keepalive), counted(20, 50, 30, 20));
}

/// xAI takes a fee for a request that its rules block, whatever the request would cost.
#[test]
fn cp26_refused_request_at_xai_costs_nothing_and_goes_past_the_limit() {
    let fee = 50_000;
    for maker in MAKERS {
        let takes = (maker.id == "xai").then_some(fee);
        for status in [302, 400, 403, 413, 422] {
            assert_eq!(
                maker.fee_for_refusal(status),
                takes,
                "{} {status}",
                maker.id
            );
        }
        for status in [401, 402, 404, 429, 500, 599] {
            assert_eq!(maker.fee_for_refusal(status), None, "{} {status}", maker.id);
        }
    }
    let mut ledger = Ledger::default();
    let (_, hold) = send(&mut ledger, &small(GROK)).expect("it is sent");
    // The longest answer is held for it, which is more than the fee, so there is nothing to raise.
    let needs = ledger.held();
    assert!(needs >= fee, "{needs}");
    ledger.settle(hold, End::Fee(fee), Duration::ZERO);
    assert_eq!(
        (ledger.spent(), ledger.kept().guessed, ledger.held()),
        (fee, 1, 0)
    );

    // A limit with room for one such request has none for a second one after a refusal.
    let mut ledger = limited(needs + fee - 1);
    let (_, hold) = send(&mut ledger, &small(GROK)).expect("it is sent");
    ledger.settle(hold, End::Fee(fee), Duration::ZERO);
    let next = send(&mut ledger, &small(GROK)).map(drop);
    assert!(
        matches!(next, Err(Not::Sent(NotSent::Limit { .. }))),
        "{next:?}"
    );
}
