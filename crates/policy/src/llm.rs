//! One LLM request from the sandbox: forwarded only if it is made of what pi 1.10.0 sends.
//!
//! The Anthropic API acts for its caller. Server tools and MCP connectors reach other
//! hosts, and an image or document given by URL or file id is fetched for the caller.
//! Left alone, code in the sandbox would send workspace contents out without an approval.
//! So the body is parsed once, within limits, and every field, content block, source type
//! and tool definition must be one that pi sends. The list was recorded from pi 1.10.0
//! (`tests/fixtures/llm_requests_pi_1.10.0.json`) and is recorded again at each pi upgrade.
//!
//! The check is on structure, not on text: a conversation that talks about `mcp_servers`
//! passes. What goes upstream is written from the parsed value, so the API cannot read a
//! duplicate key, an escape or a stray byte differently from this module. Key order and
//! the text of every number are kept, and a body in the form `JSON.stringify` writes comes
//! out byte for byte.

use std::collections::BTreeSet;
use std::fmt;
use std::str::Chars;

/// The host of the LLM API. Only the LLM route talks to it; a tunnel to it is refused.
pub const HOST: &str = "api.anthropic.com";
/// The one request target, as pi sends it and as it is sent on.
pub const TARGET: &str = "/v1/messages?beta=true";
/// The one `anthropic-version`, as pi sends it and as it is sent on.
pub const VERSION: &str = "2023-06-01";
/// The API refuses a larger request itself.
pub const MAX_BODY: usize = 32 << 20;

/// Containers inside containers. Tool schemas nest; nothing pi sends comes near this.
const MAX_DEPTH: usize = 128;
/// Every value costs memory beyond its bytes, so their number is bounded too.
const MAX_VALUES: usize = 1 << 20;

/// `inline-tools` lets a message define a tool, a server tool included, and a server tool
/// reaches other hosts. What stops that is [`ADDED_TOOL`], which has no `type`. None of the
/// others makes the API reach another host. `server-side-fallback` lets another model answer.
const BETAS: [&str; 5] = [
    "inline-tools-2026-09-15",
    "interleaved-thinking-2025-05-14",
    "mid-conversation-output-config-2026-07-01",
    "server-side-fallback-2026-07-01",
    "thinking-binding-controls-2026-08-01",
];

/// A request as it arrived, before anything in it is believed.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub method: &'a str,
    /// Path and query as written in the request line.
    pub target: &'a str,
    /// Every header line: name in any case, and value.
    pub headers: &'a [(&'a str, &'a [u8])],
    pub body: &'a [u8],
}

/// What to send to [`HOST`] for an accepted request, besides [`TARGET`], [`VERSION`],
/// the JSON content type and the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upstream {
    /// `anthropic-beta` values, each taken from the list of what pi sends.
    pub betas: BTreeSet<&'static str>,
    /// The model that the request names, cut short and made safe as the names in a [`Refusal`].
    pub model: String,
    /// The request written again from its parsed value.
    pub body: Vec<u8>,
}

/// Why a request is not forwarded. Names taken from the request are cut short and hold
/// only ASCII letters, digits, `_`, `-`, `.` and `?`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not `POST`.
    Method,
    /// Not [`TARGET`].
    Target,
    /// This header is missing, given twice, or not what pi sends.
    Header(&'static str),
    /// An `anthropic-beta` value that pi does not send.
    Beta(String),
    /// More than [`MAX_BODY`] bytes.
    TooLarge,
    /// Not UTF-8, or not one JSON value as RFC 8259 defines it. That covers a byte order
    /// mark, text after the value, `NaN`, and half of a surrogate pair.
    NotJson,
    /// An object names this key twice. Parsers disagree on which one counts.
    DuplicateKey(String),
    TooDeep,
    TooManyValues,
    /// A field that pi does not send in this place.
    Field(String),
    /// A `type` or `role` that pi does not send in this place. Server tools, documents,
    /// and URL and file sources end here.
    Type(String),
    /// The value of this field is not of the JSON kind that pi sends.
    Kind(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Method | Self::Target => write!(f, "only POST {TARGET} is forwarded"),
            Self::Header(name) => write!(f, "header {name} is missing or not what pi sends"),
            Self::Beta(beta) => write!(f, "anthropic-beta '{beta}' is not one that pi sends"),
            Self::TooLarge => write!(f, "the body is larger than {MAX_BODY} bytes"),
            Self::NotJson => f.write_str("the body is not JSON"),
            Self::DuplicateKey(name) => write!(f, "the body has the key '{name}' twice"),
            Self::TooDeep => write!(f, "the body nests deeper than {MAX_DEPTH} levels"),
            Self::TooManyValues => write!(f, "the body has more than {MAX_VALUES} values"),
            Self::Field(name) => write!(f, "pi does not send the field '{name}' here"),
            Self::Type(name) => write!(f, "pi does not send the type '{name}' here"),
            Self::Kind(name) => write!(f, "the field '{name}' is not the kind of value pi sends"),
        }
    }
}

/// Decides one request. `Ok` is the only answer that forwards, and what it holds is all
/// that is forwarded.
pub fn check(request: &Request<'_>) -> Result<Upstream, Refusal> {
    if request.method != "POST" {
        return Err(Refusal::Method);
    }
    if request.target != TARGET {
        return Err(Refusal::Target);
    }
    if !sole(request, "content-type")?.eq_ignore_ascii_case(b"application/json") {
        return Err(Refusal::Header("content-type"));
    }
    if sole(request, "anthropic-version")? != VERSION.as_bytes() {
        return Err(Refusal::Header("anthropic-version"));
    }
    let betas = betas(request)?;
    if request.body.len() > MAX_BODY {
        return Err(Refusal::TooLarge);
    }
    let text = std::str::from_utf8(request.body).map_err(|_| Refusal::NotJson)?;
    let json = parse(text)?;
    fits("body", &REQUEST, &json)?;
    let mut model = String::new();
    if let Json::Object(members) = &json
        && let Some((_, Json::Text(named))) = members.iter().find(|(key, _)| key == "model")
    {
        model = shown(named);
    }
    let mut body = String::with_capacity(text.len());
    write(&json, &mut body);
    Ok(Upstream {
        betas,
        model,
        body: body.into_bytes(),
    })
}

/// The value of a header that must be there exactly once.
fn sole<'a>(request: &Request<'a>, name: &'static str) -> Result<&'a [u8], Refusal> {
    let mut values = request
        .headers
        .iter()
        .filter(|(header, _)| header.eq_ignore_ascii_case(name))
        .map(|(_, value)| *value);
    match (values.next(), values.next()) {
        (Some(value), None) => Ok(value),
        (None, _) | (Some(_), Some(_)) => Err(Refusal::Header(name)),
    }
}

fn betas(request: &Request<'_>) -> Result<BTreeSet<&'static str>, Refusal> {
    request
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("anthropic-beta"))
        .flat_map(|(_, value)| value.split(|byte| *byte == b','))
        .map(|beta| {
            let beta = beta.trim_ascii();
            let known = BETAS.iter().find(|known| known.as_bytes() == beta);
            known
                .copied()
                .ok_or_else(|| Refusal::Beta(shown(&String::from_utf8_lossy(beta))))
        })
        .collect()
}

/// A name from the request in a form that is safe to repeat in a message.
pub(crate) fn shown(name: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
    name.chars()
        .take(40)
        .map(|c| if plain(c) { c } else { '?' })
        .collect()
}

// ---------------------------------------------------------------------------------------
// What pi sends
// ---------------------------------------------------------------------------------------

/// The form of a value. Nothing here asks for a field to be present: a request that
/// lacks one is the API's to refuse.
enum Shape {
    Text,
    Number,
    Flag,
    /// One of these strings.
    Word(&'static [&'static str]),
    /// Any object. A tool's input and its schema are the tool author's.
    Free,
    List(&'static Shape),
    /// An object with none but these fields.
    Record(Fields),
    /// An object whose `type` is one of these and picks its other fields.
    Tagged(&'static [(&'static str, Fields)]),
    /// The second is tried when the first does not fit.
    Either(&'static Shape, &'static Shape),
}

type Fields = &'static [(&'static str, Shape)];

use Shape::{Either, Flag, Free, List, Number, Record, Tagged, Text, Word};

const CACHE_CONTROL: (&str, Shape) = ("cache_control", Tagged(&[("ephemeral", &[])]));
const OUTPUT_CONFIG: (&str, Shape) = ("output_config", Record(&[("effort", Text)]));

/// `base64` only. A `url` or `file` source would be fetched or read by the API.
const IMAGE_SOURCE: (&str, Shape) = (
    "source",
    Tagged(&[("base64", &[("media_type", Text), ("data", Text)])]),
);

/// A tool of the user's own. No `type`: every tool the API runs itself has one.
const TOOL: Shape = Record(&[
    ("name", Text),
    ("description", Text),
    ("input_schema", Free),
    ("strict", Flag),
    ("eager_input_streaming", Flag),
    ("defer_loading", Flag),
    CACHE_CONTROL,
]);

/// The same, as pi sends it inside a message when the tool list changes. Without `type` a
/// message cannot define a server tool, which the beta `inline-tools` would let it do.
const ADDED_TOOL: Shape = Record(&[
    ("name", Text),
    ("description", Text),
    ("input_schema", Free),
    ("strict", Flag),
    ("eager_input_streaming", Flag),
]);

const SYSTEM_BLOCK: Shape = Tagged(&[("text", &[("text", Text), CACHE_CONTROL])]);

const RESULT_BLOCK: Shape = Tagged(&[("text", &[("text", Text)]), ("image", &[IMAGE_SOURCE])]);

/// No `document`, and none of the blocks that carry a server tool's call or result.
const BLOCK: Shape = Tagged(&[
    ("text", &[("text", Text), CACHE_CONTROL]),
    ("image", &[IMAGE_SOURCE, CACHE_CONTROL]),
    ("thinking", &[("thinking", Text), ("signature", Text)]),
    ("redacted_thinking", &[("data", Text)]),
    ("tool_use", &[("id", Text), ("name", Text), ("input", Free)]),
    (
        "tool_result",
        &[
            ("tool_use_id", Text),
            ("content", Either(&Text, &List(&RESULT_BLOCK))),
            ("is_error", Flag),
            CACHE_CONTROL,
        ],
    ),
    (
        "tool_addition",
        &[
            (
                "tool",
                Tagged(&[("tool_definition", &[("definition", ADDED_TOOL)])]),
            ),
            CACHE_CONTROL,
        ],
    ),
    (
        "tool_removal",
        &[
            ("tool", Tagged(&[("tool_reference", &[("name", Text)])])),
            CACHE_CONTROL,
        ],
    ),
]);

const MESSAGE: Shape = Record(&[
    ("role", Word(&["user", "assistant", "system"])),
    ("content", List(&BLOCK)),
    OUTPUT_CONFIG,
]);

const THINKING: Shape = Tagged(&[
    (
        "adaptive",
        &[
            ("display", Text),
            (
                "block_binding",
                Record(&[("prefix_mismatch_behavior", Text)]),
            ),
        ],
    ),
    ("enabled", &[("budget_tokens", Number), ("display", Text)]),
    ("disabled", &[]),
]);

/// No `mcp_servers`, no `container`, and nothing else that pi was not seen to send.
const REQUEST: Shape = Record(&[
    ("model", Text),
    ("messages", List(&MESSAGE)),
    ("max_tokens", Number),
    ("stream", Flag),
    ("system", List(&SYSTEM_BLOCK)),
    ("tools", List(&TOOL)),
    ("thinking", THINKING),
    OUTPUT_CONFIG,
    ("fallbacks", List(&Record(&[("model", Text)]))),
]);

/// Whether `value`, found under the field `name`, has this shape.
fn fits(name: &str, shape: &Shape, value: &Json<'_>) -> Result<(), Refusal> {
    match (shape, value) {
        (Text, Json::Text(_))
        | (Number, Json::Number(_))
        | (Flag, Json::Bool(_))
        | (Free, Json::Object(_)) => Ok(()),
        (Word(words), Json::Text(word)) => {
            if words.contains(&word.as_str()) {
                Ok(())
            } else {
                Err(Refusal::Type(shown(word)))
            }
        }
        (List(shape), Json::List(items)) => {
            items.iter().try_for_each(|item| fits(name, shape, item))
        }
        (Record(fields), Json::Object(members)) => members
            .iter()
            .try_for_each(|(key, value)| field(fields, key, value)),
        (Tagged(variants), Json::Object(members)) => {
            let tag = members.iter().find(|(key, _)| key == "type");
            let Some((_, Json::Text(tag))) = tag else {
                return Err(Refusal::Kind("type".to_owned()));
            };
            let (_, fields) = variants
                .iter()
                .find(|(variant, _)| variant == tag)
                .ok_or_else(|| Refusal::Type(shown(tag)))?;
            members
                .iter()
                .filter(|(key, _)| key != "type")
                .try_for_each(|(key, value)| field(fields, key, value))
        }
        (Either(first, second), value) => {
            fits(name, first, value).or_else(|_| fits(name, second, value))
        }
        _ => Err(Refusal::Kind(shown(name))),
    }
}

fn field(fields: Fields, key: &str, value: &Json<'_>) -> Result<(), Refusal> {
    let (_, shape) = fields
        .iter()
        .find(|(name, _)| *name == key)
        .ok_or_else(|| Refusal::Field(shown(key)))?;
    fits(key, shape, value)
}

// ---------------------------------------------------------------------------------------
// JSON, read once and written back
// ---------------------------------------------------------------------------------------

pub(crate) enum Json<'a> {
    Null,
    Bool(bool),
    /// As written. It is never read as a quantity, so it is never rounded.
    Number(&'a str),
    Text(String),
    List(Vec<Json<'a>>),
    /// In the order written, and no name twice.
    Object(Vec<(String, Json<'a>)>),
}

struct Parser<'a> {
    rest: &'a str,
    values_left: usize,
}

pub(crate) fn parse(text: &str) -> Result<Json<'_>, Refusal> {
    let mut parser = Parser {
        rest: text,
        values_left: MAX_VALUES,
    };
    let json = parser.value(MAX_DEPTH)?;
    parser.skip_space();
    if parser.rest.is_empty() {
        Ok(json)
    } else {
        Err(Refusal::NotJson)
    }
}

impl<'a> Parser<'a> {
    fn skip_space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\n', '\r']);
    }

    /// Steps over `token` if the rest starts with it.
    fn eat(&mut self, token: &str) -> bool {
        let after = self.rest.strip_prefix(token);
        self.rest = after.unwrap_or(self.rest);
        after.is_some()
    }

    /// `depth` is how many more containers may open inside one another.
    fn value(&mut self, depth: usize) -> Result<Json<'a>, Refusal> {
        self.values_left = self
            .values_left
            .checked_sub(1)
            .ok_or(Refusal::TooManyValues)?;
        self.skip_space();
        if self.eat("{") {
            self.object(depth.checked_sub(1).ok_or(Refusal::TooDeep)?)
        } else if self.eat("[") {
            self.list(depth.checked_sub(1).ok_or(Refusal::TooDeep)?)
        } else if self.eat("\"") {
            self.string().map(Json::Text)
        } else if self.eat("true") {
            Ok(Json::Bool(true))
        } else if self.eat("false") {
            Ok(Json::Bool(false))
        } else if self.eat("null") {
            Ok(Json::Null)
        } else {
            self.number().map(Json::Number)
        }
    }

    fn list(&mut self, depth: usize) -> Result<Json<'a>, Refusal> {
        let mut items = Vec::new();
        self.skip_space();
        if self.eat("]") {
            return Ok(Json::List(items));
        }
        loop {
            items.push(self.value(depth)?);
            self.skip_space();
            if self.eat("]") {
                return Ok(Json::List(items));
            }
            if !self.eat(",") {
                return Err(Refusal::NotJson);
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json<'a>, Refusal> {
        let mut members = Vec::new();
        self.skip_space();
        if self.eat("}") {
            return Ok(Json::Object(members));
        }
        loop {
            self.skip_space();
            if !self.eat("\"") {
                return Err(Refusal::NotJson);
            }
            let name = self.string()?;
            self.skip_space();
            if !self.eat(":") {
                return Err(Refusal::NotJson);
            }
            members.push((name, self.value(depth)?));
            self.skip_space();
            if self.eat("}") {
                break;
            }
            if !self.eat(",") {
                return Err(Refusal::NotJson);
            }
        }
        let mut names: Vec<&str> = members.iter().map(|(name, _)| name.as_str()).collect();
        names.sort_unstable();
        let twice = names.iter().zip(names.iter().skip(1)).find(|(a, b)| a == b);
        match twice {
            Some((name, _)) => Err(Refusal::DuplicateKey(shown(name))),
            None => Ok(Json::Object(members)),
        }
    }

    /// The rest of a string whose opening quote has been read.
    fn string(&mut self) -> Result<String, Refusal> {
        let mut text = String::new();
        let mut chars = self.rest.chars();
        loop {
            match chars.next().ok_or(Refusal::NotJson)? {
                '"' => break,
                '\\' => text.push(escape(&mut chars).ok_or(Refusal::NotJson)?),
                control if control < ' ' => return Err(Refusal::NotJson),
                other => text.push(other),
            }
        }
        self.rest = chars.as_str();
        Ok(text)
    }

    /// `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`. A digit after a leading zero is
    /// left unread, and the caller finds it where a comma or a bracket must be.
    fn number(&mut self) -> Result<&'a str, Refusal> {
        let start = self.rest;
        let mut rest = start.strip_prefix('-').unwrap_or(start);
        rest = match rest.strip_prefix('0') {
            Some(rest) => rest,
            None => digits(rest)?,
        };
        if let Some(fraction) = rest.strip_prefix('.') {
            rest = digits(fraction)?;
        }
        if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
            rest = digits(exponent.strip_prefix(['+', '-']).unwrap_or(exponent))?;
        }
        self.rest = rest;
        // By length: comparing the two texts would read the whole rest for every number.
        start
            .get(..start.len() - rest.len())
            .ok_or(Refusal::NotJson)
    }
}

/// What follows one or more digits.
fn digits(text: &str) -> Result<&str, Refusal> {
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == text.len() {
        Err(Refusal::NotJson)
    } else {
        Ok(rest)
    }
}

/// The character that an escape stands for, read from after its backslash.
fn escape(chars: &mut Chars<'_>) -> Option<char> {
    Some(match chars.next()? {
        '"' => '"',
        '\\' => '\\',
        '/' => '/',
        'b' => '\u{8}',
        'f' => '\u{c}',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'u' => {
            let first = hex4(chars)?;
            let mut units = vec![first];
            // A character above U+FFFF is two escapes. Half of a pair is not a character.
            if (0xD800..=0xDBFF).contains(&first) {
                if chars.next()? != '\\' || chars.next()? != 'u' {
                    return None;
                }
                units.push(hex4(chars)?);
            }
            char::decode_utf16(units).next()?.ok()?
        }
        _ => return None,
    })
}

fn hex4(chars: &mut Chars<'_>) -> Option<u16> {
    (0..4).try_fold(0u16, |unit, _| {
        let digit = u16::try_from(chars.next()?.to_digit(16)?).ok()?;
        Some(unit * 16 + digit)
    })
}

/// Writes the value in one form only: no space, and the escapes `JSON.stringify` uses.
pub(crate) fn write(json: &Json<'_>, out: &mut String) {
    write_with(json, out, quote);
}

/// The same with another way to write a string.
pub(crate) fn write_with(json: &Json<'_>, out: &mut String, quote: fn(&str, &mut String)) {
    match json {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Number(text) => out.push_str(text),
        Json::Text(text) => quote(text, out),
        Json::List(items) => {
            out.push('[');
            let mut comma = "";
            for item in items {
                out.push_str(comma);
                comma = ",";
                write_with(item, out, quote);
            }
            out.push(']');
        }
        Json::Object(members) => {
            out.push('{');
            let mut comma = "";
            for (name, value) in members {
                out.push_str(comma);
                comma = ",";
                quote(name, out);
                out.push(':');
                write_with(value, out, quote);
            }
            out.push('}');
        }
    }
}

pub(crate) fn quote(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            control if control < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(control))),
            other => out.push(other),
        }
    }
    out.push('"');
}
