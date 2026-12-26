//! `github.com` for a test: git's own HTTP server behind TLS. Its repositories are real, so what
//! a push did is there to be looked at.

use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use rustls::{ServerConnection, StreamOwned};

use crate::anthropic::{PATIENCE, Request, lock, read_request};
use crate::tls;

/// A request with its body as it came.
pub type GitRequest = Request<Vec<u8>>;

/// What becomes of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Answered,
    /// It is carried out, and the connection closes without an answer.
    Lost,
}

/// Runs until the test process ends.
#[derive(Debug)]
pub struct FakeGitHub {
    address: SocketAddr,
    root: Vec<u8>,
    requests: Arc<Mutex<Vec<GitRequest>>>,
}

impl FakeGitHub {
    /// Serves the bare repositories in this directory, `owner/name.git`. `decide` sees a request
    /// before it is carried out, on a thread of its own, and may take its time.
    pub fn start(
        repositories: PathBuf,
        decide: impl Fn(&GitRequest) -> Fate + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let (root, tls) = tls::server(&["github.com"])?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let requests: Arc<Mutex<Vec<GitRequest>>> = Arc::default();
        let place = Arc::new((repositories, decide, Arc::clone(&requests)));
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let (place, tls) = (Arc::clone(&place), Arc::clone(&tls));
                // An error means that the client is gone, which is its right.
                thread::spawn(move || -> io::Result<()> {
                    let (repositories, decide, requests) = &*place;
                    client.set_read_timeout(Some(PATIENCE))?;
                    let session = ServerConnection::new(tls).map_err(io::Error::other)?;
                    let mut client = StreamOwned::new(session, client);
                    let request = read_request(&mut client)?;
                    lock(requests).push(request.clone());
                    let fate = decide(&request);
                    let protocol = request.header("git-protocol");
                    let (method, path) = (&request.method, &request.path);
                    let answered = git_backend(repositories, method, path, protocol, &request.body);
                    let (status, kind, body) = answered?;
                    if fate == Fate::Lost {
                        return Ok(());
                    }
                    write!(
                        client,
                        "HTTP/1.1 {status} -\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n\
                         connection: close\r\n\r\n",
                        body.len()
                    )?;
                    client.write_all(&body)?;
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
    pub fn requests(&self) -> Vec<GitRequest> {
        lock(&self.requests).clone()
    }
}

/// What git's own HTTP server answers to somebody it knows: status, content type and body.
#[expect(
    clippy::disallowed_methods,
    reason = "the tests start the real git, wherever it is"
)]
pub fn git_backend(
    repositories: &Path,
    method: &str,
    target: &str,
    protocol: Option<&str>,
    body: &[u8],
) -> io::Result<(u16, String, Vec<u8>)> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let service = path.rsplit('/').next().unwrap_or_default();
    let mut server = Command::new("git");
    server
        .arg("http-backend")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", repositories)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_PROJECT_ROOT", repositories)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("GIT_PROTOCOL", protocol.unwrap_or_default())
        .env("REMOTE_USER", "someone")
        .env("REQUEST_METHOD", method)
        .env("PATH_INFO", path)
        .env("QUERY_STRING", query)
        .env("CONTENT_TYPE", format!("application/x-{service}-request"));
    let output = feed(server, body)?;
    let broken = || io::Error::other(format!("git http-backend: {output:?}"));
    let mut pieces = output.stdout.windows(4);
    let end = pieces.position(|end| end == b"\r\n\r\n");
    let (head, body) = output.stdout.split_at(end.ok_or_else(broken)? + 4);
    let head = String::from_utf8_lossy(head);
    let header = |name: &str| head.lines().find_map(|line| line.strip_prefix(name));
    let status = header("Status: ").map_or(Some(200), |status| status.get(..3)?.parse().ok());
    let kind = header("Content-Type: ").unwrap_or("text/plain");
    Ok((status.ok_or_else(broken)?, kind.to_owned(), body.to_vec()))
}

/// Runs a program on this input.
pub fn feed(mut program: Command, input: &[u8]) -> io::Result<Output> {
    let mut child = program
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take();
    let input = input.to_vec();
    // git may answer before it has read everything, or leave without reading the rest.
    let writer = thread::spawn(move || stdin.map(|mut stdin| stdin.write_all(&input)));
    let output = child.wait_with_output();
    drop(writer.join());
    output
}
