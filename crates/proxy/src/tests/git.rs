//! The git route: whose credential goes where, what of a request goes on, and what git is told.

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use secrecy::ExposeSecret;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use super::{Authority, Limits, Reply, Seen, World, find, outside, read_request, tls_server};
use crate::{Fake, GitToken, Question};

/// Stands for the user's token. It must show up at the fake GitHub and nowhere else.
pub(super) const TOKEN: &str = "github_pat_MARKER-OF-THE-GIT-TOKEN";
/// `x-access-token:` and the token, as the system's `base64` writes them.
pub(super) const BASIC: &str =
    "eC1hY2Nlc3MtdG9rZW46Z2l0aHViX3BhdF9NQVJLRVItT0YtVEhFLUdJVC1UT0tFTg==";
/// A public address. Nothing is sent to it: the fake outside routes it to the test.
pub(super) const GITHUB: IpAddr = IpAddr::V4(Ipv4Addr::new(140, 82, 112, 3));
pub(super) const LISTED: &str = "git_repositories = ['github.com/owner/name']";
pub(super) const OLD: &str = "9e80398ee0a2b268e1a5d309ad0063926cf797d1";
pub(super) const NEW: &str = "17fbfff1bf27afd44e9a3ae4ecf3bab5cfbe8079";

const REFS: &str = "GET /git/owner/name.git/info/refs?service=git-upload-pack";
const FETCH: &str = "POST /git/owner/name.git/git-upload-pack";
pub(super) const PUSH: &str = "POST /git/owner/name.git/git-receive-pack";

pub(super) fn packet(line: &str) -> String {
    format!("{:04x}{line}", line.len() + 4)
}

/// An answer with a length.
pub(super) fn http(status: &str, kind: &str, body: impl AsRef<[u8]>) -> Vec<u8> {
    let body = body.as_ref();
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/x-git-{kind}\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    [head.as_bytes(), body].concat()
}

/// What a server lists that has one branch, in protocol 0.
fn list(service: &str, capabilities: &str) -> String {
    let service = packet(&format!("# service=git-{service}\n"));
    let line = packet(&format!("{OLD} refs/heads/main\0{capabilities}\n"));
    format!("{service}0000{line}0000")
}

/// GitHub as it answers when all is well.
pub(super) fn well(seen: &Seen) -> Vec<u8> {
    let target = seen.head.split(' ').nth(1).unwrap_or_default();
    match target.strip_prefix("/owner/name.git/").unwrap() {
        "info/refs?service=git-upload-pack" => http(
            "200 OK",
            "upload-pack-advertisement",
            list("upload-pack", "side-band-64k new-thing agent=git/github"),
        ),
        "info/refs?service=git-receive-pack" => http(
            "200 OK",
            "receive-pack-advertisement",
            list("receive-pack", "report-status side-band-64k push-options"),
        ),
        "git-upload-pack" => http("200 OK", "upload-pack-result", "0008NAK\nPACK of objects"),
        "git-receive-pack" => http(
            "200 OK",
            "receive-pack-result",
            "002e\x01000eunpack ok\n0017ok refs/heads/main\n00000000",
        ),
        other => unreachable!("{other}"),
    }
}

/// A GitHub that records every request and answers it with `answer`.
pub(super) async fn github(
    acceptor: TlsAcceptor,
    answer: impl Fn(&Seen) -> Vec<u8> + Clone + Send + Sync + 'static,
) -> (SocketAddr, mpsc::Receiver<Seen>) {
    let (tell, requests) = mpsc::channel(32);
    let serve = move |mut stream: TlsStream<TcpStream>| {
        let (tell, answer) = (tell.clone(), answer.clone());
        async move {
            let seen = read_request(&mut stream).await;
            let answer = answer(&seen);
            tell.send(seen).await.unwrap();
            // The proxy may hang up inside an answer that it does not want.
            let _sent = stream.write_all(&answer).await;
            let _closed = stream.shutdown().await;
        }
    };
    (tls_server(acceptor, serve).await, requests)
}

/// An outside with this GitHub and no LLM API.
pub(super) fn only_github(authority: &Authority, github: SocketAddr) -> Fake {
    with_github(outside(authority, (Ipv4Addr::LOCALHOST, 1).into()), github)
}

pub(super) fn with_github(mut fake: Fake, github: SocketAddr) -> Fake {
    fake.names.insert("github.com.".to_owned(), vec![GITHUB]);
    fake.routes.insert(SocketAddr::new(GITHUB, 443), github);
    fake
}

/// A proxy with one listed repository, the questions it asks, and what its GitHub sees.
pub(super) async fn world_with(
    limits: Limits,
    answer: impl Fn(&Seen) -> Vec<u8> + Clone + Send + Sync + 'static,
) -> (World, mpsc::Receiver<Question>, mpsc::Receiver<Seen>) {
    let authority = Authority::new();
    let (github, seen) = github(authority.server("github.com"), answer).await;
    let (world, questions) = World::asking(LISTED, only_github(&authority, github), limits).await;
    (world, questions, seen)
}

impl World {
    /// The headers of git 2.54.0, with the one that the proxy's own configuration adds.
    pub(super) fn git(&self) -> Vec<(&'static str, String)> {
        let config = self.proxy.git_config();
        let config = config.expose_secret();
        let header = config
            .split_once("extraHeader = Authorization: ")
            .unwrap()
            .1;
        vec![
            ("Host", format!("127.0.0.1:{}", self.port)),
            ("Authorization", header.lines().next().unwrap().to_owned()),
            ("User-Agent", "git/2.54.0".to_owned()),
            ("Accept", "*/*".to_owned()),
            ("Accept-Encoding", "deflate, gzip".to_owned()),
            ("Pragma", "no-cache".to_owned()),
        ]
    }

    /// A request of git with these headers more, as bytes.
    pub(super) fn git_request(&self, first: &str, more: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
        request(first, &self.git(), more, body)
    }

    pub(super) async fn ask_git(&self, first: &str, more: &[(&str, &str)], body: &[u8]) -> Reply {
        self.exchange(&self.git_request(first, more, body)).await
    }
}

/// `body` gets its length unless `more` says how it is framed.
fn request(
    first: &str,
    headers: &[(&'static str, String)],
    more: &[(&str, &str)],
    body: &[u8],
) -> Vec<u8> {
    let mut head = format!("{first} HTTP/1.1\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    for (name, value) in more {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    let framed = |name: &str| ["Transfer-Encoding", "Content-Length"].contains(&name);
    if !body.is_empty() && !more.iter().any(|(name, _)| framed(name)) {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    [head.as_bytes(), b"\r\n", body].concat()
}

/// What a clone in protocol 0 asks for.
fn want(id: &str) -> String {
    let want = packet(&format!("want {id} side-band-64k agent=git/2.54.0\n"));
    format!("{want}0000{}", packet("done\n"))
}

pub(super) fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

pub(super) fn chunk(body: &[u8]) -> Vec<u8> {
    let size = format!("{:x}\r\n", body.len());
    [size.as_bytes(), body, b"\r\n0\r\n\r\n"].concat()
}

/// The head that GitHub gets, word for word. `body` is the service and the length.
pub(super) fn sent_head(first: &str, protocol: &str, body: Option<(&str, usize)>) -> String {
    let mut head = format!(
        "{first} HTTP/1.1\r\nhost: github.com\r\nuser-agent: git/piecrust\r\n\
         accept-encoding: identity\r\nauthorization: Basic {BASIC}\r\n"
    );
    match body {
        Some((service, length)) => head.push_str(&format!(
            "accept: application/x-git-{service}-result\r\n\
             content-type: application/x-git-{service}-request\r\ncontent-length: {length}\r\n"
        )),
        None => head.push_str("accept: */*\r\n"),
    }
    head + protocol + "\r\n"
}

#[tokio::test]
async fn cp06_request_to_github_carries_something_of_the_client() {
    let (world, _questions, mut seen) = world_with(Limits::PRODUCT, well).await;
    let own = [
        ("Git-Protocol", "version=1"),
        ("Cookie", "session=EVIL"),
        ("X-Evil", "EVIL"),
        ("Referer", "http://evil.example/"),
    ];
    let reply = world.ask_git(REFS, &own, b"").await;
    // Without the capability that this proxy does not know.
    let offer = list("upload-pack", "side-band-64k agent=git/github");
    assert_eq!((reply.status, &reply.body), (200, &offer));
    let kind = "content-type: application/x-git-upload-pack-advertisement";
    assert!(reply.head.contains(kind), "{reply:?}");
    let first = "GET /owner/name.git/info/refs?service=git-upload-pack";
    let refs = seen.recv().await.unwrap();
    assert_eq!(refs.head, sent_head(first, "", None));

    // The other version, compressed and in chunks, as git sends a long body.
    let body = want(OLD);
    let packed = gzip(body.as_bytes());
    let cut = |at: usize| {
        let (one, two) = packed.split_at(at);
        let size = format!("{at:x}\r\n");
        [size.as_bytes(), one, b"\r\n", &chunk(two)].concat()
    };
    let chunks = cut(7);
    let framing = [
        ("Content-Encoding", "gzip"),
        ("Transfer-Encoding", "chunked"),
        ("Git-Protocol", "version=2"),
    ];
    let reply = world.ask_git(FETCH, &framing, &chunks).await;
    // In protocol 2 this body is no fetch.
    assert!(reply.body.contains("ERR "), "{reply:?}");
    let reply = world.ask_git(FETCH, &framing[..2], &chunks).await;
    assert_eq!(
        (reply.status, reply.body.as_str()),
        (200, "0008NAK\nPACK of objects")
    );
    let kind = "content-type: application/x-git-upload-pack-result";
    assert!(reply.head.contains(kind), "{reply:?}");
    let fetch = seen.recv().await.unwrap();
    let first = "POST /owner/name.git/git-upload-pack";
    let head = sent_head(first, "", Some(("upload-pack", body.len())));
    assert_eq!((fetch.head, fetch.body), (head, body.into_bytes()));
    assert_eq!(world.asked(), ["github.com.", "github.com."]);
    // Wherever the pieces end: inside the head of the gzip format, right behind it, and inside
    // its checksum.
    for at in (1..20).chain(packed.len() - 9..packed.len()) {
        let reply = world.ask_git(FETCH, &framing[..2], &cut(at)).await;
        assert_eq!(reply.body, "0008NAK\nPACK of objects", "{at}");
        let _seen = seen.recv().await;
    }
}

#[tokio::test]
async fn cp06_git_request_without_the_session_token_gets_the_credential() {
    let (world, _questions, _seen) = world_with(Limits::PRODUCT, well).await;
    let good = world.git();
    let token = good[1].1.clone();
    let without = |name: &str| {
        let mut headers = good.clone();
        headers.retain(|(header, _)| *header != name);
        headers
    };
    let bearer = format!("Bearer {}", world.token);
    let cut = token.get(..token.len() - 1).unwrap();
    for authorization in [
        &[][..],
        &[""],
        &["Basic "],
        &[cut],
        &[bearer.as_str()],
        &[token.as_str(), token.as_str()],
        // `piecrust:` without a password.
        &["Basic cGllY3J1c3Q6"],
    ] {
        let more: Vec<_> = authorization
            .iter()
            .map(|value| ("Authorization", *value))
            .collect();
        for first in [REFS, FETCH, PUSH] {
            let reply = world
                .exchange(&request(first, &without("Authorization"), &more, b""))
                .await;
            assert_eq!(reply.status, 403, "{authorization:?}: {reply:?}");
            assert_eq!(
                reply.body,
                "PieCrust: this needs the token of the session\n"
            );
        }
    }
    // The token in the place where pi puts it opens nothing here.
    let more = [("x-api-key", world.token.as_str())];
    let reply = world
        .exchange(&request(REFS, &without("Authorization"), &more, b""))
        .await;
    assert_eq!(reply.status, 403);
    // Nor does a web page that knows it, or a name that leads to loopback.
    let reply = world
        .ask_git(REFS, &[("Origin", "http://evil.example")], b"")
        .await;
    assert_eq!(reply.status, 403);
    let named = request(REFS, &without("Host"), &[("Host", "localhost")], b"");
    assert_eq!(world.exchange(&named).await.status, 403);
    assert!(world.asked().is_empty());
    assert_eq!(world.ask_git(REFS, &[], b"").await.status, 200);
}

/// git shows the text of a failed first request as `remote: ...`, and the `ERR` line of a
/// fetch as `fatal: remote error: ...`.
#[tokio::test]
async fn cp06_refused_git_request_is_sent_or_says_no_reason() {
    let (world, _questions, _seen) = world_with(Limits::PRODUCT, well).await;
    let not_listed = "the policy of this session does not list github.com/owner/other";
    let only = "only git fetch and git push over smart HTTP are forwarded";
    for (first, reason) in [
        (
            "GET /git/owner/other.git/info/refs?service=git-upload-pack",
            not_listed,
        ),
        (
            "GET /git/owner/other/info/refs?service=git-receive-pack",
            not_listed,
        ),
        ("POST /git/owner/other/git-upload-pack", not_listed),
        ("GET /git/owner/name.git/info/refs", only),
        ("GET /git/owner/name.git/HEAD", only),
        ("PUT /git/owner/name.git/git-upload-pack", only),
        ("GET /git/", only),
        (
            "GET /git/owner/name.git/../../o/n/info/refs?service=git-upload-pack",
            only,
        ),
    ] {
        let reply = world.ask_git(first, &[], b"").await;
        assert_eq!(reply.status, 403, "{first}: {reply:?}");
        assert_eq!(reply.body, format!("PieCrust: {reason}\n"), "{first}");
        assert!(
            reply.head.contains("content-type: text/plain"),
            "{first}: {reply:?}"
        );
    }
    // git LFS shows the message of such an answer. Of any other it says that access is denied.
    let batch = "POST /git/owner/name.git/info/lfs/objects/batch";
    let reply = world.ask_git(batch, &[], b"{}").await;
    let message = "PieCrust: git LFS is not forwarded; \
                   the user can fetch and push its files outside this session";
    assert_eq!(reply.status, 403);
    assert_eq!(reply.body, format!("{{\"message\":\"{message}\"}}"));
    let kind = "content-type: application/vnd.git-lfs+json\r\n";
    assert!(reply.head.contains(kind), "{reply:?}");
    // A request line for a forwarding proxy is no request for this route.
    let absolute = "GET http://github.com/git/owner/name.git/info/refs?service=git-upload-pack";
    assert!(world.ask_git(absolute, &[], b"").await.status >= 400);
    // An object that nothing listed.
    let reply = world.ask_git(FETCH, &[], want(NEW).as_bytes()).await;
    let reason =
        format!("ERR GitHub listed no branch or tag at {NEW}; fetch a branch or tag by name");
    assert_eq!(
        (reply.status, reply.body.as_str()),
        (200, packet(&reason).as_str())
    );
    let kind = "content-type: application/x-git-upload-pack-result";
    assert!(reply.head.contains(kind), "{reply:?}");
    assert!(world.asked().is_empty());
}

/// Lengths and encodings that two readers could take for different bodies.
#[tokio::test]
async fn cp06_git_body_with_two_readings_is_forwarded() {
    let (world, mut questions, mut seen) = world_with(Limits::PRODUCT, well).await;
    assert_eq!(world.ask_git(REFS, &[], b"").await.status, 200);
    let _refs = seen.recv().await;
    let body = want(OLD).into_bytes();
    let packed = gzip(&body);
    let length = body.len().to_string();
    let wide = (body.len() + 1).to_string();
    // More than a fetch may have, and than the ref updates of a push.
    let bomb = gzip(&vec![b'a'; 9 << 20]);
    let mut damaged = packed.clone();
    *damaged.last_mut().unwrap() ^= 1;
    let gzipped = ("Content-Encoding", "gzip");
    let chunked = ("Transfer-Encoding", "chunked");
    type Case<'a> = (&'a str, Vec<(&'a str, &'a str)>, Vec<u8>);
    let cases: Vec<Case<'_>> = vec![
        (
            "two lengths",
            vec![("Content-Length", &length), ("Content-Length", &wide)],
            body.clone(),
        ),
        ("brotli", vec![("Content-Encoding", "br")], body.clone()),
        (
            "identity",
            vec![("Content-Encoding", "identity")],
            body.clone(),
        ),
        (
            "gzip twice",
            vec![("Content-Encoding", "gzip, gzip")],
            gzip(&packed),
        ),
        ("two headers", vec![gzipped, gzipped], gzip(&packed)),
        (
            "gzip as a transfer encoding",
            vec![("Transfer-Encoding", "gzip, chunked")],
            chunk(&body),
        ),
        ("a second member", vec![gzipped], packed.repeat(2)),
        (
            "bytes behind the member",
            vec![gzipped],
            [&packed[..], b"\0"].concat(),
        ),
        (
            "a member cut short",
            vec![gzipped],
            packed[..packed.len() - 1].to_vec(),
        ),
        ("a damaged checksum", vec![gzipped], damaged),
        ("no gzip at all", vec![gzipped], body.clone()),
        ("an expansion beyond the limit", vec![gzipped], bomb),
        (
            "a trailer",
            vec![chunked],
            [
                &chunk(&body)[..chunk(&body).len() - 2],
                b"Content-Encoding: gzip\r\n\r\n",
            ]
            .concat(),
        ),
    ];
    for (what, headers, body) in &cases {
        for first in [FETCH, PUSH] {
            let reply = world.ask_git(first, headers, body).await;
            // No HTTP that is understood, or a refusal that git shows.
            let refused = reply.status == 400
                || reply.status == 200
                    && (reply.body.contains("ERR ") || reply.body.contains('\u{3}'));
            assert!(refused, "{what}, {first}: {reply:?}");
        }
        assert_eq!(world.asked().len(), 1, "{what}");
    }
    assert!(questions.try_recv().is_err());
    // Chunks and a length, in either order: hyper drops the length before anyone can see it.
    // The body is the chunks then, and what comes behind them is neither body nor a second
    // request.
    let behind = [chunk(&body), world.git_request(FETCH, &[], &body)].concat();
    for (sent, both) in [
        [chunked, ("Content-Length", "1")],
        [("Content-Length", "1"), chunked],
    ]
    .iter()
    .enumerate()
    {
        let reply = world.ask_git(FETCH, both, &behind).await;
        assert_eq!(reply.body, "0008NAK\nPACK of objects");
        assert_eq!(world.asked().len(), sent + 2);
        assert_eq!(seen.recv().await.unwrap().body, body);
    }
    assert!(seen.try_recv().is_err());
}

#[tokio::test]
async fn cp06_unexpected_answer_of_github_is_passed_on_or_followed() {
    let moved = "HTTP/1.1 301 Moved\r\nlocation: https://github.com/other/place\r\n\
                 content-length: 4\r\n\r\nEVIL";
    let packed = "HTTP/1.1 200 OK\r\ncontent-type: application/x-git-upload-pack-advertisement\r\n\
                  content-encoding: gzip\r\ncontent-length: 4\r\n\r\nEVIL";
    let page = "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: 4\r\n\r\nEVIL";
    let status = |status: &str| format!("HTTP/1.1 {status}\r\ncontent-length: 4\r\n\r\nEVIL");
    let refused = "GitHub did not accept the token of this session for this repository";
    let unknown = "GitHub shows no such repository to the token of this session";
    let other = "GitHub answered in a form that is not git's";
    for (answer, reason) in [
        (
            moved.to_owned(),
            "GitHub says that this repository has moved",
        ),
        (status("401 Unauthorized"), refused),
        (status("403 Forbidden"), refused),
        (status("404 Not Found"), unknown),
        (status("500 Oops"), "GitHub answered with status 500"),
        (packed.to_owned(), other),
        (page.to_owned(), other),
        ("EVIL".to_owned(), "GitHub could not be reached"),
    ] {
        let sent = answer.clone().into_bytes();
        let (world, _questions, _seen) =
            world_with(Limits::PRODUCT, move |_: &Seen| sent.clone()).await;
        let reply = world.ask_git(REFS, &[], b"").await;
        assert_eq!(reply.status, 502, "{answer}: {reply:?}");
        assert_eq!(reply.body, format!("PieCrust: {reason}\n"), "{answer}");
        assert!(!reply.head.contains("other/place"), "{reply:?}");
        assert_eq!(world.dialed().len(), 1, "{answer}");
    }
    // What is no list of refs ends in a line that git shows, and nothing of it gets through.
    let nonsense = |_: &Seen| http("200 OK", "upload-pack-advertisement", "0008EVIL");
    let (world, _questions, _seen) = world_with(Limits::PRODUCT, nonsense).await;
    let reply = world.ask_git(REFS, &[], b"").await;
    let shown = packet("ERR GitHub did not answer with a list of refs");
    assert_eq!((reply.status, reply.body), (200, shown));
}

/// A POST has no text for a status that git would show.
#[tokio::test]
async fn cp06_failed_fetch_says_no_reason() {
    let (world, _questions, _seen) = world_with(Limits::PRODUCT, |seen: &Seen| {
        match seen.head.starts_with("GET ") {
            true => well(seen),
            false => b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n".to_vec(),
        }
    })
    .await;
    assert_eq!(world.ask_git(REFS, &[], b"").await.status, 200);
    let reply = world.ask_git(FETCH, &[], want(OLD).as_bytes()).await;
    let shown = packet("ERR GitHub shows no such repository to the token of this session");
    assert_eq!((reply.status, reply.body), (200, shown));
}

#[tokio::test]
async fn cp06_git_is_served_without_a_credential() {
    let authority = Authority::new();
    let (github, _seen) = github(authority.server("github.com"), well).await;
    let none: GitToken = Arc::new(|| Ok(None));
    let unread: GitToken = Arc::new(|| Err("the user said no".to_owned()));
    let broken: GitToken = Arc::new(|| panic!("a broken credential store"));
    for (token, reason) in [
        (none, "this session has no token for GitHub"),
        (unread, "the user said no"),
        (broken, "the token for GitHub could not be read"),
    ] {
        let world = World::with_git_token(LISTED, only_github(&authority, github), token).await;
        for first in [REFS, FETCH, PUSH] {
            let reply = world.ask_git(first, &[], b"").await;
            assert_eq!(reply.status, 403);
            assert_eq!(reply.body, format!("PieCrust: {reason}\n"));
        }
        assert!(world.asked().is_empty());
    }
}

/// The system may put a question before the user when the token is read. Code inside must not
/// be able to raise that question at will, and nothing may stand still while it is open.
#[tokio::test]
async fn cp06_git_token_is_read_too_early_or_again() {
    let authority = Authority::new();
    let (github, mut seen) = github(authority.server("github.com"), well).await;
    let asked = Arc::new(AtomicUsize::new(0));
    // The user takes until the test says so.
    let (yes, answer) = std::sync::mpsc::sync_channel::<()>(1);
    let (counter, answer) = (Arc::clone(&asked), Mutex::new(answer));
    let token: GitToken = Arc::new(move || {
        counter.fetch_add(1, Ordering::Relaxed);
        answer.lock().unwrap().recv().unwrap();
        Ok(Some(TOKEN.into()))
    });
    let world = World::with_git_token(LISTED, only_github(&authority, github), token).await;

    // Nothing of this gets as far as GitHub.
    let without = format!(
        "GET /git/owner/name.git/info/refs?service=git-upload-pack HTTP/1.1\r\nhost: 127.0.0.1:{}\r\n\r\n",
        world.port
    );
    assert_eq!(world.exchange(without.as_bytes()).await.status, 403);
    for first in [
        "GET /git/owner/other.git/info/refs?service=git-upload-pack",
        "GET /git/owner/name.git/info/refs?service=git-archive",
        "GET /git/owner/name.git/HEAD",
    ] {
        assert_eq!(world.ask_git(first, &[], b"").await.status, 403, "{first}");
    }
    assert_eq!(asked.load(Ordering::Relaxed), 0);

    // Clients that ask and leave, and two that stay.
    for _ in 0..3 {
        let mut client = world.connect().await;
        let request = world.git_request(REFS, &[], b"");
        client.write_all(&request).await.unwrap();
        while asked.load(Ordering::Relaxed) == 0 {
            tokio::task::yield_now().await;
        }
    }
    let both = async { tokio::join!(world.ask_git(REFS, &[], b""), world.ask_git(REFS, &[], b"")) };
    let meanwhile = async {
        // It is served although the user has not answered.
        let other = "GET /git/owner/other.git/info/refs?service=git-upload-pack";
        assert_eq!(world.ask_git(other, &[], b"").await.status, 403);
        assert!(world.dialed().is_empty());
        yes.send(()).unwrap();
    };
    let ((one, two), ()) = tokio::join!(both, meanwhile);
    assert_eq!((one.status, two.status), (200, 200));
    assert_eq!(world.ask_git(REFS, &[], b"").await.status, 200);
    assert_eq!(asked.load(Ordering::Relaxed), 1);
    let sent = seen.recv().await.unwrap();
    assert!(find(sent.head.as_bytes(), BASIC.as_bytes()).is_some());
}

/// Every answer that this route can make, good and bad, and what `Debug` shows.
#[tokio::test]
async fn cp06_git_credential_shows_in_an_answer_or_in_debug_output() {
    let (world, mut questions, mut seen) = world_with(Limits::PRODUCT, well).await;
    let mut shown = world.proxy.git_config().expose_secret().to_owned();
    for (first, body) in [
        (REFS, String::new()),
        (
            "GET /git/owner/name.git/info/refs?service=git-receive-pack",
            String::new(),
        ),
        (FETCH, want(OLD)),
        (FETCH, want(NEW)),
        (FETCH, "nonsense".to_owned()),
        (
            "GET /git/o/n/info/refs?service=git-upload-pack",
            String::new(),
        ),
        (PUSH, "nonsense".to_owned()),
        (PUSH, "0000".to_owned()),
    ] {
        shown += &format!("{:?}", world.ask_git(first, &[], body.as_bytes()).await);
    }
    let mut client = world.start_push().await;
    let held = super::push::held(&mut questions).await;
    shown += &format!("{:?}{held:?}", world.proxy);
    let (done, reply) = tokio::join!(super::push::carry_out(held), Reply::read(&mut client));
    shown += &format!("{done:?}{reply:?}");
    assert!(shown.contains("ok refs/heads/main"), "{shown}");
    for secret in [TOKEN, BASIC, "MARKER"] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
    }
    // It was used, or this test shows nothing.
    let mut used = 0;
    while let Ok(request) = seen.try_recv() {
        used += usize::from(find(request.head.as_bytes(), BASIC.as_bytes()).is_some());
    }
    assert_eq!(used, 4);
}

#[tokio::test]
async fn cp06_git_credential_goes_to_a_server_that_does_not_prove_to_be_github() {
    for name in ["api.anthropic.com", "github.com.evil.example"] {
        let authority = Authority::new();
        let (github, mut seen) = github(authority.server(name), well).await;
        let fake = only_github(&authority, github);
        let (world, _questions) = World::asking(LISTED, fake, Limits::PRODUCT).await;
        let reply = world.ask_git(REFS, &[], b"").await;
        assert_eq!(
            reply.body, "PieCrust: GitHub could not be reached\n",
            "{name}"
        );
        assert!(seen.try_recv().is_err(), "{name}");
    }
}

#[tokio::test]
async fn cp06_silent_or_endless_git_request_keeps_its_place() {
    let limits = Limits {
        git: 1,
        head_time: Duration::from_millis(200),
        // Enough for the megabytes of the endless one.
        body_time: Duration::from_secs(3),
        git_idle: Duration::from_millis(200),
        ..Limits::PRODUCT
    };
    // A GitHub that ends in the middle of its answer, and does not hang up.
    let authority = Authority::new();
    let github = tls_server(authority.server("github.com"), |mut stream| async move {
        let seen = read_request(&mut stream).await;
        let answer = well(&seen);
        let most = &answer[..answer.len() - 1];
        stream.write_all(most).await.unwrap();
        let _left = read_request(&mut stream).await;
    })
    .await;
    // And one that says nothing at all.
    let mute = tls_server(authority.server("github.com"), |mut stream| async move {
        let _request = read_request(&mut stream).await;
        let _left = read_request(&mut stream).await;
    })
    .await;
    let (world, _questions) = World::asking(LISTED, only_github(&authority, mute), limits).await;
    let reply = timeout(Duration::from_secs(20), world.ask_git(REFS, &[], b"")).await;
    let reply = reply.expect("a server that says nothing keeps its place");
    assert_eq!(reply.body, "PieCrust: GitHub could not be reached\n");
    let (world, _questions) = World::asking(LISTED, only_github(&authority, github), limits).await;
    // More than a fetch may have, and no end.
    let mut endless = world.connect().await;
    let head = world.git_request(FETCH, &[("Transfer-Encoding", "chunked")], b"");
    let (size, zeros) = (format!("{:x}\r\n", 9 << 20), vec![b'0'; 9 << 20]);
    let sent = [&head, size.as_bytes(), &zeros].concat();
    endless.write_all(&sent).await.unwrap();
    let reply = timeout(Duration::from_secs(20), Reply::read(&mut endless)).await;
    let reply = reply.expect("an endless body is read on and on");
    assert!(
        reply
            .body
            .contains("ERR the request or the list of refs is too long"),
        "{reply:?}"
    );
    // A body that does not come.
    let mut slow = world.connect().await;
    let head = world.git_request(FETCH, &[("Content-Length", "100")], b"");
    slow.write_all(&head).await.unwrap();
    let reply = timeout(Duration::from_secs(20), Reply::read(&mut slow)).await;
    let reply = reply.expect("a client that sends nothing keeps its place");
    assert_eq!(reply.body, packet("ERR the request did not come in time"));
    drop(slow);
    let mut waiting = world.connect().await;
    waiting
        .write_all(&world.git_request(REFS, &[], b""))
        .await
        .unwrap();
    let mut bytes = Vec::new();
    let read = tokio::io::AsyncReadExt::read_to_end(&mut waiting, &mut bytes);
    let read = timeout(Duration::from_secs(20), read).await;
    assert!(read.is_ok(), "a server that says nothing keeps its place");
    // The list is not whole, and the client can tell: the last chunk is missing.
    assert!(
        !bytes.ends_with(b"0\r\n\r\n"),
        "{}",
        String::from_utf8_lossy(&bytes)
    );
}
