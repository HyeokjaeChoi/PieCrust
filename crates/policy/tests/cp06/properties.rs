//! Claims about every body, run with a fixed seed and count.
//!
//! The generators below know what pi sends and how JSON may be spelled. They are written
//! apart from the crate, and `serde_json` is the second opinion on what a text means.

use std::collections::BTreeSet;
use std::fmt::Debug;

use piecrust_policy::llm::Refusal;
use proptest::collection::{btree_map, vec};
use proptest::option;
use proptest::prelude::{Just, Strategy, any};
use proptest::sample::{Index, select};
use proptest::test_runner::{Config, RngSeed, TestCaseError, TestRunner};
use proptest::{prop_assert, prop_assert_eq, prop_oneof};
use serde_json::{Map, Value, json};

use crate::{Fixture, decide};

fn forall<S: Strategy>(
    strategy: S,
    property: impl Fn(S::Value) -> Result<(), TestCaseError>,
) -> Fixture
where
    S::Value: Debug,
{
    // The same run every time. To search further, raise `PROPTEST_CASES` or set another
    // `PROPTEST_RNG_SEED`; proptest reads both into its default configuration.
    let from_environment = Config::default();
    let config = Config {
        cases: from_environment.cases.max(1024),
        rng_seed: match from_environment.rng_seed {
            RngSeed::Random => RngSeed::Fixed(0x0C06),
            RngSeed::Fixed(seed) => RngSeed::Fixed(seed),
        },
        failure_persistence: None,
        ..from_environment
    };
    TestRunner::new(config)
        .run(&strategy, property)
        .map_err(|failure| failure.to_string())
}

// ---------------------------------------------------------------------------------------
// What pi sends, as values
// ---------------------------------------------------------------------------------------

/// An object of the fields that were drawn. No field has to be there.
fn object<const N: usize>(fields: [(&str, Option<Value>); N]) -> Value {
    let present = fields
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), value?)));
    Value::Object(present.collect())
}

fn text() -> impl Strategy<Value = Option<Value>> {
    option::of(any::<String>().prop_map(Value::from))
}

fn flag() -> impl Strategy<Value = Option<Value>> {
    option::of(any::<bool>().prop_map(Value::from))
}

fn cache() -> impl Strategy<Value = Option<Value>> {
    option::of(Just(json!({"type": "ephemeral"})))
}

/// Any JSON, under names that mean something elsewhere in a request.
fn free() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_map(
            |number| serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number)
        ),
        any::<String>().prop_map(Value::from),
    ];
    leaf.prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            vec(inner.clone(), 0..4).prop_map(Value::from),
            free_object_of(inner),
        ]
    })
}

fn free_object_of(inner: impl Strategy<Value = Value>) -> impl Strategy<Value = Value> {
    let name = select(vec![
        "type",
        "url",
        "source",
        "mcp_servers",
        "tools",
        "input",
        "input_schema",
        "name",
        "a",
        "b",
    ]);
    btree_map(name, inner, 0..4)
        .prop_map(|members| {
            members
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect()
        })
        .prop_map(Value::Object)
}

fn free_object() -> impl Strategy<Value = Option<Value>> {
    option::of(free_object_of(free()))
}

fn image() -> impl Strategy<Value = Value> {
    (text(), text()).prop_map(|(media_type, data)| {
        let source = object([
            ("type", Some(json!("base64"))),
            ("media_type", media_type),
            ("data", data),
        ]);
        object([("type", Some(json!("image"))), ("source", Some(source))])
    })
}

fn tool_result() -> impl Strategy<Value = Value> {
    let inner = prop_oneof![
        text().prop_map(|text| object([("type", Some(json!("text"))), ("text", text)])),
        image(),
    ];
    let content = prop_oneof![
        any::<String>().prop_map(Value::from),
        vec(inner, 0..3).prop_map(Value::from)
    ];
    (text(), option::of(content), flag(), cache()).prop_map(|(id, content, is_error, cache)| {
        object([
            ("type", Some(json!("tool_result"))),
            ("tool_use_id", id),
            ("content", content),
            ("is_error", is_error),
            ("cache_control", cache),
        ])
    })
}

fn block() -> impl Strategy<Value = Value> {
    let definition = (text(), text(), free_object(), flag(), flag()).prop_map(
        |(name, description, schema, strict, eager)| {
            object([
                ("name", name),
                ("description", description),
                ("input_schema", schema),
                ("strict", strict),
                ("eager_input_streaming", eager),
            ])
        },
    );
    prop_oneof![
        (text(), cache()).prop_map(|(text, cache)| object([
            ("type", Some(json!("text"))),
            ("text", text),
            ("cache_control", cache)
        ])),
        (image(), cache()).prop_map(|(image, cache)| {
            let mut image = image;
            if let (Some(members), Some(cache)) = (image.as_object_mut(), cache) {
                members.insert("cache_control".to_owned(), cache);
            }
            image
        }),
        (text(), text()).prop_map(|(thinking, signature)| {
            object([
                ("type", Some(json!("thinking"))),
                ("thinking", thinking),
                ("signature", signature),
            ])
        }),
        text()
            .prop_map(|data| object([("type", Some(json!("redacted_thinking"))), ("data", data)])),
        (text(), text(), free_object()).prop_map(|(id, name, input)| {
            object([
                ("type", Some(json!("tool_use"))),
                ("id", id),
                ("name", name),
                ("input", input),
            ])
        }),
        tool_result(),
        (option::of(definition), cache()).prop_map(|(definition, cache)| {
            let tool = object([
                ("type", Some(json!("tool_definition"))),
                ("definition", definition),
            ]);
            object([
                ("type", Some(json!("tool_addition"))),
                ("tool", Some(tool)),
                ("cache_control", cache),
            ])
        }),
        (text(), cache()).prop_map(|(name, cache)| {
            let tool = object([("type", Some(json!("tool_reference"))), ("name", name)]);
            object([
                ("type", Some(json!("tool_removal"))),
                ("tool", Some(tool)),
                ("cache_control", cache),
            ])
        }),
    ]
}

fn output_config() -> impl Strategy<Value = Option<Value>> {
    option::of(text().prop_map(|effort| object([("effort", effort)])))
}

fn thinking() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(json!({"type": "disabled"})),
        (option::of(any::<u32>().prop_map(Value::from)), text()).prop_map(|(budget, display)| {
            object([
                ("type", Some(json!("enabled"))),
                ("budget_tokens", budget),
                ("display", display),
            ])
        }),
        (text(), option::of(text())).prop_map(|(display, binding)| {
            let binding = binding.map(|behavior| object([("prefix_mismatch_behavior", behavior)]));
            object([
                ("type", Some(json!("adaptive"))),
                ("display", display),
                ("block_binding", binding),
            ])
        }),
    ]
}

fn request() -> impl Strategy<Value = Value> {
    let role = option::of(select(vec!["user", "assistant", "system"]).prop_map(Value::from));
    let message = (
        role,
        option::of(vec(block(), 0..4).prop_map(Value::from)),
        output_config(),
    )
        .prop_map(|(role, content, config)| {
            object([
                ("role", role),
                ("content", content),
                ("output_config", config),
            ])
        });
    let system = (text(), cache()).prop_map(|(text, cache)| {
        object([
            ("type", Some(json!("text"))),
            ("text", text),
            ("cache_control", cache),
        ])
    });
    let tool = (
        text(),
        text(),
        free_object(),
        flag(),
        flag(),
        flag(),
        cache(),
    )
        .prop_map(|(name, description, schema, strict, eager, defer, cache)| {
            object([
                ("name", name),
                ("description", description),
                ("input_schema", schema),
                ("strict", strict),
                ("eager_input_streaming", eager),
                ("defer_loading", defer),
                ("cache_control", cache),
            ])
        });
    let fallback = text().prop_map(|model| object([("model", model)]));
    let lists = (
        option::of(vec(message, 0..4).prop_map(Value::from)),
        option::of(vec(system, 0..3).prop_map(Value::from)),
        option::of(vec(tool, 0..3).prop_map(Value::from)),
        option::of(vec(fallback, 0..3).prop_map(Value::from)),
    );
    // No other names are sent at all, which `cp30` has.
    let model = select(vec!["claude-opus-5-5", "claude-haiku-5-5-20260930"]);
    let plain = (
        model.prop_map(|model| Some(Value::from(model))),
        option::of(any::<u32>().prop_map(Value::from)),
        flag(),
        option::of(thinking()),
        output_config(),
    );
    (lists, plain).prop_map(
        |((messages, system, tools, fallbacks), (model, max_tokens, stream, thinking, config))| {
            object([
                ("model", model),
                ("messages", messages),
                ("max_tokens", max_tokens),
                ("stream", stream),
                ("system", system),
                ("tools", tools),
                ("thinking", thinking),
                ("output_config", config),
                ("fallbacks", fallbacks),
            ])
        },
    )
}

/// A JSON pointer to every object, and whether its fields are pi's to choose. Inside a
/// tool's schema and a tool call's input they are the tool author's.
fn objects(value: &Value, pointer: &str, pis: bool, found: &mut Vec<(String, bool)>) {
    match value {
        Value::Object(members) => {
            found.push((pointer.to_owned(), pis));
            for (name, inner) in members {
                let pis = pis && name != "input_schema" && name != "input";
                objects(inner, &format!("{pointer}/{name}"), pis, found);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                objects(item, &format!("{pointer}/{index}"), pis, found);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn members_at<'a>(
    body: &'a mut Value,
    pointer: &str,
) -> Result<&'a mut Map<String, Value>, TestCaseError> {
    let members = body.pointer_mut(pointer).and_then(Value::as_object_mut);
    members.ok_or_else(|| TestCaseError::fail(format!("no object at {pointer}")))
}

/// What goes upstream. `serde_json` writes the one form of that, so nothing else may change. Only
/// the user says who answers instead.
fn sent(body: &Value) -> String {
    let mut body = body.clone();
    body.as_object_mut()
        .map(|members| members.remove("fallbacks"));
    body.to_string()
}

#[test]
fn cp06_request_made_of_what_pi_sends_is_refused_or_changed() -> Fixture {
    forall(request(), |body| {
        let upstream = decide(body.to_string().as_bytes()).map(|upstream| upstream.body);
        prop_assert_eq!(upstream.map(String::from_utf8), Ok(Ok(sent(&body))));
        Ok(())
    })
}

#[test]
fn cp06_field_from_outside_the_list_is_forwarded_somewhere() -> Fixture {
    let foreign = select(vec![
        "mcp_servers",
        "container",
        "url",
        "file_id",
        "citations",
        "metadata",
        "tool_choice",
        "caller",
        "ttl",
        "x",
    ]);
    forall(
        (request(), any::<Index>(), foreign, free()),
        |(mut body, place, name, value)| {
            let mut found = Vec::new();
            objects(&body, "", true, &mut found);
            let (pointer, pis) = place.get(&found).clone();
            let members = members_at(&mut body, &pointer)?;
            let was_there = members.insert(name.to_owned(), value).is_some();
            let decision = decide(body.to_string().as_bytes()).map(|upstream| upstream.body);
            if pis {
                prop_assert!(!was_there, "pi sends no field called {}", name);
                prop_assert_eq!(
                    decision,
                    Err(Refusal::Field(name.to_owned())),
                    "{}",
                    pointer
                );
            } else {
                // The check is on structure: a tool may call its own fields anything.
                prop_assert_eq!(decision, Ok(sent(&body).into_bytes()), "{}", pointer);
            }
            Ok(())
        },
    )
}

#[test]
fn cp06_type_from_outside_the_list_is_forwarded_somewhere() -> Fixture {
    let foreign = select(vec![
        "document",
        "server_tool_use",
        "web_fetch_tool_result",
        "mcp_tool_use",
        "url",
        "file",
        "custom",
        "web_search_20250305",
        "web_fetch_20250910",
        "code_execution_20250825",
        "mcp_toolset",
        "auto",
        "",
    ]);
    forall(
        (request(), any::<Index>(), foreign),
        |(mut body, place, name)| {
            let mut found = Vec::new();
            objects(&body, "", true, &mut found);
            let (pointer, pis) = place.get(&found).clone();
            let members = members_at(&mut body, &pointer)?;
            let had_type = members.insert("type".to_owned(), json!(name)).is_some();
            let decision = decide(body.to_string().as_bytes()).map(|upstream| upstream.body);
            let refusal = if had_type {
                Refusal::Type(name.to_owned())
            } else {
                // A tool of the user's own has no type; every tool the API runs has one.
                Refusal::Field("type".to_owned())
            };
            if pis {
                prop_assert_eq!(decision, Err(refusal), "{}", pointer);
            } else {
                prop_assert_eq!(decision, Ok(sent(&body).into_bytes()), "{}", pointer);
            }
            Ok(())
        },
    )
}

// ---------------------------------------------------------------------------------------
// How JSON may be spelled
// ---------------------------------------------------------------------------------------

/// One value in some spelling, and the one spelling that may go upstream.
#[derive(Debug, Clone)]
struct Spelled {
    written: String,
    upstream: String,
}

/// The escapes `JSON.stringify` writes, from ECMA-262 `QuoteJSONString`.
fn stringified(c: char) -> String {
    match c {
        '"' => "\\\"".to_owned(),
        '\\' => "\\\\".to_owned(),
        '\u{8}' => "\\b".to_owned(),
        '\t' => "\\t".to_owned(),
        '\n' => "\\n".to_owned(),
        '\u{c}' => "\\f".to_owned(),
        '\r' => "\\r".to_owned(),
        '\u{0}'..='\u{1f}' => format!("\\u{:04x}", u32::from(c)),
        _ => c.to_string(),
    }
}

/// One of the ways RFC 8259 lets a character be written.
fn spelled(c: char, way: u8) -> String {
    let mut units = [0; 2];
    let hex = c.encode_utf16(&mut units).iter();
    match way {
        0 => hex.map(|unit| format!("\\u{unit:04x}")).collect(),
        1 => hex.map(|unit| format!("\\u{unit:04X}")).collect(),
        2 if c == '/' => "\\/".to_owned(),
        _ if c < ' ' || c == '"' || c == '\\' => stringified(c),
        _ => c.to_string(),
    }
}

/// A string, with the characters it stands for.
fn string() -> impl Strategy<Value = (String, Spelled)> {
    let character = prop_oneof![
        any::<char>(),
        select(vec![
            '"', '\\', '/', '\u{0}', '\u{8}', '\t', '\n', '\u{c}', '\r', '\u{1f}', ' ', '\u{7f}'
        ]),
        select(vec![
            '\u{80}',
            '\u{2028}',
            '\u{d7ff}',
            '\u{e000}',
            '\u{feff}',
            '\u{ffff}',
            '\u{10000}',
            '\u{10ffff}'
        ]),
    ];
    vec((character, 0..5u8), 0..6).prop_map(|characters| {
        let quoted = |inside: String| format!("\"{inside}\"");
        let spelling = Spelled {
            written: quoted(
                characters
                    .iter()
                    .map(|(c, way)| spelled(*c, *way))
                    .collect(),
            ),
            upstream: quoted(characters.iter().map(|(c, _)| stringified(*c)).collect()),
        };
        (characters.iter().map(|(c, _)| *c).collect(), spelling)
    })
}

fn space() -> impl Strategy<Value = String> {
    vec(select(vec![" ", "\t", "\n", "\r"]), 0..3).prop_map(|spaces| spaces.concat())
}

/// `open`, the items with commas and any space around them, `close`.
fn sequence(
    open: char,
    items: Vec<(Spelled, String, String)>,
    inside: String,
    close: char,
) -> Spelled {
    let written: Vec<String> = items
        .iter()
        .map(|(item, before, after)| format!("{before}{}{after}", item.written))
        .collect();
    let upstream: Vec<&str> = items
        .iter()
        .map(|(item, _, _)| item.upstream.as_str())
        .collect();
    Spelled {
        written: match written.is_empty() {
            true => format!("{open}{inside}{close}"),
            false => format!("{open}{}{close}", written.join(",")),
        },
        upstream: format!("{open}{}{close}", upstream.join(",")),
    }
}

fn value() -> impl Strategy<Value = Spelled> {
    let same = |written: String| Spelled {
        upstream: written.clone(),
        written,
    };
    let digits =
        |most| vec(select(vec!['0', '1', '2', '5', '9']), 1..most).prop_map(String::from_iter);
    let whole = prop_oneof![
        Just("0".to_owned()),
        (select(vec!['1', '4', '9']), digits(30))
            .prop_map(|(first, rest)| format!("{first}{rest}"))
    ];
    let exponent = (
        select(vec!["e", "E"]),
        select(vec!["", "+", "-"]),
        digits(3),
    )
        .prop_map(|(e, sign, digits)| format!("{e}{sign}{digits}"));
    let number = (
        any::<bool>(),
        whole,
        option::of(digits(30)),
        option::of(exponent),
    )
        .prop_map(|(minus, whole, fraction, exponent)| {
            let minus = if minus { "-" } else { "" };
            let fraction = fraction.map_or(String::new(), |digits| format!(".{digits}"));
            format!("{minus}{whole}{fraction}{}", exponent.unwrap_or_default())
        });
    let leaf = prop_oneof![
        select(vec!["null", "true", "false"]).prop_map(move |word| same(word.to_owned())),
        number.prop_map(same),
        string().prop_map(|(_, spelling)| spelling),
    ];
    leaf.prop_recursive(4, 32, 4, |inner| {
        let item = (inner.clone(), space(), space());
        let member = (string(), space(), (inner, space(), space())).prop_map(
            |((name, key), gap, (value, before, after))| {
                let member = Spelled {
                    written: format!("{}{gap}:{before}{}", key.written, value.written),
                    upstream: format!("{}:{}", key.upstream, value.upstream),
                };
                (name, member, after)
            },
        );
        prop_oneof![
            (vec(item, 0..4), space())
                .prop_map(|(items, inside)| sequence('[', items, inside, ']')),
            (vec((member, space()), 0..4), space()).prop_map(|(members, inside)| {
                // An object names no key twice, however the names are spelled.
                let mut names = BTreeSet::new();
                let members = members
                    .into_iter()
                    .filter(|((name, _, _), _)| names.insert(name.clone()));
                let members = members.map(|((_, member, after), before)| (member, before, after));
                sequence('{', members.collect(), inside, '}')
            }),
        ]
    })
}

const BEFORE: &str = r#"{"model":"claude-opus-5-5","tools":[{"input_schema":{"v":"#;
const AFTER: &str = "}}]}";

#[test]
fn cp06_upstream_reads_another_body_than_the_one_checked() -> Fixture {
    forall((value(), space(), space()), |(value, before, after)| {
        let body = format!(
            "{before}{BEFORE}{before}{}{after}{AFTER}{after}",
            value.written
        );
        let expected = format!("{BEFORE}{}{AFTER}", value.upstream);
        // The second opinion, on the generator: both spellings mean the same.
        let meaning = |text: &str| {
            serde_json::from_str::<Value>(text)
                .map_err(|error| TestCaseError::fail(format!("{error}: {text}")))
        };
        prop_assert_eq!(meaning(&body)?, meaning(&expected)?);
        let upstream = decide(body.as_bytes()).map(|upstream| String::from_utf8(upstream.body));
        prop_assert_eq!(upstream, Ok(Ok(expected.clone())));
        // What is sent is never larger than what was received, and is in its final form.
        prop_assert!(expected.len() <= body.len());
        let again = decide(expected.as_bytes()).map(|upstream| String::from_utf8(upstream.body));
        prop_assert_eq!(again, Ok(Ok(expected)));
        Ok(())
    })
}

#[test]
fn cp06_damaged_body_is_read_differently_upstream() -> Fixture {
    let damage = prop_oneof![
        select(
            b"{}[]\",:\\ \n\t0123456789-+.eEaftnul/\x00\x7f\x80\xc0\xed\xa0\xef\xbb\xbf\xff"
                .to_vec()
        )
        .prop_map(Some),
        Just(None),
    ];
    forall(
        (value(), vec((any::<Index>(), damage), 1..4)),
        |(value, damages)| {
            let mut body = format!("{BEFORE}{}{AFTER}", value.written).into_bytes();
            for (place, byte) in damages {
                let at = place.index(body.len());
                match byte {
                    Some(byte) if at % 2 == 0 => body.insert(at, byte),
                    Some(byte) => body.splice(at..=at, [byte]).for_each(drop),
                    None => drop(body.remove(at)),
                }
            }
            let Ok(upstream) = decide(&body) else {
                return Ok(());
            };
            // Whatever was forwarded, a second parser reads it as it reads what came in.
            // A number too large for a float is text here and an error there.
            match serde_json::from_slice::<Value>(&body) {
                Ok(meaning) => prop_assert_eq!(
                    serde_json::from_slice::<Value>(&upstream.body).ok(),
                    Some(meaning)
                ),
                Err(error) => prop_assert!(
                    error.to_string().starts_with("number out of range"),
                    "{}",
                    error
                ),
            }
            Ok(())
        },
    )
}
