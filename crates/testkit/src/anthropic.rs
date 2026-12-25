//! A server that answers `POST /v1/messages` from a script, over real HTTP and SSE, and over
//! TLS as `api.anthropic.com` when asked to.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::crypto::ring;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use serde_json::{Value, json};

/// Longer than any test needs. Only a broken one waits this long.
const PATIENCE: Duration = Duration::from_secs(30);
const MAX_HEAD: u64 = 64 << 10;
const MAX_BODY: u64 = 64 << 20;

/// What the model does with one request. Replies are used up in order, whoever asks.
#[derive(Debug, Clone)]
pub enum Reply {
    /// Streams the blocks and ends the message.
    Message(Vec<Block>),
    /// Streams the blocks, then keeps the connection open and silent until the client leaves.
    Hang(Vec<Block>),
    /// Streams the blocks, then sends an `error` event such as `overloaded_error`.
    BreakOff(Vec<Block>, &'static str),
    /// An HTTP error with Anthropic's JSON body: the status and the error type.
    Error(u16, &'static str),
}

#[derive(Debug, Clone)]
pub enum Block {
    Text(&'static str),
    Thinking(&'static str),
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

/// A request as it arrived.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    /// With the query.
    pub path: String,
    /// In order, names in lower case.
    pub headers: Vec<(String, String)>,
    /// `Null` if it was not JSON.
    pub body: Value,
}

impl Request {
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
    /// One message for each client that left during a [`Reply::Hang`].
    left: SyncSender<()>,
}

impl FakeAnthropic {
    /// Listens on a free loopback port. A request beyond the script gets status 500.
    pub fn start(script: impl IntoIterator<Item = Reply>) -> io::Result<Self> {
        Self::listen(script, None)
    }

    /// The same behind TLS, as the host `api.anthropic.com` under a certificate authority that
    /// lives as long as this server: [`root`](Self::root) is what a client must trust.
    pub fn start_tls(script: impl IntoIterator<Item = Reply>) -> io::Result<Self> {
        let (root, tls) = authority().map_err(io::Error::other)?;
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
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A certificate authority in DER, and a server that proves under it to be the LLM host.
#[expect(
    deprecated,
    reason = "rustls prefers aws-lc-rs for its post-quantum key exchange; ring needs no C library build"
)]
fn authority() -> Result<(Vec<u8>, Arc<ServerConfig>), Box<dyn std::error::Error + Send + Sync>> {
    let authority_key = KeyPair::generate()?;
    let mut authority = CertificateParams::new(Vec::new())?;
    authority.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    // Its own name: OpenSSL takes a certificate whose issuer has its name for self-signed.
    authority
        .distinguished_name
        .push(DnType::CommonName, "authority of one fake model");
    let root = authority.self_signed(&authority_key)?.der().to_vec();

    let key = KeyPair::generate()?;
    let certificate = CertificateParams::new(vec!["api.anthropic.com".to_owned()])?
        .signed_by(&key, &Issuer::from_params(&authority, &authority_key))?;
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![certificate.der().clone()], key)?;
    Ok((root, Arc::new(config)))
}

impl Shared {
    /// `socket` is the connection below `client`, which is the same or TLS over it.
    fn serve(&self, mut client: impl Read + Write, socket: &TcpStream) -> io::Result<()> {
        socket.set_read_timeout(Some(PATIENCE))?;
        let request = read_request(&mut client)?;
        let messages = request.method == "POST" && request.path.starts_with("/v1/messages");
        let number = {
            let mut requests = lock(&self.requests);
            requests.push(request);
            requests.len()
        };
        if !messages {
            return send_error(&mut client, 404, "not_found_error", "no such path");
        }
        let reply = lock(&self.script).pop_front();
        match reply {
            None => send_error(
                &mut client,
                500,
                "api_error",
                "the script has no more replies",
            ),
            Some(Reply::Error(status, kind)) => send_error(&mut client, status, kind, kind),
            Some(Reply::Message(blocks)) => {
                let mut stream = Stream::open(&mut client, number)?;
                stream.blocks(&blocks)?;
                stream.end(&blocks)
            }
            Some(Reply::BreakOff(blocks, kind)) => {
                let mut stream = Stream::open(&mut client, number)?;
                stream.blocks(&blocks)?;
                stream.event("error", json!({"error": {"type": kind, "message": kind}}))?;
                stream.close()
            }
            Some(Reply::Hang(blocks)) => {
                Stream::open(&mut client, number)?.blocks(&blocks)?;
                socket.set_read_timeout(None)?;
                // The client has sent its request, so this returns only when it leaves.
                while matches!(client.read(&mut [0; 64]), Ok(1..)) {}
                self.left.send(()).map_err(io::Error::other)
            }
        }
    }
}

fn read_request(client: &mut impl Read) -> io::Result<Request> {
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
        body: Value::Null,
    };
    let length = request
        .header("content-length")
        .and_then(|n| n.parse().ok());
    let mut body = Vec::new();
    head.set_limit(length.unwrap_or(0).min(MAX_BODY));
    head.read_to_end(&mut body)?;
    request.body = serde_json::from_slice(&body).unwrap_or_default();
    Ok(request)
}

fn send_error(client: &mut impl Write, status: u16, kind: &str, message: &str) -> io::Result<()> {
    let body = json!({"type": "error", "error": {"type": kind, "message": message}}).to_string();
    write!(
        client,
        "HTTP/1.1 {status} Error\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A chunked `text/event-stream` body with Anthropic's events.
struct Stream<'a, C> {
    client: &'a mut C,
    /// Makes the ids of this message unlike those of the others.
    number: usize,
}

impl<'a, C: Write> Stream<'a, C> {
    fn open(client: &'a mut C, number: usize) -> io::Result<Self> {
        client.write_all(
            b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
              transfer-encoding: chunked\r\nconnection: close\r\n\r\n",
        )?;
        let mut stream = Self { client, number };
        let message = json!({
            "id": format!("msg_fake_{number}"),
            "type": "message",
            "role": "assistant",
            "model": "fake",
            "content": [],
            "stop_reason": null,
            "stop_sequence": null,
            "usage": {"input_tokens": 10, "output_tokens": 1},
        });
        stream.event("message_start", json!({ "message": message }))?;
        stream.event("ping", json!({}))?;
        Ok(stream)
    }

    fn event(&mut self, kind: &str, mut data: Value) -> io::Result<()> {
        if let Some(fields) = data.as_object_mut() {
            fields.insert("type".into(), kind.into());
        }
        let event = format!("event: {kind}\ndata: {data}\n\n");
        write!(self.client, "{:x}\r\n{event}\r\n", event.len())
    }

    fn blocks(&mut self, blocks: &[Block]) -> io::Result<()> {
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
                Block::Tool { name, input } => (
                    json!({
                        "type": "tool_use",
                        "id": format!("toolu_fake_{}_{index}", self.number),
                        "name": name,
                        "input": {},
                    }),
                    input
                        .chars()
                        .collect::<Vec<_>>()
                        .chunks(7)
                        .map(|piece| {
                            let piece = piece.iter().collect::<String>();
                            json!({"type": "input_json_delta", "partial_json": piece})
                        })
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

    fn end(&mut self, blocks: &[Block]) -> io::Result<()> {
        let calls_tool = blocks
            .iter()
            .any(|block| matches!(block, Block::Tool { .. }));
        let reason = if calls_tool { "tool_use" } else { "end_turn" };
        self.event(
            "message_delta",
            json!({
                "delta": {"stop_reason": reason, "stop_sequence": null},
                "usage": {"output_tokens": 20},
            }),
        )?;
        self.event("message_stop", json!({}))?;
        self.close()
    }

    fn close(&mut self) -> io::Result<()> {
        self.client.write_all(b"0\r\n\r\n")
    }
}
