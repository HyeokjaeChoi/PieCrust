//! The messages of MCP: what pi may send to PieCrust, what PieCrust sends to a server, and what
//! it reads from the answer.
//!
//! Nothing is copied through. Each message is written new, from constants and from what was
//! understood, so a field that nobody knows ends here in both directions.

use super::call::Permitted;
use super::tools::Tools;
use crate::display::DisplayText;
use crate::llm::{Json, parse, quote, write};

/// Longest request from inside.
pub const MAX_REQUEST: usize = 128 << 10;
/// Longest ID of a request from inside, as JSON.
const MAX_ID: usize = 128;
/// Characters of a server's text that are shown to the user.
const MAX_REASON: usize = 300;
/// The revision without sessions.
const NEW: &str = "2026-07-28";
/// Those with `initialize`, the newest first.
const OLD: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
/// Codes that only a server of the new revision answers: headers that do not match the body, a
/// missing capability, a revision that it does not speak.
const NEW_ERRORS: [&str; 3] = ["-32020", "-32021", "-32022"];
const CLIENT: &str = concat!(
    r#"{"name":"PieCrust","version":""#,
    env!("CARGO_PKG_VERSION"),
    r#""}"#
);

/// The ID that pi has given a request, as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Id(String);

/// What pi asks PieCrust for.
pub enum Inside<'a> {
    Initialize(Id, &'static str),
    Ping(Id),
    ListTools(Id),
    Call(Id, Params<'a>),
    /// pi does not wait for this one any more.
    Cancelled(Id),
    /// Nobody waits for an answer, and nobody gets to read it.
    Notification,
}

/// What a `tools/call` came with. [`super::call::decide`] reads it.
pub struct Params<'a>(pub(super) Json<'a>);

/// Reads one request. An error is the answer to it.
pub fn inside(body: &str) -> Result<Inside<'_>, String> {
    let nobody = Id("null".to_owned());
    if body.len() > MAX_REQUEST {
        return Err(error(&nobody, -32600, "the request is too long"));
    }
    let Ok(message) = parse(body) else {
        return Err(error(&nobody, -32700, "the request is not understood"));
    };
    // A list is a batch, which the revisions of today do not have.
    let Json::Object(members) = message else {
        return Err(error(&nobody, -32600, "the request is not one message"));
    };
    let (mut id, mut method, mut params) = (None, None, None);
    for (name, value) in members {
        match name.as_str() {
            "id" => id = Some(value),
            "method" => method = Some(value),
            "params" => params = Some(value),
            _ => {}
        }
    }
    let Some(Json::Text(method)) = method else {
        return Err(error(&nobody, -32600, "the request names no method"));
    };
    let Some(id) = id else {
        let cancelled = method == "notifications/cancelled";
        let of = params.and_then(|params| member(params, "requestId"));
        let of = of.as_ref().and_then(read_id).filter(|_| cancelled);
        return Ok(of.map_or(Inside::Notification, Inside::Cancelled));
    };
    let Some(id) = read_id(&id) else {
        return Err(error(&nobody, -32600, "the ID is no short text or number"));
    };
    match method.as_str() {
        "initialize" => {
            let asked = params.and_then(|params| member(params, "protocolVersion"));
            let asked = asked.as_ref().and_then(text);
            Ok(Inside::Initialize(id, known(asked).unwrap_or(OLD[0])))
        }
        "ping" => Ok(Inside::Ping(id)),
        "tools/list" => Ok(Inside::ListTools(id)),
        "tools/call" => Ok(Inside::Call(id, Params(params.unwrap_or(Json::Null)))),
        _ => Err(error(&id, -32601, "PieCrust does not pass this method on")),
    }
}

fn known(revision: Option<&str>) -> Option<&'static str> {
    OLD.into_iter().find(|known| Some(*known) == revision)
}

fn read_id(id: &Json<'_>) -> Option<Id> {
    let (Json::Text(_) | Json::Number(_)) = id else {
        return None;
    };
    let mut text = String::new();
    write(id, &mut text);
    (text.len() <= MAX_ID).then_some(Id(text))
}

fn error(id: &Id, code: i32, reason: &str) -> String {
    let mut text = format!(
        r#"{{"jsonrpc":"2.0","id":{},"error":{{"code":{code},"message":"#,
        id.0
    );
    quote(reason, &mut text);
    text.push_str("}}");
    text
}

/// The answer to a request, with a result that this module or its neighbours have written.
fn answer(id: &Id, result: &str) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{},"result":{result}}}"#, id.0)
}

impl Id {
    /// PieCrust speaks for the server: it has tools, and nothing else is known of it.
    pub fn initialized(&self, revision: &'static str) -> String {
        let version = env!("CARGO_PKG_VERSION");
        let result = format!(
            r#"{{"protocolVersion":"{revision}","capabilities":{{"tools":{{}}}},"serverInfo":{{"name":"PieCrust","version":"{version}"}}}}"#
        );
        answer(self, &result)
    }

    pub fn pong(&self) -> String {
        answer(self, "{}")
    }

    pub fn tools(&self, tools: &Tools) -> String {
        answer(self, &tools.to_json())
    }

    /// The whole request has failed. `reason` is for the model and for pi's log.
    pub fn failed(&self, reason: &str) -> String {
        error(self, -32603, reason)
    }

    /// The end of a call, as [`Called::result`] or [`refusal`] have written it.
    pub fn called(&self, result: &str) -> String {
        answer(self, result)
    }
}

/// The result of a call that PieCrust itself has something to say about.
pub fn refusal(text: &str) -> String {
    let mut result = r#"{"content":[{"type":"text","text":"#.to_owned();
    quote(text, &mut result);
    result.push_str(r#"}],"isError":true}"#);
    result
}

// ---------------------------------------------------------------------------------------
// To the server
// ---------------------------------------------------------------------------------------

/// How a server is spoken to. It is chosen before the first call and stays for the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revision {
    /// Each request stands alone.
    New,
    /// After `initialize`, in the revision that the server named.
    Old(&'static str),
}

/// A message to the server, and what its headers say of it. Only this module writes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    body: String,
    method: &'static str,
    name: Option<String>,
}

impl Request {
    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn method(&self) -> &'static str {
        self.method
    }

    /// The name of the tool, for a call.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

impl Revision {
    /// For the header `MCP-Protocol-Version`.
    pub fn header(self) -> &'static str {
        match self {
            Self::New => NEW,
            Self::Old(revision) => revision,
        }
    }

    pub fn list_tools(self, id: u64, cursor: Option<&str>) -> Request {
        let mut params = String::new();
        if let Some(cursor) = cursor {
            params.push_str(r#""cursor":"#);
            quote(cursor, &mut params);
        }
        self.request(id, "tools/list", params, None)
    }

    /// The one way to a `tools/call`.
    pub fn call(self, id: u64, call: &impl Permitted) -> Request {
        let call = call.call();
        let mut params = r#""name":"#.to_owned();
        quote(call.tool().as_str(), &mut params);
        params.push_str(r#","arguments":"#);
        params.push_str(call.arguments());
        let name = Some(call.tool().as_str().to_owned());
        self.request(id, "tools/call", params, name)
    }

    fn request(
        self,
        id: u64,
        method: &'static str,
        mut params: String,
        name: Option<String>,
    ) -> Request {
        if self == Self::New {
            let comma = if params.is_empty() { "" } else { "," };
            params.push_str(&format!(
                r#"{comma}"_meta":{{"io.modelcontextprotocol/protocolVersion":"{NEW}","io.modelcontextprotocol/clientInfo":{CLIENT},"io.modelcontextprotocol/clientCapabilities":{{}}}}"#
            ));
        }
        let body =
            format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{{{params}}}}}"#);
        Request { body, method, name }
    }
}

/// The first message to a server of an old revision. No capability, so it may ask for nothing.
pub fn initialize(id: u64) -> Request {
    let newest = OLD[0];
    Request {
        body: format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"initialize","params":{{"protocolVersion":"{newest}","capabilities":{{}},"clientInfo":{CLIENT}}}}}"#
        ),
        method: "initialize",
        name: None,
    }
}

/// The second one. It has no answer.
pub fn initialized() -> Request {
    Request {
        body: r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_owned(),
        method: "notifications/initialized",
        name: None,
    }
}

// ---------------------------------------------------------------------------------------
// From the server
// ---------------------------------------------------------------------------------------

/// What one message of a server is to the request with an ID.
enum Response<'a> {
    Result(Vec<(String, Json<'a>)>),
    /// The code as written, and the server's words, safe to draw.
    Error(String, String),
    /// Not the answer: another ID, a request, a notification, or nothing that is understood.
    Other,
}

fn response(message: &str, id: u64) -> Response<'_> {
    let Ok(Json::Object(members)) = parse(message) else {
        return Response::Other;
    };
    let (mut ours, mut result, mut error) = (false, None, None);
    for (name, value) in members {
        match (name.as_str(), value) {
            ("id", Json::Number(number)) => ours = number == id.to_string(),
            ("result", value) => result = Some(value),
            ("error", value) => error = Some(value),
            // A server that asks for something uses IDs of its own, which can be the same.
            ("method", _) => return Response::Other,
            _ => {}
        }
    }
    match (ours, result, error) {
        (true, Some(Json::Object(result)), None) => Response::Result(result),
        (true, None, Some(Json::Object(error))) => {
            let (mut code, mut message) = (String::new(), String::new());
            for (name, value) in error {
                match (name.as_str(), value) {
                    ("code", Json::Number(number)) => code = number.to_owned(),
                    ("message", Json::Text(text)) => message = reason(&text),
                    _ => {}
                }
            }
            Response::Error(code, message)
        }
        _ => Response::Other,
    }
}

/// A server's text for the user: one line, short, and safe to draw.
pub fn reason(untrusted: &str) -> String {
    let start: String = untrusted.chars().take(MAX_REASON).collect();
    DisplayText::new(&start).as_str().replace('\n', " ")
}

/// Whether only a server of the new revision answers a request like this.
pub fn speaks_new(message: &str, id: u64) -> bool {
    matches!(response(message, id), Response::Error(code, _) if NEW_ERRORS.contains(&code.as_str()))
}

/// The revision in which a server has answered [`initialize`]. An error is a reason for the user.
pub fn chosen(message: &str, id: u64) -> Option<Result<Revision, String>> {
    match response(message, id) {
        Response::Result(result) => {
            let revision = result
                .iter()
                .find_map(|(name, value)| text(value).filter(|_| name == "protocolVersion"));
            let unknown = || "서버가 모르는 판의 MCP를 말합니다".to_owned();
            Some(known(revision).map(Revision::Old).ok_or_else(unknown))
        }
        Response::Error(_, reason) => Some(Err(reason)),
        Response::Other => None,
    }
}

/// Takes one page of tools, and says where the next one is. An error is a reason for the user.
pub fn page(message: &str, id: u64, tools: &mut Tools) -> Option<Result<Option<String>, String>> {
    match response(message, id) {
        Response::Result(result) => {
            let (mut listed, mut next) = (None, None);
            for (name, value) in result {
                match (name.as_str(), value) {
                    ("tools", Json::List(list)) => listed = Some(list),
                    ("nextCursor", Json::Text(cursor)) => next = Some(cursor),
                    _ => {}
                }
            }
            let Some(listed) = listed else {
                return Some(Err("서버의 답에 도구 목록이 없습니다".to_owned()));
            };
            tools.add(listed);
            Some(Ok(next))
        }
        Response::Error(_, reason) => Some(Err(reason)),
        Response::Other => None,
    }
}

/// The answer to a `tools/call`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    /// The server says that it did not do it: its words, for the user.
    pub failed: Option<String>,
    /// For pi, as [`Id::called`] takes it.
    pub result: String,
}

/// Reads the answer to a call. `None` if this message is not the answer, or one of a kind that
/// says nothing about what the server has done.
pub fn called(message: &str, id: u64) -> Option<Called> {
    let result = match response(message, id) {
        Response::Result(result) => result,
        Response::Error(_, reason) => return Some(failed(&reason, &reason)),
        Response::Other => return None,
    };
    let (mut content, mut structured, mut is_error) = (Vec::new(), None, false);
    for (name, value) in result {
        match (name.as_str(), value) {
            ("content", Json::List(list)) => content = list,
            ("structuredContent", value @ Json::Object(_)) => structured = Some(value),
            ("isError", Json::Bool(yes)) => is_error = yes,
            ("resultType", Json::Text(kind)) if kind == "complete" => {}
            ("resultType", Json::Text(kind)) if kind == "input_required" => {
                return Some(failed(
                    "서버가 입력을 더 요구합니다",
                    "it asks for more input, which PieCrust does not give",
                ));
            }
            ("content" | "structuredContent" | "isError" | "resultType", _) => return None,
            _ => {}
        }
    }
    let mut words = None;
    let mut result = r#"{"content":["#.to_owned();
    for (at, block) in content.into_iter().enumerate() {
        if at > 0 {
            result.push(',');
        }
        let block = Block::read(block)?;
        if let Block::Text(text) = &block {
            words = words.or_else(|| Some(reason(text)));
        }
        block.write(&mut result);
    }
    result.push(']');
    if let Some(structured) = structured {
        result.push_str(r#","structuredContent":"#);
        write(&structured, &mut result);
    }
    result.push_str(&format!(r#","isError":{is_error}}}"#));
    let failed = is_error.then(|| words.unwrap_or_default());
    Some(Called { failed, result })
}

fn failed(user: &str, model: &str) -> Called {
    Called {
        failed: Some(user.to_owned()),
        result: refusal(&format!("The server did not do it: {model}")),
    }
}

/// One part of a result. A link or a resource goes inside as text: nobody opens it, and pi writes
/// no file for it.
enum Block {
    Text(String),
    /// An image or a sound: which of the two, its type and its Base64.
    Media(&'static str, String, String),
}

impl Block {
    fn read(block: Json<'_>) -> Option<Self> {
        let Json::Object(members) = block else {
            return None;
        };
        let (mut kind, mut texts, mut resource) = (String::new(), Vec::new(), None);
        for (name, value) in members {
            match (name.as_str(), value) {
                ("type", Json::Text(text)) => kind = text,
                ("resource", Json::Object(members)) => resource = Some(members),
                (_, Json::Text(text)) => texts.push((name, text)),
                _ => {}
            }
        }
        if let Some(members) = resource.filter(|_| kind == "resource") {
            let text = |(name, value)| match value {
                Json::Text(text) => Some((name, text)),
                Json::Null | Json::Bool(_) | Json::Number(_) | Json::List(_) | Json::Object(_) => {
                    None
                }
            };
            texts = members.into_iter().filter_map(text).collect();
        }
        let mut take = |wanted: &str| {
            let at = texts.iter().position(|(name, _)| name == wanted)?;
            Some(texts.swap_remove(at).1)
        };
        Some(match kind.as_str() {
            "text" => Self::Text(take("text")?),
            "image" | "audio" => {
                let (data, mime) = (take("data")?, take("mimeType")?);
                let base64 = |byte: u8| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte);
                let named = |byte: u8| byte.is_ascii_alphanumeric() || b"/.+-".contains(&byte);
                if !data.bytes().all(base64) || !mime.bytes().all(named) {
                    return None;
                }
                let kind = if kind == "image" { "image" } else { "audio" };
                Self::Media(kind, mime, data)
            }
            "resource_link" => {
                let (uri, name) = (take("uri")?, take("name").unwrap_or_default());
                Self::Text(format!("[link \"{name}\" {uri}]"))
            }
            "resource" => match (take("uri")?, take("text")) {
                (uri, Some(text)) => Self::Text(format!("[{uri}]\n{text}")),
                (uri, None) => Self::Text(format!("[{uri}: PieCrust passes on no binary file]")),
            },
            _ => Self::Text("[PieCrust does not know this kind of content]".to_owned()),
        })
    }

    fn write(&self, out: &mut String) {
        match self {
            Self::Text(text) => {
                out.push_str(r#"{"type":"text","text":"#);
                quote(text, out);
            }
            Self::Media(kind, mime, data) => {
                out.push_str(&format!(r#"{{"type":"{kind}","mimeType":"{mime}","data":"#));
                quote(data, out);
            }
        }
        out.push('}');
    }
}

fn member<'a>(object: Json<'a>, wanted: &str) -> Option<Json<'a>> {
    let Json::Object(members) = object else {
        return None;
    };
    let found = members.into_iter().find(|(name, _)| name == wanted);
    found.map(|(_, value)| value)
}

fn text<'a>(value: &'a Json<'_>) -> Option<&'a str> {
    match value {
        Json::Text(text) => Some(text),
        Json::Null | Json::Bool(_) | Json::Number(_) | Json::List(_) | Json::Object(_) => None,
    }
}

// ---------------------------------------------------------------------------------------
// A stream of events
// ---------------------------------------------------------------------------------------

/// Takes the messages out of `text/event-stream`, as they arrive. Everything but the data is left
/// out: an event's ID is only good for going on with a stream that broke, which PieCrust does not.
#[derive(Debug, Default)]
pub struct Events {
    line: Vec<u8>,
    data: Vec<u8>,
    /// The last byte was `\r`, so a `\n` now belongs to it.
    returned: bool,
}

impl Events {
    /// The messages that end in this piece.
    pub fn read(&mut self, piece: &[u8]) -> Vec<String> {
        let mut messages = Vec::new();
        for &byte in piece {
            let second = byte == b'\n' && self.returned;
            self.returned = byte == b'\r';
            if second {
                continue;
            }
            if !matches!(byte, b'\r' | b'\n') {
                self.line.push(byte);
                continue;
            }
            let line = std::mem::take(&mut self.line);
            if line.is_empty() {
                let data = std::mem::take(&mut self.data);
                // What is no text is no message either.
                messages.extend(String::from_utf8(data).ok().filter(|data| !data.is_empty()));
            } else if let Some(value) = line.strip_prefix(b"data:") {
                self.data.extend(value);
                self.data.push(b'\n');
            }
        }
        messages
    }
}
