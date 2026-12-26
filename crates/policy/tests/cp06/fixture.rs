//! Both ways against the recording of pi 1.10.0: what it sent is forwarded, and a field,
//! a type or a kind of value that it never sent is not.
//!
//! The recording names a place by a path: `.key` for a field, `[]` for an item of a list
//! and `[text]` for an item whose `type` is `text`. Here `<base64>` is added after a field
//! whose object has that `type`, so that every object is known together with its type.

use std::collections::{BTreeMap, BTreeSet};

use piecrust_policy::llm::{Refusal, Request};
use serde_json::{Map, Value, json};

use crate::{Fixture, check, decide};

const RECORDING: &str = include_str!("../fixtures/llm_requests_pi_1.10.0.json");

const AFTER_AN_UPGRADE: &str = "If pi was upgraded and the fixture recorded again, decide \
     whether the API may be asked for this. Then change `policy::llm`, or leave it refused.";

/// Per object: its fields, and for each the values seen in it.
type Seen = BTreeMap<String, BTreeMap<String, Vec<Value>>>;

/// Fields of the API that pi does not send. Fields that pi sends somewhere are tried in
/// every other place too.
const OTHER_FIELDS: &[&str] = &[
    "allowed_callers",
    "allowed_domains",
    "authorization_token",
    "betas",
    "blocked_domains",
    "caller",
    "citations",
    "container",
    "context",
    "context_management",
    "file_id",
    "format",
    "inference_geo",
    "input_examples",
    "max_uses",
    "mcp_server_name",
    "mcp_servers",
    "metadata",
    "server_name",
    "service_tier",
    "speed",
    "stop_sequences",
    "temperature",
    "title",
    "tool_choice",
    "tool_configuration",
    "top_k",
    "top_p",
    "ttl",
    "url",
    "user_location",
];

/// Types of the API that pi does not send. Types that pi sends somewhere are tried in
/// every other place too.
const OTHER_TYPES: &[&str] = &[
    "any",
    "auto",
    "bash_20250124",
    "bash_code_execution_tool_result",
    "code_execution_20250825",
    "code_execution_tool_result",
    "computer_20250124",
    "container_upload",
    "content",
    "custom",
    "document",
    "file",
    "mcp_tool_result",
    "mcp_tool_use",
    "mcp_toolset",
    "memory_20250818",
    "search_result",
    "server_tool_use",
    "text_editor_20250728",
    "text_editor_code_execution_tool_result",
    "tool",
    "tool_search_tool_regex_20251119",
    "url",
    "web_fetch_20250910",
    "web_fetch_tool_result",
    "web_search_20250305",
    "web_search_tool_result",
];

fn recording() -> Result<Value, String> {
    serde_json::from_str(RECORDING).map_err(|error| error.to_string())
}

fn tag(value: &Value) -> Option<&str> {
    value.get("type").and_then(Value::as_str)
}

/// The path of the field `key` of the object at `path`, when it holds `value`.
fn below(path: &str, key: &str, value: &Value) -> String {
    match tag(value) {
        Some(tag) => format!("{path}.{key}<{tag}>"),
        None => format!("{path}.{key}"),
    }
}

/// Calls `visit` for every object in `value`, with its path.
fn objects<'a>(path: &str, value: &'a Value, visit: &mut impl FnMut(&str, &'a Map<String, Value>)) {
    match value {
        Value::Object(members) => {
            visit(path, members);
            for (key, inner) in members {
                objects(&below(path, key, inner), inner, visit);
            }
        }
        Value::Array(items) => {
            for item in items {
                objects(&format!("{path}[{}]", tag(item).unwrap_or("")), item, visit);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

/// The one type recorded for the object at `path`, if the recording gives it as a field.
fn type_at(fields: &Map<String, Value>, path: &str) -> Result<Option<String>, String> {
    let Some(seen) = fields
        .get(&format!("{path}.type"))
        .and_then(Value::as_array)
    else {
        return Ok(None);
    };
    match seen.as_slice() {
        [Value::String(literal)] => serde_json::from_str(literal).map_err(|e| e.to_string()),
        _ => Err(format!(
            "{path} was recorded with more than one type, and the recording does not say \
             which fields go with which. Record it as a list item, `[type]`."
        )),
    }
}

/// Values to try for one recorded description: a kind of value, or a JSON text.
fn samples(
    fields: &Map<String, Value>,
    path: &str,
    description: &str,
) -> Result<Vec<Value>, String> {
    Ok(match description {
        // Any other is refused, whatever its form. `cp30` has that.
        "string" if path == "body.model" => vec![json!("claude-opus-5-5")],
        "string" => vec![json!("x")],
        "number" => vec![json!(1)],
        "boolean" => vec![json!(true), json!(false)],
        "array" => vec![json!([])],
        "object" => vec![match type_at(fields, path)? {
            Some(tag) => json!({ "type": tag }),
            None => json!({}),
        }],
        literal => vec![serde_json::from_str(literal).map_err(|e| format!("{path}: {e}"))?],
    })
}

/// Everything the recording knows, per object.
fn seen() -> Result<Seen, String> {
    let recording = recording()?;
    let fields = recording
        .get("fields")
        .and_then(Value::as_object)
        .ok_or("the fixture has no `fields`")?;
    let mut seen = Seen::new();
    for (path, descriptions) in fields {
        let (parent, key) = path.rsplit_once('.').ok_or("a path without a field")?;
        // The parent with the types of the objects on the way to it.
        let mut plain = String::new();
        let mut typed = String::new();
        for step in parent.split('.') {
            let dot = if plain.is_empty() { "" } else { "." };
            plain = format!("{plain}{dot}{step}");
            typed = format!("{typed}{dot}{step}");
            // An item of a list has its type in its brackets already.
            if !step.ends_with(']')
                && let Some(tag) = type_at(fields, &plain)?
            {
                typed = format!("{typed}<{tag}>");
            }
        }
        for description in descriptions.as_array().ok_or("a path without values")? {
            let description = description.as_str().ok_or("a value that is not text")?;
            for value in samples(fields, path, description)? {
                // Fields inside a recorded value are recorded with it.
                objects(&below(&typed, key, &value), &value, &mut |path, members| {
                    for (key, value) in members {
                        let values = seen.entry(path.to_owned()).or_default();
                        values.entry(key.clone()).or_default().push(value.clone());
                    }
                });
                let values = seen.entry(typed.clone()).or_default();
                values.entry(key.to_owned()).or_default().push(value);
            }
        }
    }
    Ok(seen)
}

/// An object with this `type`, unless it has one.
fn typed(mut value: Value, tag: &str) -> Value {
    if let Some(members) = value.as_object_mut() {
        members.entry("type").or_insert_with(|| json!(tag));
    }
    value
}

/// The smallest value that has `leaf` at `path`, a path as [`objects`] gives it.
fn holding(path: &str, leaf: &Value) -> Result<Value, String> {
    let split = |rest: &str, end: char| {
        let (tag, rest) = rest.split_once(end).ok_or(format!("path {path}"))?;
        Ok::<_, String>((tag.to_owned(), holding(rest, leaf)?))
    };
    if let Some(rest) = path.strip_prefix('.') {
        let end = rest.find(['.', '[', '<']).unwrap_or(rest.len());
        let (key, rest) = rest.split_at(end);
        Ok(json!({ key: holding(rest, leaf)? }))
    } else if let Some(rest) = path.strip_prefix('[') {
        let (tag, item) = split(rest, ']')?;
        Ok(json!([if tag.is_empty() {
            item
        } else {
            typed(item, &tag)
        }]))
    } else if let Some(rest) = path.strip_prefix('<') {
        let (tag, object) = split(rest, '>')?;
        Ok(typed(object, &tag))
    } else if path.is_empty() {
        Ok(leaf.clone())
    } else {
        Err(format!("path {path}"))
    }
}

/// Every recorded value in the smallest body that holds it: place, field, value and body.
fn bodies(seen: &Seen) -> Result<Vec<(&str, &str, &Value, Value)>, String> {
    let mut bodies = Vec::new();
    for (place, fields) in seen {
        let inside = place
            .strip_prefix("body")
            .ok_or("a path outside the body")?;
        for (key, values) in fields {
            for value in values {
                let body = holding(&format!("{inside}.{key}"), value)?;
                bodies.push((place.as_str(), key.as_str(), value, body));
            }
        }
    }
    Ok(bodies)
}

/// Without a model there is no request, so one that has none gets one.
fn sent(body: &Value) -> Result<(), Refusal> {
    let mut body = body.clone();
    if let Some(members) = body.as_object_mut() {
        let model = members.entry("model");
        model.or_insert_with(|| json!("claude-opus-5-5"));
    }
    decide(body.to_string().as_bytes()).map(|_| ())
}

#[test]
fn cp06_field_that_pi_sends_is_refused() -> Fixture {
    let seen = seen()?;
    let bodies = bodies(&seen)?;
    // The recording is the size it was when this was written, not an empty file.
    assert!(
        seen.len() >= 30 && bodies.len() >= 100,
        "{} places",
        seen.len()
    );
    for (place, key, value, body) in bodies {
        sent(&body).map_err(|refusal| {
            format!(
                "pi sends `{key}` = {value} in {place}, and `policy::llm` refuses it: \
                 {refusal}. {AFTER_AN_UPGRADE}"
            )
        })?;
    }
    Ok(())
}

/// `body` with the object at `place` changed by `change`.
fn changed(body: &Value, place: &str, change: &impl Fn(&mut Map<String, Value>)) -> Value {
    fn inner(
        path: &str,
        value: &mut Value,
        place: &str,
        change: &impl Fn(&mut Map<String, Value>),
    ) {
        match value {
            Value::Object(members) => {
                if path == place {
                    change(members);
                }
                for (key, value) in members.iter_mut() {
                    let path = below(path, key, value);
                    inner(&path, value, place, change);
                }
            }
            Value::Array(items) => {
                for item in items {
                    let path = format!("{path}[{}]", tag(item).unwrap_or(""));
                    inner(&path, item, place, change);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
        }
    }
    let mut body = body.clone();
    inner("body", &mut body, place, change);
    body
}

#[test]
fn cp06_field_that_pi_never_sent_is_forwarded() -> Fixture {
    let seen = seen()?;
    let mut names: BTreeSet<&str> = OTHER_FIELDS.iter().copied().collect();
    names.extend(
        seen.values()
            .flat_map(|fields| fields.keys().map(String::as_str)),
    );
    let mut tried = BTreeSet::new();
    for (_, _, _, body) in bodies(&seen)? {
        let mut places = Vec::new();
        objects("body", &body, &mut |path, _| places.push(path.to_owned()));
        for place in places {
            // An object the recording did not look into is the tool author's: anything goes.
            let Some(fields) = seen.get(&place) else {
                continue;
            };
            if !tried.insert(place.clone()) {
                continue;
            }
            for name in names.iter().filter(|name| !fields.contains_key(**name)) {
                for value in [
                    json!("x"),
                    json!(1),
                    json!(true),
                    json!(null),
                    json!([]),
                    json!({}),
                ] {
                    let body = changed(&body, &place, &|members| {
                        members.insert((*name).to_owned(), value.clone());
                    });
                    assert_eq!(
                        sent(&body),
                        Err(Refusal::Field((*name).to_owned())),
                        "`{name}` = {value} in {place}: {body}"
                    );
                }
            }
        }
    }
    assert!(tried.len() >= 30, "{} places", tried.len());
    Ok(())
}

#[test]
fn cp06_type_that_pi_never_sent_is_forwarded() -> Fixture {
    let seen = seen()?;
    // A place without its type: the types recorded for `…content[` or `…source<`.
    let family = |place: &str| {
        let end = place
            .rfind(['[', '<'])
            .filter(|_| place.ends_with([']', '>']))?;
        let (family, tag) = place.split_at_checked(end + 1)?;
        Some((
            family.to_owned(),
            tag.trim_end_matches([']', '>']).to_owned(),
        ))
    };
    let mut recorded: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (family, tag) in seen.keys().filter_map(|place| family(place)) {
        recorded.entry(family).or_default().insert(tag);
    }
    let mut names: BTreeSet<&str> = OTHER_TYPES.iter().copied().collect();
    names.extend(recorded.values().flatten().map(String::as_str));
    let mut tried = BTreeSet::new();
    for (_, _, _, body) in bodies(&seen)? {
        let mut places = Vec::new();
        objects("body", &body, &mut |path, _| places.push(path.to_owned()));
        for place in places {
            let Some((family, _)) = family(&place) else {
                continue;
            };
            let Some(sent_here) = recorded.get(&family).filter(|tags| !tags.contains("")) else {
                continue;
            };
            if !tried.insert(family.clone()) {
                continue;
            }
            for name in names.iter().filter(|name| !sent_here.contains(**name)) {
                let body = changed(&body, &place, &|members| {
                    members.insert("type".to_owned(), json!(name));
                });
                assert_eq!(
                    sent(&body),
                    Err(Refusal::Type((*name).to_owned())),
                    "type `{name}` in {place}: {body}"
                );
            }
        }
    }
    assert!(tried.len() >= 12, "{tried:?}");
    Ok(())
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

#[test]
fn cp06_kind_of_value_that_pi_never_sent_is_forwarded() -> Fixture {
    let seen = seen()?;
    for (place, fields) in &seen {
        let inside = place
            .strip_prefix("body")
            .ok_or("a path outside the body")?;
        for (key, values) in fields {
            let kinds: BTreeSet<&str> = values.iter().map(kind).collect();
            for other in [
                json!("x"),
                json!(1),
                json!(true),
                json!(null),
                json!([]),
                json!({}),
            ] {
                if kinds.contains(kind(&other)) {
                    continue;
                }
                let body = holding(&format!("{inside}.{key}"), &other)?;
                assert_eq!(
                    sent(&body),
                    Err(Refusal::Kind(key.clone())),
                    "`{key}` = {other} in {place}: {body}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn cp06_header_set_that_pi_sends_is_refused() -> Fixture {
    let recording = recording()?;
    let texts = |pointer: &str| {
        let list = recording.pointer(pointer).and_then(Value::as_array);
        let texts = list.map(|list| list.iter().filter_map(Value::as_str).collect::<Vec<_>>());
        texts
            .filter(|texts| !texts.is_empty())
            .ok_or(format!("the fixture has no {pointer}"))
    };
    let mut lines = Vec::new();
    for line in texts("/anthropic_beta")? {
        lines.push(line);
    }
    let by_model = recording
        .pointer("/anthropic_beta_by_model")
        .and_then(Value::as_object);
    for model in by_model.ok_or("the fixture has no betas by model")?.keys() {
        lines.extend(texts(&format!("/anthropic_beta_by_model/{model}"))?);
    }
    assert!(lines.len() >= 16, "{lines:?}");
    for request_line in texts("/request")? {
        let (method, target) = request_line
            .split_once(' ')
            .ok_or("a request without a target")?;
        for content_type in texts("/headers/content-type")? {
            for version in texts("/headers/anthropic-version")? {
                for line in &lines {
                    let mut headers: Vec<(&str, &[u8])> = vec![
                        ("content-type", content_type.as_bytes()),
                        ("anthropic-version", version.as_bytes()),
                    ];
                    let mut betas = BTreeSet::new();
                    if *line != "(none)" {
                        headers.push(("anthropic-beta", line.as_bytes()));
                        betas = line.split(',').collect();
                        // It goes with the choice of the user.
                        betas.remove("server-side-fallback-2026-07-01");
                    }
                    let request = Request {
                        method,
                        target,
                        headers: &headers,
                        body: br#"{"model":"claude-opus-5-5"}"#,
                    };
                    let upstream = check(&request).map_err(|refusal| {
                        format!(
                            "pi sends {request_line} with anthropic-beta {line}, and \
                             `policy::llm` refuses it: {refusal}. {AFTER_AN_UPGRADE}"
                        )
                    })?;
                    assert_eq!(upstream.betas, betas, "{line}");
                }
            }
        }
    }
    Ok(())
}
