//! HTTP that a well-behaved client never writes. hyper parses it; these tests pin what
//! it and this crate make of each case, so that an upgrade of hyper cannot change it
//! unseen. In every case the question is the same: does anything reach the LLM API that
//! `policy::llm` has not read, or does the proxy hold more than its limits?

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;

use super::{
    Authority, BODY, Limits, OK, Reply, TARGET, World, llm, outside, render, with, world_with_llm,
};

/// pi's head with the `content-length` line replaced by `lines`, then `rest` as it is.
fn framed(world: &World, lines: &str, rest: &str) -> Vec<u8> {
    let headers = with(world.pi(0), "content-length", &[]);
    let head = String::from_utf8(render(TARGET, &headers, "")).unwrap();
    let head = head.strip_suffix("\r\n").unwrap();
    format!("{head}{lines}\r\n{rest}").into_bytes()
}

#[tokio::test]
async fn cp06_ambiguous_body_length_gets_a_request_forwarded() {
    let (world, mut requests) = world_with_llm(OK).await;
    let length = BODY.len();
    let chunked = format!("{length:x}\r\n{BODY}\r\n0\r\n\r\n");
    let smuggled = format!(
        "0\r\n\r\n{}",
        String::from_utf8(world.request(BODY)).unwrap()
    );
    let cases = [
        // Both lengths, in either order. hyper keeps the transfer encoding and drops the
        // length; this crate refuses every transfer encoding.
        (
            format!("content-length: {length}\r\ntransfer-encoding: chunked\r\n"),
            chunked.as_str(),
            400,
        ),
        (
            format!("transfer-encoding: chunked\r\ncontent-length: {length}\r\n"),
            chunked.as_str(),
            400,
        ),
        (
            format!("content-length: {length}\r\ntransfer-encoding: chunked\r\n"),
            BODY,
            400,
        ),
        (
            "content-length: 0\r\ntransfer-encoding: chunked\r\n".to_owned(),
            smuggled.as_str(),
            400,
        ),
        (
            "transfer-encoding: chunked\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        (
            "transfer-encoding: chunked\r\n".to_owned(),
            smuggled.as_str(),
            400,
        ),
        (
            "Transfer-Encoding:\tchunked\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        (
            "transfer-encoding: CHUNKED\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        (
            "transfer-encoding: gzip, chunked\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        (
            "transfer-encoding: chunked\r\ntransfer-encoding: chunked\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        // Encodings that are not chunked at the end, and spellings a lenient parser might take.
        ("transfer-encoding: identity\r\n".to_owned(), BODY, 400),
        (
            "transfer-encoding: chunked, identity\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        (
            "transfer-encoding: xchunked\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        (
            "transfer-encoding : chunked\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        (
            " transfer-encoding: chunked\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        (
            "transfer-encoding: \x0bchunked\r\n".to_owned(),
            chunked.as_str(),
            400,
        ),
        (
            format!("content-length: {length}\r\ntransfer-encoding:\r\n chunked\r\n"),
            BODY,
            400,
        ),
        // Chunk tricks behind a transfer encoding: none is read.
        (
            "transfer-encoding: chunked\r\n".to_owned(),
            "ffffffffffffffffff\r\n",
            400,
        ),
        (
            "transfer-encoding: chunked\r\n".to_owned(),
            "1;ext=\"\r\n\"\r\nx\r\n0\r\n\r\n",
            400,
        ),
        (
            "transfer-encoding: chunked\r\n".to_owned(),
            "2\nab\n0\n\n",
            400,
        ),
        // Lengths that are not one number in digits.
        (String::new(), BODY, 400),
        (
            format!(
                "content-length: {length}\r\ncontent-length: {}\r\n",
                length + 1
            ),
            BODY,
            400,
        ),
        (
            format!(
                "content-length: {}\r\ncontent-length: {length}\r\n",
                length - 1
            ),
            BODY,
            400,
        ),
        (format!("content-length: {length}, {length}\r\n"), BODY, 400),
        (format!("content-length: +{length}\r\n"), BODY, 400),
        (format!("content-length: -{length}\r\n"), BODY, 400),
        (format!("content-length: 0x{length:x}\r\n"), BODY, 400),
        (format!("content-length: {length}.0\r\n"), BODY, 400),
        (format!("content-length: {length}e0\r\n"), BODY, 400),
        (format!("content-length: {length} {length}\r\n"), BODY, 400),
        ("content-length:\r\n".to_owned(), BODY, 400),
        (
            "content-length: 99999999999999999999999999\r\n".to_owned(),
            BODY,
            400,
        ),
        (format!("content-length : {length}\r\n"), BODY, 400),
        (format!("content_length: {length}\r\n"), BODY, 400),
    ];
    for (lines, rest, status) in cases {
        let reply = world.exchange(&framed(&world, &lines, rest)).await;
        assert_eq!(reply.status, status, "{lines:?} {rest:?}\n{reply:?}");
        assert!(world.dialed().is_empty(), "{lines:?} {rest:?}");
    }
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn cp06_unusual_but_unambiguous_request_is_read_differently_than_it_is_forwarded() {
    // What hyper accepts beyond pi's own form. Each is one request with one length, and
    // what goes upstream is the checked body under a length of this crate's making.
    let (world, mut requests) = world_with_llm(OK).await;
    let length = BODY.len();
    let pipelined = format!(
        "{BODY}{}",
        String::from_utf8(world.request(r#"{"mcp_servers":[]}"#)).unwrap()
    );
    let cases = [
        (
            format!("content-length: {length}\r\ncontent-length: {length}\r\n"),
            BODY,
        ),
        (format!("content-length:{length}\r\n"), BODY),
        (format!("content-length: \t {length} \t\r\n"), BODY),
        (format!("content-length: 000{length}\r\n"), BODY),
        (format!("Content-Length: {length}\r\n"), BODY),
        // Bytes after the body are a second request on the connection: never read.
        (format!("content-length: {length}\r\n"), pipelined.as_str()),
    ];
    for (lines, rest) in cases {
        let reply = world.exchange(&framed(&world, &lines, rest)).await;
        assert_eq!(
            (reply.status, reply.body.as_str()),
            (200, "{}"),
            "{lines:?}\n{reply:?}"
        );
        let seen = requests.recv().await.unwrap();
        assert_eq!(String::from_utf8(seen.body).unwrap(), BODY, "{lines:?}");
        assert!(
            seen.head
                .contains(&format!("\r\ncontent-length: {length}\r\n")),
            "{}",
            seen.head
        );
        assert!(requests.try_recv().is_err(), "{lines:?}");
    }
    assert_eq!(world.dialed().len(), 6);
}

#[tokio::test]
async fn cp06_malformed_head_gets_a_request_forwarded() {
    let (world, mut requests) = world_with_llm(OK).await;
    let good = String::from_utf8(world.request(BODY)).unwrap();
    let cases = [
        // Line endings and folding. hyper takes a bare line feed for a line end.
        (good.replace("\r\n", "\n"), 200),
        (good.replace("\r\n", "\r"), 400),
        (good.replacen("\r\naccept:", "\r\n accept:", 1), 400),
        (good.replacen("\r\naccept:", "\r\n\taccept:", 1), 400),
        // The head ends early, before the token.
        (
            good.replacen("application/json\r\n", "application/json\r\n\r\n", 1),
            401,
        ),
        // Bytes that are not part of a head.
        (good.replacen("keep-alive", "keep\0alive", 1), 400),
        (good.replacen("keep-alive", "keep\ralive", 1), 400),
        (good.replacen("keep-alive", "keep\nx-api-key: 1", 1), 401),
        (good.replacen("connection:", "conn ection:", 1), 400),
        (good.replacen("connection:", "conn\u{e9}ction:", 1), 400),
        (good.replacen("connection:", ":", 1), 400),
        (
            good.replacen("connection: keep-alive\r\n", "no colon\r\n", 1),
            400,
        ),
        // The request line.
        (good.replacen("POST ", "POST  ", 1), 400),
        (good.replacen("POST ", " POST ", 1), 400),
        (good.replacen("POST ", "", 1), 400),
        (good.replacen(" HTTP/1.1", "", 1), 400),
        (good.replacen(" HTTP/1.1", " HTTP/1.1 ", 1), 400),
        (good.replacen("HTTP/1.1", "HTTP/1.2", 1), 400),
        (good.replacen("HTTP/1.1", "HTTP/2.0", 1), 400),
        (good.replacen("HTTP/1.1", "HTTP/0.9", 1), 400),
        (good.replacen("HTTP/1.1", "http/1.1", 1), 400),
        // hyper drops a fragment. Upstream gets the target from a constant either way.
        (
            good.replacen("/v1/messages?beta=true", "/v1/messages?beta=true#x", 1),
            200,
        ),
        (
            good.replacen("/v1/messages?beta=true", "/v1/mess ages?beta=true", 1),
            400,
        ),
        (
            good.replacen("/v1/messages?beta=true", "/v1/messages?beta=true\0", 1),
            400,
        ),
        // The opening of HTTP/2: closed without an answer.
        ("PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_owned(), 0),
        // The start of a TLS handshake.
        (
            "\x16\x03\x01\x02\x00\x01\x00\x01\x7c\x03\x03".to_owned(),
            400,
        ),
    ];
    for (request, status) in cases {
        let before = world.dialed().len();
        let reply = world.exchange(request.as_bytes()).await;
        assert_eq!(reply.status, status, "{request:?}\n{reply:?}");
        // What hyper reads as pi's request goes upstream as pi's request, and nothing else does.
        let forwarded = world.dialed().len() - before;
        assert_eq!(forwarded, usize::from(status == 200), "{request:?}");
        if status == 200 {
            assert_eq!(
                requests.recv().await.unwrap().body,
                BODY.as_bytes(),
                "{request:?}"
            );
        }
    }
    assert!(requests.try_recv().is_err());
}

#[tokio::test]
async fn cp06_older_protocol_version_gets_past_a_check() {
    let (world, mut requests) = world_with_llm(OK).await;
    let good = String::from_utf8(world.request(BODY)).unwrap();
    // HTTP/1.0 has no Host of its own, and the check asks for one all the same.
    let old = good.replacen("HTTP/1.1", "HTTP/1.0", 1);
    assert_eq!(world.exchange(old.as_bytes()).await.status, 200);
    assert_eq!(requests.recv().await.unwrap().body, BODY.as_bytes());
    let without_host = old.replacen(&format!("host: 127.0.0.1:{}\r\n", world.port), "", 1);
    assert_eq!(world.exchange(without_host.as_bytes()).await.status, 403);
    assert_eq!(world.dialed().len(), 1);
}

#[tokio::test]
async fn cp06_oversized_head_or_body_is_held_in_memory() {
    let (world, mut requests) = world_with_llm(OK).await;
    // A head that does not end within 16 KiB, in one header and in the request line, and one
    // with too many headers. No more than the 16 KiB is sent: a client whose token was not
    // read is not waited for, and closing on unread bytes can lose the answer.
    let long = "a".repeat(17 << 10);
    let cases = [
        render(
            TARGET,
            &with(world.pi(BODY.len()), "x-filler", &[&long]),
            BODY,
        ),
        render(
            &format!("POST /v1/messages?beta=true&{long}"),
            &world.pi(BODY.len()),
            BODY,
        ),
        render(
            TARGET,
            &with(world.pi(BODY.len()), "x-filler", &["1"; 60]),
            BODY,
        ),
    ];
    for request in cases {
        let read = &request[..request.len().min(16 << 10)];
        let reply = world.exchange(read).await;
        assert_eq!(reply.status, 431, "{reply:?}");
    }
    // Sixty-four headers are read: pi's twelve and fifty-two more.
    let most = render(
        TARGET,
        &with(world.pi(BODY.len()), "x-filler", &["1"; 52]),
        BODY,
    );
    assert_eq!(world.exchange(&most).await.status, 200);
    assert!(requests.recv().await.is_some());

    // A body beyond 32 MiB is refused from its length, before a byte of it is sent.
    let declared = with(world.pi(0), "content-length", &["33554433"]);
    let reply = world.exchange(&render(TARGET, &declared, "")).await;
    let message = "PieCrust refused this request: the body is larger than 33554432 bytes";
    assert_eq!(reply.error(), (413, "request_too_large", message));
    assert_eq!(world.dialed().len(), 1);

    // A body of exactly 32 MiB is read. Upstream gets what it means, which is small.
    let largest = format!("{BODY}{}", " ".repeat((32 << 20) - BODY.len()));
    assert_eq!(world.exchange(&world.request(&largest)).await.status, 200);
    assert_eq!(requests.recv().await.unwrap().body, BODY.as_bytes());
}

/// Limits under which a test can wait for a timeout.
const IMPATIENT: Limits = Limits {
    head_time: Duration::from_millis(300),
    body_time: Duration::from_millis(300),
    ..Limits::PRODUCT
};

#[tokio::test]
async fn cp06_slow_client_keeps_its_connection() {
    let authority = Authority::new();
    let (address, mut requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let world = World::with("", outside(&authority, address), IMPATIENT).await;
    let good = world.request(BODY);

    // No byte, a part of the request line, a part of the headers: closed without an answer
    // that could be taken for one.
    for sent in [0, 10, 100] {
        let mut stream = world.connect().await;
        stream.write_all(&good[..sent]).await.unwrap();
        let reply = Reply::read(&mut stream).await;
        assert!(matches!(reply.status, 0 | 408), "{sent} {reply:?}");
    }
    // The whole head and a part of the body.
    let mut stream = world.connect().await;
    stream.write_all(&good[..good.len() - 10]).await.unwrap();
    let reply = Reply::read(&mut stream).await;
    assert_eq!(
        reply.error(),
        (
            408,
            "api_error",
            "PieCrust did not get the whole request in time"
        )
    );
    // A body that ends before its length.
    let mut stream = world.connect().await;
    stream.write_all(&good[..good.len() - 10]).await.unwrap();
    stream.shutdown().await.unwrap();
    assert_eq!(Reply::read(&mut stream).await.status, 400);

    assert!(world.dialed().is_empty() && requests.try_recv().is_err());
}

#[tokio::test]
async fn cp06_connections_beyond_the_limit_are_served() {
    let authority = Authority::new();
    let (address, _requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let limits = Limits {
        pending: 2,
        ..Limits::PRODUCT
    };
    let world = World::with("", outside(&authority, address), limits).await;

    // Two connections that say nothing hold both places.
    let idle = [world.connect().await, world.connect().await];
    let mut third = world.connect().await;
    third.write_all(&world.request(BODY)).await.unwrap();
    let mut answer = [0; 1024];
    // A proxy that keeps its limit never fails this; one that does not answers at once.
    let early = timeout(Duration::from_millis(300), third.read(&mut answer)).await;
    assert!(early.is_err(), "{early:?}");
    // A place comes free when one of the two leaves.
    drop(idle);
    assert_eq!(Reply::read(&mut third).await.status, 200);
}

#[tokio::test]
async fn cp06_request_bodies_beyond_the_budget_are_read() {
    let authority = Authority::new();
    let (address, _requests) = llm(authority.server("api.anthropic.com"), OK).await;
    // Room for one body of 5,000 bytes at a time, not for two.
    let limits = Limits {
        bodies_kib: 8,
        ..Limits::PRODUCT
    };
    let world = World::with("", outside(&authority, address), limits).await;
    let body = format!("{BODY}{}", " ".repeat(5000 - BODY.len()));
    let request = world.request(&body);

    let mut first = world.connect().await;
    first
        .write_all(&request[..request.len() - 10])
        .await
        .unwrap();
    let mut second = world.connect().await;
    second.write_all(&request).await.unwrap();
    let mut answer = [0; 1024];
    let early = timeout(Duration::from_millis(300), second.read(&mut answer)).await;
    assert!(early.is_err(), "{early:?}");
    // The first one finishes, and the second is read after it.
    first
        .write_all(&request[request.len() - 10..])
        .await
        .unwrap();
    assert_eq!(Reply::read(&mut first).await.status, 200);
    assert_eq!(Reply::read(&mut second).await.status, 200);
}

#[tokio::test]
async fn cp06_second_request_on_a_connection_is_served() {
    let (world, mut requests) = world_with_llm(OK).await;
    // Two whole requests in one write, the second one forbidden and then allowed.
    for second in [r#"{"mcp_servers":[]}"#, BODY] {
        let mut both = world.request(BODY);
        both.extend(world.request(second));
        let mut stream = world.connect().await;
        stream.write_all(&both).await.unwrap();
        let mut answers = Vec::new();
        stream.read_to_end(&mut answers).await.unwrap();
        let answers = String::from_utf8(answers).unwrap();
        assert_eq!(answers.matches("HTTP/1.1 ").count(), 1, "{answers}");
        assert!(
            answers.starts_with("HTTP/1.1 200 OK\r\n") && answers.contains("connection: close"),
            "{answers}"
        );
        assert!(requests.recv().await.is_some() && requests.try_recv().is_err());
    }
    assert_eq!(world.dialed().len(), 2);
}

#[tokio::test]
async fn cp06_answer_to_a_refused_request_is_lost_in_a_reset() {
    // A megabyte that the proxy has no reason to read. Closing on it resets the
    // connection, and a client that is still writing may never see why it was refused.
    // Only a client with the token is worth waiting for.
    let megabyte = " ".repeat(1 << 20);
    for (requests, status) in [(1, 413), (1, 400), (0, 503)] {
        let authority = Authority::new();
        let (address, mut seen) = llm(authority.server("api.anthropic.com"), OK).await;
        let limits = Limits {
            requests,
            ..Limits::PRODUCT
        };
        let world = World::with("", outside(&authority, address), limits).await;
        let headers = match status {
            413 => world.pi(33_554_433),
            400 => {
                let chunked = with(world.pi(0), "content-length", &[]);
                with(chunked, "transfer-encoding", &["chunked"])
            }
            // No place comes free.
            _ => world.pi(megabyte.len()),
        };
        let mut stream = world.connect().await;
        let request = render(TARGET, &headers, &megabyte);
        stream.write_all(&request).await.unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).await.unwrap();
        assert_eq!(Reply::parse(&answer).status, status);
        assert!(world.dialed().is_empty() && seen.try_recv().is_err());
    }
}

#[tokio::test]
async fn cp06_client_that_stays_after_its_answer_keeps_its_place() {
    let authority = Authority::new();
    let (address, _requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let limits = Limits {
        requests: 1,
        ..IMPATIENT
    };
    let world = World::with("", outside(&authority, address), limits).await;

    // Answered, and still here, sending.
    let mut staying = world.connect().await;
    let refused = with(world.pi(0), "content-length", &["none"]);
    staying
        .write_all(&render(TARGET, &refused, ""))
        .await
        .unwrap();
    let mut answer = Vec::new();
    staying.read_to_end(&mut answer).await.unwrap();
    assert_eq!(Reply::parse(&answer).status, 400);
    staying.write_all(b"still here").await.unwrap();

    // The one place comes free without it leaving.
    assert_eq!(world.exchange(&world.request(BODY)).await.status, 200);
    drop(staying);
}

#[tokio::test]
async fn cp06_client_without_the_token_keeps_a_place_after_its_answer() {
    let authority = Authority::new();
    let (address, _requests) = llm(authority.server("api.anthropic.com"), OK).await;
    // The one place would not come free before the test is stopped.
    let limits = Limits {
        pending: 1,
        head_time: Duration::from_secs(600),
        ..Limits::PRODUCT
    };
    let world = World::with("", outside(&authority, address), limits).await;
    let wrong = with(world.pi(0), "x-api-key", &["wrong"]);
    // It also announces a body that never comes.
    let waiting = with(world.pi(1000), "x-api-key", &["wrong"]);
    let without_token = "CONNECT allowed.example:443";
    for (request, status) in [
        (render(TARGET, &wrong, ""), 401),
        (render(TARGET, &waiting, ""), 401),
        (render(without_token, &[], ""), 407),
        (render("GET /", &[], ""), 403),
        (b"no request\r\n\r\n".to_vec(), 400),
    ] {
        // It has its answer, and stays without closing its side.
        let mut staying = world.connect().await;
        staying.write_all(&request).await.unwrap();
        assert_eq!(Reply::read(&mut staying).await.status, status);
        let pi = world.request(BODY);
        let served = timeout(Duration::from_secs(20), world.exchange(&pi)).await;
        assert_eq!(served.expect("the place is still taken").status, 200);
        drop(staying);
    }
}

#[tokio::test]
async fn cp06_clients_with_the_token_take_the_places_for_asking() {
    let authority = Authority::new();
    let (address, _requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let limits = Limits {
        pending: 1,
        requests: 1,
        ..Limits::PRODUCT
    };
    let world = World::with("", outside(&authority, address), limits).await;
    // A request that is being read has shown its token. It holds the one place for
    // requests, and leaves the one for asking.
    let mut reading = world.connect().await;
    let request = world.request(BODY);
    let (most, last) = request.split_at(request.len() - 1);
    reading.write_all(most).await.unwrap();
    let ask = render("CONNECT allowed.example:443", &[], "");
    let asked = timeout(Duration::from_secs(20), world.exchange(&ask)).await;
    assert_eq!(asked.expect("nobody else can ask").status, 407);
    reading.write_all(last).await.unwrap();
    assert_eq!(Reply::read(&mut reading).await.status, 200);
}
