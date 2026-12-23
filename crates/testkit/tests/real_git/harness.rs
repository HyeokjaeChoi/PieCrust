//! A real git client and a real git server, and between them a small HTTP server that hands
//! every request to the test.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::{fs, thread};

/// The server's repository in a [`Place`].
pub(crate) const SERVER: &str = "server/owner/name.git";
/// The same repository as the user knows it.
pub(crate) const GITHUB: &str = "https://github.com/Owner/Name.git";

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
    let output = feed(tool, input);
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

/// A directory with the server's repositories in `server` and the client's beside it.
#[derive(Debug, Clone)]
pub(crate) struct Place(PathBuf);

impl Place {
    /// `server/owner/name.git` has the branches `main` and `old`. `work` has a clone with one
    /// more commit on `main`, and its `origin` is GitHub's address of that repository.
    pub(crate) fn new(name: &str, object_format: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join("real_git")
            .join(name);
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(root.join("home")).unwrap();
        let place = Self(root);
        let format = format!("--object-format={object_format}");
        place.done(
            ".",
            &["init", "-q", "--bare", "-b", "main", &format, SERVER],
        );
        place.done(".", &["init", "-q", "-b", "main", &format, "work"]);
        for message in ["one", "two"] {
            place.commit("work", message);
        }
        let server = format!("../{SERVER}");
        place.done(
            "work",
            &["push", "-q", &server, "main", "main~1:refs/heads/old"],
        );
        place.commit("work", "three");
        place.done("work", &["remote", "add", "origin", GITHUB]);
        place
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The same content, dates and parents always give the same object ID.
    pub(crate) fn commit(&self, directory: &str, message: &str) {
        self.done(directory, &["commit", "-q", "--allow-empty", "-m", message]);
    }

    pub(crate) fn done(&self, directory: &str, arguments: &[&str]) -> String {
        let output = self.git(directory, arguments).output().unwrap();
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    pub(crate) fn program(&self, path: &str, script: &str) {
        fs::write(self.path(path), script).unwrap();
        fs::set_permissions(self.path(path), fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Runs git in `work` with GitHub's addresses led to the server at `url`, as in a session.
    pub(crate) fn push(&self, url: &str, arguments: &[&str]) -> Output {
        self.push_command(url, arguments).output().unwrap()
    }

    pub(crate) fn push_command(&self, url: &str, arguments: &[&str]) -> Command {
        let instead = format!("url.{url}/git/.insteadOf=https://github.com/");
        let mut git = self.git("work", &["-c", &instead]);
        git.args(arguments);
        git
    }

    /// git without this machine's configuration, credentials or repositories.
    #[expect(clippy::disallowed_methods, reason = "the tests start the real git")]
    pub(crate) fn git(&self, directory: &str, arguments: &[&str]) -> Command {
        let mut git = Command::new("git");
        git.args(arguments)
            .current_dir(self.0.join(directory))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.0.join("home"))
            .env("GIT_CEILING_DIRECTORIES", &self.0)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .stdin(Stdio::null());
        for who in ["AUTHOR", "COMMITTER"] {
            git.env(format!("GIT_{who}_NAME"), "Test")
                .env(format!("GIT_{who}_EMAIL"), "test@example.com")
                .env(format!("GIT_{who}_DATE"), "2026-01-01T00:00:00Z");
        }
        git
    }

    /// What git's own HTTP server answers. `target` starts at `server`.
    pub(crate) fn backend(
        &self,
        method: &str,
        target: &str,
        header: Option<&str>,
        body: &[u8],
    ) -> Answer {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let service = path.rsplit('/').next().unwrap();
        let mut server = self.git(".", &["http-backend"]);
        server
            .env("GIT_PROJECT_ROOT", self.path("server"))
            .env("GIT_HTTP_EXPORT_ALL", "1")
            .env("GIT_PROTOCOL", header.unwrap_or(""))
            .env("REMOTE_USER", "someone")
            .env("REQUEST_METHOD", method)
            .env("PATH_INFO", path)
            .env("QUERY_STRING", query)
            .env("CONTENT_TYPE", format!("application/x-{service}-request"));
        let output = feed(server, body);
        assert!(output.status.success(), "{output:?}");
        let end = output
            .stdout
            .windows(4)
            .position(|end| end == b"\r\n\r\n")
            .unwrap();
        let (head, body) = output.stdout.split_at(end + 4);
        let head = String::from_utf8(head.to_vec()).unwrap();
        let header = |name: &str| head.lines().find_map(|line| line.strip_prefix(name));
        let status = header("Status: ").map_or(200, |status| {
            let (code, _) = status.split_once(' ').unwrap();
            code.parse().unwrap()
        });
        let content_type = header("Content-Type: ").unwrap_or("text/plain");
        (status, content_type.to_owned(), body.to_vec())
    }

    /// Adds a commit to `main` on the server that `work` does not have.
    pub(crate) fn commit_on_the_server(&self) {
        let commit = [
            "commit-tree",
            "main^{tree}",
            "-p",
            "main",
            "-m",
            "elsewhere",
        ];
        let commit = self.done(SERVER, &commit);
        self.done(SERVER, &["update-ref", "refs/heads/main", &commit]);
    }

    /// Every ref of the server's repository, as `<object ID> <name>`.
    pub(crate) fn refs(&self) -> Vec<String> {
        self.refs_of(SERVER)
    }

    pub(crate) fn refs_of(&self, repository: &str) -> Vec<String> {
        let format = "--format=%(objectname) %(refname)";
        let refs = self.done(repository, &["for-each-ref", format]);
        refs.lines().map(str::to_owned).collect()
    }
}

/// Runs a program on this input.
pub(crate) fn feed(mut program: Command, input: &[u8]) -> Output {
    let program = program
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = program.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let input = input.to_vec();
    // git may answer before it has read everything, or leave without reading the rest.
    let writer = thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output().unwrap();
    drop(writer.join().unwrap());
    output
}
