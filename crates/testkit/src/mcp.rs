//! A remote MCP server for a test, behind TLS. It has the tools `create_issue` and `get_issue`,
//! and does nothing but remember what it was asked for. A call without arguments fails.

use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::thread;

use rustls::{ServerConnection, StreamOwned};
use serde_json::{Value, json};

use crate::Fate;
use crate::anthropic::{PATIENCE, Request, lock, read_request};
use crate::tls;

/// The ID of the one session that a server with sessions has.
const SESSION: &str = "session-of-the-fake";

/// Runs until the test process ends.
#[derive(Debug)]
pub struct FakeMcp {
    address: SocketAddr,
    root: Vec<u8>,
    requests: Arc<Mutex<Vec<Request>>>,
}

impl FakeMcp {
    /// The server at `host`. With `sessions` it speaks 2025-06-18, and otherwise 2026-07-28, and
    /// not the other one. `decide` sees each call of a tool, on a thread of its own, and may take
    /// its time.
    pub fn start(
        host: &str,
        sessions: bool,
        decide: impl Fn(&Request) -> Fate + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let (root, tls) = tls::server(&[host])?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let requests: Arc<Mutex<Vec<Request>>> = Arc::default();
        let place = Arc::new((decide, Arc::clone(&requests)));
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let (place, tls) = (Arc::clone(&place), Arc::clone(&tls));
                // An error means that the client is gone, which is its right.
                thread::spawn(move || -> io::Result<()> {
                    let (decide, requests) = &*place;
                    client.set_read_timeout(Some(PATIENCE))?;
                    let session = ServerConnection::new(tls).map_err(io::Error::other)?;
                    let mut client = StreamOwned::new(session, client);
                    let Request {
                        method,
                        path,
                        headers,
                        body,
                    } = read_request(&mut client)?;
                    let request = Request {
                        method,
                        path,
                        headers,
                        body: serde_json::from_slice(&body).map_err(io::Error::other)?,
                    };
                    lock(requests).push(request.clone());
                    let answer = answer(&request, sessions);
                    if request.body["method"] == "tools/call" && decide(&request) == Fate::Lost {
                        return Ok(());
                    }
                    client.write_all(answer.as_bytes())?;
                    client.conn.send_close_notify();
                    client.flush()
                });
            }
        });
        Ok(Self {
            address,
            root,
            requests,
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The certificate authority in DER. It is the one of every fake of this process.
    pub fn root(&self) -> &[u8] {
        &self.root
    }

    /// Every request so far, in the order they arrived.
    pub fn requests(&self) -> Vec<Request> {
        lock(&self.requests).clone()
    }

    /// What the calls among them were for: the name and the arguments.
    pub fn calls(&self) -> Vec<(String, Value)> {
        let requests = self.requests();
        let calls = requests.iter().map(|request| &request.body);
        calls
            .filter(|body| body["method"] == "tools/call")
            .map(|body| {
                let params = &body["params"];
                let name = params["name"].as_str().unwrap_or_default();
                (name.to_owned(), params["arguments"].clone())
            })
            .collect()
    }
}

fn answer(request: &Request, sessions: bool) -> String {
    let http = |status: &str, headers: &str, body: &str| {
        format!(
            "HTTP/1.1 {status} -\r\ncontent-type: application/json\r\n{headers}content-length: \
             {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    let result = |headers: &str, result: Value| {
        let body = json!({"jsonrpc": "2.0", "id": request.body["id"], "result": result});
        http("200", headers, &body.to_string())
    };
    let tool = |name: &str, about: &str| json!({"name": name, "description": about, "inputSchema": {"type": "object"}});
    let in_session = request.header("mcp-session-id") == Some(SESSION);
    match request.body["method"].as_str() {
        Some("initialize") if sessions => result(
            &format!("mcp-session-id: {SESSION}\r\n"),
            json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}}),
        ),
        _ if in_session != sessions => http("400", "", "{}"),
        Some("notifications/initialized") => http("202", "", ""),
        Some("tools/list") => result(
            "",
            json!({"tools": [
                tool("create_issue", "Makes an issue."),
                tool("get_issue", "Reads an issue."),
            ]}),
        ),
        Some("tools/call") => {
            let params = &request.body["params"];
            let fails = params["arguments"] == json!({});
            let how = if fails { "no title" } else { "done" };
            let text = format!("{how}: {}", params["name"].as_str().unwrap_or_default());
            let content = json!([{"type": "text", "text": text}]);
            result("", json!({"content": content, "isError": fails}))
        }
        _ => http("404", "", "{}"),
    }
}
