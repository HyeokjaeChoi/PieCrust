//! CP-07 on the `CONNECT` route: a tunnel opens to a host the policy opens, at a public
//! address that was checked, and to nothing else.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use piecrust_policy::Policy;
use piecrust_policy::domain::Host;
use piecrust_policy::path::PathFlavor;
use secrecy::ExposeSecret;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::{Fake, Reply, World, find, render};

/// Public addresses. Nothing is sent to them: the fake outside routes them to the test.
const A: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
const B: IpAddr = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));

/// A host that says `banner` to whoever connects, and then says back what it is told.
async fn host(banner: &'static str) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                stream.write_all(banner.as_bytes()).await.unwrap();
                let (mut reading, mut writing) = stream.split();
                let _ended = tokio::io::copy(&mut reading, &mut writing).await;
            });
        }
    });
    address
}

/// An outside where each name resolves to its addresses and every address is `at`.
fn names(listed: &[(&str, &[IpAddr])], at: SocketAddr) -> Fake {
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
fn tool_base64(text: &str) -> String {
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
fn credential(world: &World) -> String {
    let url = world.proxy.https_proxy().expose_secret().to_owned();
    let rest = url.strip_prefix("http://").unwrap();
    let (userinfo, address) = rest.split_once('@').unwrap();
    assert_eq!(address, format!("127.0.0.1:{}", world.port));
    assert_eq!(userinfo, format!("piecrust:{}", world.token));
    format!("Basic {}", tool_base64(userinfo))
}

/// A `CONNECT` as curl writes it.
fn connect(world: &World, authority: &str) -> Vec<u8> {
    let headers = [
        ("Host", authority.to_owned()),
        ("Proxy-Authorization", credential(world)),
        ("User-Agent", "curl/8.7.1".to_owned()),
        ("Proxy-Connection", "Keep-Alive".to_owned()),
    ];
    render(&format!("CONNECT {authority}"), &headers, "")
}

/// Sends `request` and reads the head of the answer. The connection stays open.
async fn ask(world: &World, request: &[u8]) -> (u16, TcpStream) {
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
        let (status, mut stream) = ask(&world, &connect(&world, authority)).await;
        assert_eq!(status, 200, "{authority}");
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

    // A name under a wildcard, with bytes sent before the answer was read.
    let mut early = connect(&world, "deep.er.wild.example:443");
    early.extend_from_slice(b"early");
    let (status, mut stream) = ask(&world, &early).await;
    assert_eq!(status, 200);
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
    let (status, mut stream) = ask(&world, old.as_bytes()).await;
    assert_eq!(status, 200);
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
        let (status, mut stream) = ask(&world, head.replace("{}", &given).as_bytes()).await;
        assert_eq!(status, 200, "{head}");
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
    let unlisted = Host::parse("unlisted.example").unwrap();
    world.policy.lock().unwrap().approve_host(unlisted);
    let (status, mut stream) = ask(&world, &connect(&world, "unlisted.example:443")).await;
    assert_eq!(status, 200);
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
        .find(|text| Policy::parse(text, PathFlavor::Linux).is_ok())
        .unwrap();
    let world = World::new(
        text,
        names(&[("api.anthropic.com.", &[A])], host("open ").await),
    )
    .await;
    let llm = Host::parse("api.anthropic.com").unwrap();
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
    let (status, mut stream) = ask(&world, &connect(&world, "allowed.example:443")).await;
    assert_eq!(status, 200);
    assert_eq!(read(&mut stream, 7).await, "second ");
}

#[tokio::test]
async fn cp08_dropped_proxy_keeps_a_tunnel_open() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let at = listener.local_addr().unwrap();
    let world = World::new(POLICY, names(&[("allowed.example.", &[A])], at)).await;
    let (status, mut client) = ask(&world, &connect(&world, "allowed.example:443")).await;
    assert_eq!(status, 200);
    let (mut host, _) = listener.accept().await.unwrap();
    client.write_all(b"ping").await.unwrap();
    assert_eq!(read(&mut host, 4).await, "ping");

    drop(world);
    // Both ends are told, and nothing more arrives at either.
    let (mut at_client, mut at_host) = (Vec::new(), Vec::new());
    let _closed = client.read_to_end(&mut at_client).await;
    let _closed = host.read_to_end(&mut at_host).await;
    assert_eq!((at_client, at_host), (Vec::new(), Vec::new()));
}
