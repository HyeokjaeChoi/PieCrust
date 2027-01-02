//! Servers in the sandbox. "Inside" is a connection of the test that waits at the table, as
//! `serve.cjs` and `piecrust-inside` make them.

use std::time::Duration;

use tokio::time::{Instant, sleep, timeout};

use super::tunnel::{ask, connect, credential};
use super::*;
use crate::Server;

pub(super) const OWNER: &str = "0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210";
pub(super) const PORT: u16 = 5173;

/// An outside in which nothing can be reached.
async fn world(policy: &str) -> World {
    World::new(policy, Fake::default()).await
}

/// The headers of a server that waits.
fn waits(world: &World, owner: &str) -> Vec<(&'static str, String)> {
    vec![
        ("Host", format!("127.0.0.1:{}", world.port)),
        ("x-api-key", world.token.clone()),
        ("x-piecrust-owner", owner.to_owned()),
        ("Connection", "Upgrade".to_owned()),
        ("Upgrade", "piecrust-serve".to_owned()),
    ]
}

/// Enters a connection for `port` and says what came of it.
pub(super) async fn enter(world: &World, port: u16, owner: &str) -> (u16, TcpStream) {
    let request = render(&format!("GET /serve/{port}"), &waits(world, owner), "");
    ask(world, &request).await
}

pub(super) async fn wait(world: &World, port: u16) -> TcpStream {
    let (status, inside) = enter(world, port, OWNER).await;
    assert_eq!(status, 101);
    inside
}

/// The one byte that says that a client is there.
pub(super) async fn joined(inside: &mut TcpStream) {
    let byte = timeout(Duration::from_secs(5), inside.read_u8()).await;
    assert_eq!(byte.expect("no client came").unwrap(), 1);
}

/// A server on `port` that answers every request with `answer` and tells what it saw.
pub(super) async fn server(world: &World, port: u16, answer: &'static str) -> mpsc::Receiver<Seen> {
    let (seen, requests) = mpsc::channel(16);
    for _ in 0..2 {
        let mut inside = wait(world, port).await;
        let seen = seen.clone();
        tokio::spawn(async move {
            joined(&mut inside).await;
            let request = read_request(&mut inside).await;
            let _nobody_looks = seen.send(request).await;
            let _gone = inside.write_all(answer.as_bytes()).await;
        });
    }
    requests
}

fn get(world: &World, address: &str) -> Vec<u8> {
    let headers = [
        ("Host", "localhost:5173".to_owned()),
        ("Proxy-Authorization", credential(world)),
        ("Proxy-Connection", "Keep-Alive".to_owned()),
    ];
    render(&format!("GET {address}"), &headers, "")
}

/// Waits until the list of servers is as wanted.
pub(super) async fn listed(world: &World, wanted: &[(u16, bool, bool)]) {
    let mut servers = world.proxy.servers().list();
    let shape = |servers: &Vec<Server>| {
        let shape = servers
            .iter()
            .map(|server| (server.port, server.running, server.address.is_some()));
        shape.collect::<Vec<_>>() == wanted
    };
    let seen = timeout(Duration::from_secs(5), servers.wait_for(shape)).await;
    assert!(seen.is_ok(), "{:?}", world.proxy.servers().list().borrow());
}

/// A program of the user that listens on the real loopback, and whether anybody came.
pub(super) async fn trap() -> (u16, Arc<Mutex<usize>>) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let came = Arc::new(Mutex::new(0));
    let counted = came.clone();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            *counted.lock().unwrap() += 1;
            tokio::spawn(async move {
                let mut request = [0; 1024];
                let _read = client.read(&mut request).await;
                let real = "HTTP/1.1 200 OK\r\ncontent-length: 4\r\n\r\nreal";
                let _sent = client.write_all(real.as_bytes()).await;
            });
        }
    });
    (port, came)
}

/// The authority of the address at which `port` is offered.
fn offered(world: &World, port: u16) -> String {
    let address = world.proxy.servers().offer(port, |_| Ok(false)).unwrap();
    let servers = world.proxy.servers().list();
    let servers = servers.borrow();
    let server = servers.iter().find(|server| server.port == port).unwrap();
    assert_eq!(server.address.as_ref(), Some(&address));
    let host = address.strip_prefix("http://").unwrap();
    host.strip_suffix('/').unwrap().to_owned()
}

/// One request to the listener of an offer.
async fn browse(host: &str, first: &str, headers: &[(&str, String)]) -> Reply {
    let port: u16 = host.rsplit_once(':').unwrap().1.parse().unwrap();
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    let _sent = stream.write_all(&render(first, headers, "")).await;
    Reply::read(&mut stream).await
}

pub(super) const PAGE: &str = "HTTP/1.1 200 OK\r\ncontent-length: 6\r\nconnection: keep-alive\r\nkeep-alive: timeout=5\r\nx-of-server: yes\r\n\r\ninside";

#[tokio::test]
async fn cp25_name_in_the_table_reaches_the_real_loopback() {
    let world = world("").await;
    let (port, came) = trap().await;
    // Nobody in the sandbox serves the port on which a program of the user listens.
    for name in ["localhost", "127.0.0.1", "[::1]", "LOCALHOST"] {
        let authority = format!("{name}:{port}");
        let reply = world.exchange(&connect(&world, &authority)).await;
        assert_eq!(reply.status, 502, "{authority}");
        let address = format!("http://{authority}/");
        let reply = world.exchange(&get(&world, &address)).await;
        assert_eq!(reply.status, 502, "{address}");
    }
    // Other ways to write the same address, and names that resolve to it.
    for name in [
        "localhost.",
        "127.1",
        "2130706433",
        "0.0.0.0",
        "[::]",
        "[::ffff:127.0.0.1]",
        "user@localhost",
        "a.localhost",
        "localtest.me",
    ] {
        let authority = format!("{name}:{port}");
        let reply = world.exchange(&connect(&world, &authority)).await;
        assert_eq!(reply.status, 403, "{authority}");
        let address = format!("http://{authority}/");
        let reply = world.exchange(&get(&world, &address)).await;
        assert!(matches!(reply.status, 400 | 403), "{address}: {reply:?}");
    }
    // A server that has died does not leave its clients to the program outside.
    let inside = wait(&world, port).await;
    let host = offered(&world, port);
    drop(inside);
    listed(&world, &[(port, false, true)]).await;
    let reply = browse(&host, "GET /", &[("Host", host.clone())]).await;
    assert_eq!(reply.status, 502);
    let reply = world
        .exchange(&connect(&world, &format!("localhost:{port}")))
        .await;
    assert_eq!(reply.status, 502);
    assert_eq!(*came.lock().unwrap(), 0);
}

#[tokio::test]
async fn cp25_policy_port_is_reached_by_another_listener_or_name() {
    let (listed_port, came) = trap().await;
    let (other_port, others) = trap().await;
    let world = world(&format!("loopback_ports = [{listed_port}]")).await;
    // What the sandbox reaches directly it also reaches by way of `http_proxy`.
    let address = format!("http://localhost:{listed_port}/");
    let reply = world.exchange(&get(&world, &address)).await;
    assert_eq!((reply.status, &*reply.body), (200, "real"));
    let authority = format!("localhost:{listed_port}");
    let (status, mut real) = ask(&world, &connect(&world, &authority)).await;
    assert_eq!(status, 200);
    real.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
    assert_eq!(Reply::read(&mut real).await.body, "real");
    assert_eq!(*came.lock().unwrap(), 2);

    // Only with the token, only this port, and nobody in the sandbox can pretend to be it.
    let bare = render(
        &format!("GET {address}"),
        &[("Host", authority.clone())],
        "",
    );
    assert_eq!(world.exchange(&bare).await.status, 407);
    let other = format!("http://localhost:{other_port}/");
    assert_eq!(world.exchange(&get(&world, &other)).await.status, 502);
    assert_eq!(enter(&world, listed_port, OWNER).await.0, 403);
    // The user's browser does not come to it through a listener of ours either.
    assert!(
        world
            .proxy
            .servers()
            .offer(listed_port, |_| Ok(false))
            .is_err()
    );
    let _inside = wait(&world, PORT).await;
    let host = offered(&world, PORT);
    let reply = browse(&host, "GET /", &[("Host", authority.clone())]).await;
    assert_eq!(reply.status, 403);
    let headers = [("Host", host.clone())];
    let reply = browse(&host, &format!("GET {address}"), &headers).await;
    assert_eq!(reply.status, 403);
    let headers = [("Host", authority.clone())];
    let reply = browse(&host, &format!("CONNECT {authority}"), &headers).await;
    assert_eq!(reply.status, 403);
    assert_eq!(*came.lock().unwrap(), 2);
    assert_eq!(*others.lock().unwrap(), 0);
}

#[tokio::test]
async fn cp25_port_is_registered_without_the_token() {
    let world = world("").await;
    let path = format!("/serve/{PORT}");
    let all = |world: &World| waits(world, OWNER);
    let own = format!("GET /serve/{}", world.port);
    let get = format!("GET {path}");
    for (first, headers, status) in [
        (&*get, with(all(&world), "x-api-key", &[]), 401),
        (&*get, with(all(&world), "x-api-key", &["0"]), 401),
        (
            &*get,
            with(all(&world), "Origin", &["http://localhost"]),
            403,
        ),
        (&*get, with(all(&world), "Host", &["localhost"]), 403),
        (&*get, with(all(&world), "x-piecrust-owner", &[]), 400),
        (&*get, with(all(&world), "x-piecrust-owner", &["a"]), 400),
        (&*get, with(all(&world), "Upgrade", &["websocket"]), 400),
        (&*get, with(all(&world), "Upgrade", &[]), 400),
        (&*format!("POST {path}"), all(&world), 400),
        (&*format!("{get}?x"), all(&world), 400),
        (&*format!("{get}/"), all(&world), 400),
        ("GET /serve/05173", all(&world), 400),
        ("GET /serve/+5173", all(&world), 400),
        ("GET /serve/0", all(&world), 400),
        ("GET /serve/65536", all(&world), 400),
        ("GET /serve/", all(&world), 400),
        ("GET /serve/1023", all(&world), 403),
        ("GET /serve/443", all(&world), 403),
        (&*own, all(&world), 403),
    ] {
        let request = render(first, &headers, "");
        let reply = world.exchange(&request).await;
        assert_eq!(
            reply.status,
            status,
            "{}",
            String::from_utf8_lossy(&request)
        );
    }
    listed(&world, &[]).await;
    // A client needs it too.
    let _inside = wait(&world, PORT).await;
    let to = format!("CONNECT localhost:{PORT}");
    let bare = render(&to, &[("Host", format!("localhost:{PORT}"))], "");
    assert_eq!(world.exchange(&bare).await.status, 407);
}

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "lets a client come before the server"
)]
async fn cp25_client_gets_the_server_of_another_program_or_none() {
    let world = world("").await;
    let mut inside = wait(&world, PORT).await;
    listed(&world, &[(PORT, true, false)]).await;
    // A second program does not get a port that the first one has.
    assert_eq!(enter(&world, PORT, OTHER).await.0, 409);
    let _beside = wait(&world, PORT + 1).await;

    let authority = format!("127.0.0.1:{PORT}");
    let (status, mut client) = ask(&world, &connect(&world, &authority)).await;
    assert_eq!(status, 200);
    joined(&mut inside).await;
    // Both ways, whoever speaks first, and the end of each side.
    inside.write_all(b"from inside").await.unwrap();
    let mut heard = [0; 11];
    client.read_exact(&mut heard).await.unwrap();
    assert_eq!(&heard, b"from inside");
    client.write_all(b"from outside").await.unwrap();
    client.shutdown().await.unwrap();
    let mut heard = String::new();
    inside.read_to_string(&mut heard).await.unwrap();
    assert_eq!(heard, "from outside");

    // Its last connection is in use. A client that comes now waits for the next one, and in that
    // time the port is not free for another program.
    assert_eq!(enter(&world, PORT, OTHER).await.0, 409);
    let request = connect(&world, &authority);
    let (late, mut next) = tokio::join!(ask(&world, &request), async {
        sleep(Duration::from_millis(100)).await;
        wait(&world, PORT).await
    });
    assert_eq!(late.0, 200);
    joined(&mut next).await;
    // Then the port is free, and a client is told so at once.
    listed(&world, &[(PORT + 1, true, false)]).await;
    let began = Instant::now();
    assert_eq!(world.exchange(&request).await.status, 502);
    assert!(began.elapsed() < Duration::from_millis(500));
    assert_eq!(enter(&world, PORT, OTHER).await.0, 101);
}

#[tokio::test]
async fn cp25_server_that_dies_or_speaks_too_early_stays_in_the_table() {
    let world = world("").await;
    let all = [wait(&world, PORT).await, wait(&world, PORT).await];
    listed(&world, &[(PORT, true, false)]).await;
    drop(all);
    listed(&world, &[]).await;
    // Bytes that come before a client would be taken for the server's answer to it.
    let mut inside = wait(&world, PORT).await;
    inside.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await.unwrap();
    listed(&world, &[]).await;
    let mut together = render(&format!("GET /serve/{PORT}"), &waits(&world, OWNER), "");
    together.extend_from_slice(b"HTTP/1.1 200 OK\r\n\r\n");
    // It stays open here, so only the proxy can end it.
    let (status, _open) = ask(&world, &together).await;
    assert_eq!(status, 101);
    listed(&world, &[]).await;
}

#[tokio::test]
async fn cp25_server_learns_the_password_of_the_proxy_or_gets_a_second_request() {
    let world = world("").await;
    let mut requests = server(&world, PORT, PAGE).await;
    let headers = [
        ("Host", "localhost:5173".to_owned()),
        ("Origin", "http://localhost:3000".to_owned()),
        ("Proxy-Authorization", credential(&world)),
        ("Proxy-Connection", "keep-alive".to_owned()),
        ("Connection", "keep-alive".to_owned()),
        ("Content-Length", "4".to_owned()),
    ];
    let first = "POST http://localhost:5173/a%20b?c=/../d";
    let mut both = render(first, &headers, "body");
    both.extend_from_slice(&render(first, &headers, "twoo"));
    let reply = world.exchange(&both).await;
    assert_eq!((reply.status, &*reply.body), (200, "inside"));
    // The answer is the server's, but for what concerns its connection with the proxy.
    assert!(reply.head.contains("x-of-server: yes"), "{}", reply.head);
    assert!(!reply.head.contains("keep-alive"), "{}", reply.head);

    let seen = requests.recv().await.unwrap();
    assert!(
        seen.head.starts_with("POST /a%20b?c=/../d HTTP/1.1\r\n"),
        "{}",
        seen.head
    );
    assert_eq!(seen.body, b"body");
    let head = seen.head.to_ascii_lowercase();
    assert!(!head.contains("proxy-") && !head.contains(&credential(&world).to_ascii_lowercase()));
    assert!(!head.contains(&world.token));
    for kept in [
        "host: localhost:5173",
        "origin: http://localhost:3000",
        "connection: close",
    ] {
        assert!(head.contains(kept), "{head}");
    }
    let second = timeout(Duration::from_millis(100), requests.recv()).await;
    assert!(second.is_err(), "a second request went along");
}

#[tokio::test]
async fn cp25_offered_address_answers_another_host() {
    let world = world("").await;
    // Not before a server runs there.
    assert!(world.proxy.servers().offer(PORT, |_| Ok(false)).is_err());
    let mut requests = server(&world, PORT, PAGE).await;
    let host = offered(&world, PORT);
    let (name, at) = host.rsplit_once(':').unwrap();
    let secret = name.strip_prefix("p-").unwrap();
    let secret = secret.strip_suffix(".localhost").unwrap();
    assert!(secret.len() == 16 && secret.bytes().all(|byte| byte.is_ascii_hexdigit()));
    for wrong in [
        format!("localhost:{at}"),
        format!("127.0.0.1:{at}"),
        format!("[::1]:{at}"),
        format!("p-0000000000000000.localhost:{at}"),
        format!("evil.example:{at}"),
        name.to_owned(),
        format!("{name}:{PORT}"),
        format!("{host}0"),
        format!("x{host}"),
        String::new(),
    ] {
        let reply = browse(&host, "GET /", &[("Host", wrong.clone())]).await;
        assert_eq!(reply.status, 403, "{wrong}");
    }
    let twice = [("Host", host.clone()), ("Host", host.clone())];
    assert_ne!(browse(&host, "GET /", &twice).await.status, 200);
    assert_ne!(browse(&host, "GET /", &[]).await.status, 200);
    // The token of the session opens nothing here, and none of its routes is here.
    let session = [
        ("Host", format!("127.0.0.1:{}", world.port)),
        ("x-api-key", world.token.clone()),
        ("Proxy-Authorization", credential(&world)),
    ];
    for first in [TARGET, "GET /serve/3000", "POST /host-command"] {
        assert_eq!(browse(&host, first, &session).await.status, 403);
    }
    let to = format!("CONNECT localhost:{PORT}");
    assert_eq!(browse(&host, &to, &session).await.status, 403);
    assert!(requests.try_recv().is_err());

    let right = [("Host", host.clone()), ("Origin", format!("http://{host}"))];
    let reply = browse(&host, "GET /page", &right).await;
    assert_eq!((reply.status, &*reply.body), (200, "inside"));
    // The server hears the name by which it was called. With another one it would send the
    // browser to the user's own `localhost`.
    let seen = requests.recv().await.unwrap().head.to_ascii_lowercase();
    assert!(seen.contains(&format!("host: {host}\r\n")), "{seen}");
}

#[tokio::test]
async fn cp25_offer_outlives_its_withdrawal_or_uses_its_name_again() {
    let world = world("").await;
    let mut inside = wait(&world, PORT).await;
    let host = offered(&world, PORT);
    assert_eq!(offered(&world, PORT), host, "asked twice");
    let port: u16 = host.rsplit_once(':').unwrap().1.parse().unwrap();
    let mut open = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    let headers = [
        ("Host", host.clone()),
        ("Connection", "keep-alive, Upgrade".to_owned()),
        ("Upgrade", "websocket".to_owned()),
    ];
    open.write_all(&render("GET /hmr", &headers, ""))
        .await
        .unwrap();
    joined(&mut inside).await;
    let seen = read_request(&mut inside).await.head.to_ascii_lowercase();
    assert!(seen.contains("connection: upgrade\r\n"), "{seen}");
    // What the server sends right behind its answer is part of the new protocol.
    let switched = "HTTP/1.1 101 Switching Protocols\r\nconnection: Upgrade\r\nupgrade: websocket\r\n\r\nhello";
    inside.write_all(switched.as_bytes()).await.unwrap();
    let mut heard = Vec::new();
    while find(&heard, b"hello").is_none() {
        heard.push(open.read_u8().await.unwrap());
    }
    open.write_all(b"back").await.unwrap();
    let mut back = [0; 4];
    inside.read_exact(&mut back).await.unwrap();
    assert_eq!(&back, b"back");

    let _more = wait(&world, PORT).await;
    world.proxy.servers().withdraw(PORT);
    listed(&world, &[(PORT, true, false)]).await;
    // The open connection ends with it, on both sides, and the listener is gone.
    for side in [&mut open, &mut inside] {
        let ended = timeout(Duration::from_secs(5), side.read_u8()).await;
        assert!(ended.expect("it goes on").is_err());
    }
    let gone = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await;
    assert!(gone.is_err());
    let again = offered(&world, PORT);
    let name = |host: &str| host.split_once(':').unwrap().0.to_owned();
    assert_ne!(name(&again), name(&host));
    let host = again;

    // The end of the session ends it too, though a UI still holds what it was given.
    let servers = world.proxy.servers();
    drop(world);
    let port: u16 = host.rsplit_once(':').unwrap().1.parse().unwrap();
    let gone = async {
        while TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_ok()
        {}
    };
    assert!(timeout(Duration::from_secs(5), gone).await.is_ok());
    assert!(servers.offer(PORT, |_| Ok(false)).is_err());
}

#[tokio::test]
async fn cp25_offer_gets_a_port_that_is_taken() {
    let world = world("").await;
    let _inside = wait(&world, PORT).await;
    let refused = Mutex::new(Vec::new());
    let taken = |port| {
        let mut refused = refused.lock().unwrap();
        refused.push(port);
        Ok(refused.len() < 4)
    };
    world.proxy.servers().offer(PORT, taken).unwrap();
    let mut ports = refused.into_inner().unwrap();
    let last = ports.pop().unwrap();
    let host = offered(&world, PORT);
    assert!(host.ends_with(&format!(":{last}")), "{host}");
    assert!(ports.len() == 3 && !ports.contains(&last));
    // The sandbox cannot serve the port of the listener, which would look like this one.
    assert_eq!(enter(&world, last, OWNER).await.0, 403);
}

#[tokio::test]
async fn cp25_table_grows_without_end() {
    let authority = Authority::new();
    let (address, _requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let limits = Limits {
        served: 3,
        waiting: 2,
        joined: 4,
        strangers: 2,
        head_time: Duration::from_millis(200),
        ..Limits::PRODUCT
    };
    let world = World::with("", outside(&authority, address), limits).await;
    let mut inside = Vec::new();
    for port in 0..3 {
        inside.push(wait(&world, PORT + port).await);
    }
    // There are places left, but not for another port.
    assert_eq!(enter(&world, PORT + 3, OWNER).await.0, 503);
    for port in 0..3 {
        inside.push(wait(&world, PORT + port).await);
        assert_eq!(enter(&world, PORT + port, OWNER).await.0, 503);
    }
    let host = offered(&world, PORT);

    // Clients take all places of their own, and more come than there are.
    let mut clients = Vec::new();
    for port in [0, 0, 1, 1] {
        let authority = format!("localhost:{}", PORT + port);
        let (status, client) = ask(&world, &connect(&world, &authority)).await;
        assert_eq!(status, 200);
        clients.push(client);
    }
    let last = connect(&world, &format!("localhost:{}", PORT + 2));
    assert_eq!(world.exchange(&last).await.status, 503);
    // Strangers at the offered address keep nobody out for longer than their time.
    let port: u16 = host.rsplit_once(':').unwrap().1.parse().unwrap();
    let mut strangers = Vec::new();
    for _ in 0..8 {
        strangers.push(
            TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .unwrap(),
        );
    }
    let reply = browse(&host, "GET /", &[("Host", host.clone())]).await;
    assert_eq!(reply.status, 503);

    // pi still reaches the LLM.
    let reply = world.exchange(&world.request(BODY)).await;
    assert_eq!(reply.status, 200);
    // And a place that is given back is there for the next one.
    drop(clients.pop());
    // Both of the second port.
    drop((inside.remove(4), inside.remove(1)));
    let (status, _client) = ask(&world, &last).await;
    assert_eq!(status, 200);
}
