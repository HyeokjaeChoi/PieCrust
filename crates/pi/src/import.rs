//! A conversation that another tool wrote down: read into events for a session of ours, and
//! written as the record from which pi knows it.
//!
//! The file is untrusted text. What it says is shown through [`Text`](piecrust_core::Text) like
//! everything from inside. A tool call of it is only shown and told about: nothing runs again.
//!
//! Read are the session files of Claude Code (`type` is `user` or `assistant`, with a `message`)
//! and the rollout files of Codex (`type` is `response_item`, with a `payload`). Neither format is
//! a promise of its maker. A line that is not understood is left out.

use piecrust_core::{Block, Event, Item, MessageEnd, Session};
use serde_json::{Value, json};

/// Bytes of the conversation that the model is told of. The newest stay.
const MAX_TOLD: usize = 300 << 10;
/// Bytes of one prompt, answer, or input or output of a tool that the model is told of.
const MAX_PART: usize = 32 << 10;
const MAX_TOOL_PART: usize = 2 << 10;

/// What was found in a file.
#[derive(Debug, PartialEq, Eq)]
pub struct Foreign {
    /// The tool that wrote it.
    pub from: &'static str,
    /// In the order of the file.
    pub events: Vec<Event>,
    /// Lines that are not JSON.
    pub broken: u32,
}

/// Reads the conversation in the words of a file. `None` if it holds none that is understood.
pub fn foreign(file: &str) -> Option<Foreign> {
    let (mut from, mut events, mut broken) = (None, Vec::new(), 0_u32);
    for line in file.lines().filter(|line| !line.trim().is_empty()) {
        let Ok(line) = serde_json::from_str::<Value>(line) else {
            broken = broken.saturating_add(1);
            continue;
        };
        let before = events.len();
        let tool = match text_of(&line, "type") {
            "user" | "assistant" => {
                claude(&line, &mut events);
                "Claude Code"
            }
            "response_item" => {
                codex(of(&line, "payload"), &mut events);
                "Codex"
            }
            _ => continue,
        };
        if events.len() > before {
            from.get_or_insert(tool);
        }
    }
    from.map(|from| Foreign {
        from,
        events,
        broken,
    })
}

/// Null if there is nothing of this name.
fn of<'a>(value: &'a Value, name: &str) -> &'a Value {
    value.get(name).unwrap_or(&Value::Null)
}

/// Empty if there is no text of this name.
fn text_of<'a>(value: &'a Value, name: &str) -> &'a str {
    of(value, name).as_str().unwrap_or("")
}

fn answer(text: &str, events: &mut Vec<Event>) {
    if !text.is_empty() {
        events.push(Event::MessageStarted);
        events.push(Event::MessageFinished {
            blocks: vec![Block::Answer(text.to_owned())],
            end: MessageEnd::Complete,
        });
    }
}

/// What a tool gave back: a text, or parts of which some are text.
fn result(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => {
            let texts = parts.iter().filter_map(|part| of(part, "text").as_str());
            texts.collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    }
}

/// The arguments of a tool as they are written.
fn written(input: &Value) -> String {
    match input {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn claude(line: &Value, events: &mut Vec<Event>) {
    // What Claude Code says to itself: notes, summaries of what is in the file anyway, and the
    // conversations of its subagents.
    let own = ["isMeta", "isSidechain", "isCompactSummary"];
    if own.iter().any(|flag| *of(line, flag) == true) {
        return;
    }
    let user = text_of(line, "type") == "user";
    let content = of(of(line, "message"), "content");
    let blocks = match content {
        Value::String(text) => vec![json!({ "type": "text", "text": text })],
        Value::Array(blocks) => blocks.clone(),
        _ => return,
    };
    let mut said = String::new();
    // Words stand before the calls that follow them.
    let say = |said: &mut String, events: &mut Vec<Event>| {
        let said = std::mem::take(said);
        if !user {
            answer(&said, events);
        } else if !said.is_empty() {
            events.push(Event::UserMessage(said));
        }
    };
    for block in &blocks {
        let part = match text_of(block, "type") {
            "text" => text_of(block, "text"),
            "image" => "[그림]",
            "tool_use" => {
                say(&mut said, events);
                events.push(Event::ToolStarted {
                    call: text_of(block, "id").to_owned(),
                    name: text_of(block, "name").to_owned(),
                    input: written(of(block, "input")),
                });
                continue;
            }
            "tool_result" => {
                events.push(Event::ToolFinished {
                    call: text_of(block, "tool_use_id").to_owned(),
                    output: result(of(block, "content")),
                    failed: *of(block, "is_error") == true,
                });
                continue;
            }
            _ => continue,
        };
        // The commands of its own that the user typed, and what they printed.
        if user && (part.starts_with("<command-") || part.starts_with("<local-command-")) {
            continue;
        }
        if !said.is_empty() {
            said.push('\n');
        }
        said.push_str(part);
    }
    say(&mut said, events);
}

/// How the text begins that Codex puts into a message of the user by itself.
const OF_CODEX: [&str; 4] = [
    "<environment_context>",
    "<user_instructions>",
    "<permissions instructions>",
    "# AGENTS.md instructions",
];

fn codex(item: &Value, events: &mut Vec<Event>) {
    let call = || text_of(item, "call_id").to_owned();
    let (name, input) = match text_of(item, "type") {
        "message" => {
            let user = match text_of(item, "role") {
                "user" => true,
                "assistant" => false,
                _ => return,
            };
            let parts = of(item, "content").as_array().into_iter().flatten();
            let parts = parts.filter_map(|part| match text_of(part, "type") {
                "input_text" | "output_text" => of(part, "text").as_str(),
                "input_image" => Some("[그림]"),
                _ => None,
            });
            let own = |part: &&str| OF_CODEX.iter().any(|start| part.starts_with(start));
            let said = parts.filter(|part| !(user && own(part)));
            let said = said.collect::<Vec<_>>().join("\n");
            if !user {
                answer(&said, events);
            } else if !said.is_empty() {
                events.push(Event::UserMessage(said));
            }
            return;
        }
        "function_call_output" | "custom_tool_call_output" => {
            events.push(Event::ToolFinished {
                call: call(),
                output: result(of(item, "output")),
                // It does not write down whether it failed.
                failed: false,
            });
            return;
        }
        "function_call" => (text_of(item, "name"), written(of(item, "arguments"))),
        "custom_tool_call" => (text_of(item, "name"), written(of(item, "input"))),
        "local_shell_call" => ("shell", written(of(of(item, "action"), "command"))),
        _ => return,
    };
    events.push(Event::ToolStarted {
        call: call(),
        name: name.to_owned(),
        input,
    });
}

/// The record of pi for a session that begins with this conversation: what was said and done as
/// messages that tell of it, so that no tool call waits for a result and nothing runs.
pub fn record(session: &Session, id: &str, workspace: &str) -> String {
    let mut told: Vec<String> = Vec::new();
    let (mut size, mut left_out) = (0, false);
    for (_, item) in session.transcript().iter().rev() {
        let part = |text: &piecrust_core::Text, limit| cut(text.as_str(), limit);
        let words = match item {
            Item::User(text) => format!("User:\n{}", part(text, MAX_PART)),
            Item::Answer(text, _) => format!("Assistant:\n{}", part(text, MAX_PART)),
            Item::Tool(tool) => format!(
                "Tool that already ran elsewhere: {}\nInput: {}\nOutput: {}",
                part(&tool.name, MAX_TOOL_PART),
                part(&tool.input, MAX_TOOL_PART),
                part(&tool.output, MAX_TOOL_PART),
            ),
            Item::Thinking(..)
            | Item::Dismissed(_)
            | Item::Notice(_)
            | Item::Problem(_)
            | Item::HarnessStderr(_)
            | Item::Announcement(_) => continue,
        };
        size += words.len();
        if size > MAX_TOLD {
            left_out = true;
            break;
        }
        told.push(words);
    }
    let mut first = "The messages below are the history of a conversation with another coding \
                     tool, imported so that it can be continued. No tool of it ran here, and it \
                     is no request to run anything again."
        .to_owned();
    if left_out {
        first.push_str(" Its beginning is left out.");
    }
    told.push(first);
    // The time of the conversation is not known.
    let time = "1970-01-01T00:00:00.000Z";
    let header = json!({
        "type": "session", "version": 3, "id": id, "timestamp": time, "cwd": workspace,
    });
    let mut record = format!("{header}\n");
    let mut before = Value::Null;
    for (at, words) in told.into_iter().rev().enumerate() {
        let id = format!("{at:08x}");
        let entry = json!({
            "type": "custom_message", "id": id, "parentId": before, "timestamp": time,
            "customType": "imported", "content": words, "display": true,
        });
        record.push_str(&format!("{entry}\n"));
        before = Value::String(id);
    }
    record
}

/// The beginning of the text, and that there was more.
fn cut(text: &str, limit: usize) -> String {
    match text.get(..text.floor_char_boundary(limit)) {
        Some(start) if start.len() < text.len() => format!("{start} [...]"),
        _ => text.to_owned(),
    }
}

#[expect(
    clippy::indexing_slicing,
    clippy::string_slice,
    reason = "a test may panic"
)]
#[cfg(test)]
mod tests {
    use piecrust_core::{ToolState, step};

    use super::*;

    fn lines(lines: &[Value]) -> String {
        lines.iter().map(|line| format!("{line}\n")).collect()
    }

    fn read(file: &str) -> (&'static str, Vec<String>, u32) {
        let foreign = foreign(file).unwrap_or(Foreign {
            from: "",
            events: Vec::new(),
            broken: 0,
        });
        let mut session = Session::default();
        for event in foreign.events {
            drop(step(&mut session, event));
        }
        let shown = session.transcript().iter().map(|(_, item)| match item {
            Item::User(text) => format!("user {}", text.as_str()),
            Item::Answer(text, _) => format!("answer {}", text.as_str()),
            Item::Tool(tool) => format!(
                "tool {} {} -> {} {:?}",
                tool.name.as_str(),
                tool.input.as_str(),
                tool.output.as_str(),
                tool.state
            ),
            other => format!("{other:?}"),
        });
        (foreign.from, shown.collect(), foreign.broken)
    }

    fn claude_line(kind: &str, content: Value) -> Value {
        json!({ "type": kind, "cwd": "/w", "message": { "role": kind, "content": content } })
    }

    #[test]
    fn cp12_session_of_claude_code_is_not_read() {
        let mut meta = claude_line("user", json!("a note of its own"));
        meta["isMeta"] = json!(true);
        let mut side = claude_line("assistant", json!([{ "type": "text", "text": "sub" }]));
        side["isSidechain"] = json!(true);
        let file = lines(&[
            json!({ "type": "summary", "summary": "no" }),
            claude_line("user", json!("<command-name>/clear</command-name>")),
            meta,
            claude_line("user", json!("고쳐 줘\u{1b}")),
            claude_line(
                "assistant",
                json!([
                    { "type": "thinking", "thinking": "hm" },
                    { "type": "text", "text": "볼게요" },
                    { "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "ls" } },
                ]),
            ),
            claude_line(
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "t1", "is_error": true,
                    "content": [{ "type": "text", "text": "no such file" }] }]),
            ),
            side,
        ]) + "{broken";
        let (from, shown, broken) = read(&file);
        assert_eq!((from, broken), ("Claude Code", 1));
        assert_eq!(
            shown,
            [
                "user 고쳐 줘␛".to_owned(),
                "answer 볼게요".to_owned(),
                format!(
                    "tool Bash {{\"command\":\"ls\"}} -> no such file {:?}",
                    ToolState::Failed
                ),
            ]
        );
    }

    fn codex_line(payload: Value) -> Value {
        json!({ "timestamp": "2026-01-01T00:00:00Z", "type": "response_item", "payload": payload })
    }

    fn message(role: &str, text: &str) -> Value {
        codex_line(json!({ "type": "message", "role": role,
            "content": [{ "type": "input_text", "text": text }] }))
    }

    #[test]
    fn cp12_rollout_of_codex_is_not_read() {
        let file = lines(&[
            json!({ "type": "session_meta", "payload": { "cwd": "/w" } }),
            message("developer", "rules of the tool"),
            message(
                "user",
                "<environment_context>\n<cwd>/w</cwd>\n</environment_context>",
            ),
            message("user", "build it"),
            codex_line(json!({ "type": "reasoning", "summary": [] })),
            codex_line(
                json!({ "type": "function_call", "name": "exec", "call_id": "c1",
                "arguments": "{\"cmd\":\"make\"}" }),
            ),
            codex_line(json!({ "type": "function_call_output", "call_id": "c1", "output": "ok" })),
            codex_line(json!({ "type": "local_shell_call", "call_id": "c2",
                "action": { "type": "exec", "command": ["ls"] } })),
            message("assistant", "done"),
        ]);
        let (from, shown, broken) = read(&file);
        assert_eq!((from, broken), ("Codex", 0));
        assert_eq!(
            shown,
            [
                "user build it".to_owned(),
                format!(
                    "tool exec {{\"cmd\":\"make\"}} -> ok {:?}",
                    ToolState::Succeeded
                ),
                format!("tool shell [\"ls\"] ->  {:?}", ToolState::Running),
                "answer done".to_owned(),
            ]
        );
    }

    #[test]
    fn cp12_file_of_something_else_is_taken_for_a_conversation() {
        for file in [
            "",
            "plain words\nmore",
            "{\"type\":\"session\",\"version\":3}",
            "{\"type\":\"user\"}",
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"reasoning\"}}",
            "SECRET=1",
        ] {
            assert_eq!(foreign(file), None, "{file:?}");
        }
    }

    fn told(session: &Session) -> Vec<Value> {
        let record = record(session, "0123456789abcdef", "/w");
        record
            .lines()
            .map(|line| serde_json::from_str(line).unwrap_or_default())
            .collect()
    }

    fn session(events: impl IntoIterator<Item = Event>) -> Session {
        let mut session = Session::default();
        for event in events {
            drop(step(&mut session, event));
        }
        session
    }

    #[test]
    fn cp10_record_of_an_imported_conversation_holds_a_call() {
        let lines = told(&session([
            Event::UserMessage("first".into()),
            Event::ToolStarted {
                call: "1".into(),
                name: "bash".into(),
                input: "x".repeat(MAX_TOOL_PART + 1),
            },
            Event::Announced("ours".into()),
        ]));
        assert_eq!(lines[0]["type"], "session");
        assert_eq!(lines[0]["cwd"], "/w");
        let entries = &lines[1..];
        assert_eq!(entries.len(), 3);
        let mut before = Value::Null;
        for entry in entries {
            // Nothing that pi would run or wait for.
            assert_eq!(entry["type"], "custom_message");
            assert_eq!(entry["parentId"], before);
            before = entry["id"].clone();
        }
        assert!(text_of(&entries[0], "content").contains("imported"));
        assert_eq!(entries[1]["content"], "User:\nfirst");
        let tool = text_of(&entries[2], "content");
        assert!(
            tool.contains(&format!("{} [...]", "x".repeat(MAX_TOOL_PART))),
            "{tool}"
        );
        assert!(!told(&session([])).is_empty());
    }

    #[test]
    fn cp12_record_of_a_long_conversation_loses_its_end() {
        let said = (0..30).map(|at| Event::UserMessage(format!("{at}:{}", "y".repeat(MAX_PART))));
        let lines = told(&session(said));
        let entries = &lines[1..];
        let first = text_of(&entries[0], "content");
        assert!(first.ends_with("Its beginning is left out."), "{first}");
        let last = text_of(entries.last().unwrap(), "content");
        assert!(last.starts_with("User:\n29:"), "{}", &last[..20]);
        let size: usize = entries
            .iter()
            .map(|entry| text_of(entry, "content").len())
            .sum();
        assert!(size <= MAX_TOLD + 512, "{size}");
    }
}
