//! CP-30 and CP-26 for Google's `generateContent`: nothing in a request lets Google reach out for
//! its caller or keep the conversation, no path names a model that is not in the table, and what the
//! request costs is bounded and counted.
//!
//! The forms are those of Google's documentation (`docs/evidence/m7-model-makers.md`) and of what
//! its client writes for pi 1.10.0. `testkit` has pi itself send its requests through the same
//! check. Each name says what is broken when the test fails.
#![expect(clippy::expect_used, reason = "a test may panic")]

use std::time::Duration;

use piecrust_policy::cost::{End, Hold, Kept, Ledger, NotSent, Tokens};
use piecrust_policy::llm::{Refusal, Request, Upstream, check, shown};
use piecrust_policy::makers::GOOGLE;
use piecrust_policy::usage::Meter;
use serde_json::{Value, json};

const HEADERS: &[(&str, &[u8])] = &[("content-type", b"application/json")];
const PICTURE: &str = "iVBORw0KGgo+/A==";
const CARBON: &str = "gemini-4-carbon";
const NEON: &str = "gemini-4-neon";
const HYDROGEN: &str = "gemini-4-hydrogen";

#[derive(Debug, PartialEq, Eq)]
enum Not {
    Checked(Refusal),
    Sent(NotSent),
}

/// The path that pi asks for this model, behind the name of the maker.
fn path_of(model: &str) -> String {
    format!("/models/{model}:streamGenerateContent?alt=sse")
}

fn send_to(ledger: &mut Ledger, target: &str, body: &Value) -> Result<(Upstream, Hold), Not> {
    let body = body.to_string();
    let request = Request {
        method: "POST",
        target,
        headers: HEADERS,
        body: body.as_bytes(),
    };
    let checked = check(&GOOGLE, &request, ledger.rules()).map_err(Not::Checked)?;
    checked.admit(ledger).map_err(Not::Sent)
}

fn send(ledger: &mut Ledger, model: &str, body: &Value) -> Result<(Upstream, Hold), Not> {
    send_to(ledger, &path_of(model), body)
}

fn refused(body: &Value) -> Option<Refusal> {
    // Without a limit, each that was checked is sent.
    let not = send(&mut Ledger::default(), NEON, body).err()?;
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

fn picture() -> Value {
    json!({"inlineData": {"mimeType": "image/png", "data": PICTURE}})
}

/// Every form that pi 1.10.0 gives a request, as Google's client writes it.
fn everything() -> Value {
    let calls = json!({"functionCall": {"name": "read", "args": {"path": "a.png"}, "id": "c1"},
        "thoughtSignature": "c2ln"});
    let seen = json!({"functionResponse": {"name": "read", "response": {"output": "o"},
        "parts": [picture()], "id": "c1"}});
    let failed = json!({"functionResponse": {"name": "read", "response": {"error": "e"},
        "id": "c2"}});
    json!({
        "contents": [
            {"parts": [{"text": "https://example.com/?q=googleSearch"}, picture()], "role": "user"},
            {"parts": [
                {"text": "t", "thought": true, "thoughtSignature": "c2ln"},
                {"text": "a", "thoughtSignature": "c2ln"},
                calls,
            ], "role": "model"},
            {"parts": [seen, failed], "role": "user"},
        ],
        "systemInstruction": {"parts": [{"text": "s"}], "role": "user"},
        "tools": [{"functionDeclarations": [{"name": "mcp__a-b_C9", "description": "d",
            "parametersJsonSchema": {"type": "object", "properties": {}}}]}],
        "toolConfig": {"functionCallingConfig": {"mode": "VALIDATED"}},
        "generationConfig": {
            "maxOutputTokens": 32_000,
            "thinkingConfig": {"includeThoughts": true, "thinkingLevel": "HIGH"},
        },
    })
}

fn small() -> Value {
    json!({
        "contents": [{"role": "user", "parts": [{"text": "hi"}]}],
        "generationConfig": {"maxOutputTokens": 1_000},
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
fn cp30_google_request_that_pi_sends_is_refused() {
    for model in GOOGLE.models {
        let body = everything();
        let (sent, _) = send(&mut Ledger::default(), model.id, &body).expect(model.id);
        // The same, but that one field is written here.
        let mut expected = body.to_string();
        expected.pop();
        expected.push_str(r#","store":false}"#);
        let sent = String::from_utf8(sent.body).expect("text");
        assert_eq!(sent, expected, "{}", model.id);
    }
    // Without thinking, and with the other ways of calling a tool.
    let mut body = everything();
    body["generationConfig"]["thinkingConfig"] = json!({"thinkingBudget": 0});
    assert_eq!(refused(&body), None);
    for mode in ["AUTO", "NONE", "ANY"] {
        let at = "/toolConfig/functionCallingConfig/mode";
        assert_eq!(changed(&everything(), at, &json!(mode)), None, "{mode}");
    }
    for kind in ["jpeg", "gif", "webp"] {
        let kind = json!(format!("image/{kind}"));
        let at = "/contents/0/parts/1/inlineData/mimeType";
        assert_eq!(changed(&everything(), at, &kind), None, "{kind}");
    }
}

#[test]
fn cp30_google_request_lets_the_maker_reach_out() {
    let body = everything();
    assert_eq!(refused(&body), None);
    let field = |name: &str| Some(Refusal::Field(name.to_owned()));
    // The tools that Google runs itself, alone and beside the ones of the user.
    for tool in [
        "googleSearch",
        "googleSearchRetrieval",
        "urlContext",
        "codeExecution",
        "fileSearch",
        "googleMaps",
        "computerUse",
        "mcpServers",
    ] {
        let alone = changed(&body, "/tools/0", &json!({ (tool): {} }));
        assert_eq!(alone, field(tool));
        let beside = changed(&body, &format!("/tools/0/{tool}"), &json!({}));
        assert_eq!(beside, field(tool));
    }
    // What Google would fetch, or has run itself, in a message and in what a tool said.
    for part in [
        "fileData",
        "executableCode",
        "codeExecutionResult",
        "toolCall",
    ] {
        let value = json!({"fileUri": "https://example.com/a.pdf"});
        for at in [
            "/contents/0/parts/0",
            "/contents/2/parts/0/functionResponse/parts/0",
        ] {
            let alone = changed(&body, at, &json!({ (part): value }));
            assert_eq!(alone, field(part), "{at}");
            let beside = changed(&body, &format!("{at}/{part}"), &value);
            assert_eq!(beside, field(part), "{at}");
        }
    }
    // What Google has kept from elsewhere, and what changes who serves the request or how.
    for name in [
        "cachedContent",
        "continuationToken",
        "serviceTier",
        "labels",
        "safetySettings",
    ] {
        assert_eq!(
            changed(&small(), &format!("/{name}"), &json!("a")),
            field(name)
        );
    }
    // More answers, other kinds of them, and pictures that cost more.
    for name in [
        "candidateCount",
        "responseModalities",
        "speechConfig",
        "imageConfig",
        "mediaResolution",
    ] {
        let at = format!("/generationConfig/{name}");
        assert_eq!(changed(&body, &at, &json!(2)), field(name));
    }
    let resolution = changed(&body, "/contents/0/parts/1/mediaResolution", &json!("a"));
    assert_eq!(resolution, field("mediaResolution"));
    for mime in ["image/heic", "application/pdf", "video/mp4"] {
        for at in [
            "/contents/0/parts/1/inlineData/mimeType",
            "/contents/2/parts/0/functionResponse/parts/0/inlineData/mimeType",
        ] {
            let refusal = changed(&body, at, &json!(mime));
            assert_eq!(refusal, Some(Refusal::Type(shown(mime))), "{at}");
        }
    }
}

/// Google keeps each request of a project made since 2026-10-26 unless it is told not to.
#[test]
fn cp30_google_request_is_stored_at_the_maker() {
    for model in GOOGLE.models {
        let stored = |body: &Value| {
            let (sent, _) = send(&mut Ledger::default(), model.id, body).expect(model.id);
            let text = String::from_utf8(sent.body).expect("text");
            assert_eq!(text.matches(r#""store""#).count(), 1, "{text}");
            serde_json::from_str::<Value>(&text).expect("JSON")["store"].clone()
        };
        let mut body = small();
        assert_eq!(stored(&body), json!(false), "{}", model.id);
        for other in [json!(true), json!(null), json!("false")] {
            let refusal = changed(&body, "/store", &other);
            assert_eq!(refusal, Some(Refusal::Kind("store".to_owned())), "{other}");
        }
        body["store"] = json!(false);
        assert_eq!(stored(&body), json!(false), "{}", model.id);
    }
}

/// The model is in the path, and what goes there is written from the table.
#[test]
fn cp30_path_names_a_model_outside_the_table() {
    for id in [
        "gemini-5-pro",
        "",
        "claude-opus-5-5",
        "gpt-6.2-sol",
        "../models/gemini-4-neon",
        "gemini-4-neon/..",
        "%2e%2e",
        "gemini-4-neon/x",
        "gemini-4-neon:countTokens",
        "gemini-4-neon?x",
        "gemini-4-neon-2026",
    ] {
        let not = send(&mut Ledger::default(), id, &small()).err();
        assert_eq!(not, Some(Not::Checked(Refusal::Model(shown(id)))), "{id:?}");
    }
    // Nothing in the body names one either.
    let named = changed(&small(), "/model", &json!(CARBON));
    assert_eq!(named, Some(Refusal::Field("model".to_owned())));
    for target in [
        "/models/gemini-4-neon:generateContent?alt=sse",
        "/models/gemini-4-neon:generateContent",
        "/models/gemini-4-neon:countTokens",
        "/models/gemini-4-neon:streamGenerateContent",
        "/models/gemini-4-neon:streamGenerateContent?alt=json",
        "/models/gemini-4-neon:streamGenerateContent?alt=sse&key=a",
        "/models/gemini-4-neon:streamGenerateContent?key=a&alt=sse",
        "/models/gemini-4-neon:streamGenerateContent?alt=sse/..",
        "/v1beta/models/gemini-4-neon:streamGenerateContent?alt=sse",
        "/models/gemini-4-neon",
    ] {
        let not = send_to(&mut Ledger::default(), target, &small()).err();
        assert_eq!(not, Some(Not::Checked(Refusal::Target)), "{target}");
    }
    // What is sent outside has the id of the table, also for one with the date of a snapshot.
    for model in GOOGLE.models {
        let expected = format!("/v1beta/models/{}:streamGenerateContent?alt=sse", model.id);
        for id in [model.id.to_owned(), format!("{}-20261201", model.id)] {
            let (sent, _) = send(&mut Ledger::default(), &id, &small()).expect(&id);
            assert_eq!(sent.target, expected, "{id}");
        }
    }
}

#[test]
fn cp26_google_request_without_a_maximum_is_sent() {
    let refusal = Some(Refusal::Maximum("maxOutputTokens"));
    let mut body = small();
    body["generationConfig"] = json!({});
    assert_eq!(refused(&body), refusal);
    body["generationConfig"]["maxOutputTokens"] = json!(0);
    assert_eq!(refused(&body), refusal);
    body.as_object_mut()
        .expect("an object")
        .remove("generationConfig");
    assert_eq!(refused(&body), refusal);
    // A number elsewhere bounds nothing.
    let elsewhere = changed(&body, "/maxOutputTokens", &json!(1_000));
    assert_eq!(
        elsewhere,
        Some(Refusal::Field("maxOutputTokens".to_owned()))
    );
    for number in [json!(-1), json!(1.5), json!("1000"), json!(null)] {
        let refusal = changed(&small(), "/generationConfig/maxOutputTokens", &number);
        assert_eq!(
            refusal,
            Some(Refusal::Kind("maxOutputTokens".to_owned())),
            "{number}"
        );
    }
    let config = changed(&small(), "/generationConfig", &json!("a"));
    assert_eq!(config, Some(Refusal::Kind("generationConfig".to_owned())));
    let one = changed(&small(), "/generationConfig/maxOutputTokens", &json!(1));
    assert_eq!(one, None);

    // With a limit the number is lowered to what it pays, and the rest of the object stays.
    let mut body = everything();
    body["generationConfig"]["maxOutputTokens"] = json!(60_000);
    let (_, held) = send(&mut Ledger::default(), NEON, &body).expect("there is no limit");
    let (sent, _) = send(&mut limited(held.amount() / 2), NEON, &body).expect("half pays some");
    let sent: Value = serde_json::from_slice(&sent.body).expect("JSON");
    let number = sent["generationConfig"]["maxOutputTokens"]
        .as_u64()
        .expect("a number");
    assert!((8_192..60_000).contains(&number), "{number}");
    body["generationConfig"]["maxOutputTokens"] = json!(number);
    body["store"] = json!(false);
    assert_eq!(sent, body);
}

/// What one million tokens of input, of reading from the cache, of writing to it and of output cost,
/// in thousandths of a dollar.
type Prices = [u64; 4];

/// From the documentation of 2026-12-26. Writing to the cache costs a quarter more than the input
/// from 2027-01-12 on, and is counted so already.
const DOCUMENTED: [(&str, &str, Prices); 3] = [
    (CARBON, "Gemini Carbon", [4_000, 200, 5_000, 20_000]),
    (NEON, "Gemini Neon", [3_000, 150, 3_750, 15_000]),
    (HYDROGEN, "Gemini Hydrogen", [1_500, 75, 1_875, 7_500]),
];

/// The most tokens of one image and of all that the model reads, from the same documentation. `None`
/// is what nobody says, and 0 a model that gets no image.
const READS: [(&str, Option<u64>, u64); 3] = [
    ("gemini-4-carbon", Some(2_500), 1 << 20),
    ("gemini-4-neon", Some(2_500), 1 << 20),
    ("gemini-4-hydrogen", Some(2_500), 1 << 20),
];

#[test]
fn cp26_google_model_reads_more_than_the_table_says() {
    let models = GOOGLE.models.iter();
    let sizes = models.map(|model| (model.id, model.image, model.window));
    assert_eq!(sizes.collect::<Vec<_>>(), READS);
}

#[test]
fn cp26_price_of_google_is_not_the_documented_one() {
    let named: Vec<&str> = DOCUMENTED.iter().map(|(model, ..)| *model).collect();
    let known: Vec<&str> = GOOGLE.models.iter().map(|model| model.id).collect();
    assert_eq!(named, known);
    let cost = |model: &str, tokens: Tokens| {
        let mut ledger = Ledger::default();
        let (_, hold) = send(&mut ledger, model, &small()).expect("there is no limit");
        let end = End::Counted(vec![(model.to_owned(), tokens)]);
        ledger.settle(hold, end, Duration::from_secs(1));
        ledger.spent()
    };
    for (model, name, [input, read, write, output]) in DOCUMENTED {
        assert_eq!(GOOGLE.name_of(model).as_deref(), Some(name));
        // As much as a request can have, and there is no other price for a long one.
        let all = 1_000_000;
        let [mut plain, mut cached, mut written, mut answer] = [Tokens::default(); 4];
        plain.input = all;
        cached.read = all;
        written.write = all;
        answer.output = all;
        for (tokens, price) in [
            (plain, input),
            (cached, read),
            (written, write),
            (answer, output),
        ] {
            assert_eq!(cost(model, tokens), price * 1_000, "{model}: {tokens:?}");
        }
    }
}

#[test]
fn cp26_picture_costs_more_than_was_held_for_it_at_google() {
    let said = |pictures: usize| json!({"role": "user", "parts": vec![picture(); pictures]});
    let seen = |pictures: usize| {
        json!({"role": "user", "parts": [{"functionResponse": {"name": "read",
            "response": {"output": "o"}, "parts": vec![picture(); pictures], "id": "c1"}}]})
    };
    let with = |model: &str, content: Value| {
        let mut body = small();
        body["contents"][0] = content;
        let (_, hold) = send(&mut Ledger::default(), model, &body).expect(model);
        hold.amount()
    };
    // The most that Google documents for one, at the highest resolution.
    for (model, write) in [(CARBON, 5_000), (NEON, 3_750), (HYDROGEN, 1_875)] {
        for item in [said, seen] {
            let more = with(model, item(3)) - with(model, item(1));
            assert!(more >= 2 * 2_240 * write / 1_000, "{model}: {more}");
            // So a picture goes under a limit too.
            let mut body = small();
            body["contents"][0] = item(1);
            let needs = with(model, item(1));
            assert!(send(&mut limited(needs), model, &body).is_ok(), "{model}");
        }
    }
}

/// The API has counted what a request begins with. That is known again only while the settings are
/// the same that go into the count.
#[test]
fn cp26_count_of_another_google_conversation_is_taken_for_this_one() {
    let mut body = everything();
    body["contents"] = json!([{"role": "user", "parts": [{"text": "a".repeat(10_000)}]}]);
    let held = |first: &Value, second: &Value| {
        let mut ledger = Ledger::default();
        let (_, hold) = send(&mut ledger, NEON, first).expect("there is no limit");
        let tokens = Tokens {
            write: 100,
            output: 1,
            ..Tokens::default()
        };
        let end = End::Counted(vec![(NEON.to_owned(), tokens)]);
        ledger.settle(hold, end, Duration::from_secs(1));
        let (_, hold) = send(&mut ledger, NEON, second).expect("there is no limit");
        hold.amount()
    };
    let known = held(&body, &body);
    for (at, value) in [
        ("/systemInstruction/parts/0/text", json!("other")),
        (
            "/tools/0/functionDeclarations/0/description",
            json!("other"),
        ),
        ("/toolConfig/functionCallingConfig/mode", json!("NONE")),
        (
            "/generationConfig/thinkingConfig/thinkingLevel",
            json!("LOW"),
        ),
        ("/contents/0/parts/0/text", json!("b".repeat(10_000))),
    ] {
        let mut other = body.clone();
        *other.pointer_mut(at).expect("a place") = value;
        assert!(held(&body, &other) > known + 20_000, "{at}");
    }
    // The number that is lowered for a limit is no part of it.
    let mut other = body.clone();
    other["generationConfig"]["maxOutputTokens"] = json!(31_000);
    assert!(held(&body, &other) <= known);
    // What goes on from there is known up to there.
    let mut longer = body.clone();
    let contents = longer["contents"].as_array_mut().expect("a list");
    contents.push(json!({"role": "model", "parts": [{"text": "b"}]}));
    assert!(held(&body, &longer) < known + 1_000);
}

const AFTER: Duration = Duration::from_secs(7);

fn event(candidates: &Value, usage: &Value) -> String {
    let data = json!({"candidates": candidates, "usageMetadata": usage, "modelVersion": NEON});
    format!("data: {data}\n\n")
}

/// A piece of the answer, whose words may be anything, and then the reason why it ends.
fn stream(usage: &Value) -> String {
    let content = json!({"role": "model", "parts": [{"text": "\"finishReason\":\"STOP\""}]});
    let first = json!({"promptTokenCount": 100, "totalTokenCount": 100});
    event(&json!([{ "content": content }]), &first)
        + &event(&json!([{"finishReason": "STOP"}]), usage)
}

fn read(text: &str) -> End {
    read_to(text, true)
}

/// `whole` if the answer came to its end.
fn read_to(text: &str, whole: bool) -> End {
    let mut meter = Meter::of(NEON);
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
    End::Counted(vec![(NEON.to_owned(), tokens)])
}

#[test]
fn cp26_thinking_of_google_is_left_out() {
    // What the model has thought is counted beside the answer.
    let usage = json!({"promptTokenCount": 100, "cachedContentTokenCount": 30,
        "candidatesTokenCount": 20, "thoughtsTokenCount": 300, "totalTokenCount": 420});
    let expected = || counted(70, 30, 320);
    let text = stream(&usage);
    for at in 0..=text.len() {
        let mut meter = Meter::of(NEON);
        let (first, second) = text.as_bytes().split_at(at);
        meter.feed(first);
        meter.feed(second);
        assert_eq!(meter.answered(), Some(NEON));
        assert!(!meter.refused());
        assert_eq!(meter.end_of(true, AFTER, false), expected(), "{at}");
    }
    let at_the_end = |usage: Value| read(&stream(&usage));
    let base = json!({"promptTokenCount": 100, "candidatesTokenCount": 20, "totalTokenCount": 120});
    assert_eq!(at_the_end(base.clone()), counted(100, 0, 20));
    let mut other = base.clone();
    other["thoughtsTokenCount"] = json!(300);
    assert_eq!(at_the_end(other), counted(100, 0, 320));
    // A total that is larger than the sum has thought in it too.
    let mut other = base.clone();
    other["totalTokenCount"] = json!(500);
    assert_eq!(at_the_end(other), counted(100, 0, 400));
    // What a tool of Google's own has read is part of the prompt.
    let mut other = base.clone();
    other["toolUsePromptTokenCount"] = json!(50);
    other["totalTokenCount"] = json!(170);
    assert_eq!(at_the_end(other), counted(150, 0, 20));
    // A number that is zero is left out.
    let none = json!({"promptTokenCount": 100, "totalTokenCount": 100});
    assert_eq!(at_the_end(none.clone()), counted(100, 0, 0));
    // A question that Google does not let through has a reason too, and no candidate.
    let blocked = json!({"promptFeedback": {"blockReason": "SAFETY"}, "usageMetadata": none,
        "modelVersion": NEON});
    assert_eq!(read(&format!("data: {blocked}\n\n")), counted(100, 0, 0));
    // The usage comes once more after the end, and the last one counts.
    let last = json!({"promptTokenCount": 100, "candidatesTokenCount": 25, "totalTokenCount": 125});
    let text = stream(&base) + &event(&json!([]), &last);
    assert_eq!(read(&text), counted(100, 0, 25));

    // What was said before a reason is not trusted until a real key has shown it.
    let so_far = json!({"promptTokenCount": 100, "candidatesTokenCount": 5,
        "thoughtsTokenCount": 10, "totalTokenCount": 115});
    let text = event(
        &json!([{"content": {"role": "model", "parts": []}}]),
        &so_far,
    );
    let End::Cut {
        by,
        begun,
        after,
        by_user,
    } = read_to(&text, false)
    else {
        panic!("it was counted");
    };
    assert_eq!((by.as_deref(), begun), (Some(NEON), None));
    assert_eq!((after, by_user), (AFTER, false));
    assert_eq!(read(&text), End::Unsaid);
    // It gave up in the middle.
    let error = json!({"error": {"code": 503, "message": "m", "status": "UNAVAILABLE"}});
    let end = read(&(text + &format!("data: {error}\n\n")));
    assert!(matches!(end, End::Cut { begun: None, .. }));
    // One piece of JSON instead of a stream says nothing.
    let piece = json!({"candidates": [], "usageMetadata": usage}).to_string();
    assert_eq!(read(&piece), End::Unsaid);

    // Another model has answered than the one that was asked.
    let other = stream(&usage).replace(NEON, HYDROGEN);
    let mut meter = Meter::of(NEON);
    meter.feed(other.as_bytes());
    assert_eq!(meter.answered(), Some(HYDROGEN));
    // These events say nothing to the meters of the other kinds of API.
    for model in ["claude-opus-5-5", "kimi-k3", "gpt-6.2-sol"] {
        let mut meter = Meter::of(model);
        meter.feed(stream(&usage).as_bytes());
        assert_eq!(meter.answered(), None, "{model}");
    }
}

/// One number that is missing or in another form, and the answer costs all that was held.
#[test]
fn cp26_count_of_google_that_is_missing_or_in_another_form_is_taken_for_nothing() {
    let whole = json!({"promptTokenCount": 100, "cachedContentTokenCount": 30,
        "candidatesTokenCount": 20, "thoughtsTokenCount": 300, "totalTokenCount": 420});
    let ends = |usage: &Value| read(&stream(usage));
    assert_eq!(ends(&whole), counted(70, 30, 320));
    let without = |name: &str| {
        let mut without = whole.clone();
        without.as_object_mut().expect("an object").remove(name);
        ends(&without)
    };
    for name in ["promptTokenCount", "totalTokenCount"] {
        assert_eq!(without(name), End::Unsaid, "without {name}");
    }
    // The total has the others too, and what came from the cache never costs more.
    assert_eq!(without("candidatesTokenCount"), counted(70, 30, 320));
    assert_eq!(without("thoughtsTokenCount"), counted(70, 30, 320));
    assert_eq!(without("cachedContentTokenCount"), counted(100, 0, 320));
    for name in [
        "promptTokenCount",
        "cachedContentTokenCount",
        "candidatesTokenCount",
        "thoughtsTokenCount",
        "totalTokenCount",
    ] {
        for form in [json!("100"), json!(-1), json!(1.5), json!([100])] {
            let mut other = whole.clone();
            other[name] = form;
            assert_eq!(ends(&other), End::Unsaid, "{name}: {other}");
        }
    }
    for (name, value) in [
        ("promptTokenCount", 0),
        // Less in all than was read, and more from the cache than there was.
        ("totalTokenCount", 99),
        ("cachedContentTokenCount", 101),
    ] {
        let mut other = whole.clone();
        other[name] = json!(value);
        assert_eq!(ends(&other), End::Unsaid, "{name}: {other}");
    }
    // No request has nothing in it.
    let nothing = json!({"promptTokenCount": 0, "totalTokenCount": 0});
    assert_eq!(ends(&nothing), End::Unsaid);
}
