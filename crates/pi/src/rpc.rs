//! The records of pi 1.10.0, from `docs/json.md`, `docs/rpc-commands.md` and `rpc-types.d.ts`.
//!
//! Every struct names only the fields that are used. serde ignores the others and refuses a
//! repeated one.

use std::borrow::Cow;
use std::fmt;

use piecrust_core::status::{Compacted, Effort, Order, Question, Report};
use piecrust_core::{Block, Effect, Event, MessageEnd, PromptAnswer, makers};
use serde::de::{Deserializer, Error, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::{Rejected, status};

/// Ids are kept or sent back, so they must be short.
const MAX_ID: usize = 1024;
/// Parts of one message. pi's have some tens at most, and an empty one takes many times the bytes
/// of its JSON.
const MAX_PARTS: usize = 4096;
/// How much of an unknown name is reported.
const MAX_NAME: usize = 64;

/// Closing records repeat whole messages and carry nothing that is used. A long run makes them
/// longer than any limit, and skipping them loses nothing.
pub(crate) fn is_summary(start: &[u8]) -> bool {
    [r#"{"type":"agent_end""#, r#"{"type":"turn_end""#]
        .iter()
        .any(|summary| start.starts_with(summary.as_bytes()))
}

pub(crate) fn decode(line: &[u8]) -> Result<Option<Event>, Rejected> {
    let line = std::str::from_utf8(line).map_err(|_| Rejected::NotJson)?;
    // serde also reads a struct from a JSON array.
    if !line.starts_with('{') {
        return Err(Rejected::NotJson);
    }
    let whole = replace_lone_surrogates(line);
    // Reads to the end of the line, so everything below works on valid JSON.
    let kind = match serde_json::from_str::<Record<'_>>(&whole) {
        Ok(record) => record.kind,
        Err(error) if error.is_data() => return Err(Rejected::Malformed("untyped")),
        Err(_) => return Err(Rejected::NotJson),
    };
    let event = match kind.as_ref() {
        "agent_start" => Event::RunStarted,
        "agent_settled" => Event::RunSettled,
        "message_start" => return message_start(&whole),
        "message_update" => return message_update(&whole),
        "message_end" => return message_end(&whole),
        "tool_execution_start" => {
            let record: ToolStart<'_> = parse(&whole, "tool_execution_start")?;
            Event::ToolStarted {
                call: id(record.id, "tool_execution_start")?,
                name: record.name,
                input: record
                    .args
                    .map_or_else(String::new, |args| args.get().to_owned()),
            }
        }
        "tool_execution_update" => {
            let record: ToolUpdate<'_> = parse(&whole, "tool_execution_update")?;
            Event::ToolOutput {
                call: id(record.id, "tool_execution_update")?,
                output: tool_output(record.partial),
            }
        }
        "tool_execution_end" => {
            let record: ToolEnd<'_> = parse(&whole, "tool_execution_end")?;
            Event::ToolFinished {
                call: id(record.id, "tool_execution_end")?,
                output: tool_output(record.result),
                failed: record.failed,
            }
        }
        "extension_error" => {
            let record: ExtensionError = parse(&whole, "extension_error")?;
            Event::Problem(format!("{}: {}", record.path, record.error))
        }
        "extension_ui_request" => return extension_ui(&whole),
        "queue_update" => {
            let record: QueueUpdate = parse(&whole, "queue_update")?;
            Event::QueueHeld {
                steering: record.steering.len().try_into().unwrap_or(u32::MAX),
                follow_up: record.follow_up.len().try_into().unwrap_or(u32::MAX),
            }
        }
        "response" => return response(&whole),
        "agent_end"
        | "turn_start"
        | "turn_end"
        | "entry_appended"
        | "session_info_changed"
        | "summarization_retry_attempt_start"
        | "bash_execution_update" => return Ok(None),
        kind => match status::record(kind, &whole)? {
            Some(report) => Event::Reported(report),
            None => return Err(unknown_name(kind)),
        },
    };
    Ok(Some(event))
}

fn message_start(line: &str) -> Result<Option<Event>, Rejected> {
    let record: MessageRecord<'_> = parse(line, "message_start")?;
    Ok(match role(&record.message)? {
        Role::Assistant => Some(Event::MessageStarted),
        // Reported when they end, as a whole.
        Role::User | Role::Other => None,
    })
}

fn message_end(line: &str) -> Result<Option<Event>, Rejected> {
    const KIND: &str = "message_end";
    let message = parse::<MessageRecord<'_>>(line, KIND)?.message;
    let event = match role(&message)? {
        Role::User => Event::UserMessage(content_text(message.content, false, KIND)?),
        Role::Other => return Ok(None),
        Role::Assistant => {
            let end = match message.stop_reason.as_deref() {
                Some("stop" | "toolUse" | "deferred") => MessageEnd::Complete,
                Some("length" | "aborted") => MessageEnd::Cut,
                Some("error") => MessageEnd::Failed(message.error.unwrap_or_default()),
                Some(unknown) => return Err(unknown_name(unknown)),
                None => return Err(Rejected::Malformed(KIND)),
            };
            let blocks = message
                .content
                .map(|content| parts(content.get(), KIND))
                .transpose()?
                .unwrap_or_default()
                .into_iter()
                .map(|part| block(part, KIND))
                .collect::<Result<_, _>>()?;
            Event::MessageFinished { blocks, end }
        }
    };
    Ok(Some(event))
}

enum Role {
    User,
    Assistant,
    /// Tool results arrive as tool events. The rest has no place on the screen yet.
    Other,
}

fn role(message: &Message<'_>) -> Result<Role, Rejected> {
    match message.role.as_ref() {
        "user" => Ok(Role::User),
        "assistant" => Ok(Role::Assistant),
        "system" | "toolResult" | "custom" | "bashExecution" | "branchSummary"
        | "compactionSummary" => Ok(Role::Other),
        unknown => Err(unknown_name(unknown)),
    }
}

fn message_update(line: &str) -> Result<Option<Event>, Rejected> {
    const KIND: &str = "message_update";
    const MALFORMED: Rejected = Rejected::Malformed(KIND);
    let update = parse::<MessageUpdate<'_>>(line, KIND)?.event;
    let start = |content| {
        let block = update.block.ok_or(MALFORMED)?;
        Ok(Some(Event::BlockStarted { block, content }))
    };
    let finish = |content| {
        let block = update.block.ok_or(MALFORMED)?;
        Ok(Some(Event::BlockFinished { block, content }))
    };
    match update.kind.as_ref() {
        "text_start" => start(Block::Answer(String::new())),
        "thinking_start" => start(Block::Thinking(String::new())),
        "toolcall_start" => start(Block::Tool {
            call: id(update.id.ok_or(MALFORMED)?, KIND)?,
            name: update.tool_name.ok_or(MALFORMED)?,
            input: String::new(),
        }),
        "text_delta" | "thinking_delta" | "toolcall_delta" => Ok(Some(Event::BlockGrew {
            block: update.block.ok_or(MALFORMED)?,
            text: update.delta.ok_or(MALFORMED)?,
        })),
        "text_end" => finish(Block::Answer(update.content.ok_or(MALFORMED)?)),
        "thinking_end" => finish(Block::Thinking(update.content.ok_or(MALFORMED)?)),
        "toolcall_end" => finish(block(update.tool_call.ok_or(MALFORMED)?, KIND)?),
        // pi turns these into message_start and message_end.
        "start" | "done" | "error" => Ok(None),
        unknown => Err(unknown_name(unknown)),
    }
}

fn extension_ui(line: &str) -> Result<Option<Event>, Rejected> {
    const KIND: &str = "extension_ui_request";
    let request: UiRequest<'_> = parse(line, KIND)?;
    Ok(match request.method.as_ref() {
        // Only the tool of our extension that asks the user selects.
        "select" => Some(Event::Asked {
            id: id(request.id, KIND)?,
            question: request.title.unwrap_or_default(),
            choices: request.options.unwrap_or_default(),
        }),
        "confirm" | "input" | "editor" => Some(Event::DialogOpened {
            id: id(request.id, KIND)?,
            title: request.title.unwrap_or_default(),
        }),
        "notify" => request.message.map(Event::Notice),
        "setStatus" => Some(Event::Reported(Report::Note {
            key: id(request.key.ok_or(Rejected::Malformed(KIND))?, KIND)?,
            text: request.text,
        })),
        "setWidget" | "setTitle" | "set_editor_text" => None,
        unknown => return Err(unknown_name(unknown)),
    })
}

fn response(line: &str) -> Result<Option<Event>, Rejected> {
    const KIND: &str = "response";
    let response: Response<'_> = parse(line, KIND)?;
    let error = response.error.unwrap_or_default();
    if matches!(response.id.as_deref(), Some(RECONNECT | TO_EXTENSION)) {
        return Ok(None);
    }
    // As [`encode`] gave it to a prompt.
    if response.id.as_deref() == Some(TO_EXTENSION) {
        return Ok(None);
    }
    let number = response.id.and_then(|id| id.parse().ok());
    let number = number.ok_or(Rejected::Malformed(KIND));
    Ok(match (response.command.as_ref(), response.success) {
        ("prompt", true) => {
            let data = response.data.ok_or(Rejected::Malformed(KIND))?;
            let data: PromptData<'_> = parse(data.get(), KIND)?;
            let answer = match data.disposition.as_ref() {
                "started" => PromptAnswer::Started,
                "queued" => PromptAnswer::Queued,
                "handled" => PromptAnswer::Handled,
                unknown => return Err(unknown_name(unknown)),
            };
            Some(Event::PromptAnswered(number?, answer))
        }
        ("prompt", false) => Some(Event::PromptAnswered(number?, PromptAnswer::Refused(error))),
        ("abort", true) => Some(Event::AbortConfirmed),
        ("bash", true) => {
            let data = response.data.ok_or(Rejected::Malformed(KIND))?;
            Some(shell_done(parse(data.get(), KIND)?))
        }
        ("bash", false) => Some(Event::ShellDone {
            output: error,
            failed: true,
            cancelled: false,
        }),
        // The command says itself that it was stopped.
        ("abort_bash", true) => None,
        // `compaction_end` has said why.
        ("compact", false) => Some(Event::Reported(Report::Compacted(Compacted::Stopped))),
        (command, true) => status::answer(command, response.data)?.map(Event::Reported),
        (command, false) => Some(Event::Problem(format!("{command}: {error}"))),
    })
}

fn shell_done(data: ShellData) -> Event {
    let mut output = data.output;
    let code = data.exit_code.filter(|&code| code != 0);
    if let Some(code) = code {
        output.push_str(&format!("\n종료 코드 {code}"));
    }
    if data.truncated {
        output.insert_str(0, "[길어서 끝부분만 남았습니다]\n");
    }
    Event::ShellDone {
        output,
        failed: code.is_some(),
        cancelled: data.cancelled,
    }
}

pub(crate) fn parse<'a, T: Deserialize<'a>>(
    json: &'a str,
    kind: &'static str,
) -> Result<T, Rejected> {
    serde_json::from_str(json).map_err(|_| Rejected::Malformed(kind))
}

/// The parts of a message, or nothing if there are more than [`MAX_PARTS`].
fn parts<'a>(json: &'a str, kind: &'static str) -> Result<Vec<Part<'a>>, Rejected> {
    struct Few;

    impl<'de> Visitor<'de> for Few {
        type Value = Vec<Part<'de>>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "a list of at most {MAX_PARTS} parts")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut list: A) -> Result<Self::Value, A::Error> {
            let mut parts = Vec::new();
            while let Some(part) = list.next_element()? {
                if parts.len() == MAX_PARTS {
                    return Err(A::Error::invalid_length(MAX_PARTS + 1, &self));
                }
                parts.push(part);
            }
            Ok(parts)
        }
    }

    let mut json = serde_json::Deserializer::from_str(json);
    json.deserialize_seq(Few)
        .map_err(|_| Rejected::Malformed(kind))
}

fn id(id: String, kind: &'static str) -> Result<String, Rejected> {
    if id.len() <= MAX_ID {
        Ok(id)
    } else {
        Err(Rejected::Malformed(kind))
    }
}

fn unknown_name(name: &str) -> Rejected {
    Rejected::Unknown(name.chars().take(MAX_NAME).collect())
}

fn block(part: Part<'_>, kind: &'static str) -> Result<Block, Rejected> {
    match part.kind.as_ref() {
        "text" => Ok(Block::Answer(part.text.ok_or(Rejected::Malformed(kind))?)),
        "thinking" => Ok(Block::Thinking(
            part.thinking.ok_or(Rejected::Malformed(kind))?,
        )),
        "toolCall" => Ok(Block::Tool {
            call: id(part.id.ok_or(Rejected::Malformed(kind))?, kind)?,
            name: part.name.ok_or(Rejected::Malformed(kind))?,
            input: part
                .arguments
                .ok_or(Rejected::Malformed(kind))?
                .get()
                .to_owned(),
        }),
        unknown => Err(unknown_name(unknown)),
    }
}

/// The content of a user message or a tool result: a string, or a list of texts and images. What
/// our extension put beside the words of the user is in parts that name the hook that said it.
pub(crate) fn content_text(
    content: Option<&RawValue>,
    of_hooks: bool,
    kind: &'static str,
) -> Result<String, Rejected> {
    let Some(content) = content.map(RawValue::get) else {
        return Ok(String::new());
    };
    if content.starts_with('"') {
        return parse(content, kind);
    }
    let mut text = String::new();
    for part in parts(content, kind)? {
        if part.hook.is_some() && !of_hooks {
            continue;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        match part.kind.as_ref() {
            "text" => text.push_str(&part.text.unwrap_or_default()),
            other => {
                text.push('[');
                text.extend(other.chars().take(MAX_NAME));
                text.push(']');
            }
        }
    }
    Ok(text)
}

/// A tool may return anything. What has no readable content is shown as the JSON it is: the call
/// has ended either way.
fn tool_output(result: Option<&RawValue>) -> String {
    let Some(result) = result else {
        return String::new();
    };
    parse::<ToolResult<'_>>(result.get(), "tool result")
        .and_then(|result| content_text(result.content, true, "tool result"))
        .unwrap_or_else(|_| result.get().to_owned())
}

/// JavaScript strings may hold half of a surrogate pair, for example where pi cut a text, and
/// `JSON.stringify` writes it as `\ud83d`. serde refuses the whole record for that.
pub(crate) fn replace_lone_surrogates(line: &str) -> Cow<'_, str> {
    if !line.contains("\\ud") && !line.contains("\\uD") {
        return Cow::Borrowed(line);
    }
    let mut whole = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((before, escape)) = rest.split_once('\\') {
        whole.push_str(before);
        // `\u` and four digits, or `\` and one character.
        let pair = escape.split_at_checked(11);
        let (kept, after) = match (surrogate(escape), pair) {
            (Some(Half::High), Some((pair, after)))
                if pair.get(5..6) == Some("\\")
                    && matches!(pair.get(6..).and_then(surrogate), Some(Half::Low)) =>
            {
                (pair, after)
            }
            (Some(_), _) => ("ufffd", escape.get(5..).unwrap_or_default()),
            (None, _) => {
                let one = escape.chars().next().map_or(0, char::len_utf8);
                escape.split_at_checked(one).unwrap_or_default()
            }
        };
        whole.push('\\');
        whole.push_str(kept);
        rest = after;
    }
    whole.push_str(rest);
    Cow::Owned(whole)
}

enum Half {
    High,
    Low,
}

/// Which half `uXXXX` at the start of the text is, if any.
fn surrogate(escape: &str) -> Option<Half> {
    let digits = escape.strip_prefix('u')?.get(..4)?;
    match u32::from_str_radix(digits, 16).ok()? {
        0xd800..=0xdbff => Some(Half::High),
        0xdc00..=0xdfff => Some(Half::Low),
        _ => None,
    }
}

/// In the place of a number, for a prompt that is no word of the user.
const TO_EXTENSION: &str = "piecrust";

/// The id of [`reconnect`]. A prompt has a number.
const RECONNECT: &str = "reconnect";

/// A word of `PieCrust` to its extension, which takes it before the model could see it. No event
/// says what came of it.
pub(crate) fn to_extension(word: &str) -> Vec<u8> {
    line(&Command {
        id: Some(TO_EXTENSION),
        streaming: Some("followUp"),
        message: Some(word),
        ..Command::new("prompt")
    })
}

/// A command of pi's own MCP. It goes to no model, and pi answers it like a prompt.
pub(crate) fn reconnect(server: &str) -> Vec<u8> {
    line(&Command {
        id: Some(RECONNECT),
        message: Some(&format!("/mcp reconnect {server}")),
        ..Command::new("prompt")
    })
}

pub(crate) fn encode(effect: &Effect, images: &[Image]) -> Vec<u8> {
    let images = (!images.is_empty()).then_some(images);
    match effect {
        // During a run the prompt waits for its end. pi ignores the field when none is going on.
        Effect::SendPrompt(number, message) => line(&Command {
            id: Some(&number.to_string()),
            streaming: Some("followUp"),
            message: Some(message),
            images,
            ..Command::new("prompt")
        }),
        Effect::SendSteer(number, message) => line(&Command {
            id: Some(&number.to_string()),
            streaming: Some("steer"),
            message: Some(message),
            images,
            ..Command::new("prompt")
        }),
        Effect::SendUnqueue => line(&Command::new("clear_queue")),
        // pi's abort leaves queued prompts where they are, and they would run with the next one.
        Effect::SendAbort => {
            let mut lines = line(&Command::new("clear_queue"));
            lines.extend(line(&Command::new("abort")));
            lines
        }
        Effect::DismissDialog { id } => line(&Command {
            id: Some(id),
            cancelled: Some(true),
            ..Command::new("extension_ui_response")
        }),
        Effect::AnswerDialog { id, value } => line(&Command {
            id: Some(id),
            value: Some(value),
            ..Command::new("extension_ui_response")
        }),
        Effect::SendShell(command) => line(&Command {
            id: Some("shell"),
            command: Some(command),
            ..Command::new("bash")
        }),
        Effect::SendAbortShell => line(&Command::new("abort_bash")),
        Effect::Order(Order::Model(id)) => line(&Command {
            provider: makers::of(id).map(|maker| maker.id),
            model: Some(id),
            ..Command::new("set_model")
        }),
        Effect::Order(Order::Effort(effort)) => line(&Command {
            level: Some(*effort),
            ..Command::new("set_thinking_level")
        }),
        Effect::Order(Order::Compact) => line(&Command::new("compact")),
        // The state makes no effect of them.
        Effect::Order(
            Order::Plan(_)
            | Order::RefusePlan
            | Order::Fast { .. }
            | Order::Fallback { .. }
            | Order::Advice(_)
            | Order::Limit(_)
            | Order::Search(_)
            | Order::Images(_)
            | Order::Goal { .. }
            | Order::EndGoal,
        ) => Vec::new(),
        Effect::Ask(Question::Models) => line(&Command::new("get_available_models")),
        Effect::Ask(Question::Uses) => {
            let mut lines = line(&Command::new("get_state"));
            lines.extend(line(&Command::new("get_available_thinking_levels")));
            lines
        }
        Effect::Ask(Question::Usage) => line(&Command::new("get_session_stats")),
        Effect::Ask(Question::Commands) => line(&Command::new("get_commands")),
    }
}

fn line(command: &Command<'_>) -> Vec<u8> {
    let mut line = serde_json::to_vec(command).unwrap_or_default();
    line.push(b'\n');
    line
}

/// An image that goes with a prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename = "image")]
pub struct Image {
    #[serde(rename = "mimeType")]
    pub mime: &'static str,
    /// The bytes in base64.
    pub data: String,
}

#[derive(Serialize)]
struct Command<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    images: Option<&'a [Image]>,
    #[serde(rename = "streamingBehavior", skip_serializing_if = "Option::is_none")]
    streaming: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cancelled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<&'static str>,
    #[serde(rename = "modelId", skip_serializing_if = "Option::is_none")]
    model: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<Effort>,
}

impl Command<'_> {
    fn new(kind: &'static str) -> Self {
        Self {
            kind,
            id: None,
            message: None,
            command: None,
            images: None,
            streaming: None,
            cancelled: None,
            value: None,
            provider: None,
            model: None,
            level: None,
        }
    }
}

#[derive(Deserialize)]
struct Record<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
}

#[derive(Deserialize)]
struct MessageRecord<'a> {
    #[serde(borrow)]
    message: Message<'a>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow)]
    role: Cow<'a, str>,
    #[serde(borrow)]
    content: Option<&'a RawValue>,
    #[serde(rename = "stopReason", borrow)]
    stop_reason: Option<Cow<'a, str>>,
    #[serde(rename = "errorMessage")]
    error: Option<String>,
}

/// One content block of any message.
#[derive(Deserialize)]
struct Part<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
    text: Option<String>,
    thinking: Option<String>,
    id: Option<String>,
    name: Option<String>,
    #[serde(borrow)]
    arguments: Option<&'a RawValue>,
    #[serde(borrow)]
    hook: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct MessageUpdate<'a> {
    #[serde(rename = "assistantMessageEvent", borrow)]
    event: Update<'a>,
}

#[derive(Deserialize)]
struct Update<'a> {
    #[serde(rename = "type", borrow)]
    kind: Cow<'a, str>,
    #[serde(rename = "contentIndex")]
    block: Option<u32>,
    delta: Option<String>,
    content: Option<String>,
    id: Option<String>,
    #[serde(rename = "toolName")]
    tool_name: Option<String>,
    #[serde(rename = "toolCall", borrow)]
    tool_call: Option<Part<'a>>,
}

#[derive(Deserialize)]
struct ToolStart<'a> {
    #[serde(rename = "toolCallId")]
    id: String,
    #[serde(rename = "toolName")]
    name: String,
    #[serde(borrow)]
    args: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct ToolUpdate<'a> {
    #[serde(rename = "toolCallId")]
    id: String,
    #[serde(rename = "partialResult", borrow)]
    partial: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct ToolEnd<'a> {
    #[serde(rename = "toolCallId")]
    id: String,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    #[serde(rename = "isError")]
    failed: bool,
}

#[derive(Deserialize)]
struct ToolResult<'a> {
    #[serde(borrow)]
    content: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct QueueUpdate {
    steering: Vec<IgnoredAny>,
    #[serde(rename = "followUp")]
    follow_up: Vec<IgnoredAny>,
}

#[derive(Deserialize)]
struct ExtensionError {
    #[serde(rename = "extensionPath")]
    path: String,
    error: String,
}

#[derive(Deserialize)]
struct UiRequest<'a> {
    id: String,
    #[serde(borrow)]
    method: Cow<'a, str>,
    title: Option<String>,
    options: Option<Vec<String>>,
    message: Option<String>,
    #[serde(rename = "statusKey")]
    key: Option<String>,
    #[serde(rename = "statusText")]
    text: Option<String>,
}

#[derive(Deserialize)]
struct Response<'a> {
    #[serde(default, borrow)]
    id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    command: Cow<'a, str>,
    success: bool,
    error: Option<String>,
    #[serde(borrow)]
    data: Option<&'a RawValue>,
}

/// The result of a command of the user.
#[derive(Deserialize)]
struct ShellData {
    output: String,
    #[serde(rename = "exitCode")]
    exit_code: Option<i64>,
    cancelled: bool,
    truncated: bool,
}

#[derive(Deserialize)]
struct PromptData<'a> {
    #[serde(borrow)]
    disposition: Cow<'a, str>,
}
