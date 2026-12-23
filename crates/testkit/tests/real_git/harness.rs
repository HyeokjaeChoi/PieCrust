//! A real git client and a real git server, and between them a small HTTP server that hands
//! every request to the test.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::thread;

use piecrust_testkit::{Place, feed};

/// One request of git's client, with its body in one piece.
#[derive(Debug, Clone, Default)]
pub(crate) struct Request {
    pub(crate) method: String,
    pub(crate) target: String,
    /// Names in lower case.
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Request {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        let (_, value) = self.headers.iter().find(|(key, _)| key == name)?;
        Some(value)
    }
}

/// Status, content type and body.
pub(crate) type Answer = (u16, String, Vec<u8>);

/// Starts a server that lives as long as the test process, and returns its URL.
pub(crate) fn serve(mut answer: impl FnMut(Request) -> Answer + Send + 'static) -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let Some(request) = read(&client) else {
                continue;
            };
            let (status, content_type, body) = answer(request);
            let head = format!(
                "HTTP/1.1 {status} -\r\nContent-Type: {content_type}\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let sent = (&client).write_all(&[head.as_bytes(), &body].concat());
            sent.unwrap();
        }
    });
    url
}

/// The client is git itself, so this reads no more of HTTP than git writes.
fn read(client: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(client);
    let first = line(&mut reader)?;
    let mut words = first.split(' ').map(str::to_owned);
    let mut request = Request {
        method: words.next()?,
        target: words.next()?,
        ..Request::default()
    };
    while let Some((name, value)) = line(&mut reader)?.split_once(':') {
        let header = (name.to_ascii_lowercase(), value.trim().to_owned());
        request.headers.push(header);
    }
    if request.header("transfer-encoding") == Some("chunked") {
        loop {
            let size = usize::from_str_radix(&line(&mut reader)?, 16).ok()?;
            let chunk = bytes(&mut reader, size)?;
            line(&mut reader)?;
            if size == 0 {
                break;
            }
            request.body.extend(chunk);
        }
    } else {
        let length = request.header("content-length").unwrap_or("0");
        request.body = bytes(&mut reader, length.parse().ok()?)?;
    }
    // git packs the body of a longer fetch.
    if request.header("content-encoding") == Some("gzip") {
        request.body = tool("gzip", &["-dc"], &request.body);
    }
    Some(request)
}

#[expect(
    clippy::disallowed_methods,
    reason = "a system tool saves this test a crate"
)]
pub(crate) fn tool(name: &str, arguments: &[&str], input: &[u8]) -> Vec<u8> {
    let mut tool = Command::new(name);
    tool.args(arguments);
    let output = feed(tool, input).unwrap();
    assert!(output.status.success(), "{output:?}");
    output.stdout
}

fn line(reader: &mut impl BufRead) -> Option<String> {
    let mut line = Vec::new();
    reader.take(1 << 16).read_until(b'\n', &mut line).ok()?;
    String::from_utf8(line.trim_ascii_end().to_vec()).ok()
}

fn bytes(reader: &mut impl Read, size: usize) -> Option<Vec<u8>> {
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

pub(crate) fn place(name: &str, object_format: &str) -> Place {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("real_git");
    Place::new(root.join(name), object_format)
}
