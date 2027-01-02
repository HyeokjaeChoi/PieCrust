//! A server that answers `POST /v1/messages` from a script, the makers with an API of the Chat
//! kind at `/chat/completions`, those with one of the Responses kind at `/responses` and Google at
//! `:streamGenerateContent`, over real HTTP and SSE, and over TLS as the host of every maker when
//! asked to.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use piecrust_core::makers::{self, MAKERS, Way};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{Value, json};

use crate::tls;

/// Longer than any test needs. Only a broken one waits this long.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);
const MAX_HEAD: u64 = 64 << 10;
const MAX_BODY: u64 = 64 << 20;

/// What the model does with one request. Replies are used up in order, whoever asks.
#[derive(Debug, Clone)]
pub enum Reply {
    /// Streams the blocks and ends the message.
    Message(Vec<Block>),
    /// The same by another model than the one that was asked.
    Instead(&'static str, Vec<Block>),
    /// Has searched the web for these words, and says what it found in one piece.
    Searched(&'static str),
    /// Has made the image [`IMAGE`], and says what it has cost: four cents by xAI, a little more
    /// by `OpenAI`, and a little less by Google.
    Image,
    /// The model's safety check refuses before it answers anything.
    Refusal,
    /// Streams the blocks, then keeps the connection open and silent until the client leaves.
    Hang(Vec<Block>),
    /// Streams the blocks, then sends an `error` event such as `overloaded_error`.
    BreakOff(Vec<Block>, &'static str),
    /// An HTTP error with Anthropic's JSON body: the status and the error type.
    Error(u16, &'static str),
}

/// A PNG of one pixel, in base64.
pub const IMAGE: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[derive(Debug, Clone)]
pub enum Block {
    Text(&'static str),
    Thinking(&'static str),
    /// Thinking that only the API can read.
    Redacted,
    Tool {
        name: &'static str,
        /// JSON. It is sent in small pieces that cut through it anywhere.
        input: String,
    },
}

impl Block {
    pub fn tool(name: &'static str, input: impl Into<String>) -> Self {
        Self::Tool {
            name,
            input: input.into(),
        }
    }
}

/// A request as it arrived. The body of one to the model is JSON, or `Null` if it was not.
#[derive(Debug, Clone)]
pub struct Request<Body = Value> {
    pub method: String,
    /// With the query.
    pub path: String,
    /// In order, names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

impl Request {
    /// The model that a request to the model is for. Google names it in the path, the others in
    /// the body.
    pub fn model(&self) -> &str {
        let in_path = || {
            let (_, after) = self.path.split_once("/models/")?;
            Some(after.split_once(":streamGenerateContent")?.0)
        };
        let named = self.body["model"].as_str().or_else(in_path);
        named.unwrap_or_default()
    }
}

impl<Body> Request<Body> {
    /// The first header of this name, which must be in lower case.
    pub fn header(&self, name: &str) -> Option<&str> {
        let (_, value) = self.headers.iter().find(|(key, _)| key == name)?;
        Some(value)
    }
}

/// Runs until the test process ends.
#[derive(Debug)]
pub struct FakeAnthropic {
    address: SocketAddr,
    shared: Arc<Shared>,
    left: Mutex<Receiver<()>>,
    root: Vec<u8>,
}

#[derive(Debug)]
struct Shared {
    script: Mutex<VecDeque<Reply>>,
    requests: Mutex<Vec<Request>>,
    bodies: Mutex<Vec<Vec<u8>>>,
    /// One message for each client that left during a [`Reply::Hang`].
    left: SyncSender<()>,
}

impl FakeAnthropic {
    /// Listens on a free loopback port. A request beyond the script gets status 500.
    pub fn start(script: impl IntoIterator<Item = Reply>) -> io::Result<Self> {
        Self::listen(script, None)
    }

    /// The same behind TLS, as the host of every maker under a certificate authority that lives as
    /// long as this process: [`root`](Self::root) is what a client must trust. A request says in
    /// its `host` which one it is for.
    pub fn start_tls(script: impl IntoIterator<Item = Reply>) -> io::Result<Self> {
        let (root, tls) = tls::server(&MAKERS.map(|maker| maker.host))?;
        let mut model = Self::listen(script, Some(tls))?;
        model.root = root;
        Ok(model)
    }

    fn listen(
        script: impl IntoIterator<Item = Reply>,
        tls: Option<Arc<ServerConfig>>,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let (sender, left) = sync_channel(64);
        let shared = Arc::new(Shared {
            script: Mutex::new(script.into_iter().collect()),
            requests: Mutex::default(),
            bodies: Mutex::default(),
            left: sender,
        });
        let server = Arc::clone(&shared);
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let server = Arc::clone(&server);
                let tls = tls.clone();
                // An error means that the client is gone, which is its right.
                thread::spawn(move || match tls {
                    None => server.serve(&client, &client),
                    Some(tls) => {
                        let session = ServerConnection::new(tls).map_err(io::Error::other)?;
                        server.serve(StreamOwned::new(session, client.try_clone()?), &client)
                    }
                });
            }
        });
        Ok(Self {
            address,
            shared,
            left: Mutex::new(left),
            root: Vec::new(),
        })
    }

    /// The certificate authority of [`start_tls`](Self::start_tls) in DER. Empty without TLS.
    pub fn root(&self) -> &[u8] {
        &self.root
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// For pi's `models.json`: `{"providers":{"anthropic":{"baseUrl":...}}}`.
    pub fn base_url(&self) -> String {
        format!("http://{}", self.address)
    }

    /// Every request so far, in the order they arrived.
    pub fn requests(&self) -> Vec<Request> {
        lock(&self.shared.requests).clone()
    }

    /// The body of each of them, byte for byte.
    pub fn bodies(&self) -> Vec<Vec<u8>> {
        lock(&self.shared.bodies).clone()
    }

    /// From now on these replies, in place of what is left of the script.
    pub fn answer_with(&self, script: impl IntoIterator<Item = Reply>) {
        *lock(&self.shared.script) = script.into_iter().collect();
    }

    /// Replies nobody has asked for yet.
    pub fn unused(&self) -> usize {
        lock(&self.shared.script).len()
    }

    /// Waits until a client leaves a [`Reply::Hang`]. False if none does within 30 seconds.
    pub fn client_left(&self) -> bool {
        lock(&self.left).recv_timeout(PATIENCE).is_ok()
    }
}

/// A test that panicked elsewhere must not hide behind a poisoned lock.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// `socket` is the connection below `client`, which is the same or TLS over it.
    fn serve(&self, mut client: impl Read + Write, socket: &TcpStream) -> io::Result<()> {
        socket.set_read_timeout(Some(PATIENCE))?;
        let Request {
            method,
            path,
            headers,
            body,
        } = read_request(&mut client)?;
        let request: Request = Request {
            method,
            path,
            headers,
            body: serde_json::from_slice(&body).unwrap_or_default(),
        };
        let path = request.path.strip_prefix("/anthropic");
        let path = path.unwrap_or(&request.path);
        let chats = path.ends_with("/chat/completions");
        let responds = path.ends_with("/responses");
        let generates = path.contains(":streamGenerateContent");
        let pictures = path.ends_with("/images/generations") || path.ends_with(":generateContent");
        let known = request.method == "POST"
            && (chats || responds || generates || pictures || path.starts_with("/v1/messages"));
        let model = request.model().to_owned();
        let number = {
            let mut requests = lock(&self.requests);
            requests.push(request);
            lock(&self.bodies).push(body);
            requests.len()
        };
        if !known {
            return send_error(&mut client, 404, "not_found_error", "no such path");
        }
        let form = match makers::of(&model).map(|maker| maker.way) {
            Some(Way::Mistral { .. }) if chats => Form::Mistral,
            _ if chats => Form::Chat,
            _ if responds => Form::Responses,
            _ if generates => Form::Google,
            _ => Form::Messages,
        };
        let reply = lock(&self.script).pop_front();
        match reply {
            None => send_error(
                &mut client,
                500,
                "api_error",
                "the script has no more replies",
            ),
            Some(Reply::Error(status, kind)) if form == Form::Google => {
                let body = json!({"error": {"code": status, "message": kind, "status": kind}});
                send(&mut client, &format!("{status} Error"), &body)
            }
            Some(Reply::Error(status, kind)) => send_error(&mut client, status, kind, kind),
            Some(Reply::Message(blocks)) => {
                Stream::open(&mut client, number, &model, form)?.message(&blocks)
            }
            Some(Reply::Instead(model, blocks)) => {
                Stream::open(&mut client, number, model, form)?.message(&blocks)
            }
            // Google names the model in the path.
            Some(Reply::Image) if model.is_empty() => {
                let part = json!({"inlineData": {"mimeType": "image/png", "data": IMAGE}});
                let body = json!({
                    "candidates": [{"content": {"parts": [part]}, "finishReason": "STOP"}],
                    "usageMetadata": {
                        "promptTokenCount": 20,
                        "thoughtsTokenCount": 400,
                        "candidatesTokenCount": 1120,
                        "totalTokenCount": 1540,
                    },
                });
                send(&mut client, "200 OK", &body)
            }
            Some(Reply::Image) => {
                let usage = if model.starts_with("grok") {
                    json!({"cost_in_usd_ticks": 400_000_000})
                } else {
                    json!({
                        "input_tokens": 20,
                        "input_tokens_details": {"text_tokens": 20, "image_tokens": 0},
                        "output_tokens": 1449,
                        "total_tokens": 1469,
                    })
                };
                let body = json!({"data": [{"b64_json": IMAGE}], "usage": usage});
                send(&mut client, "200 OK", &body)
            }
            Some(Reply::Searched(words)) if form == Form::Responses => {
                let action = json!({"type": "search", "query": words, "queries": [words]});
                let cited = json!({
                    "type": "url_citation",
                    "start_index": 0,
                    "end_index": 11,
                    "url": "https://example.com/release",
                    "title": "Release notes",
                });
                let text = json!({
                    "type": "output_text",
                    "text": "Version 2.0 is out.",
                    "annotations": [cited],
                });
                let body = json!({
                    "model": model,
                    "status": "completed",
                    "output": [
                        {"type": "web_search_call", "id": "ws", "status": "completed", "action": action},
                        {"type": "message", "role": "assistant", "content": [text]},
                    ],
                    "usage": {
                        "input_tokens": 1000,
                        "input_tokens_details": {"cached_tokens": 0},
                        "output_tokens": 100,
                        "total_tokens": 1100,
                    },
                });
                send(&mut client, "200 OK", &body)
            }
            Some(Reply::Searched(words)) => {
                let result = json!({
                    "type": "web_search_result",
                    "url": "https://example.com/release",
                    "title": "Release notes",
                    "encrypted_content": "SEALED",
                });
                let body = json!({
                    "type": "message",
                    "model": model,
                    "content": [
                        {"type": "server_tool_use", "name": "web_search", "input": {"query": words}},
                        {"type": "web_search_tool_result", "content": [result]},
                        {"type": "text", "text": "Version 2.0 is out."},
                    ],
                    "stop_reason": "end_turn",
                    "usage": {
                        "input_tokens": 1000,
                        "output_tokens": 100,
                        "server_tool_use": {"web_search_requests": 1},
                    },
                });
                send(&mut client, "200 OK", &body)
            }
            Some(Reply::Refusal) => Stream::open(&mut client, number, &model, form)?.end("refusal"),
            Some(Reply::BreakOff(blocks, kind)) => {
                let mut stream = Stream::open(&mut client, number, &model, form)?;
                stream.blocks(&blocks)?;
                // Google's client takes an event for an error by the number in it.
                let error = match form {
                    Form::Google => json!({"code": 503, "message": kind, "status": kind}),
                    _ => json!({"type": kind, "message": kind}),
                };
                stream.event("error", json!({ "error": error }))?;
                stream.close()
            }
            Some(Reply::Hang(blocks)) => {
                Stream::open(&mut client, number, &model, form)?.blocks(&blocks)?;
                socket.set_read_timeout(None)?;
                // The client has sent its request, so this returns only when it leaves.
                while matches!(client.read(&mut [0; 64]), Ok(1..)) {}
                self.left.send(()).map_err(io::Error::other)
            }
        }
    }
}

pub(crate) fn read_request(client: &mut impl Read) -> io::Result<Request<Vec<u8>>> {
    let mut head = BufReader::new(client).take(MAX_HEAD);
    let mut lines = Vec::new();
    loop {
        let mut line = Vec::new();
        head.read_until(b'\n', &mut line)?;
        let line = String::from_utf8_lossy(&line).trim_end().to_owned();
        if line.is_empty() {
            break;
        }
        lines.push(line);
    }
    let mut lines = lines.into_iter();
    let start = lines.next().unwrap_or_default();
    let mut start = start.split(' ').map(str::to_owned);
    let mut request = Request {
        method: start.next().unwrap_or_default(),
        path: start.next().unwrap_or_default(),
        headers: lines
            .filter_map(|line| {
                let (name, value) = line.split_once(':')?;
                Some((name.to_ascii_lowercase(), value.trim().to_owned()))
            })
            .collect(),
        body: Vec::new(),
    };
    let length = request
        .header("content-length")
        .and_then(|n| n.parse().ok());
    head.set_limit(length.unwrap_or(0).min(MAX_BODY));
    head.read_to_end(&mut request.body)?;
    Ok(request)
}

fn send_error(client: &mut impl Write, status: u16, kind: &str, message: &str) -> io::Result<()> {
    let body = json!({"type": "error", "error": {"type": kind, "message": message}});
    send(client, &format!("{status} Error"), &body)
}

fn send(client: &mut impl Write, status: &str, body: &Value) -> io::Result<()> {
    let body = body.to_string();
    write!(
        client,
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Messages,
    Chat,
    /// It writes what the model thinks into the content.
    Mistral,
    Responses,
    Google,
}

/// A chunked `text/event-stream` body with Anthropic's events, with pieces of the Chat kind, with
/// the events of the Responses kind, or with Google's.
struct Stream<'a, C> {
    client: &'a mut C,
    /// Makes the ids of this message unlike those of the others.
    number: usize,
    form: Form,
    model: &'a str,
}

impl<'a, C: Write> Stream<'a, C> {
    fn open(client: &'a mut C, number: usize, model: &'a str, form: Form) -> io::Result<Self> {
        client.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
              transfer-encoding: chunked\r\nconnection: close\r\n\r\n",
        )?;
        let mut stream = Self {
            client,
            number,
            form,
            model,
        };
        if form == Form::Google {
            return Ok(stream);
        }
        if form == Form::Responses {
            let response = json!({
                "id": format!("resp_fake_{number}"),
                "status": "in_progress",
                "model": model,
                "usage": null,
            });
            stream.event("response.created", json!({ "response": response }))?;
            return Ok(stream);
        }
        if form != Form::Messages {
            stream.piece(&json!({"role": "assistant", "content": ""}), None)?;
            return Ok(stream);
        }
        let message = json!({
            "id": format!("msg_fake_{number}"),
            "type": "message",
            "role": "assistant",
            "model": model,
            "content": [],
            "stop_reason": null,
            "stop_sequence": null,
            "usage": {"input_tokens": 10, "cache_creation_input_tokens": 0,
                "cache_read_input_tokens": 0, "output_tokens": 1,
                "inference_geo": "global"},
        });
        stream.event("message_start", json!({ "message": message }))?;
        stream.event("ping", json!({}))?;
        Ok(stream)
    }

    fn event(&mut self, kind: &str, mut data: Value) -> io::Result<()> {
        if let Some(fields) = data.as_object_mut() {
            fields.insert("type".into(), kind.into());
        }
        let name = match self.form {
            Form::Messages | Form::Responses => format!("event: {kind}\n"),
            Form::Chat | Form::Mistral | Form::Google => String::new(),
        };
        self.write(&format!("{name}data: {data}\n\n"))
    }

    fn write(&mut self, event: &str) -> io::Result<()> {
        write!(self.client, "{:x}\r\n{event}\r\n", event.len())
    }

    /// Of an answer of the Chat kind.
    fn piece(&mut self, delta: &Value, end: Option<&str>) -> io::Result<()> {
        let choice = json!({"index": 0, "delta": delta, "finish_reason": end});
        let id = format!("chat_fake_{}", self.number);
        let piece = json!({"id": id, "model": self.model, "choices": [choice], "usage": null});
        self.write(&format!("data: {piece}\n\n"))
    }

    fn pieces(&mut self, blocks: &[Block]) -> io::Result<()> {
        for (index, block) in blocks.iter().enumerate() {
            match block {
                Block::Text(text) => {
                    for word in text.split_inclusive(' ') {
                        self.piece(&json!({"content": word}), None)?;
                    }
                }
                Block::Thinking(text) if self.form == Form::Mistral => {
                    let thinking = json!([{"type": "text", "text": text}]);
                    let part = json!({"type": "thinking", "thinking": thinking});
                    self.piece(&json!({"content": [part]}), None)?;
                }
                // OpenRouter says it twice: as text, and as a piece that pi gives back as it came.
                Block::Thinking(text) if makers::of(self.model) == Some(&makers::OPENROUTER) => {
                    let detail = json!({
                        "type": "reasoning.text", "text": text, "format": "unknown",
                        "index": 0, "signature": null,
                    });
                    self.piece(
                        &json!({"reasoning": text, "reasoning_details": [detail]}),
                        None,
                    )?;
                }
                Block::Thinking(text) => {
                    self.piece(&json!({"reasoning_content": text}), None)?;
                }
                Block::Redacted => {}
                Block::Tool { name, input } => {
                    let id = format!("call_fake_{}_{index}", self.number);
                    let function = json!({"name": name, "arguments": ""});
                    let call = json!({
                        "index": 0, "id": id, "type": "function", "function": function,
                    });
                    self.piece(&json!({"tool_calls": [call]}), None)?;
                    for piece in cut(input) {
                        let call = json!({"index": 0, "function": {"arguments": piece}});
                        self.piece(&json!({"tool_calls": [call]}), None)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Of an answer of the Responses kind. Each block is an item, which pi takes as a whole from
    /// the event that ends it.
    fn items(&mut self, blocks: &[Block]) -> io::Result<()> {
        for (index, block) in blocks.iter().enumerate() {
            let id = format!("fake_{}_{index}", self.number);
            let thought = |summary: Value, sealed: Option<&str>| {
                json!({
                    "type": "reasoning",
                    "id": format!("rs_{id}"),
                    "summary": summary,
                    "encrypted_content": sealed,
                })
            };
            let (added, between, done) = match block {
                Block::Text(text) => {
                    let part = |text: &str| json!({"type": "output_text", "text": text, "annotations": []});
                    let message = |status: &str, content: Value| {
                        json!({
                            "type": "message",
                            "id": format!("msg_{id}"),
                            "role": "assistant",
                            "status": status,
                            "content": content,
                        })
                    };
                    let mut between = vec![("content_part.added", json!({"part": part("")}))];
                    between.extend(
                        text.split_inclusive(' ')
                            .map(|word| ("output_text.delta", json!({"delta": word}))),
                    );
                    let done = message("completed", json!([part(text)]));
                    (message("in_progress", json!([])), between, done)
                }
                Block::Thinking(text) => (
                    thought(json!([]), None),
                    vec![
                        ("reasoning_summary_text.delta", json!({"delta": text})),
                        ("reasoning_summary_part.done", json!({})),
                    ],
                    thought(
                        json!([{"type": "summary_text", "text": text}]),
                        Some("c2ln"),
                    ),
                ),
                Block::Redacted => (
                    thought(json!([]), None),
                    Vec::new(),
                    thought(json!([]), Some("c2VjcmV0")),
                ),
                Block::Tool { name, input } => {
                    let call = |status: &str, arguments: &str| {
                        json!({
                            "type": "function_call",
                            "id": format!("fc_{id}"),
                            "call_id": format!("call_{id}"),
                            "name": name,
                            "arguments": arguments,
                            "status": status,
                        })
                    };
                    let mut between: Vec<_> = cut(input)
                        .into_iter()
                        .map(|piece| ("function_call_arguments.delta", json!({"delta": piece})))
                        .collect();
                    between.push(("function_call_arguments.done", json!({"arguments": input})));
                    (call("in_progress", ""), between, call("completed", input))
                }
            };
            self.event(
                "response.output_item.added",
                json!({"output_index": index, "item": added}),
            )?;
            for (kind, mut data) in between {
                data["output_index"] = index.into();
                self.event(&format!("response.{kind}"), data)?;
            }
            self.event(
                "response.output_item.done",
                json!({"output_index": index, "item": done}),
            )?;
        }
        Ok(())
    }

    /// One event of Google's: what it has to say of the answer, and the usage so far.
    fn generated(&mut self, candidate: Value, usage: Value) -> io::Result<()> {
        let event = json!({
            "candidates": [candidate],
            "usageMetadata": usage,
            "modelVersion": self.model,
        });
        self.write(&format!("data: {event}\n\n"))
    }

    /// Of an answer of Google's. A signature stands beside what it signs, and one of thinking that
    /// only the API can read beside no text at all.
    fn parts(&mut self, blocks: &[Block]) -> io::Result<()> {
        for (index, block) in blocks.iter().enumerate() {
            let parts = match block {
                Block::Text(text) => text
                    .split_inclusive(' ')
                    .map(|word| json!({"text": word}))
                    .collect(),
                Block::Thinking(text) => vec![
                    json!({"text": text, "thought": true}),
                    json!({"text": "", "thought": true, "thoughtSignature": "c2ln"}),
                ],
                Block::Redacted => vec![json!({"text": "", "thoughtSignature": "c2VjcmV0"})],
                Block::Tool { name, input } => {
                    let id = format!("call_fake_{}_{index}", self.number);
                    let args: Value = serde_json::from_str(input).unwrap_or_default();
                    let call = json!({"name": name, "args": args, "id": id});
                    vec![json!({"functionCall": call, "thoughtSignature": "c2ln"})]
                }
            };
            for part in parts {
                let content = json!({"role": "model", "parts": [part]});
                let usage = json!({"promptTokenCount": 10, "totalTokenCount": 10});
                self.generated(json!({ "content": content }), usage)?;
            }
        }
        Ok(())
    }

    fn blocks(&mut self, blocks: &[Block]) -> io::Result<()> {
        if self.form == Form::Google {
            return self.parts(blocks);
        }
        if self.form == Form::Responses {
            return self.items(blocks);
        }
        if self.form != Form::Messages {
            return self.pieces(blocks);
        }
        for (index, block) in blocks.iter().enumerate() {
            let (start, deltas) = match block {
                Block::Text(text) => (
                    json!({"type": "text", "text": ""}),
                    text.split_inclusive(' ')
                        .map(|word| json!({"type": "text_delta", "text": word}))
                        .collect::<Vec<_>>(),
                ),
                Block::Thinking(text) => (
                    json!({"type": "thinking", "thinking": "", "signature": ""}),
                    vec![
                        json!({"type": "thinking_delta", "thinking": text}),
                        json!({"type": "signature_delta", "signature": "c2ln"}),
                    ],
                ),
                Block::Redacted => (
                    json!({"type": "redacted_thinking", "data": "c2VjcmV0"}),
                    Vec::new(),
                ),
                Block::Tool { name, input } => (
                    json!({
                        "type": "tool_use",
                        "id": format!("toolu_fake_{}_{index}", self.number),
                        "name": name,
                        "input": {},
                    }),
                    cut(input)
                        .into_iter()
                        .map(|piece| json!({"type": "input_json_delta", "partial_json": piece}))
                        .collect(),
                ),
            };
            self.event(
                "content_block_start",
                json!({"index": index, "content_block": start}),
            )?;
            for delta in deltas {
                self.event(
                    "content_block_delta",
                    json!({"index": index, "delta": delta}),
                )?;
            }
            self.event("content_block_stop", json!({ "index": index }))?;
        }
        Ok(())
    }

    fn message(&mut self, blocks: &[Block]) -> io::Result<()> {
        self.blocks(blocks)?;
        let calls_tool = blocks
            .iter()
            .any(|block| matches!(block, Block::Tool { .. }));
        self.end(if calls_tool { "tool_use" } else { "end_turn" })
    }

    /// The event that ends an answer of the Responses kind has the usage. pi sees by the items
    /// whether a tool is called.
    fn last(&mut self, reason: &str) -> io::Result<()> {
        let (status, why) = match reason {
            "refusal" => ("incomplete", json!({"reason": "content_filter"})),
            _ => ("completed", Value::Null),
        };
        let usage = json!({
            "input_tokens": 10,
            "output_tokens": 20,
            "total_tokens": 30,
            "input_tokens_details": {"cached_tokens": 0},
            "output_tokens_details": {"reasoning_tokens": 0},
        });
        let response = json!({
            "id": format!("resp_fake_{}", self.number),
            "status": status,
            "model": self.model,
            "incomplete_details": why,
            "usage": usage,
        });
        self.event(
            &format!("response.{status}"),
            json!({ "response": response }),
        )?;
        self.close()
    }

    fn end(&mut self, reason: &str) -> io::Result<()> {
        if self.form == Form::Google {
            // A tool that is called ends an answer in no other way.
            let reason = if reason == "refusal" {
                "SAFETY"
            } else {
                "STOP"
            };
            let usage = json!({
                "promptTokenCount": 10,
                "candidatesTokenCount": 15,
                "thoughtsTokenCount": 5,
                "totalTokenCount": 30,
            });
            self.generated(json!({ "finishReason": reason }), usage)?;
            return self.close();
        }
        if self.form == Form::Responses {
            return self.last(reason);
        }
        if self.form != Form::Messages {
            let reason = match reason {
                "tool_use" => "tool_calls",
                "refusal" => "content_filter",
                _ => "stop",
            };
            self.piece(&json!({}), Some(reason))?;
            let usage = json!({"prompt_tokens": 10, "completion_tokens": 20, "total_tokens": 30});
            let last = json!({"model": self.model, "choices": [], "usage": usage});
            self.write(&format!("data: {last}\n\n"))?;
            self.write("data: [DONE]\n\n")?;
            return self.close();
        }
        self.event(
            "message_delta",
            json!({
                "delta": {"stop_reason": reason, "stop_sequence": null},
                "usage": {"input_tokens": 10, "cache_creation_input_tokens": 0,
                    "cache_read_input_tokens": 0, "output_tokens": 20},
            }),
        )?;
        self.event("message_stop", json!({}))?;
        self.close()
    }

    fn close(&mut self) -> io::Result<()> {
        self.client.write_all(b"0\r\n\r\n")
    }
}

/// The pieces in which the input of a tool is sent.
fn cut(input: &str) -> Vec<String> {
    let chars: Vec<char> = input.chars().collect();
    chars
        .chunks(7)
        .map(|piece| piece.iter().collect())
        .collect()
}
