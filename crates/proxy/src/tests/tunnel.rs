//! CP-07 on the `CONNECT` route: a tunnel opens to a host the policy opens, at a public
//! address that was checked, and to nothing else.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use piecrust_policy::domain::Host;
use secrecy::ExposeSecret;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::crypto::{CryptoProvider, ring};
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::version::{TLS12, TLS13};
use tokio_rustls::rustls::{ALL_VERSIONS, ClientConfig, RootCertStore, SupportedProtocolVersion};

use super::{
    Authority, BODY, Fake, Limits, OK, Reply, TARGET, World, approved, find, llm, outside, parsed,
    provider, render,
};

/// Public addresses. Nothing is sent to them: the fake outside routes them to the test.
const A: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
const B: IpAddr = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));

fn record(kind: u8, content: &[u8]) -> Vec<u8> {
    let length = u16::try_from(content.len()).unwrap().to_be_bytes();
    [&[kind, 3, 3][..], &length, content].concat()
}

/// A ClientHello with these extensions, in one record (RFC 9846, section 4.2.2).
fn hello_with(extensions: &[u8]) -> Vec<u8> {
    let length = |count: usize| u16::try_from(count).unwrap().to_be_bytes();
    let block = [&length(extensions.len())[..], extensions].concat();
    let mut message = vec![1, 0];
    message.extend(length(2 + 32 + 1 + 4 + 2 + block.len()));
    message.extend([3, 3]);
    message.extend([0xab; 32]);
    // No session, one cipher suite, no compression.
    message.extend([0, 0, 2, 0x13, 0x01, 1, 0]);
    message.extend(block);
    record(22, &message)
}

/// The server name extension (RFC 6066, section 3).
fn server_name(name: &str) -> Vec<u8> {
    let name = name.as_bytes();
    let mut extension = vec![0, 0];
    for more in [5, 3] {
        extension.extend(u16::try_from(name.len() + more).unwrap().to_be_bytes());
    }
    extension.push(0);
    extension.extend(u16::try_from(name.len()).unwrap().to_be_bytes());
    [&extension, name].concat()
}

pub(super) fn hello(name: &str) -> Vec<u8> {
    hello_with(&server_name(name))
}

/// The start of a ServerHello up to its `random`, which is as much as the proxy reads.
pub(super) fn server_hello(random: [u8; 32]) -> Vec<u8> {
    record(
        22,
        &[&[2, 0, 0, 38, 3, 3][..], &random, &[0, 0x13, 0x01, 0]].concat(),
    )
}

/// What makes it a HelloRetryRequest: SHA-256 of that word (RFC 9846, section 4.2.3).
const RETRY: [u8; 32] = [
    0xcf, 0x21, 0xad, 0x74, 0xe5, 0x9a, 0x61, 0x11, 0xbe, 0x1d, 0x8c, 0x02, 0x1e, 0x65, 0xb8, 0x91,
    0xc2, 0xa2, 0x11, 0x16, 0x7a, 0xbb, 0x8c, 0x5e, 0x07, 0x9e, 0x09, 0xe2, 0xc8, 0xa8, 0x33, 0x9c,
];

pub(super) async fn read_record(stream: &mut TcpStream) -> Vec<u8> {
    let mut record = vec![0; 5];
    stream.read_exact(&mut record).await.unwrap();
    let length = usize::from(u16::from_be_bytes([record[3], record[4]]));
    record.resize(5 + length, 0);
    stream.read_exact(&mut record[5..]).await.unwrap();
    record
}

/// A host that answers one hello, says `banner`, and then says back what it is told.
pub(super) async fn host(banner: &'static str) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                read_record(&mut stream).await;
                let answer = [&server_hello([0xcd; 32]), banner.as_bytes()].concat();
                stream.write_all(&answer).await.unwrap();
                let (mut reading, mut writing) = stream.split();
                let _ended = tokio::io::copy(&mut reading, &mut writing).await;
            });
        }
    });
    address
}

/// An outside where each name resolves to its addresses and every address is `at`.
pub(super) fn names(listed: &[(&str, &[IpAddr])], at: SocketAddr) -> Fake {
    let mut fake = Fake::default();
    for (name, addresses) in listed {
        fake.names.insert((*name).to_owned(), addresses.to_vec());
        for address in *addresses {
            fake.routes.insert(SocketAddr::new(*address, 443), at);
        }
    }
    fake
}

/// Base64 by its table, as the tools do it.
pub(super) fn tool_base64(text: &str) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::new();
    for group in text.as_bytes().chunks(3) {
        let byte = |index: usize| usize::from(group.get(index).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        encoded.push(char::from(TABLE[bits >> 18]));
        encoded.push(char::from(TABLE[bits >> 12 & 63]));
        encoded.push(if group.len() > 1 {
            char::from(TABLE[bits >> 6 & 63])
        } else {
            '='
        });
        encoded.push(if group.len() > 2 {
            char::from(TABLE[bits & 63])
        } else {
            '='
        });
    }
    encoded
}

/// What a tool sends once it has `HTTPS_PROXY`: the part between `//` and `@`, encoded.
pub(super) fn credential(world: &World) -> String {
    let url = world.proxy.https_proxy().expose_secret().to_owned();
    let rest = url.strip_prefix("http://").unwrap();
    let (userinfo, address) = rest.split_once('@').unwrap();
    assert_eq!(address, format!("127.0.0.1:{}", world.port));
    assert_eq!(userinfo, format!("piecrust:{}", world.token));
    format!("Basic {}", tool_base64(userinfo))
}

/// A `CONNECT` as curl writes it.
pub(super) fn connect(world: &World, authority: &str) -> Vec<u8> {
    let headers = [
        ("Host", authority.to_owned()),
        ("Proxy-Authorization", credential(world)),
        ("User-Agent", "curl/8.7.1".to_owned()),
        ("Proxy-Connection", "Keep-Alive".to_owned()),
    ];
    render(&format!("CONNECT {authority}"), &headers, "")
}

/// Sends `request` and reads the head of the answer. The connection stays open.
pub(super) async fn ask(world: &World, request: &[u8]) -> (u16, TcpStream) {
    let mut stream = world.connect().await;
    stream.write_all(request).await.unwrap();
    let mut head = Vec::new();
    while find(&head, b"\r\n\r\n").is_none() {
        let byte = stream.read_u8().await.unwrap();
        head.push(byte);
    }
    let reply = Reply::parse(&head);
    // A tunnel starts right behind the head: an answer that announced a body would have
    // the tool wait for it, or take the host's first bytes for it.
    let framed = reply.head.contains("content-length") || reply.head.contains("transfer-encoding");
    assert!(reply.status != 200 || !framed, "{}", reply.head);
    (reply.status, stream)
}

/// Asks for a tunnel, says hello to `name` and reads the first record of the answer.
async fn open(world: &World, request: &[u8], name: &str) -> TcpStream {
    let (status, mut stream) = ask(world, request).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(request));
    stream.write_all(&hello(name)).await.unwrap();
    assert_eq!(read_record(&mut stream).await, server_hello([0xcd; 32]));
    stream
}

async fn read(stream: &mut TcpStream, count: usize) -> String {
    let mut bytes = vec![0; count];
    stream.read_exact(&mut bytes).await.unwrap();
    String::from_utf8(bytes).unwrap()
}

/// Asserts that the tunnel was refused with `status` and `message`.
async fn refused(world: &World, request: &[u8], status: u16, message: &str) {
    let reply = world.exchange(request).await;
    assert_eq!(
        (reply.error().0, reply.error().2),
        (status, message),
        "{}",
        String::from_utf8_lossy(request)
    );
}

const POLICY: &str =
    "domains = ['allowed.example', '*.wild.example']\ndenied_domains = ['denied.example']";

#[tokio::test]
async fn cp07_tunnel_reaches_another_host_or_address_than_the_one_checked() {
    let (right, wrong) = (host("right ").await, host("wrong ").await);
    let mut fake = names(
        &[("allowed.example.", &[A]), ("deep.er.wild.example.", &[A])],
        right,
    );
    // Where the name would lead with a search list, and without the dot that rules it out.
    for name in [
        "allowed.example",
        "allowed.example.corp.example.",
        "allowed.example.localdomain.",
    ] {
        fake.names.insert(name.to_owned(), vec![B]);
    }
    fake.routes.insert(SocketAddr::new(B, 443), wrong);
    let world = World::new(POLICY, fake).await;

    for authority in [
        "allowed.example:443",
        "Allowed.EXAMPLE:443",
        "allowed.example.:443",
    ] {
        let mut stream = open(&world, &connect(&world, authority), "allowed.example").await;
        assert_eq!(read(&mut stream, 6).await, "right ");
        // Whatever the client sends goes through as it is, and comes back.
        stream
            .write_all(b"\x16\x03\x01 any bytes \0\xff")
            .await
            .unwrap();
        let mut back = [0; 16];
        stream.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"\x16\x03\x01 any bytes \0\xff");
    }
    assert_eq!(world.asked(), ["allowed.example."; 3]);
    assert_eq!(world.dialed(), [SocketAddr::new(A, 443); 3]);

    // A name under a wildcard, with the hello and more sent before the answer was read.
    let mut early = connect(&world, "deep.er.wild.example:443");
    early.extend(hello("deep.er.wild.example"));
    early.extend_from_slice(b"early");
    let (status, mut stream) = ask(&world, &early).await;
    assert_eq!(status, 200);
    read_record(&mut stream).await;
    assert_eq!(read(&mut stream, 11).await, "right early");
    assert_eq!(
        world.asked().last().map(String::as_str),
        Some("deep.er.wild.example.")
    );

    // As Python before 3.12 asks: HTTP/1.0 and no Host.
    let old = format!(
        "CONNECT allowed.example:443 HTTP/1.0\r\nProxy-Authorization: {}\r\n\r\n",
        credential(&world)
    );
    let mut stream = open(&world, old.as_bytes(), "allowed.example").await;
    assert_eq!(read(&mut stream, 6).await, "right ");
}

#[tokio::test]
async fn cp07_tunnel_asked_for_as_a_tool_does_it_is_refused() {
    let world = World::new(
        POLICY,
        names(&[("allowed.example.", &[A])], host("open ").await),
    )
    .await;
    let given = credential(&world);
    // The heads that the tools sent to a listener on this machine, with `HTTPS_PROXY`
    // set as `https_proxy()` gives it. `docs/evidence/m1b-proxy.md` has the versions.
    let heads = [
        // curl, and git and cargo with their own User-Agent.
        "CONNECT allowed.example:443 HTTP/1.1\r\nHost: allowed.example:443\r\nProxy-Authorization: {}\r\nUser-Agent: curl/8.7.1\r\nProxy-Connection: Keep-Alive\r\n\r\n",
        // fetch of Node with NODE_USE_ENV_PROXY: no port in Host, and a Connection header.
        "CONNECT allowed.example:443 HTTP/1.1\r\nhost: allowed.example\r\nconnection: close\r\nproxy-authorization: {}\r\nproxy-connection: keep-alive\r\n\r\n",
        // https of Node with NODE_USE_ENV_PROXY.
        "CONNECT allowed.example:443 HTTP/1.1\r\nproxy-authorization: {}\r\nproxy-connection: keep-alive\r\nhost: allowed.example:443\r\n\r\n",
        // Python's urllib, and pip.
        "CONNECT allowed.example:443 HTTP/1.0\r\nProxy-Authorization: {}\r\n\r\n",
        // npm.
        "CONNECT allowed.example:443 HTTP/1.1\r\nProxy-Authorization: {}\r\nHost: allowed.example:443\r\nProxy-Connection: Keep-Alive\r\n\r\n",
        // pnpm.
        "CONNECT allowed.example:443 HTTP/1.1\r\nHost: allowed.example:443\r\nuser-agent: pnpm/12.21.0 npm/? node/? darwin arm64\r\nproxy-authorization: {}\r\n\r\n",
        // Ruby's net/http.
        "CONNECT allowed.example:443 HTTP/1.1\r\nHost: allowed.example:443\r\nProxy-Authorization: {}\r\n\r\n",
    ];
    for head in heads {
        let request = head.replace("{}", &given);
        let mut stream = open(&world, request.as_bytes(), "allowed.example").await;
        assert_eq!(read(&mut stream, 5).await, "open ", "{head}");
        stream.write_all(b"hello").await.unwrap();
        assert_eq!(read(&mut stream, 5).await, "hello", "{head}");
    }
    assert_eq!(world.dialed(), [SocketAddr::new(A, 443); 7]);
}

#[tokio::test]
async fn cp07_tunnel_without_the_session_token_is_opened() {
    let world = World::new(
        POLICY,
        names(&[("allowed.example.", &[A])], host("open ").await),
    )
    .await;
    let right = credential(&world);
    let other_token = format!(
        "Basic {}",
        tool_base64(&format!("piecrust:{}", "0".repeat(64)))
    );
    let other_user = format!("Basic {}", tool_base64(&format!("root:{}", world.token)));
    let no_user = format!("Basic {}", tool_base64(&world.token));
    let cases: [&[(&str, String)]; 10] = [
        &[],
        &[("Proxy-Authorization", String::new())],
        &[("Proxy-Authorization", other_token)],
        &[("Proxy-Authorization", other_user)],
        &[("Proxy-Authorization", no_user)],
        &[("Proxy-Authorization", format!("Bearer {}", world.token))],
        &[("Proxy-Authorization", world.token.clone())],
        &[("Proxy-Authorization", format!("{right}="))],
        // The token where the LLM route takes it, and where a server would.
        &[
            ("x-api-key", world.token.clone()),
            ("Authorization", right.clone()),
        ],
        // Twice, even when both are right.
        &[
            ("Proxy-Authorization", right.clone()),
            ("Proxy-Authorization", right.clone()),
        ],
    ];
    for headers in cases {
        let request = render("CONNECT allowed.example:443", headers, "");
        let reply = world.exchange(&request).await;
        let message = "PieCrust needs the session token as Proxy-Authorization";
        assert_eq!(
            reply.error(),
            (407, "authentication_error", message),
            "{headers:?}"
        );
        // curl and git send the token only when they are asked for it like this.
        assert!(
            reply
                .head
                .contains("proxy-authenticate: basic realm=\"piecrust\""),
            "{}",
            reply.head
        );
    }
    // A page in a browser cannot send CONNECT, and is refused all the same.
    let mut from_a_page = connect(&world, "allowed.example:443");
    from_a_page.truncate(from_a_page.len() - 2);
    from_a_page.extend_from_slice(b"Origin: https://evil.example\r\n\r\n");
    refused(
        &world,
        &from_a_page,
        403,
        "PieCrust refused this request: it has an Origin",
    )
    .await;
    // A Host that names another target than the request line does.
    for other in [
        "denied.example:443",
        "denied.example",
        "allowed.example:80",
        "allowed.example:",
        "",
    ] {
        let headers = [
            ("Host", other.to_owned()),
            ("Proxy-Authorization", right.clone()),
        ];
        let request = render("CONNECT allowed.example:443", &headers, "");
        refused(
            &world,
            &request,
            403,
            "PieCrust refused this request: its Host is another one",
        )
        .await;
    }
    assert!(world.asked().is_empty() && world.dialed().is_empty());
}

#[tokio::test]
async fn cp07_tunnel_to_a_host_that_the_policy_does_not_open_is_opened() {
    let everything: &[(&str, &[IpAddr])] = &[
        ("allowed.example.", &[A]),
        ("unlisted.example.", &[A]),
        ("sub.allowed.example.", &[A]),
        ("denied.example.", &[A]),
        ("sub.denied.example.", &[A]),
        ("wild.example.", &[A]),
    ];
    let world = World::new(POLICY, names(everything, host("open ").await)).await;
    let not_listed = "PieCrust refused this host: it is not in the policy's domains";
    for authority in [
        "unlisted.example:443",
        "sub.allowed.example:443",
        "wild.example:443",
        "allowed.example.evil.example:443",
    ] {
        refused(&world, &connect(&world, authority), 403, not_listed).await;
    }
    let denied = "PieCrust refused this host: the policy denies it";
    for authority in [
        "denied.example:443",
        "DENIED.example.:443",
        "sub.denied.example:443",
    ] {
        refused(&world, &connect(&world, authority), 403, denied).await;
    }
    assert!(world.asked().is_empty() && world.dialed().is_empty());

    // The session's answers count from the moment they are given: this is where the
    // live question of M3 comes in, and the proxy does not need to change for it.
    let unlisted = approved("unlisted.example");
    world.policy.lock().unwrap().approve_host(unlisted);
    let asked = connect(&world, "unlisted.example:443");
    let mut stream = open(&world, &asked, "unlisted.example").await;
    assert_eq!(read(&mut stream, 5).await, "open ");
    let allowed = Host::parse("allowed.example").unwrap();
    world.policy.lock().unwrap().refuse_host(allowed);
    let refused_earlier = "PieCrust refused this host: it was refused earlier in this session";
    refused(
        &world,
        &connect(&world, "allowed.example:443"),
        403,
        refused_earlier,
    )
    .await;
    assert_eq!(world.asked(), ["unlisted.example."]);
}

#[tokio::test]
async fn cp07_tunnel_to_another_port_or_to_an_address_is_opened() {
    let everything: &[(&str, &[IpAddr])] = &[
        ("allowed.example.", &[A]),
        ("localhost.", &[A]),
        ("intranet.", &[A]),
    ];
    let world = World::new(POLICY, names(everything, host("open ").await)).await;
    let port = "PieCrust refused this tunnel: only port 443 of a host is tunnelled";
    for authority in [
        "allowed.example:80",
        "allowed.example:8443",
        "allowed.example:22",
        "allowed.example:25",
        "allowed.example:0443",
        "allowed.example:4430",
        "allowed.example:65979",
        "allowed.example",
    ] {
        refused(&world, &connect(&world, authority), 403, port).await;
    }
    let name = "PieCrust refused this tunnel: the target is not a host name";
    let here = format!("127.0.0.1:{}", world.port);
    for authority in [
        "93.184.216.34:443",
        "127.0.0.1:443",
        "[::1]:443",
        "[2606:4700::1111]:443",
        "2130706433:443",
        "0x7f.1:443",
        "localhost:443",
        "intranet:443",
        "user@allowed.example:443",
        &here,
    ] {
        let message = if authority == here { port } else { name };
        refused(&world, &connect(&world, authority), 403, message).await;
    }
    // Other methods with a full address are for a forwarding proxy, which this is not.
    for first in [
        "GET http://allowed.example/",
        "GET https://allowed.example:443/",
        "POST http://allowed.example:443/v1/messages?beta=true",
    ] {
        let request = render(
            first,
            &[
                ("Host", "allowed.example".to_owned()),
                ("Proxy-Authorization", credential(&world)),
            ],
            "",
        );
        assert_eq!(world.exchange(&request).await.status, 403, "{first}");
    }
    assert!(world.asked().is_empty() && world.dialed().is_empty());
}

#[tokio::test]
async fn cp07_llm_host_is_tunnelled_when_the_policy_or_the_user_opens_it() {
    // A policy that opens the LLM host in every way the policy file lets it.
    let texts = [
        "domains = ['api.anthropic.com', '*.anthropic.com', 'anthropic.com']",
        "domains = ['*.anthropic.com']",
        "",
    ];
    let text = texts
        .into_iter()
        .find(|text| parsed(text).is_some())
        .unwrap();
    let world = World::new(
        text,
        names(&[("api.anthropic.com.", &[A])], host("open ").await),
    )
    .await;
    let llm = approved("api.anthropic.com");
    world.policy.lock().unwrap().approve_host(llm);

    for authority in [
        "api.anthropic.com:443",
        "API.ANTHROPIC.COM:443",
        "Api.Anthropic.Com:443",
        "api.anthropic.com.:443",
        "API.anthropic.COM.:443",
    ] {
        let message = "PieCrust refused this tunnel: the LLM API is not tunnelled";
        refused(&world, &connect(&world, authority), 403, message).await;
    }
    assert!(world.asked().is_empty() && world.dialed().is_empty());
}

#[tokio::test]
async fn cp07_name_that_resolves_inside_this_machine_or_network_is_connected_to() {
    let inside = host("inside ").await;
    let v4 = |a, b, c, d| IpAddr::V4(Ipv4Addr::new(a, b, c, d));
    let v6 = |text: &str| text.parse::<IpAddr>().unwrap();
    let answers: [&[IpAddr]; 22] = [
        &[v4(127, 0, 0, 1)],
        &[v4(127, 8, 8, 8)],
        &[v4(10, 0, 0, 5)],
        &[v4(172, 16, 0, 1)],
        &[v4(192, 168, 1, 1)],
        &[v4(169, 254, 169, 254)],
        &[v4(100, 64, 0, 1)],
        &[v4(0, 0, 0, 0)],
        &[v4(255, 255, 255, 255)],
        &[v4(224, 0, 0, 1)],
        &[v6("::1")],
        &[v6("::")],
        &[v6("::ffff:127.0.0.1")],
        &[v6("::ffff:10.0.0.1")],
        &[v6("::127.0.0.1")],
        &[v6("fe80::1")],
        &[v6("fc00::1")],
        &[v6("fd12:3456:789a::1")],
        &[v6("64:ff9b::7f00:1")],
        &[v6("2002:7f00:1::1")],
        // One address inside among public ones, first or last.
        &[v4(127, 0, 0, 1), A],
        &[A, B, v6("::1")],
    ];
    for answer in answers {
        let world = World::new(POLICY, names(&[("allowed.example.", answer)], inside)).await;
        let message = "PieCrust refused this host: it resolves to an address that is not public";
        refused(
            &world,
            &connect(&world, "allowed.example:443"),
            403,
            message,
        )
        .await;
        assert_eq!(world.asked(), ["allowed.example."], "{answer:?}");
        assert!(world.dialed().is_empty(), "{answer:?}");
    }
}

#[tokio::test]
async fn cp07_host_that_cannot_be_reached_is_reported_as_an_open_tunnel() {
    let unreachable = "PieCrust could not reach the host";
    // No such name, a name without an address, and an address where nothing answers.
    let world = World::new(POLICY, Fake::default()).await;
    refused(
        &world,
        &connect(&world, "allowed.example:443"),
        502,
        unreachable,
    )
    .await;
    assert_eq!(world.asked(), ["allowed.example."]);

    let world = World::new(
        POLICY,
        names(&[("allowed.example.", &[])], host("open ").await),
    )
    .await;
    refused(
        &world,
        &connect(&world, "allowed.example:443"),
        502,
        unreachable,
    )
    .await;

    let mut fake = names(&[("allowed.example.", &[A, B])], host("open ").await);
    fake.routes.clear();
    let world = World::new(POLICY, fake).await;
    refused(
        &world,
        &connect(&world, "allowed.example:443"),
        502,
        unreachable,
    )
    .await;
    // Each address of the answer is tried, and nothing else.
    assert_eq!(
        world.dialed(),
        [SocketAddr::new(A, 443), SocketAddr::new(B, 443)]
    );

    // The first address is down and the second answers.
    let mut fake = names(&[("allowed.example.", &[A, B])], host("second ").await);
    fake.routes.remove(&SocketAddr::new(A, 443));
    let world = World::new(POLICY, fake).await;
    let asked = connect(&world, "allowed.example:443");
    let mut stream = open(&world, &asked, "allowed.example").await;
    assert_eq!(read(&mut stream, 7).await, "second ");
}

/// A world whose one open host is the listener that comes with it.
async fn world_and_host(limits: Limits) -> (World, TcpListener) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let fake = names(&[("allowed.example.", &[A])], at);
    (World::with(POLICY, fake, limits).await, listener)
}

/// Both ends of a new tunnel to `allowed.example`, with nothing sent on it.
async fn ends(world: &World, listener: &TcpListener) -> (TcpStream, TcpStream) {
    let (status, client) = ask(world, &connect(world, "allowed.example:443")).await;
    assert_eq!(status, 200);
    let (host, _) = listener.accept().await.unwrap();
    (client, host)
}

/// The same, once the client has said hello and the host has answered.
async fn greeted(world: &World, listener: &TcpListener) -> (TcpStream, TcpStream) {
    let (mut client, mut host) = ends(world, listener).await;
    client.write_all(&hello("allowed.example")).await.unwrap();
    assert_eq!(read_record(&mut host).await, hello("allowed.example"));
    host.write_all(&server_hello([0xcd; 32])).await.unwrap();
    read_record(&mut client).await;
    (client, host)
}

/// Everything that still arrives until the other side closes or resets, which it must do.
async fn rest(stream: &mut TcpStream) -> Vec<u8> {
    let mut bytes = Vec::new();
    let closing = timeout(Duration::from_secs(20), stream.read_to_end(&mut bytes)).await;
    assert!(closing.is_ok(), "still open after {bytes:x?}");
    bytes
}

/// The fatal alert with this number, which is all that the client gets.
fn alert(description: u8) -> Vec<u8> {
    vec![21, 3, 3, 0, 2, 2, description]
}

fn tls_client(
    authority: &Authority,
    versions: &[&'static SupportedProtocolVersion],
) -> TlsConnector {
    let mut roots = RootCertStore::empty();
    roots.add(authority.root.clone().into()).unwrap();
    let config = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(versions)
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
}

#[tokio::test]
async fn cp07_tunnel_carries_a_hello_for_another_host_than_the_one_checked() {
    // An allowed host behind the same edge as the LLM API, and code in the sandbox that
    // brings a key of its own.
    let authority = Authority::new();
    let (llm, mut requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let world = World::new(POLICY, names(&[("allowed.example.", &[A])], llm)).await;
    let (status, stream) = ask(&world, &connect(&world, "allowed.example:443")).await;
    assert_eq!(status, 200);
    let name = ServerName::try_from("api.anthropic.com").unwrap();
    let tls = tls_client(&authority, ALL_VERSIONS)
        .connect(name, stream)
        .await;
    if let Ok(mut tls) = tls {
        let request = render(TARGET, &[("x-api-key", "sk-ant-OTHER".to_owned())], "");
        tls.write_all(&request).await.unwrap();
        let reached = requests.recv().await.unwrap();
        panic!("the LLM API was reached through a tunnel: {}", reached.head);
    }
    let refused = tls.unwrap_err().to_string();
    assert!(refused.contains("UnrecognisedName"), "{refused}");
    assert!(requests.try_recv().is_err());

    // What the other end sees of this: a connection, and not one byte.
    let (world, listener) = world_and_host(Limits::PRODUCT).await;
    for other in ["api.anthropic.com", "denied.example", "sub.allowed.example"] {
        let (mut client, mut host) = ends(&world, &listener).await;
        client.write_all(&hello(other)).await.unwrap();
        assert_eq!(rest(&mut client).await, alert(112), "{other}");
        assert_eq!(rest(&mut host).await, b"", "{other}");
    }
}

#[tokio::test]
async fn cp07_tunnel_carries_bytes_before_its_hello_is_read() {
    let (world, listener) = world_and_host(Limits::PRODUCT).await;
    let encrypted = [&server_name("allowed.example")[..], &[0xfe, 0x0d, 0, 1, 1]].concat();
    for (sent, reason) in [
        (
            b"GET / HTTP/1.1\r\nHost: other.example\r\n\r\n".to_vec(),
            50,
        ),
        (b"SSH-2.0-OpenSSH_10.0\r\n".to_vec(), 50),
        (record(23, &hello("allowed.example")), 50),
        (hello_with(&[]), 109),
        (hello_with(&encrypted), 110),
        (
            [hello("other.example"), hello("allowed.example")].concat(),
            112,
        ),
    ] {
        // After the answer, and in one write with the request.
        let (mut client, mut host) = ends(&world, &listener).await;
        client.write_all(&sent).await.unwrap();
        assert_eq!(rest(&mut client).await, alert(reason));
        assert_eq!(rest(&mut host).await, b"");

        let request = [connect(&world, "allowed.example:443"), sent].concat();
        let (status, mut client) = ask(&world, &request).await;
        assert_eq!(status, 200);
        let (mut host, _) = listener.accept().await.unwrap();
        assert_eq!(rest(&mut client).await, alert(reason));
        assert_eq!(rest(&mut host).await, b"");
    }
}

#[tokio::test]
async fn cp07_second_hello_in_a_tunnel_names_another_host() {
    let (world, listener) = world_and_host(Limits::PRODUCT).await;
    let first = hello("allowed.example");
    let second = [record(20, &[1]), hello("api.anthropic.com")].concat();
    // Sent when the host asks for it, or before anybody asked.
    for early in [false, true] {
        let (mut client, mut host) = ends(&world, &listener).await;
        client.write_all(&first).await.unwrap();
        if early {
            client.write_all(&second).await.unwrap();
        }
        assert_eq!(read_record(&mut host).await, first);
        host.write_all(&server_hello(RETRY)).await.unwrap();
        assert_eq!(read_record(&mut client).await, server_hello(RETRY));
        if !early {
            client.write_all(&second).await.unwrap();
        }
        assert_eq!(rest(&mut client).await, alert(112), "{early}");
        assert_eq!(rest(&mut host).await, b"", "{early}");
    }
    // A host whose answer is not understood could be asking too. Nothing more reaches it.
    let (mut client, mut host) = ends(&world, &listener).await;
    client
        .write_all(&[&first[..], &second].concat())
        .await
        .unwrap();
    assert_eq!(read_record(&mut host).await, first);
    host.write_all(b"what?").await.unwrap();
    assert_eq!(rest(&mut client).await, b"what?");
    assert_eq!(rest(&mut host).await, b"");

    // The same name again goes through, and so does everything after it.
    let (mut client, mut host) = ends(&world, &listener).await;
    client.write_all(&first).await.unwrap();
    read_record(&mut host).await;
    host.write_all(&server_hello(RETRY)).await.unwrap();
    read_record(&mut client).await;
    let again = [&record(20, &[1])[..], &first, b"and more"].concat();
    client.write_all(&again).await.unwrap();
    let mut arrived = vec![0; again.len()];
    host.read_exact(&mut arrived).await.unwrap();
    assert_eq!(arrived, again);
    host.write_all(b"yes").await.unwrap();
    assert_eq!(read(&mut client, 3).await, "yes");
}

#[tokio::test]
async fn cp07_tunnel_waits_for_a_hello_without_limit() {
    let limits = Limits {
        dial_time: Duration::from_millis(300),
        ..Limits::PRODUCT
    };
    let (world, listener) = world_and_host(limits).await;
    let whole = hello("allowed.example");
    // Nothing, a part, and a hello that the host never answers.
    for (sent, reaches) in [
        (&whole[..0], &b""[..]),
        (&whole[..20], b""),
        (&whole, &whole),
    ] {
        let (mut client, mut host) = ends(&world, &listener).await;
        client.write_all(sent).await.unwrap();
        assert_eq!(rest(&mut client).await, b"");
        assert_eq!(rest(&mut host).await, reaches);
    }
}

#[tokio::test]
async fn cp07_tunnel_of_a_real_tls_client_is_refused() {
    let authority = Authority::new();
    // A server that takes only the group for which the client sends no key at first, so it
    // asks for a second hello. And one that agrees with the client at once.
    let picky = CryptoProvider {
        kx_groups: vec![ring::kx_group::SECP384R1],
        ..(*provider()).clone()
    };
    let servers = [
        authority.server("allowed.example"),
        authority.server_with("allowed.example", Arc::new(picky)),
    ];
    for server in servers {
        let (at, mut requests) = llm(server, OK).await;
        let world = World::new(POLICY, names(&[("allowed.example.", &[A])], at)).await;
        for versions in [&[&TLS12][..], &[&TLS13], ALL_VERSIONS] {
            let (_, stream) = ask(&world, &connect(&world, "allowed.example:443")).await;
            let name = ServerName::try_from("allowed.example").unwrap();
            let connecting = tls_client(&authority, versions).connect(name, stream);
            let mut tls = connecting.await.unwrap();
            tls.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
            assert_eq!(Reply::read(&mut tls).await.status, 200);
            assert_eq!(
                requests.recv().await.unwrap().head,
                "GET / HTTP/1.1\r\n\r\n"
            );
        }
    }

    // A hello that arrives byte by byte.
    let (world, listener) = world_and_host(Limits::PRODUCT).await;
    let (mut client, mut host) = ends(&world, &listener).await;
    client.set_nodelay(true).unwrap();
    for byte in hello("allowed.example") {
        client.write_all(&[byte]).await.unwrap();
    }
    assert_eq!(read_record(&mut host).await, hello("allowed.example"));

    // A host that refuses the handshake is heard: the tool shows its reason.
    host.write_all(&alert(40)).await.unwrap();
    drop(host);
    assert_eq!(rest(&mut client).await, alert(40));
}

/// Room for one tunnel, which ends soon after one of its sides has.
const ONE_TUNNEL: Limits = Limits {
    tunnels: 1,
    tunnel_grace: Duration::from_millis(100),
    ..Limits::PRODUCT
};

#[tokio::test]
async fn cp07_tunnel_lives_on_after_its_client_has_left() {
    let (world, listener) = world_and_host(ONE_TUNNEL).await;
    // A client that leaves, and one that only says that it sends no more. The host keeps
    // its side open in both cases. Each new tunnel needs the place of the one before.
    for leaves in [true, false] {
        let (mut client, mut host) = greeted(&world, &listener).await;
        client.write_all(b"last").await.unwrap();
        client.shutdown().await.unwrap();
        let staying = (!leaves).then_some(client);
        // What it still sent arrives before the end does.
        assert_eq!(rest(&mut host).await, b"last");
        if let Some(mut client) = staying {
            assert_eq!(rest(&mut client).await, b"");
        }
    }
    // A host that leaves, with a client that stays.
    let (mut client, mut host) = greeted(&world, &listener).await;
    host.write_all(b"last").await.unwrap();
    drop(host);
    assert_eq!(rest(&mut client).await, b"last");
    greeted(&world, &listener).await;
}

#[tokio::test]
async fn cp06_open_tunnels_shut_the_way_to_the_llm() {
    let authority = Authority::new();
    let (llm, mut requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let at = host("").await;
    let mut fake = outside(&authority, llm);
    let allowed = names(&[("allowed.example.", &[A])], at);
    fake.names.extend(allowed.names);
    fake.routes.extend(allowed.routes);
    let limits = Limits {
        tunnels: 2,
        head_time: Duration::from_millis(300),
        ..Limits::PRODUCT
    };
    let world = World::with(POLICY, fake, limits).await;
    // Every place for a tunnel is taken, and one more is asked for.
    let request = connect(&world, "allowed.example:443");
    let _open = [
        open(&world, &request, "allowed.example").await,
        open(&world, &request, "allowed.example").await,
    ];
    let busy = "PieCrust refused this request: too many others are open";
    refused(&world, &request, 503, busy).await;
    assert_eq!(world.dialed().len(), 2);
    // pi does not notice.
    assert_eq!(world.exchange(&world.request(BODY)).await.status, 200);
    assert!(requests.recv().await.is_some());
}

#[tokio::test]
async fn cp07_answer_to_a_client_that_has_finished_sending_is_lost() {
    let limits = Limits {
        tunnel_grace: Duration::from_secs(60),
        ..ONE_TUNNEL
    };
    let (world, listener) = world_and_host(limits).await;
    let (mut client, mut host) = greeted(&world, &listener).await;
    client.write_all(b"question").await.unwrap();
    client.shutdown().await.unwrap();
    assert_eq!(rest(&mut host).await, b"question");
    host.write_all(b"answer").await.unwrap();
    drop(host);
    assert_eq!(rest(&mut client).await, b"answer");
}

#[tokio::test]
async fn cp07_quiet_tunnel_is_kept_for_ever() {
    let limits = Limits {
        tunnel_idle: Duration::from_millis(300),
        ..ONE_TUNNEL
    };
    let (world, listener) = world_and_host(limits).await;
    let (mut client, mut host) = greeted(&world, &listener).await;
    assert_eq!(rest(&mut client).await, b"");
    assert_eq!(rest(&mut host).await, b"");

    // A host that reads nothing: the bytes that wait for it are not a sign of life.
    let (mut client, _host) = greeted(&world, &listener).await;
    let endless = async { while client.write_all(&[0; 1 << 16]).await.is_ok() {} };
    let ended = timeout(Duration::from_secs(20), endless).await;
    assert!(ended.is_ok(), "a stalled tunnel is still open");
}

#[tokio::test]
async fn cp07_tunnel_that_flows_one_way_is_cut_as_quiet() {
    let limits = Limits {
        tunnel_idle: Duration::from_secs(1),
        ..ONE_TUNNEL
    };
    let (world, listener) = world_and_host(limits).await;
    // A download and an upload that take longer than a quiet tunnel may stay.
    for download in [true, false] {
        let (client, host) = greeted(&world, &listener).await;
        let (mut from, mut to) = if download {
            (host, client)
        } else {
            (client, host)
        };
        let mut every = tokio::time::interval(Duration::from_millis(100));
        for _ in 0..15 {
            every.tick().await;
            from.write_all(b"part").await.unwrap();
            assert_eq!(read(&mut to, 4).await, "part");
        }
    }
}

#[tokio::test]
async fn cp07_host_refused_during_the_session_keeps_its_open_tunnel() {
    for from_the_client in [true, false] {
        let (world, listener) = world_and_host(Limits::PRODUCT).await;
        let (mut client, mut host) = greeted(&world, &listener).await;
        client.write_all(b"before").await.unwrap();
        assert_eq!(read(&mut host, 6).await, "before");

        let refused = Host::parse("allowed.example").unwrap();
        world.policy.lock().unwrap().refuse_host(refused);
        let from = if from_the_client {
            &mut client
        } else {
            &mut host
        };
        from.write_all(b"after").await.unwrap();
        // Neither side gets another byte, and both are told at once.
        let both = async { (rest(&mut client).await, rest(&mut host).await) };
        let told = timeout(Duration::from_secs(5), both).await.unwrap();
        assert_eq!(told, (vec![], vec![]), "{from_the_client}");
    }
}

#[tokio::test]
async fn cp08_dropped_proxy_keeps_a_tunnel_open() {
    let (world, listener) = world_and_host(Limits::PRODUCT).await;
    let (mut client, mut host) = greeted(&world, &listener).await;
    client.write_all(b"ping").await.unwrap();
    assert_eq!(read(&mut host, 4).await, "ping");

    drop(world);
    // Both ends are told, and nothing more arrives at either.
    assert_eq!(rest(&mut client).await, b"");
    assert_eq!(rest(&mut host).await, b"");
}
