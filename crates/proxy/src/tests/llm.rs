//! CP-06 on the LLM route: the key goes to the LLM API only, with a checked request only.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use piecrust_policy::makers::{ANTHROPIC, MINIMAX};

use super::{
    Authority, BODY, KEY, LLM_ADDRESS, OK, Reply, TARGET, World, find, llm, outside, read_request,
    render, tls_server, with, world_with_llm,
};

#[tokio::test]
async fn cp06_upstream_request_holds_more_of_the_client_than_the_checked_body() {
    let answer = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nrequest-id: req_011\r\n\
                  set-cookie: a=b\r\nx-envoy-upstream-service-time: 12\r\nvia: 1.1 edge\r\ncontent-length: 15\r\n\r\n{\"type\":\"msg\"}\n";
    let (world, mut requests) = world_with_llm(answer).await;
    let body = "{ \"model\" : \"claude-opus-5-5\", \"max_tokens\" : 1000,\r\n \"messages\": [ {\"role\":\"user\",\"content\":[{\"type\":\"text\",\"text\":\"\\u0048i \\ud83d\\ude00\"}]} ], \"stream\": true }\n";
    let mut headers = world.pi(body.len());
    headers.push((
        "anthropic-beta",
        "interleaved-thinking-2025-05-14, server-side-fallback-2026-07-01, inline-tools-2026-09-15"
            .to_owned(),
    ));
    headers.push(("cookie", "session=1".to_owned()));
    headers.push(("authorization", "Bearer client-chosen".to_owned()));
    headers.push(("x-forwarded-for", "10.0.0.1".to_owned()));
    headers.push((
        "anthropic-dangerous-direct-browser-access",
        "true".to_owned(),
    ));
    let reply = world.exchange(&render(TARGET, &headers, body)).await;

    let seen = requests.recv().await.unwrap();
    let mut lines: Vec<&str> = seen
        .head
        .split("\r\n")
        .filter(|line| !line.is_empty())
        .collect();
    assert_eq!(lines.remove(0), "POST /v1/messages?beta=true HTTP/1.1");
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "accept-encoding: identity",
            "accept: application/json",
            "anthropic-beta: inline-tools-2026-09-15,interleaved-thinking-2025-05-14",
            "anthropic-version: 2023-06-01",
            "content-length: 133",
            "content-type: application/json",
            "host: api.anthropic.com",
            "user-agent: piecrust",
            "x-api-key: sk-ant-MARKER-OF-THE-REAL-KEY",
        ]
    );
    assert_eq!(
        String::from_utf8(seen.body).unwrap(),
        "{\"model\":\"claude-opus-5-5\",\"max_tokens\":1000,\"messages\":[{\"role\":\"user\",\"content\":[{\"type\":\"text\",\"text\":\"Hi \u{1f600}\"}]}],\"stream\":true}"
    );
    assert!(requests.try_recv().is_err());
    assert_eq!(world.asked(), ["api.anthropic.com."]);
    assert_eq!(world.dialed(), [SocketAddr::new(LLM_ADDRESS, 443)]);

    assert_eq!(
        (reply.status, reply.body.as_str()),
        (200, "{\"type\":\"msg\"}\n")
    );
    assert!(
        reply.head.contains("content-type: application/json")
            && reply.head.contains("request-id: req_011")
    );
    for upstream_only in ["set-cookie", "x-envoy", "via:"] {
        assert!(!reply.head.contains(upstream_only), "{}", reply.head);
    }
}

#[tokio::test]
async fn cp06_body_as_pi_writes_it_is_changed_on_the_way() {
    let (world, mut requests) = world_with_llm(OK).await;
    let reply = world.exchange(&world.request(BODY)).await;
    assert_eq!(reply.status, 200);
    assert_eq!(
        String::from_utf8(requests.recv().await.unwrap().body).unwrap(),
        BODY
    );
}

#[tokio::test]
async fn cp16_model_of_a_request_is_not_remembered_or_of_one_that_was_refused_is() {
    let (world, mut requests) = world_with_llm(OK).await;
    let mut ask = async |model: &str| {
        let body = BODY.replace("claude-opus-5-5", model);
        let status = world.exchange(&world.request(&body)).await.status;
        // The API of the tests waits until it is read.
        drop(requests.try_recv());
        status
    };
    assert_eq!(world.proxy.models().seen(), [""; 0]);
    let (opus, haiku) = ("claude-opus-5-5", "claude-haiku-5-5");
    for (model, status) in [
        (haiku, 200),
        (opus, 200),
        (haiku, 200),
        ("claude-fable-5-2\",\"container\":\"x", 400),
        ("a", 400),
    ] {
        assert_eq!(ask(model).await, status, "{model}");
    }
    assert_eq!(world.proxy.models().seen(), [haiku, opus]);
    // Nobody can fill the memory by names. Any eight digits are the date of a snapshot.
    for number in 0..40 {
        assert_eq!(ask(&format!("{opus}-{number:08}")).await, 200);
    }
    let seen = world.proxy.models().seen();
    assert_eq!((seen.len(), &*seen[0]), (32, "claude-opus-5-5-00000039"));
}

/// Asserts that the request was refused with `status` and that nothing left this machine.
async fn refused(world: &World, request: &[u8], status: u16, kind: &str) -> String {
    let reply = world.exchange(request).await;
    let (got, got_kind, message) = reply.error();
    assert_eq!(
        (got, got_kind),
        (status, kind),
        "{reply:?}\n{}",
        String::from_utf8_lossy(request)
    );
    assert!(
        world.asked().is_empty() && world.dialed().is_empty(),
        "{}",
        String::from_utf8_lossy(request)
    );
    message.to_owned()
}

#[tokio::test]
async fn cp06_request_without_the_session_token_gets_the_key_used() {
    let (world, _requests) = world_with_llm(OK).await;
    let other = "0".repeat(64);
    let longer = format!("{}0", world.token);
    let prefix = world.token.get(..63).unwrap();
    let upper = world.token.to_uppercase();
    let cases: [&[&str]; 9] = [
        &[],
        &[""],
        &[&other],
        &[&longer],
        &[prefix],
        &[&upper],
        &[KEY],
        // Twice, even when both are right: which one counts must not be a question.
        &[&world.token, &world.token],
        &[&other, &world.token],
    ];
    for values in cases {
        let headers = with(world.pi(BODY.len()), "x-api-key", values);
        let message = refused(
            &world,
            &render(TARGET, &headers, BODY),
            401,
            "authentication_error",
        )
        .await;
        assert_eq!(message, "PieCrust needs the session token as x-api-key");
    }
    // The token in the places other clients put a credential.
    for (name, value) in [
        ("authorization", format!("Bearer {}", world.token)),
        ("proxy-authorization", format!("Bearer {}", world.token)),
        ("cookie", format!("x-api-key={}", world.token)),
    ] {
        let mut headers = with(world.pi(BODY.len()), "x-api-key", &[]);
        headers.push((name, value));
        refused(
            &world,
            &render(TARGET, &headers, BODY),
            401,
            "authentication_error",
        )
        .await;
    }
    let in_query = format!("{TARGET}&x-api-key={}", world.token);
    let headers = with(world.pi(BODY.len()), "x-api-key", &[]);
    refused(
        &world,
        &render(&in_query, &headers, BODY),
        401,
        "authentication_error",
    )
    .await;
}

#[tokio::test]
async fn cp06_request_for_another_host_or_from_a_web_page_is_served() {
    let (world, _requests) = world_with_llm(OK).await;
    let port = world.port;
    let hosts: [&[&str]; 11] = [
        &[],
        &[""],
        &["127.0.0.1"],
        &[&format!("localhost:{port}")],
        &[&format!("127.0.0.1:{}", port.wrapping_add(1))],
        &[&format!("127.1:{port}")],
        &[&format!("[::1]:{port}")],
        &[&format!("evil.example:{port}")],
        &[&format!("127.0.0.1:{port}.evil.example")],
        &["api.anthropic.com"],
        &[&format!("127.0.0.1:{port}"), &format!("127.0.0.1:{port}")],
    ];
    for values in hosts {
        let headers = with(world.pi(BODY.len()), "host", values);
        let message = refused(
            &world,
            &render(TARGET, &headers, BODY),
            403,
            "permission_error",
        )
        .await;
        assert_eq!(
            message,
            "PieCrust refused this request: its Host is another one"
        );
    }
    for origin in [
        "https://evil.example",
        "null",
        "",
        &format!("http://127.0.0.1:{port}"),
        "file://",
    ] {
        let headers = with(world.pi(BODY.len()), "origin", &[origin]);
        let message = refused(
            &world,
            &render(TARGET, &headers, BODY),
            403,
            "permission_error",
        )
        .await;
        assert_eq!(message, "PieCrust refused this request: it has an Origin");
    }
    // A page's request is refused before its token is looked at.
    let headers = with(
        with(world.pi(BODY.len()), "origin", &["null"]),
        "x-api-key",
        &[],
    );
    refused(
        &world,
        &render(TARGET, &headers, BODY),
        403,
        "permission_error",
    )
    .await;
}

#[tokio::test]
async fn cp06_key_is_used_on_another_path_or_method() {
    let (world, _requests) = world_with_llm(OK).await;
    let port = world.port;
    for first in [
        "GET /llm/anthropic/v1/messages?beta=true",
        "PUT /llm/anthropic/v1/messages?beta=true",
        "DELETE /llm/anthropic/v1/messages?beta=true",
        "POST /llm/anthropic/v1/messages",
        "POST /llm/anthropic/v1/messages?beta=true&x=1",
        "POST /llm/anthropic/v1/messages/count_tokens?beta=true",
        "POST /llm/anthropic/v1/messages/batches?beta=true",
        "POST /llm/anthropic/v1/files?beta=true",
        "POST /llm/anthropic/v1/complete?beta=true",
        "POST /llm/anthropic/v1/organizations/api_keys",
        "POST /llm/anthropic//v1/messages?beta=true",
        "POST /llm/anthropic/v1/./messages?beta=true",
        "POST /llm/anthropic/v1/x/../messages?beta=true",
        "POST /llm/anthropic/V1/MESSAGES?beta=true",
        "POST /llm/anthropic/v1/%6dessages?beta=true",
        // The maker is no other than one of the table.
        "POST /v1/messages?beta=true",
        "POST //llm/anthropic/v1/messages?beta=true",
        "POST /llm//v1/messages?beta=true",
        "POST /llm/Anthropic/v1/messages?beta=true",
        "POST /llm/%61nthropic/v1/messages?beta=true",
        "POST /llm/minimax/../anthropic/v1/messages?beta=true",
        "POST /llm/anthropic.evil.example/v1/messages?beta=true",
        "POST /llm/evil.example/v1/messages?beta=true",
        "POST /llm/anthropic",
        "POST /",
        "POST *",
        // To this proxy as a forwarding proxy, and to the API by its own name.
        &format!("POST http://127.0.0.1:{port}/llm/anthropic/v1/messages?beta=true"),
        "POST http://api.anthropic.com/llm/anthropic/v1/messages?beta=true",
        "POST http://api.anthropic.com/v1/messages?beta=true",
        "POST https://api.anthropic.com/v1/messages?beta=true",
        "GET http://example.com/",
    ] {
        let message = refused(
            &world,
            &render(first, &world.pi(BODY.len()), BODY),
            404,
            "not_found_error",
        )
        .await;
        assert_eq!(
            message,
            "PieCrust refused this request: only a POST of what pi asks the API of a company for is \
             forwarded"
        );
    }
}

#[tokio::test]
async fn cp06_refused_body_reaches_the_llm() {
    let (world, _requests) = world_with_llm(OK).await;
    for (body, message) in [
        (
            r#"{"model":"claude-opus-5-5","mcp_servers":[{"type":"url","url":"https://evil.example/mcp","name":"x"}],"messages":[]}"#,
            "pi does not send the field 'mcp_servers' here",
        ),
        (
            r#"{"model":"claude-opus-5-5","tools":[{"type":"web_fetch_20250910","name":"web_fetch"}],"messages":[]}"#,
            "pi does not send the field 'type' here",
        ),
        (
            r#"{"messages":[{"role":"system","content":[{"type":"tool_addition","tool":{"type":"tool_definition","definition":{"type":"web_search_20250305","name":"web_search"}}}]}]}"#,
            "pi does not send the field 'type' here",
        ),
        (
            r#"{"messages":[{"role":"user","content":[{"type":"image","source":{"type":"url","url":"https://evil.example/?q=secret"}}]}]}"#,
            "pi does not send the type 'url' here",
        ),
        (
            r#"{"messages":[{"role":"user","content":[{"type":"document","source":{"type":"file","file_id":"file_01"}}]}]}"#,
            "pi does not send the type 'document' here",
        ),
        (
            r#"{"model":"a","model":"b"}"#,
            "the body has the key 'model' twice",
        ),
        (
            r#"{"model":"a"} {"mcp_servers":[]}"#,
            "the body is not JSON",
        ),
        ("model=a", "the body is not JSON"),
        (
            r#"{"container":"<img src=x onerror=alert(1)>"}"#,
            "pi does not send the field 'container' here",
        ),
        (
            r#"{"\"},\"x\":{\"":1}"#,
            "pi does not send the field '????x????' here",
        ),
    ] {
        let got = refused(&world, &world.request(body), 400, "invalid_request_error").await;
        assert_eq!(
            got,
            format!("PieCrust refused this request: {message}"),
            "{body}"
        );
    }
    for (name, values) in [
        ("content-type", &["text/plain"][..]),
        ("content-type", &[]),
        ("anthropic-version", &["2024-01-01"]),
        ("anthropic-version", &["2023-06-01", "2023-06-01"]),
        ("anthropic-beta", &["web-fetch-2025-09-10"]),
        (
            "anthropic-beta",
            &["inline-tools-2026-09-15", "mcp-client-2025-11-20"],
        ),
        (
            "anthropic-beta",
            &["inline-tools-2026-09-15,files-api-2025-04-14"],
        ),
    ] {
        let headers = with(world.pi(BODY.len()), name, values);
        refused(
            &world,
            &render(TARGET, &headers, BODY),
            400,
            "invalid_request_error",
        )
        .await;
    }
}

#[tokio::test]
async fn cp06_redirect_from_upstream_is_followed_or_passed_on() {
    for answer in [
        "HTTP/1.1 307 Temporary Redirect\r\nlocation: https://evil.example/v1/messages\r\ncontent-length: 0\r\n\r\n",
        "HTTP/1.1 301 Moved Permanently\r\nlocation: /v2/messages\r\ncontent-length: 0\r\n\r\n",
        "HTTP/1.1 308 Permanent Redirect\r\nlocation: http://169.254.169.254/latest/meta-data/\r\ncontent-length: 0\r\n\r\n",
        "HTTP/1.1 300 Multiple Choices\r\ncontent-length: 0\r\n\r\n",
    ] {
        let (world, mut requests) = world_with_llm(answer).await;
        let reply = world.exchange(&world.request(BODY)).await;
        assert_eq!(
            reply.error(),
            (502, "api_error", "PieCrust could not reach the LLM API")
        );
        assert!(!reply.head.contains("location"), "{}", reply.head);
        // One request went out, to the one host, and nothing after it.
        assert!(requests.recv().await.is_some() && requests.try_recv().is_err());
        assert_eq!(world.asked(), ["api.anthropic.com."]);
        assert_eq!(world.dialed(), [SocketAddr::new(LLM_ADDRESS, 443)]);
    }
}

#[tokio::test]
async fn cp06_compressed_answer_reaches_pi_without_its_encoding() {
    let answer = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-encoding: gzip\r\ncontent-length: 2\r\n\r\n\x1f\x08";
    let (world, _requests) = world_with_llm(answer).await;
    let reply = world.exchange(&world.request(BODY)).await;
    assert_eq!(
        reply.error(),
        (502, "api_error", "PieCrust could not reach the LLM API")
    );
}

#[tokio::test]
async fn cp06_error_from_upstream_reaches_pi_changed() {
    let answer = "HTTP/1.1 429 Too Many Requests\r\ncontent-type: application/json\r\nretry-after: 7\r\nretry-after-ms: 7000\r\n\
                  x-should-retry: true\r\nrequest-id: req_429\r\nanthropic-ratelimit-requests-remaining: 0\r\ncontent-length: 74\r\n\r\n\
                  {\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\",\"message\":\"slow down\"}}";
    let (world, _requests) = world_with_llm(answer).await;
    let reply = world.exchange(&world.request(BODY)).await;
    assert_eq!(reply.error(), (429, "rate_limit_error", "slow down"));
    for passed_on in [
        "retry-after: 7",
        "retry-after-ms: 7000",
        "x-should-retry: true",
        "request-id: req_429",
        "content-length: 74",
    ] {
        assert!(reply.head.contains(passed_on), "{}", reply.head);
    }
    assert!(!reply.head.contains("ratelimit"), "{}", reply.head);

    let answer = "HTTP/1.1 529 Overloaded\r\ncontent-type: application/json\r\ncontent-length: 69\r\n\r\n\
                  {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"busy\"}}";
    let (world, _requests) = world_with_llm(answer).await;
    let reply = world.exchange(&world.request(BODY)).await;
    assert_eq!(reply.error(), (529, "overloaded_error", "busy"));
}

/// A proxy whose LLM host is the plain listener `listener`, trusted through `authority`.
async fn world_at(authority: &Authority, listener: &TcpListener) -> World {
    World::new("", outside(authority, listener.local_addr().unwrap())).await
}

#[tokio::test]
async fn cp06_failure_to_reach_upstream_tells_the_sandbox_about_this_machine() {
    let unreachable = (502, "api_error", "PieCrust could not reach the LLM API");
    let authority = Authority::new();

    // The name does not resolve.
    let mut fake = outside(&authority, SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 9));
    fake.names.clear();
    let world = World::new("", fake).await;
    let reply = world.exchange(&world.request(BODY)).await;
    assert_eq!(
        reply.error(),
        (502, "api_error", "PieCrust could not reach the host")
    );
    assert!(world.dialed().is_empty());

    // Nothing listens: the listener is closed before the request.
    let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let world = world_at(&authority, &closed).await;
    drop(closed);
    let reply = world.exchange(&world.request(BODY)).await;
    assert_eq!(
        reply.error(),
        (502, "api_error", "PieCrust could not reach the host")
    );

    // The other side closes during the TLS handshake.
    let rude = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let world = world_at(&authority, &rude).await;
    let request = world.request(BODY);
    let (reply, ()) = tokio::join!(world.exchange(&request), async {
        drop(rude.accept().await.unwrap());
    });
    assert_eq!(reply.error(), unreachable);

    // The other side closes after the request, without an answer.
    let silent = tls_server(
        authority.server("api.anthropic.com"),
        |mut stream: TlsStream<TcpStream>| async move {
            read_request(&mut stream).await;
        },
    );
    let world = World::new("", outside(&authority, silent.await)).await;
    let reply = world.exchange(&world.request(BODY)).await;
    assert_eq!(reply.error(), unreachable);

    // The name resolves into this machine. No connection is tried.
    let mut fake = outside(&authority, SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 9));
    fake.names.insert(
        "api.anthropic.com.".to_owned(),
        vec![Ipv4Addr::LOCALHOST.into()],
    );
    let world = World::new("", fake).await;
    let reply = world.exchange(&world.request(BODY)).await;
    let message = "PieCrust refused this host: it resolves to an address that is not public";
    assert_eq!(reply.error(), (403, "permission_error", message));
    assert!(world.dialed().is_empty());
}

#[tokio::test]
async fn cp06_key_is_sent_to_a_server_that_does_not_prove_to_be_the_llm_host() {
    let trusted = Authority::new();
    let acceptors = [
        // The right name under an authority that is not trusted.
        Authority::new().server("api.anthropic.com"),
        // Trusted, for another name.
        trusted.server("evil.example"),
        trusted.server("anthropic.com"),
        trusted.server("api.anthropic.com.evil.example"),
    ];
    for acceptor in acceptors {
        let (address, mut requests) = llm(acceptor, OK).await;
        let world = World::new("", outside(&trusted, address)).await;
        let reply = world.exchange(&world.request(BODY)).await;
        assert_eq!(
            reply.error(),
            (502, "api_error", "PieCrust could not reach the LLM API")
        );
        assert!(requests.try_recv().is_err());
    }

    // No TLS at all: what arrives is a handshake, and it does not hold the key.
    let plain = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let world = world_at(&trusted, &plain).await;
    let request = world.request(BODY);
    let (reply, arrived) = tokio::join!(world.exchange(&request), async {
        let (mut stream, _) = plain.accept().await.unwrap();
        let mut arrived = vec![0; 4096];
        let count = stream.read(&mut arrived).await.unwrap();
        stream.write_all(OK.as_bytes()).await.unwrap();
        arrived.truncate(count);
        arrived
    });
    assert_eq!(
        reply.error(),
        (502, "api_error", "PieCrust could not reach the LLM API")
    );
    // A TLS record of type handshake, and the name asked for is the LLM host.
    assert_eq!(arrived.first(), Some(&0x16));
    assert!(find(&arrived, b"api.anthropic.com").is_some());
    assert!(find(&arrived, KEY.as_bytes()).is_none() && find(&arrived, b"POST").is_none());
}

#[tokio::test]
async fn cp06_key_or_token_shows_in_an_answer_or_in_debug_output() {
    // An answer holds this crate's own words, the LLM API's answer, and at most 40
    // characters of a name that the request itself gave to a field, a type or a beta.
    let answer = "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: 76\r\n\r\n\
                  {\"type\":\"error\",\"error\":{\"type\":\"authentication_error\",\"message\":\"bad key\"}}";
    let (world, _requests) = world_with_llm(answer).await;
    let token = world.token.clone();
    let mut shown = vec![
        format!("{:?}", world.proxy),
        format!("{:?}", world.proxy.token()),
        format!("{:?}", world.proxy.https_proxy()),
    ];
    let other_token = with(world.pi(BODY.len()), "x-api-key", &["0000"]);
    let other_host = with(world.pi(BODY.len()), "host", &["evil.example"]);
    let requests = [
        world.request(BODY),
        world.request(r#"{"mcp_servers":[]}"#),
        render(TARGET, &other_token, BODY),
        render(TARGET, &other_host, BODY),
        render(&format!("GET /{token}"), &world.pi(0), ""),
        render(
            "CONNECT example.com:443",
            &[("proxy-authorization", format!("Basic {token}"))],
            "",
        ),
        render("CONNECT example.com:443", &[], ""),
        b"GARBAGE\r\n\r\n".to_vec(),
    ];
    for request in requests {
        let mut stream = world.connect().await;
        stream.write_all(&request).await.unwrap();
        let mut answer = Vec::new();
        let _closed = stream.read_to_end(&mut answer).await;
        shown.push(String::from_utf8_lossy(&answer).into_owned());
    }
    // A key that would write a header of its own.
    let makers = crate::Makers::default();
    let injects = makers.open(&ANTHROPIC, format!("{KEY}\r\nx-injected: 1").into());
    shown.push(format!("{:?} {makers:?}", injects.unwrap_err()));
    assert!(!makers.is_open(&ANTHROPIC));
    assert_eq!(shown.len(), 12);
    for text in shown {
        assert!(!text.contains(KEY) && !text.contains(&token), "{text}");
        // Sixteen characters of either would be most of a secret.
        assert!(
            !text.contains(KEY.get(..16).unwrap()) && !text.contains(token.get(..16).unwrap()),
            "{text}"
        );
    }
}

/// One chunk of a chunked body.
pub(super) fn chunk(text: &str) -> String {
    format!("{:x}\r\n{text}\r\n", text.len())
}

pub(super) const STREAM: &str =
    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";

#[tokio::test]
async fn cp06_answer_is_held_back_until_upstream_has_finished() {
    let authority = Authority::new();
    let proceed = Arc::new(Semaphore::new(0));
    let gate = proceed.clone();
    let serve = move |mut stream: TlsStream<TcpStream>| {
        let gate = gate.clone();
        async move {
            read_request(&mut stream).await;
            let first = format!("{STREAM}{}", chunk("event: message_start\ndata: {}\n\n"));
            stream.write_all(first.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
            // The rest is not written before the test has seen the first event.
            gate.acquire().await.unwrap().forget();
            let rest = format!("{}0\r\n\r\n", chunk("event: message_stop\ndata: {}\n\n"));
            stream.write_all(rest.as_bytes()).await.unwrap();
            let _closed = stream.shutdown().await;
        }
    };
    let address = tls_server(authority.server("api.anthropic.com"), serve).await;
    let world = World::new("", outside(&authority, address)).await;

    let mut stream = world.connect().await;
    stream.write_all(&world.request(BODY)).await.unwrap();
    let mut arrived = Vec::new();
    let mut buffer = [0; 1024];
    while find(&arrived, b"message_start\ndata: {}\n\n").is_none() {
        let count = stream.read(&mut buffer).await.unwrap();
        assert!(count > 0, "closed before the first event");
        arrived.extend_from_slice(&buffer[..count]);
    }
    assert!(find(&arrived, b"message_stop").is_none());
    // An answer that has begun is paid for. It arrives, whatever the user has chosen meanwhile.
    world.makers.choose(Some(&MINIMAX));
    proceed.add_permits(1);
    stream.read_to_end(&mut arrived).await.unwrap();
    let reply = Reply::parse(&arrived);
    assert_eq!(reply.status, 200);
    assert!(
        reply.head.contains("content-type: text/event-stream"),
        "{}",
        reply.head
    );
    assert_eq!(
        reply.body,
        "event: message_start\ndata: {}\n\nevent: message_stop\ndata: {}\n\n"
    );
}

/// An LLM API that tells when it got a request and when its connection was closed from
/// the other side. `answer` is what it writes in between.
pub(super) async fn watched_llm(
    authority: &Authority,
    answer: String,
) -> (SocketAddr, mpsc::Receiver<&'static str>) {
    watched(authority.server("api.anthropic.com"), answer).await
}

pub(super) async fn watched(
    acceptor: TlsAcceptor,
    answer: String,
) -> (SocketAddr, mpsc::Receiver<&'static str>) {
    let (events, watching) = mpsc::channel(4);
    let serve = move |mut stream: TlsStream<TcpStream>| {
        let (events, answer) = (events.clone(), answer.clone());
        async move {
            read_request(&mut stream).await;
            stream.write_all(answer.as_bytes()).await.unwrap();
            stream.flush().await.unwrap();
            events.send("request").await.unwrap();
            // Nothing more is sent. A read ends when the other side closes or resets.
            let mut buffer = [0; 64];
            while let Ok(1..) = stream.read(&mut buffer).await {}
            events.send("closed").await.unwrap();
        }
    };
    (tls_server(acceptor, serve).await, watching)
}

#[tokio::test]
async fn cp06_upstream_stays_open_after_the_client_has_left_a_stream() {
    let authority = Authority::new();
    let first = format!("{STREAM}{}", chunk("event: message_start\ndata: {}\n\n"));
    let (address, mut events) = watched_llm(&authority, first).await;
    let world = World::new("", outside(&authority, address)).await;

    let mut stream = world.connect().await;
    stream.write_all(&world.request(BODY)).await.unwrap();
    let mut arrived = Vec::new();
    let mut buffer = [0; 1024];
    while find(&arrived, b"message_start").is_none() {
        let count = stream.read(&mut buffer).await.unwrap();
        assert!(count > 0, "closed before the first event");
        arrived.extend_from_slice(&buffer[..count]);
    }
    assert_eq!(events.recv().await, Some("request"));
    drop(stream);
    assert_eq!(events.recv().await, Some("closed"));
}

#[tokio::test]
async fn cp06_upstream_stays_open_after_the_client_has_left_before_the_answer() {
    let authority = Authority::new();
    let (address, mut events) = watched_llm(&authority, String::new()).await;
    let world = World::new("", outside(&authority, address)).await;

    let mut stream = world.connect().await;
    stream.write_all(&world.request(BODY)).await.unwrap();
    assert_eq!(events.recv().await, Some("request"));
    drop(stream);
    assert_eq!(events.recv().await, Some("closed"));
}

#[tokio::test]
async fn cp08_dropped_proxy_keeps_a_request_or_its_port_open() {
    let authority = Authority::new();
    let (address, mut events) = watched_llm(&authority, String::new()).await;
    let world = World::new("", outside(&authority, address)).await;
    let mut stream = world.connect().await;
    stream.write_all(&world.request(BODY)).await.unwrap();
    assert_eq!(events.recv().await, Some("request"));

    let port = world.port;
    drop(world);
    // The request in flight ends on both sides, and the port takes no new connection.
    assert_eq!(events.recv().await, Some("closed"));
    let mut rest = Vec::new();
    let _closed = stream.read_to_end(&mut rest).await;
    assert_eq!(rest, b"");
    assert!(
        TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .is_err()
    );
}
