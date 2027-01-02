//! One LLM request from the sandbox: forwarded only if it is made of what pi 1.10.0 sends.
//!
//! This is about the API of Anthropic. [`chat`] and [`responses`] have what is different for the
//! others.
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
//!
//! Three things are not the request's to say, because they change what the user pays: whether
//! it runs in fast mode, which models may answer instead, and how long the answer may get. The
//! first two are written from what the user chose, and the last is lowered to what the user's
//! limit still pays ([`crate::cost`]).

use std::collections::BTreeSet;
use std::fmt;
use std::hash::{BuildHasher, Hash, Hasher};
use std::ops::Range;
use std::str::Chars;

use crate::cost::{Ask, Hold, Ledger, Model, NotSent, Part, Price, Rules, price, stand_ins};
use crate::makers::{self, Maker, OPENAI, Way};

mod chat;
mod google;
mod responses;

/// The request target of the Messages API, as pi sends it behind the name of a [`Maker`].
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
/// others makes the API reach another host. [`FALLBACK`] lets another model answer.
pub(crate) const BETAS: [&str; 5] = [
    "inline-tools-2026-09-15",
    "interleaved-thinking-2025-05-14",
    "mid-conversation-output-config-2026-07-01",
    FALLBACK,
    "thinking-binding-controls-2026-08-01",
];
/// Goes with `fallbacks`, and only with them.
const FALLBACK: &str = "server-side-fallback-2026-07-01";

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

/// A request that may be sent, as far as its content goes. [`admit`](Self::admit) says whether
/// the user pays for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    target: String,
    betas: BTreeSet<&'static str>,
    /// The request written again from its parsed value, without its last bracket.
    body: String,
    /// Where in it the number is that bounds the answer.
    max_tokens: Range<usize>,
    ask: Ask,
    /// Whether the last user message carries the side-question marker.
    aside: bool,
}

/// What to send to the maker for an accepted request, besides [`VERSION`], the JSON content type and
/// the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upstream {
    /// The one of the maker, and in it no other word than the id of a model in the table.
    pub target: String,
    /// `anthropic-beta` values, each taken from the list of what pi sends.
    pub betas: BTreeSet<&'static str>,
    /// The model that the request names, cut short and made safe as the names in a [`Refusal`].
    pub model: String,
    pub body: Vec<u8>,
}

/// Why a request is not forwarded. Names taken from the request are cut short and hold
/// only ASCII letters, digits, `_`, `-`, `.` and `?`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not `POST`.
    Method,
    /// Not what pi asks the API of a maker for.
    Target,
    /// This header is missing, given twice, or not what pi sends.
    Header(&'static str),
    /// An `anthropic-beta` value that pi does not send to this maker.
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
    /// Not a model of this maker, as [`crate::makers`] has them.
    Model(String),
    /// Nothing in this field of the request bounds the answer, or something in another one does.
    Maximum(&'static str),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Method | Self::Target => {
                f.write_str("only a POST of what pi asks the API of a company for is forwarded")
            }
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
            Self::Model(name) => write!(f, "PieCrust knows no model '{name}' of this company"),
            Self::Maximum(name) => write!(
                f,
                "only the field '{name}' can bound the answer here, and it must"
            ),
        }
    }
}

/// Decides one request to the API of this maker. `Ok` is the only answer that forwards, and what
/// it holds is all that is forwarded.
pub fn check(maker: &Maker, request: &Request<'_>, rules: &Rules) -> Result<Checked, Refusal> {
    if request.method != "POST" {
        return Err(Refusal::Method);
    }
    let in_target = maker.way.asked(request.target).ok_or(Refusal::Target)?;
    if !sole(request, "content-type")?.eq_ignore_ascii_case(b"application/json") {
        return Err(Refusal::Header("content-type"));
    }
    let (shape, betas) = match maker.way {
        Way::Messages { betas: known, .. } => {
            if sole(request, "anthropic-version")? != VERSION.as_bytes() {
                return Err(Refusal::Header("anthropic-version"));
            }
            (&REQUEST, betas(known, request)?)
        }
        Way::Chat { .. } | Way::Mistral { .. } => (&chat::REQUEST, BTreeSet::new()),
        Way::Responses => (&responses::REQUEST, BTreeSet::new()),
        Way::Google => (&google::REQUEST, BTreeSet::new()),
    };
    if request.body.len() > MAX_BODY {
        return Err(Refusal::TooLarge);
    }
    let text = std::str::from_utf8(request.body).map_err(|_| Refusal::NotJson)?;
    let json = parse(text)?;
    fits("body", shape, &json)?;
    let model = match json.member("model") {
        Some(Json::Text(model)) => model,
        _ => in_target,
    };
    let known = maker.model(model);
    let known = known.ok_or_else(|| Refusal::Model(shown(model)))?;
    let messages = json.member(maker.way.conversation());
    let messages = messages.map_or(&[][..], Json::items);
    if known.image == Some(0) && messages.iter().any(|message| images(message).0 > 0) {
        return Err(Refusal::Type("image".to_owned()));
    }
    // A number in another form is no less than nothing, and nobody here knows what it is.
    let count = |name: &str, value: Option<&Json<'_>>| match value.map(Json::count) {
        Some(None) => Err(Refusal::Kind(name.to_owned())),
        known => Ok(known.flatten().unwrap_or_default()),
    };
    let bound = maker.way.maximum();
    // Google has it in an object of its own.
    let inner = json.member("generationConfig").unwrap_or(&json);
    let mut most = count(bound, inner.member(bound))?;
    // The others take a request without it, and then nothing bounds what it costs.
    let of_another = |name: &&str| *name != bound && json.member(name).is_some();
    let twice = ["max_tokens", "max_completion_tokens"]
        .iter()
        .any(of_another);
    if twice || (most == 0 && !matches!(maker.way, Way::Messages { .. })) {
        return Err(Refusal::Maximum(bound));
    }
    let thinking = json.member("thinking");
    let budget = thinking.and_then(|thinking| thinking.member("budget_tokens"));
    let mut budget = count("budget_tokens", budget)?;
    // What the model thinks may come on top of the number. So the longest answer counts, and a
    // lower number would save nothing.
    if known.longest > 0 {
        most = most.max(known.longest);
        budget = most;
    }

    let (body, max_tokens, parts) = rewrite(maker, known, &json, model, rules, text.len());
    let aside = has_aside(&json);
    let instead = stand_ins(model).iter().copied();
    let instead = instead.filter(|id| rules.choices.fallbacks.contains(id));
    Ok(Checked {
        target: maker.target.replace(makers::MODEL, known.id),
        betas,
        body,
        max_tokens,
        ask: Ask {
            model: model.to_owned(),
            fast: rules.choices.fast.contains(model),
            fallbacks: instead.collect(),
            max_tokens: most,
            budget,
            parts,
        },
        aside,
    })
}

/// Whether the last user message starts with the side-question marker written by `features/aside`.
/// A maker gets its text as it is or as one part. The Responses kind calls the list `input`, and
/// Google calls it `contents`, with the `parts` of a message.
fn has_aside(json: &Json<'_>) -> bool {
    const MARK: &str = "[PieCrust side question]";
    let lists = ["messages", "input", "contents"];
    let Some(messages) = lists.into_iter().find_map(|list| json.member(list)) else {
        return false;
    };
    let last = messages.items().iter().rfind(
        |message| matches!(message.member("role"), Some(Json::Text(role)) if role == "user"),
    );
    let content = last.and_then(|message| {
        message
            .member("content")
            .or_else(|| message.member("parts"))
    });
    let text = match content {
        // Of the parts of a message, only one of text has a `text`.
        Some(Json::List(parts)) => match parts.as_slice() {
            [part] => part.member("text"),
            _ => None,
        },
        content => content,
    };
    matches!(text, Some(Json::Text(text)) if text.starts_with(MARK))
}

/// Writes the request without its last bracket and without what is not its to say. The second
/// value is where the number is that bounds the answer, and the last one what can be counted of it.
fn rewrite(
    maker: &Maker,
    known: &Model,
    json: &Json<'_>,
    model: &str,
    rules: &Rules,
    length: usize,
) -> (String, Range<usize>, Vec<Part>) {
    let mut body = String::with_capacity(length);
    let mut max_tokens = 0..0;
    let mut head = rules.keys.build_hasher();
    model.hash(&mut head);
    let mut messages: Vec<(&Json<'_>, u64, bool)> = Vec::new();
    let mut written = 0;
    body.push('{');
    let mut comma = "";
    let not_its_own: &[&str] = match maker.way {
        Way::Responses | Way::Google => &["store"],
        Way::Messages { .. } | Way::Chat { .. } | Way::Mistral { .. } => {
            &["fallbacks", "stream_options"]
        }
    };
    for (name, value) in json
        .members()
        .iter()
        .filter(|(name, _)| !not_its_own.contains(&name.as_str()))
    {
        body.push_str(comma);
        comma = ",";
        quote(name, &mut body);
        body.push(':');
        let start = body.len();
        match (&**name, value) {
            (name, Json::List(items)) if name == maker.way.conversation() => {
                body.push('[');
                let mut comma = "";
                for item in items {
                    body.push_str(comma);
                    comma = ",";
                    let start = body.len();
                    write(item, &mut body);
                    let length = body.len() - start;
                    written += length;
                    let (images, bytes) = images(item);
                    let text = length.saturating_sub(bytes) as u64;
                    let unbounded = images > 0 && known.image.is_none();
                    let images = images.saturating_mul(known.image.unwrap_or(known.window));
                    messages.push((item, text.saturating_add(images), unbounded));
                }
                body.push(']');
            }
            (name, value) if name == maker.way.maximum() => {
                // A router finds nobody for an answer that is longer than the model gives.
                match value.count().filter(|_| known.server.is_some()) {
                    Some(most) => body.push_str(&most.min(known.longest).to_string()),
                    None => write(value, &mut body),
                }
                max_tokens = start..body.len();
            }
            ("generationConfig", Json::Object(members)) => {
                body.push('{');
                let mut comma = "";
                for (name, value) in members {
                    body.push_str(comma);
                    comma = ",";
                    quote(name, &mut body);
                    body.push(':');
                    let start = body.len();
                    write(value, &mut body);
                    if name == maker.way.maximum() {
                        max_tokens = start..body.len();
                    } else {
                        (name, Unmarked(value)).hash(&mut head);
                    }
                }
                body.push('}');
            }
            // What the count of the tokens goes by, beside the model.
            (
                "system" | "tools" | "thinking" | "reasoning_effort" | "enable_thinking"
                | "reasoning" | "systemInstruction" | "toolConfig",
                value,
            ) => {
                write(value, &mut body);
                (&**name, Unmarked(value)).hash(&mut head);
            }
            (_, value) => write(value, &mut body),
        }
    }
    // Without this a stream does not say what it costs. Mistral's always does.
    let streams = matches!(json.member("stream"), Some(Json::Bool(true)));
    if streams && matches!(maker.way, Way::Chat { .. }) {
        body.push_str(r#","stream_options":{"include_usage":true}"#);
    }
    // Without this the company keeps the conversation, for whoever has the key to read again.
    if maker.way.keeps() {
        body.push_str(r#","store":false"#);
    }
    // Without this a setting of the user's project may choose a faster one, which costs more.
    if *maker == OPENAI {
        body.push_str(r#","service_tier":"default""#);
    }
    if let Some(server) = known.server {
        // Nobody serves it for nothing, so it goes nowhere without a price.
        let price = known.price.unwrap_or(price(0, 0, 0, 0));
        route(server, &price, &mut body);
    }
    let mut part = Part {
        mark: head.finish(),
        most: (body.len() - written) as u64,
        unbounded: false,
    };
    let mut parts = vec![part];
    for (message, most, unbounded) in messages {
        let mark = rules.keys.hash_one((part.mark, Unmarked(message)));
        part = Part {
            mark,
            most,
            unbounded,
        };
        parts.push(part);
    }
    (body, max_tokens, parts)
}

/// Writes who may serve a request that goes to a router: this one and no other, only while it keeps
/// nothing for itself and costs no more than the table says. What the account of the user has turned
/// on stays off, where a request can say so: a search, and a second model that reads along, would
/// give the conversation to one more company, and a compression would leave parts of it out.
fn route(server: &str, price: &Price, body: &mut String) {
    let dollars = |thousandths: u64| format!("{}.{:03}", thousandths / 1_000, thousandths % 1_000);
    body.push_str(r#","provider":{"only":["#);
    quote(server, body);
    body.push_str(r#"],"allow_fallbacks":false,"data_collection":"deny","max_price":{"prompt":"#);
    quote(&dollars(price.input), body);
    body.push_str(r#","completion":"#);
    quote(&dollars(price.output), body);
    body.push_str(r#"}},"service_tier":"default","plugins":["#);
    let mut comma = "";
    for plugin in ["web", "armor", "context-compression"] {
        body.push_str(comma);
        comma = ",";
        body.push_str(r#"{"id":"#);
        quote(plugin, body);
        body.push_str(r#","enabled":false}"#);
    }
    body.push(']');
}

/// How many images a message has that the API sees as images, and how many bytes of base64 they
/// are. Of the blocks that [`BLOCK`] lets through only an image has a source, and of those of the
/// other APIs only an image has an `image_url` or `inlineData`. What a tool gets as its input is
/// text, whatever it looks like.
fn images(message: &Json<'_>) -> (u64, usize) {
    let of = |block: &Json<'_>| {
        let image = ["source", "image_url", "inlineData"]
            .iter()
            .find_map(|name| block.member(name));
        let data = image.map(|image| {
            let data = image.member("data").or_else(|| image.member("url"));
            data.unwrap_or(image)
        });
        match data {
            Some(Json::Text(data)) => (1, data.len()),
            Some(_) => (1, 0),
            None => (0, 0),
        }
    };
    // What a tool has put out is an item of its own at the Responses API.
    let blocks = ["content", "output", "parts"]
        .iter()
        .find_map(|name| message.member(name));
    let blocks = blocks.map_or(&[][..], Json::items);
    let inner = blocks.iter().flat_map(|block| {
        let put_out = || block.member("functionResponse")?.member("parts");
        let content = block.member("content").or_else(put_out);
        content.map_or(&[][..], Json::items)
    });
    blocks
        .iter()
        .chain(inner)
        .map(of)
        .fold((0, 0), |(images, bytes), (more, of_them)| {
            (images + more, bytes + of_them)
        })
}

/// The value as the model reads it. pi moves its marks for the cache from message to message.
struct Unmarked<'a>(&'a Json<'a>);

impl Hash for Unmarked<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let marked = |(name, _): &&(String, Json<'_>)| name != "cache_control";
        let block = |block: &Json<'_>, state: &mut H| match block {
            Json::Object(members) => {
                let members: Vec<_> = members.iter().filter(marked).collect();
                members.hash(state);
            }
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::Text(_) | Json::List(_) => {
                block.hash(state);
            }
        };
        match self.0 {
            Json::List(items) => {
                items.len().hash(state);
                items.iter().for_each(|item| block(item, state));
            }
            Json::Object(members) => {
                members.len().hash(state);
                for (name, value) in members {
                    name.hash(state);
                    match value {
                        Json::List(items) => {
                            items.len().hash(state);
                            items.iter().for_each(|item| block(item, state));
                        }
                        Json::Null
                        | Json::Bool(_)
                        | Json::Number(_)
                        | Json::Text(_)
                        | Json::Object(_) => value.hash(state),
                    }
                }
            }
            Json::Null | Json::Bool(_) | Json::Number(_) | Json::Text(_) => self.0.hash(state),
        }
    }
}

impl Checked {
    /// The model that the request names, in a form that is safe to show.
    pub fn model(&self) -> String {
        shown(&self.ask.model)
    }

    /// Whether the last user message carries the side-question marker.
    pub fn is_aside(&self) -> bool {
        self.aside
    }

    /// Holds what the request can cost. What comes back is all that is sent.
    pub fn admit(self, ledger: &mut Ledger) -> Result<(Upstream, Hold), NotSent> {
        let model = self.model();
        let Self {
            target,
            mut betas,
            mut body,
            max_tokens,
            ask,
            aside: _,
        } = self;
        let hold = ledger.admit(&ask)?;
        if hold.max_tokens < ask.max_tokens {
            body.replace_range(max_tokens, &hold.max_tokens.to_string());
        }
        if ask.fast {
            body.push_str(r#","speed":"fast""#);
        }
        betas.remove(FALLBACK);
        // At the speed of the request, they would cost more without anybody having chosen it.
        let fallbacks = ask.fallbacks.iter().take(hold.fallbacks);
        let fallbacks: Vec<String> = fallbacks
            .map(|id| format!(r#"{{"model":"{id}","speed":null}}"#))
            .collect();
        if !fallbacks.is_empty() {
            betas.insert(FALLBACK);
            body.push_str(&format!(r#","fallbacks":[{}]"#, fallbacks.join(",")));
        }
        body.push('}');
        let upstream = Upstream {
            target,
            betas,
            model,
            body: body.into_bytes(),
        };
        Ok((upstream, hold))
    }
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

fn betas(known: &[&'static str], request: &Request<'_>) -> Result<BTreeSet<&'static str>, Refusal> {
    request
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("anthropic-beta"))
        .flat_map(|(_, value)| value.split(|byte| *byte == b','))
        .map(|beta| {
            let beta = beta.trim_ascii();
            let known = known.iter().find(|known| known.as_bytes() == beta);
            known
                .copied()
                .ok_or_else(|| Refusal::Beta(shown(&String::from_utf8_lossy(beta))))
        })
        .collect()
}

/// A name from the request in a form that is safe to repeat in a message.
pub fn shown(name: &str) -> String {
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
    Null,
    Text,
    Number,
    Flag,
    /// `false`.
    Off,
    /// Of a tool. Moonshot calls one that it runs itself `$web_search`.
    Name,
    /// An image that is in the text itself. Any other address would be fetched by the API.
    Picture,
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
        (Shape::Null, Json::Null)
        | (Text, Json::Text(_))
        | (Number, Json::Number(_))
        | (Flag, Json::Bool(_))
        | (Shape::Off, Json::Bool(false))
        | (Free, Json::Object(_)) => Ok(()),
        (Shape::Name, Json::Text(name)) if name.bytes().all(in_name) => Ok(()),
        (Shape::Picture, Json::Text(url)) if is_picture(url) => Ok(()),
        (Shape::Name | Shape::Picture, Json::Text(_)) => Err(Refusal::Type(shown(name))),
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

fn in_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

/// `data:` and an image of a kind that pi sends, in base64.
fn is_picture(url: &str) -> bool {
    let data = url.strip_prefix("data:image/");
    let data = data.and_then(|data| data.split_once(";base64,"));
    data.is_some_and(|(kind, data)| {
        let known = ["png", "jpeg", "gif", "webp"].contains(&kind);
        let in_base64 = |byte: u8| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte);
        known && data.bytes().all(in_base64)
    })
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

#[derive(Hash)]
pub(crate) enum Json<'a> {
    Null,
    Bool(bool),
    /// As written, so that it is never rounded.
    Number(&'a str),
    Text(String),
    List(Vec<Json<'a>>),
    /// In the order written, and no name twice.
    Object(Vec<(String, Json<'a>)>),
}

impl<'a> Json<'a> {
    fn members(&self) -> &[(String, Json<'a>)] {
        match self {
            Self::Object(members) => members,
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::Text(_) | Self::List(_) => &[],
        }
    }

    pub(crate) fn items(&self) -> &[Json<'a>] {
        match self {
            Self::List(items) => items,
            Self::Null | Self::Bool(_) | Self::Number(_) | Self::Text(_) | Self::Object(_) => &[],
        }
    }

    pub(crate) fn member(&self, name: &str) -> Option<&Json<'a>> {
        let found = self.members().iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value)
    }

    /// If it is a whole number, written in digits alone.
    pub(crate) fn count(&self) -> Option<u64> {
        match self {
            Self::Number(digits) => digits.parse().ok(),
            Self::Null | Self::Bool(_) | Self::Text(_) | Self::List(_) | Self::Object(_) => None,
        }
    }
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
        loop {
            let end = self.rest.bytes().position(is_special);
            let (plain, rest) = end
                .and_then(|end| self.rest.split_at_checked(end))
                .ok_or(Refusal::NotJson)?;
            text.push_str(plain);
            let mut chars = rest.chars();
            let closed = match chars.next() {
                Some('"') => true,
                Some('\\') => {
                    text.push(escape(&mut chars).ok_or(Refusal::NotJson)?);
                    false
                }
                _ => return Err(Refusal::NotJson),
            };
            self.rest = chars.as_str();
            if closed {
                return Ok(text);
            }
        }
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

/// Whether a string of JSON cannot have this byte as it is.
fn is_special(byte: u8) -> bool {
    matches!(byte, b'"' | b'\\' | ..b' ')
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
    let mut rest = text;
    while let Some((plain, special)) = rest
        .bytes()
        .position(is_special)
        .and_then(|at| rest.split_at_checked(at))
    {
        out.push_str(plain);
        let mut chars = special.chars();
        match chars.next().unwrap_or_default() {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            control => out.push_str(&format!("\\u{:04x}", u32::from(control))),
        }
        rest = chars.as_str();
    }
    out.push_str(rest);
    out.push('"');
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::{Strategy, any};
    use proptest::sample::select;
    use proptest::test_runner::Config;
    use proptest::{prop_assert_eq, prop_oneof, proptest};

    use super::*;

    /// The rest of a string as it was read before plain text was taken as a whole, and what follows.
    fn string_one_by_one(rest: &str) -> Result<(String, &str), Refusal> {
        let mut text = String::new();
        let mut chars = rest.chars();
        loop {
            match chars.next().ok_or(Refusal::NotJson)? {
                '"' => break,
                '\\' => text.push(escape(&mut chars).ok_or(Refusal::NotJson)?),
                control if control < ' ' => return Err(Refusal::NotJson),
                other => text.push(other),
            }
        }
        Ok((text, chars.as_str()))
    }

    fn quote_one_by_one(text: &str) -> String {
        let mut out = "\"".to_owned();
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
        out
    }

    /// Whole and cut escapes, halves of pairs, controls and everything else, with and without an
    /// end.
    fn hostile() -> impl Strategy<Value = String> {
        let tokens = [
            "\"",
            "\\",
            "\\\"",
            "\\\\",
            "\\/",
            "\\b",
            "\\n",
            "\\x",
            "\\u",
            "\\u00",
            "\\u0022",
            "\\u005C",
            "\\ud83d",
            "\\ude42",
            "\\ud83d\\ude42",
            "\\ud83d\\n",
            "\n",
            "\u{8}",
            "\u{c}",
            "\0",
            "\u{1f}",
            "\u{7f}",
            "\u{80}",
            "\u{202e}",
            "가",
            "é",
            "🙂",
            ":",
            ",",
            "}",
        ];
        let piece = prop_oneof![
            6 => select(tokens.to_vec()).prop_map(str::to_owned),
            1 => any::<char>().prop_map(String::from),
            3 => "[ -~]{0,6}",
        ];
        vec(piece, 0..12).prop_map(|pieces| pieces.concat())
    }

    proptest! {
        #![proptest_config(Config { failure_persistence: None, cases: 5000, ..Config::default() })]

        #[test]
        fn cp06_string_taken_as_a_whole_says_another_thing(rest in hostile()) {
            let mut parser = Parser { rest: &rest, values_left: 1 };
            let read = parser.string().map(|text| (text, parser.rest));
            prop_assert_eq!(read, string_one_by_one(&rest));
        }

        #[test]
        fn cp06_string_written_as_a_whole_says_another_thing(text in hostile()) {
            let mut written = String::new();
            quote(&text, &mut written);
            prop_assert_eq!(written, quote_one_by_one(&text));
        }
    }
}
