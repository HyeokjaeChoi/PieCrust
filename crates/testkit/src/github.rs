//! `github.com` for a test: git's own HTTP server behind TLS. Its repositories are real, so what
//! a push did is there to be looked at.

use std::fs;
use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use rustls::{ServerConnection, StreamOwned};
use serde_json::{Value, json};

use crate::anthropic::{PATIENCE, Request, lock, read_request};
use crate::tls;

/// A request with its body as it came.
pub type GitRequest = Request<Vec<u8>>;

/// The type of the answer to a push.
const PUSHED: &str = "application/x-git-receive-pack-result";

/// What becomes of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Answered,
    /// It is carried out, and the connection closes without an answer.
    Lost,
    /// Nothing is carried out, and this is the answer to the push.
    Refused(&'static [u8]),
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
                    let (status, kind, body) = match fate {
                        Fate::Refused(answer) => (200, PUSHED.to_owned(), answer.to_vec()),
                        _ => git_backend(repositories, method, path, protocol, &request.body)?,
                    };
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

/// The API of GitHub for the same repositories, and the place where it keeps the logs of its
/// Actions. It opens pull requests and remembers them. Each commit has one workflow, which has
/// failed. Runs until the test process ends.
#[derive(Debug)]
pub struct FakeApi {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<GitRequest>>>,
}

impl FakeApi {
    /// The hosts that it is.
    pub const HOSTS: [&str; 2] = ["api.github.com", "logs.blob.core.windows.net"];

    /// What the log of the failed job says.
    pub const LOG: &str = "the log of the fake";

    /// `decide` sees a request before it is carried out.
    pub fn start(
        repositories: PathBuf,
        decide: impl Fn(&GitRequest) -> Fate + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let (_, tls) = tls::server(&Self::HOSTS)?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        let requests: Arc<Mutex<Vec<GitRequest>>> = Arc::default();
        let all = Arc::clone(&requests);
        // One after another: the product asks for one thing at a time.
        thread::spawn(move || {
            let mut pulls = Vec::new();
            for client in listener.incoming().flatten() {
                let serve = || -> io::Result<()> {
                    client.set_read_timeout(Some(PATIENCE))?;
                    let tls = ServerConnection::new(Arc::clone(&tls)).map_err(io::Error::other)?;
                    let mut client = StreamOwned::new(tls, client);
                    let request = read_request(&mut client)?;
                    lock(&all).push(request.clone());
                    let fate = decide(&request);
                    let (status, more, body) = answer(&repositories, &mut pulls, &request);
                    if fate == Fate::Lost {
                        return Ok(());
                    }
                    write!(
                        client,
                        "HTTP/1.1 {status} -\r\n{more}content-length: {}\r\n\
                         connection: close\r\n\r\n{body}",
                        body.len()
                    )?;
                    client.conn.send_close_notify();
                    client.flush()
                };
                // An error means that the client is gone, which is its right.
                serve().ok();
            }
        });
        Ok(Self { address, requests })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Every request so far, in the order they arrived.
    pub fn requests(&self) -> Vec<GitRequest> {
        lock(&self.requests).clone()
    }
}

/// Status, headers and body.
fn answer(
    repositories: &Path,
    pulls: &mut Vec<Value>,
    request: &GitRequest,
) -> (u16, String, String) {
    let ok = |json: Value| (200, String::new(), json.to_string());
    let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
    if path == "/log" {
        return (200, String::new(), FakeApi::LOG.to_owned());
    }
    let missing = || {
        (
            404,
            String::new(),
            json!({"message": "Not Found"}).to_string(),
        )
    };
    let Some((name, asked)) = path.strip_prefix("/repos/").and_then(|path| {
        let at = path
            .match_indices('/')
            .nth(1)
            .map_or(path.len(), |(at, _)| at);
        path.split_at_checked(at)
    }) else {
        return missing();
    };
    let commit = |branch: &str| {
        let refs = repositories.join(format!("{name}.git/refs/heads"));
        let id = fs::read_to_string(refs.join(branch)).ok()?;
        Some(id.trim().to_owned())
    };
    let parts: Vec<&str> = asked.split('/').skip(1).collect();
    match (&*request.method, &*parts) {
        ("GET", []) => ok(json!({"full_name": name, "default_branch": "main", "private": true})),
        ("GET", ["git", "ref", "heads", branch @ ..]) => {
            let branch = branch.join("/");
            commit(&branch).map_or_else(missing, |id| {
                ok(json!({"ref": format!("refs/heads/{branch}"),
                          "object": {"type": "commit", "sha": id}}))
            })
        }
        ("GET", ["pulls"]) => {
            let of_branch = |pull: &&Value| {
                let branch = pull["head"]["ref"].as_str().unwrap_or_default();
                query.ends_with(&format!(":{branch}"))
            };
            ok(pulls.iter().filter(of_branch).cloned().collect())
        }
        ("POST", ["pulls"]) => {
            let asked: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            let branch = asked["head"].as_str().unwrap_or_default();
            let pull = json!({
                "number": pulls.len() + 1, "state": "open", "title": asked["title"],
                "draft": asked["draft"], "base": {"ref": asked["base"]},
                "head": {"ref": branch, "sha": commit(branch), "repo": {"full_name": name}},
            });
            pulls.push(pull.clone());
            (201, String::new(), pull.to_string())
        }
        ("GET", ["actions", "runs"]) => {
            let commit = query.split(['=', '&']).nth(1);
            ok(json!({"total_count": 1, "workflow_runs": [{
                "id": 5, "name": "CI", "event": "push", "head_sha": commit,
                "status": "completed", "conclusion": "failure",
            }]}))
        }
        ("GET", ["actions", "runs", "5", "jobs"]) => {
            let step = json!({"number": 4, "name": "run", "status": "completed",
                              "conclusion": "failure"});
            ok(json!({"total_count": 1, "jobs": [{
                "id": 9, "name": "test", "status": "completed", "conclusion": "failure",
                "steps": [step],
            }]}))
        }
        ("GET", ["actions", "jobs", "9", "steps", "4", "logs"]) => {
            let [_, host] = FakeApi::HOSTS;
            (
                302,
                format!("location: https://{host}/log?sig=1\r\n"),
                String::new(),
            )
        }
        ("GET", ["commits", commit, "status"]) => {
            ok(json!({"sha": commit, "total_count": 0, "statuses": []}))
        }
        _ => missing(),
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
