//! CP-30 where the requests leave: each key goes to its own maker, and the conversation to none
//! that the user has not chosen.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use piecrust_policy::cost::NotSent;
use piecrust_policy::makers::{
    ALIBABA, ANTHROPIC, DEEPSEEK, GOOGLE, META, MINIMAX, MISTRAL, MOONSHOT, Maker, OPENAI,
    OPENROUTER, STEPFUN, SUBQUADRATIC, UPSTAGE, Way, XAI, XIAOMI, ZAI, named, own,
};
use secrecy::SecretString;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::{self, Instant};
use tokio_rustls::server::TlsStream;

use super::llm::{STREAM, chunk, watched};
use super::{
    Authority, BODY, KEY, OK, Reply, Seen, TARGET, World, find, llm, outside, plain_llm,
    read_request, render, tls_server,
};
use crate::{Account, News};

const OTHER_KEY: &str = "sk-api-MARKER-OF-THE-OTHER-KEY";
const OTHER_TARGET: &str = "POST /llm/minimax/v1/messages?beta=true";
/// Of the other maker, public like the one of the first.
const OTHER_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(47, 252, 72, 194));

fn other_body() -> String {
    BODY.replace("claude-opus-5-5", "MiniMax-M4")
}

/// Each maker is a server of its own. Nobody has chosen a model of the second one yet.
async fn two() -> (World, mpsc::Receiver<Seen>, mpsc::Receiver<Seen>) {
    two_with(OK).await
}

/// The second one answers this.
async fn two_with(answer: &'static str) -> (World, mpsc::Receiver<Seen>, mpsc::Receiver<Seen>) {
    let authority = Authority::new();
    let (first, requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let (second, other_requests) = llm(authority.server("api.minimax.io"), answer).await;
    let mut fake = outside(&authority, first);
    fake.names
        .insert("api.minimax.io.".to_owned(), vec![OTHER_ADDRESS]);
    let address = SocketAddr::new(OTHER_ADDRESS, 443);
    fake.routes.insert(address, second);
    (World::new("", fake).await, requests, other_requests)
}

impl World {
    async fn status(&self, target: &str, body: &str) -> u16 {
        let request = render(target, &self.pi(body.len()), body);
        self.exchange(&request).await.status
    }

    /// The user chooses a model of the second one.
    fn choose_other(&self) {
        self.makers.open(&MINIMAX, OTHER_KEY.into()).unwrap();
        self.makers.choose(Some(&MINIMAX));
    }

    /// The headers of pi's client for an API of the Chat kind.
    fn chat(&self, length: usize) -> Vec<(&'static str, String)> {
        let mut headers = self.pi(length);
        headers.retain(|(name, _)| !["x-api-key", "anthropic-version"].contains(name));
        headers.push(("authorization", format!("Bearer {}", self.token)));
        headers
    }

    async fn chat_status(&self, target: &str, body: &str) -> u16 {
        let request = render(target, &self.chat(body.len()), body);
        self.exchange(&request).await.status
    }

    /// The headers of Google's client.
    fn google(&self, length: usize) -> Vec<(&'static str, String)> {
        let mut headers = self.pi(length);
        headers.retain(|(name, _)| !["x-api-key", "anthropic-version"].contains(name));
        headers.push(("x-goog-api-key", self.token.clone()));
        headers
    }
}

#[tokio::test]
async fn cp30_key_goes_to_the_host_of_another_maker() {
    let (world, mut requests, mut other_requests) = two().await;
    world.choose_other();
    assert_eq!(world.status(OTHER_TARGET, &other_body()).await, 200);
    let seen = other_requests.try_recv().unwrap();
    let mut lines: Vec<&str> = seen.head.split("\r\n").collect();
    lines.retain(|line| !line.is_empty());
    assert_eq!(
        lines.remove(0),
        "POST /anthropic/v1/messages?beta=true HTTP/1.1"
    );
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "accept-encoding: identity",
            "accept: application/json",
            "anthropic-version: 2023-06-01",
            "authorization: Bearer sk-api-MARKER-OF-THE-OTHER-KEY",
            &format!("content-length: {}", other_body().len()),
            "content-type: application/json",
            "host: api.minimax.io",
            "user-agent: piecrust",
        ]
    );
    assert_eq!(seen.body, other_body().as_bytes());
    assert!(requests.try_recv().is_err());
    assert_eq!(world.asked(), ["api.minimax.io."]);

    // A model of one is not asked for at the other, whose key it would take there.
    assert_eq!(world.status(OTHER_TARGET, BODY).await, 400);
    assert!(other_requests.try_recv().is_err());

    // The first one still gets its own, and nothing of the other.
    world.makers.choose(Some(&ANTHROPIC));
    assert_eq!(world.status(TARGET, BODY).await, 200);
    let seen = requests.try_recv().unwrap();
    assert!(seen.head.contains(&format!("x-api-key: {KEY}\r\n")));
    assert!(!seen.head.contains("MARKER-OF-THE-OTHER") && !seen.head.contains("authorization"));
    assert!(other_requests.try_recv().is_err());
    assert_eq!(world.status(TARGET, &other_body()).await, 400);
    assert!(requests.try_recv().is_err() && other_requests.try_recv().is_err());
}

#[tokio::test]
async fn cp30_code_inside_reaches_a_maker_that_the_user_did_not_choose() {
    let (mut world, mut requests, mut other_requests) = two().await;
    let body = other_body();
    for _ in 0..3 {
        let request = render(OTHER_TARGET, &world.pi(body.len()), &body);
        let reply = world.exchange(&request).await;
        let (status, kind, message) = reply.error();
        assert_eq!((status, kind), (403, "permission_error"));
        assert!(message.contains("no model of MiniMax"), "{message}");
    }
    assert!(world.asked().is_empty() && world.dialed().is_empty());
    assert!(requests.try_recv().is_err() && other_requests.try_recv().is_err());
    // The user hears of it once.
    let closed = |maker, left| News::Closed { maker, left };
    assert_eq!(world.news(), [closed("MiniMax", false)]);
    // The first one is open all the time.
    assert_eq!(world.status(TARGET, BODY).await, 200);

    // The user chooses a model of it.
    assert!(!world.makers.is_open(&MINIMAX) && world.makers.is_open(&ANTHROPIC));
    world.choose_other();
    assert!(world.makers.is_open(&MINIMAX));
    assert_eq!(world.status(OTHER_TARGET, &body).await, 200);
    assert!(other_requests.try_recv().is_ok());

    // From then on nothing goes to the first one, and to nobody while the choice is not decided.
    assert!(requests.try_recv().is_ok());
    assert_eq!(world.status(TARGET, BODY).await, 403);
    world.makers.choose(None);
    assert_eq!(world.status(TARGET, BODY).await, 403);
    assert_eq!(world.status(OTHER_TARGET, &body).await, 403);
    assert!(requests.try_recv().is_err() && other_requests.try_recv().is_err());
    let mut news = world.news();
    news.retain(|news| matches!(news, News::Closed { .. }));
    assert_eq!(news, [closed("Anthropic", true), closed("MiniMax", true)]);
}

/// Its body and its connection take a while, and it had passed when it came.
#[tokio::test]
async fn cp30_request_that_is_on_its_way_goes_to_the_maker_before_the_choice() {
    let authority = Authority::new();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let mut world = World::new("", outside(&authority, address)).await;
    let mut stream = world.connect().await;
    stream.write_all(&world.request(BODY)).await.unwrap();
    let (connected, _) = listener.accept().await.unwrap();
    // The handshake waits for this side.
    world.choose_other();
    let server = authority.server("api.anthropic.com");
    let mut connected = server.accept(connected).await.unwrap();
    let mut arrived = Vec::new();
    let _closed = connected.read_to_end(&mut arrived).await;
    assert_eq!(String::from_utf8_lossy(&arrived), "");
    let reply = Reply::read(&mut stream).await;
    assert_eq!(reply.status, 403, "{reply:?}");
    let (maker, left) = ("Anthropic", true);
    assert_eq!(world.news(), [News::Closed { maker, left }]);
    // Nobody pays for it.
    let account = world.settled().await;
    assert_eq!((account.spent, account.guessed), (0, 0));
}

/// A key that cannot be sent opens nothing, or each request would fail without a reason.
#[tokio::test]
async fn cp30_key_that_is_none_opens_a_maker() {
    let (world, _requests, _other_requests) = two().await;
    for key in ["sk\r\nx: 1", "sk\n", "\u{1}"] {
        assert!(world.makers.open(&MINIMAX, key.into()).is_err());
        assert!(!world.makers.is_open(&MINIMAX));
    }
}

/// 1,000 tokens that it read and 500 that it wrote.
const COUNTS: &str = r#""input_tokens":1000,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":500"#;

/// What is not in the form of this maker costs all that was held, and the user hears of it.
#[tokio::test]
async fn cp30_answer_in_another_form_costs_less_than_was_held() {
    let answered = async |last: &str| {
        let events = [
            r#"{"type":"message_start","message":{"model":"MiniMax-M4","usage":{"input_tokens":0,"output_tokens":0}}}"#.to_owned(),
            format!(r#"{{"type":"message_delta","delta":{{"stop_reason":"end_turn"}},"usage":{{{last}}}}}"#),
        ];
        let events = events.map(|event| chunk(&format!("data: {event}\n\n")));
        let answer = format!("{STREAM}{}0\r\n\r\n", events.concat()).leak();
        let (mut world, _requests, _other_requests) = two_with(answer).await;
        world.choose_other();
        world.limit(10_000_000);
        assert_eq!(world.status(OTHER_TARGET, &other_body()).await, 200);
        let account: Account = world.settled().await;
        let mut news = world.news();
        assert_eq!(news.remove(0), News::Asked("MiniMax-M4".to_owned()));
        (account.spent, account.guessed, news)
    };
    assert_eq!(answered(COUNTS).await, (800 + 1_550, 0, vec![]));
    // One token for each byte of the request, those that the API adds, and the longest answer.
    let input = other_body().len() as u64 - 1 + 1_000;
    let output = 1_024;
    let most = (input * 800 + output * 3_100).div_ceil(1_000);
    for last in [
        r#""output_tokens":500"#,
        "",
        &COUNTS.replace("1000", "\"1000\""),
    ] {
        let unsaid = News::Unsaid("MiniMax-M4".to_owned());
        assert_eq!(answered(last).await, (most, 1, vec![unsaid]), "{last}");
    }
}

/// It says at the end what it has read, and the end never came.
#[tokio::test]
async fn cp26_beginning_of_an_answer_is_believed_that_says_nothing_yet() {
    let begun = r#"{"type":"message_start","message":{"model":"MiniMax-M4","usage":{"input_tokens":10,"output_tokens":0,"cache_creation_input_tokens":0,"cache_read_input_tokens":0}}}"#;
    let answer = format!("{STREAM}{}", chunk(&format!("data: {begun}\n\n"))).leak();
    let (world, _requests, _other_requests) = two_with(answer).await;
    world.choose_other();
    let body = other_body().replace("hi", &"a".repeat(100_000));
    let mut stream = world.connect().await;
    let request = render(OTHER_TARGET, &world.pi(body.len()), &body);
    stream.write_all(&request).await.unwrap();
    let mut arrived = Vec::new();
    let _breaks_off = stream.read_to_end(&mut arrived).await;
    assert!(String::from_utf8_lossy(&arrived).contains("message_start"));
    let account: Account = world.settled().await;
    // 80 cents for a million of the bytes that were sent, and not 10 tokens. No answer of this length
    // costs that much.
    assert!(
        account.spent > 80_000 && account.guessed == 1,
        "{account:?}"
    );
}

#[tokio::test]
async fn cp30_image_of_a_size_that_nobody_knows_leaves_under_a_limit() {
    let (mut world, _requests, mut other_requests) = two().await;
    world.choose_other();
    let image =
        r#"{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AA=="}}"#;
    let body = format!(
        r#"{{"model":"MiniMax-M4","max_tokens":1,"messages":[{{"role":"user","content":[{image}]}}],"stream":true}}"#
    );
    world.limit(100_000_000);
    assert_eq!(world.status(OTHER_TARGET, &body).await, 403);
    assert!(other_requests.try_recv().is_err());
    let model = "MiniMax-M4".to_owned();
    let why = NotSent::Image;
    assert_eq!(world.news(), [News::NotSent { model, why }]);
    world.spending.change(|ledger| ledger.set_limit(None));
    assert_eq!(world.status(OTHER_TARGET, &body).await, 200);
    assert!(other_requests.try_recv().is_ok());
}

/// Every maker with an API of the Chat or Mistral kind: its own host, path, header, maximum field,
/// `stream_options`, and what it cost.
#[tokio::test]
async fn cp30_chat_request_leaves_as_one_for_claude() {
    let makers = [
        &DEEPSEEK,
        &MOONSHOT,
        &ZAI,
        &ALIBABA,
        &MISTRAL,
        &XIAOMI,
        &STEPFUN,
        &UPSTAGE,
        &SUBQUADRATIC,
    ];
    for (index, maker) in makers.into_iter().enumerate() {
        let model = &maker.models[0];
        let authority = Authority::new();
        let (first, mut requests) = llm(authority.server("api.anthropic.com"), OK).await;
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n\
            data: {{\"model\":\"{}\",\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"stop\"}}],\
            \"usage\":{{\"prompt_tokens\":1000000,\"prompt_cache_hit_tokens\":500000,\
            \"completion_tokens\":100000,\"total_tokens\":1100000}}}}\n\ndata: [DONE]\n\n",
            model.id
        )
        .leak();
        let (second, mut other_requests) = llm(authority.server(maker.host), answer).await;
        let mut fake = outside(&authority, first);
        let ip = IpAddr::V4(Ipv4Addr::new(47, 252, 72, 194 + index as u8));
        fake.names.insert(format!("{}.", maker.host), vec![ip]);
        let address = SocketAddr::new(ip, 443);
        fake.routes.insert(address, second);
        let world = World::new("", fake).await;
        world.makers.open(maker, OTHER_KEY.into()).unwrap();
        world.makers.choose(Some(maker));

        let field = maker.way.maximum();
        let other_field = match field {
            "max_tokens" => "max_completion_tokens",
            _ => "max_tokens",
        };
        let body = format!(
            r#"{{"model":"{}","messages":[{{"role":"user","content":"hi"}}],"stream":true,"store":false,"{field}":10"#,
            model.id
        );
        let target = format!("POST /llm/{}{}", maker.id, maker.way.target());
        assert_eq!(
            world.chat_status(&target, &format!("{body}}}")).await,
            200,
            "{}",
            maker.id
        );
        let seen = other_requests.try_recv().unwrap();
        let sent = match maker.way {
            Way::Chat { .. } => format!(r#"{body},"stream_options":{{"include_usage":true}}}}"#),
            Way::Mistral { .. } => format!("{body}}}"),
            Way::Messages { .. } | Way::Responses | Way::Google => unreachable!(),
        };
        let mut lines: Vec<&str> = seen.head.split("\r\n").collect();
        lines.retain(|line| !line.is_empty());
        assert_eq!(
            lines.remove(0),
            format!("POST {} HTTP/1.1", maker.target),
            "{}",
            maker.id
        );
        lines.sort_unstable();
        assert_eq!(
            lines,
            [
                "accept-encoding: identity",
                "accept: application/json",
                "authorization: Bearer sk-api-MARKER-OF-THE-OTHER-KEY",
                &format!("content-length: {}", sent.len()),
                "content-type: application/json",
                &format!("host: {}", maker.host),
                "user-agent: piecrust",
            ],
            "{}",
            maker.id
        );
        assert_eq!(seen.body, sent.as_bytes(), "{}", maker.id);
        assert!(requests.try_recv().is_err(), "{}", maker.id);
        // 500k uncached input, 500k cache read, 100k output.
        let spent = (500_000 * model.price.unwrap().write
            + 500_000 * model.price.unwrap().read
            + 100_000 * model.price.unwrap().output)
            / 1_000;
        let account = world.settled().await;
        assert_eq!((account.spent, account.guessed), (spent, 0), "{}", maker.id);

        // Without the maker's own maximum field (or with only the other one) nothing is sent.
        let without = body.replace(&format!(r#","{field}":10"#), "}");
        assert_eq!(
            world.chat_status(&target, &without).await,
            400,
            "{}",
            maker.id
        );
        let swapped = body.replace(field, other_field) + "}";
        assert_eq!(
            world.chat_status(&target, &swapped).await,
            400,
            "{}",
            maker.id
        );
        let wrong = format!("POST /llm/{}/v1/messages?beta=true", maker.id);
        // No maker is named there, so the token is asked for as Claude's client sends it.
        assert_eq!(
            world.status(&wrong, &format!("{body}}}")).await,
            404,
            "{}",
            maker.id
        );
        assert!(
            requests.try_recv().is_err() && other_requests.try_recv().is_err(),
            "{}",
            maker.id
        );
    }
}

#[tokio::test]
async fn cp30_google_request_leaves_as_one_for_claude() {
    let authority = Authority::new();
    let (first, mut requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let answer = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n\
        data: {\"candidates\":[{\"finishReason\":\"STOP\"}],\"usageMetadata\":\
        {\"promptTokenCount\":1000000,\"cachedContentTokenCount\":500000,\
        \"candidatesTokenCount\":90000,\"thoughtsTokenCount\":10000,\
        \"totalTokenCount\":1100000},\"modelVersion\":\"gemini-4-neon\"}\n\n";
    let host = "generativelanguage.googleapis.com";
    let (second, mut other_requests) = llm(authority.server(host), answer).await;
    let mut fake = outside(&authority, first);
    fake.names.insert(format!("{host}."), vec![OTHER_ADDRESS]);
    let address = SocketAddr::new(OTHER_ADDRESS, 443);
    fake.routes.insert(address, second);
    let world = World::new("", fake).await;
    world.makers.open(&GOOGLE, OTHER_KEY.into()).unwrap();
    world.makers.choose(Some(&GOOGLE));

    let body = r#"{"contents":[{"role":"user","parts":[{"text":"hi"}]}],"generationConfig":{"maxOutputTokens":10}"#;
    let target = "POST /llm/google/models/gemini-4-neon:streamGenerateContent?alt=sse";
    let whole = format!("{body}}}");
    let request = render(target, &world.google(whole.len()), &whole);
    assert_eq!(world.exchange(&request).await.status, 200);
    let seen = other_requests.try_recv().unwrap();
    let sent = format!(r#"{body},"store":false}}"#);
    let mut lines: Vec<&str> = seen.head.split("\r\n").collect();
    lines.retain(|line| !line.is_empty());
    assert_eq!(
        lines.remove(0),
        "POST /v1beta/models/gemini-4-neon:streamGenerateContent?alt=sse HTTP/1.1"
    );
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "accept-encoding: identity",
            "accept: application/json",
            &format!("content-length: {}", sent.len()),
            "content-type: application/json",
            "host: generativelanguage.googleapis.com",
            "user-agent: piecrust",
            "x-goog-api-key: sk-api-MARKER-OF-THE-OTHER-KEY",
        ]
    );
    assert_eq!(seen.body, sent.as_bytes());
    assert!(requests.try_recv().is_err());
    // $3.75 for writing to the cache, $0.15 for reading from it and $15 for the answer, for a
    // million tokens each, with the 10,000 of thought.
    let spent = 1_875_000 + 75_000 + 1_500_000;
    let account = world.settled().await;
    assert_eq!((account.spent, account.guessed), (spent, 0));

    // The token of the session counts in no other header than the one of Google's client.
    let token = &world.token;
    for headers in [
        vec![],
        vec![("x-api-key", token.clone())],
        vec![("authorization", format!("Bearer {token}"))],
        vec![("x-goog-api-key", format!("Bearer {token}"))],
        vec![("x-goog-api-key", OTHER_KEY.to_owned())],
    ] {
        let mut all = world.google(whole.len());
        all.retain(|(name, _)| *name != "x-goog-api-key");
        all.extend(headers.clone());
        let reply = world.exchange(&render(target, &all, &whole)).await;
        let message = "PieCrust needs the session token as x-goog-api-key";
        assert_eq!(
            reply.error(),
            (401, "authentication_error", message),
            "{headers:?}"
        );
    }
    assert!(requests.try_recv().is_err() && other_requests.try_recv().is_err());
}

/// pi's client for these sends its key, which is the token of the session, in another header.
#[tokio::test]
async fn cp06_chat_request_without_the_session_token_gets_the_key_used() {
    let authority = Authority::new();
    let (first, mut requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let mut fake = outside(&authority, first);
    fake.names
        .insert("api.deepseek.com.".to_owned(), vec![OTHER_ADDRESS]);
    let world = World::new("", fake).await;
    world.makers.open(&DEEPSEEK, OTHER_KEY.into()).unwrap();
    world.makers.choose(Some(&DEEPSEEK));
    let body =
        r#"{"model":"deepseek-flash","messages":[{"role":"user","content":"hi"}],"max_tokens":10}"#;
    let token = &world.token;
    let right = format!("Bearer {token}");
    for headers in [
        vec![],
        vec![("x-api-key", token.clone())],
        vec![("authorization", token.clone())],
        vec![("authorization", format!("bearer {token}"))],
        vec![("authorization", format!("Bearer {token}0"))],
        vec![("authorization", format!("Bearer {}", "0".repeat(64)))],
        vec![("authorization", format!("Bearer {OTHER_KEY}"))],
        vec![("authorization", right.clone()), ("authorization", right)],
    ] {
        let mut all = world.chat(body.len());
        all.retain(|(name, _)| *name != "authorization");
        all.extend(headers.clone());
        let request = render("POST /llm/deepseek/chat/completions", &all, body);
        let reply = world.exchange(&request).await;
        let message = "PieCrust needs the session token as authorization";
        assert_eq!(
            reply.error(),
            (401, "authentication_error", message),
            "{headers:?}"
        );
    }
    assert!(world.asked().is_empty() && world.dialed().is_empty());
    // And that header does not stand for the one of pi's client for Claude.
    assert_eq!(world.chat_status(TARGET, BODY).await, 401);
    assert!(requests.try_recv().is_err());
}

/// Every maker with an API of the Responses kind: its own host, path, header, `store: false`,
/// `service_tier: "default"` only on OpenAI, settled cost, and 400/404/401 refusals.
#[tokio::test]
async fn cp30_responses_request_leaves_with_store_false_and_service_tier_on_openai() {
    let makers = [&OPENAI, &XAI, &META];
    for (index, maker) in makers.into_iter().enumerate() {
        let model = &maker.models[0];
        let authority = Authority::new();
        let (first, mut requests) = llm(authority.server("api.anthropic.com"), OK).await;
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n\
            event: response.completed\n\
            data: {{\"type\":\"response.completed\",\"sequence_number\":1,\
            \"response\":{{\"id\":\"r\",\"model\":\"{}\",\"output\":[],\
            \"usage\":{{\"input_tokens\":100000,\"output_tokens\":10000,\"total_tokens\":110000,\
            \"input_tokens_details\":{{\"cached_tokens\":50000}}}}}}}}\n\n",
            model.id
        )
        .leak();
        let (second, mut other_requests) = llm(authority.server(maker.host), answer).await;
        let mut fake = outside(&authority, first);
        let ip = IpAddr::V4(Ipv4Addr::new(47, 252, 72, 210 + index as u8));
        fake.names.insert(format!("{}.", maker.host), vec![ip]);
        let address = SocketAddr::new(ip, 443);
        fake.routes.insert(address, second);
        let world = World::new("", fake).await;
        world.makers.open(maker, OTHER_KEY.into()).unwrap();
        world.makers.choose(Some(maker));

        let body = format!(
            r#"{{"model":"{}","input":[{{"role":"user","content":"hi"}}],"stream":true,"max_output_tokens":10"#,
            model.id
        );
        let target = format!("POST /llm/{}{}", maker.id, maker.way.target());
        assert_eq!(
            world.chat_status(&target, &format!("{body}}}")).await,
            200,
            "{}",
            maker.id
        );
        let seen = other_requests.try_recv().unwrap();
        let sent = if *maker == OPENAI {
            format!(r#"{body},"store":false,"service_tier":"default"}}"#)
        } else {
            format!(r#"{body},"store":false}}"#)
        };
        let mut lines: Vec<&str> = seen.head.split("\r\n").collect();
        lines.retain(|line| !line.is_empty());
        assert_eq!(
            lines.remove(0),
            format!("POST {} HTTP/1.1", maker.target),
            "{}",
            maker.id
        );
        lines.sort_unstable();
        assert_eq!(
            lines,
            [
                "accept-encoding: identity",
                "accept: application/json",
                "authorization: Bearer sk-api-MARKER-OF-THE-OTHER-KEY",
                &format!("content-length: {}", sent.len()),
                "content-type: application/json",
                &format!("host: {}", maker.host),
                "user-agent: piecrust",
            ],
            "{}",
            maker.id
        );
        assert_eq!(seen.body, sent.as_bytes(), "{}", maker.id);
        assert!(requests.try_recv().is_err(), "{}", maker.id);
        // 50k cache write (unspecified write falls back to rest), 50k cache read, 10k output.
        let spent = (50_000 * model.price.unwrap().write
            + 50_000 * model.price.unwrap().read
            + 10_000 * model.price.unwrap().output)
            / 1_000;
        let account = world.settled().await;
        assert_eq!((account.spent, account.guessed), (spent, 0), "{}", maker.id);

        // Missing or swapped max field, or `store: true`, is refused before dialing.
        let without = body.replace(r#","max_output_tokens":10"#, "}");
        assert_eq!(
            world.chat_status(&target, &without).await,
            400,
            "{}",
            maker.id
        );
        for other_field in ["max_tokens", "max_completion_tokens"] {
            let swapped = body.replace("max_output_tokens", other_field) + "}";
            assert_eq!(
                world.chat_status(&target, &swapped).await,
                400,
                "{}: {other_field}",
                maker.id
            );
        }
        let stored = format!(r#"{body},"store":true}}"#);
        assert_eq!(
            world.chat_status(&target, &stored).await,
            400,
            "{}",
            maker.id
        );
        let wrong = format!("POST /llm/{}/v1/messages?beta=true", maker.id);
        assert_eq!(
            world.status(&wrong, &format!("{body}}}")).await,
            404,
            "{}",
            maker.id
        );
        // Wrong or missing session token is rejected with 401.
        let mut bad = world.chat(format!("{body}}}").len());
        bad.retain(|(name, _)| *name != "authorization");
        bad.push(("authorization", format!("Bearer {OTHER_KEY}")));
        let request = render(&target, &bad, &format!("{body}}}"));
        assert_eq!(
            world.exchange(&request).await.error().0,
            401,
            "{}",
            maker.id
        );
        assert!(
            requests.try_recv().is_err() && other_requests.try_recv().is_err(),
            "{}",
            maker.id
        );
    }
}

/// Two servers of the user's own, the same for every test here: one on this machine that takes no
/// key, and one of their team.
fn own_servers() -> [&'static Maker; 2] {
    let file = "[servers.local]\nurl = 'http://127.0.0.1:11434/v1'\n\
                [servers.local.models.small]\ncontext = 9000\nanswer = 100\n\
                [servers.team]\nurl = 'https://llm.example.com/api'\nkey = true\n\
                [servers.team.models.big]\ncontext = 9000\nanswer = 100\n";
    own::add(file).unwrap();
    ["own-local", "own-team"].map(|id| named(id).unwrap())
}

const TO_LOCAL: &str = "POST /llm/own-local/chat/completions";
const TO_TEAM: &str = "POST /llm/own-team/chat/completions";

fn own_body(model: &str) -> String {
    format!(
        r#"{{"model":"{model}","messages":[{{"role":"user","content":"hi"}}],"max_tokens":10}}"#
    )
}

/// The first line of a request and its headers, sorted.
fn lines(seen: &Seen) -> (&str, Vec<&str>) {
    let mut lines = seen.head.split("\r\n").filter(|line| !line.is_empty());
    let first = lines.next().unwrap();
    let mut headers: Vec<&str> = lines.collect();
    headers.sort_unstable();
    (first, headers)
}

#[tokio::test]
async fn cp30_own_server_gets_the_key_or_the_conversation_of_another() {
    let [local, team] = own_servers();
    let authority = Authority::new();
    let (first, mut requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let (here, mut of_local) = plain_llm(OK).await;
    let (there, mut of_team) = llm(authority.server("llm.example.com"), OK).await;
    let mut fake = outside(&authority, first);
    fake.names
        .insert("llm.example.com.".to_owned(), vec![OTHER_ADDRESS]);
    let written: SocketAddr = (Ipv4Addr::LOCALHOST, 11_434).into();
    let team_address = SocketAddr::new(OTHER_ADDRESS, 443);
    fake.routes.extend([(written, here), (team_address, there)]);
    let mut world = World::new("", fake).await;

    // Being in the file opens nothing. The user has to choose a model of it.
    let (small, big) = (own_body("small"), own_body("big"));
    assert_eq!(world.chat_status(TO_LOCAL, &small).await, 403);
    assert_eq!(world.chat_status(TO_TEAM, &big).await, 403);
    let refused = [local, team].map(|own| News::Closed {
        maker: own.name,
        left: false,
    });
    assert_eq!(world.news(), refused);
    assert!(world.asked().is_empty() && world.dialed().is_empty());

    world.makers.open(team, OTHER_KEY.into()).unwrap();
    world.makers.open(local, SecretString::default()).unwrap();
    world.makers.choose(Some(local));
    assert_eq!(world.chat_status(TO_LOCAL, &small).await, 200);
    let seen = of_local.try_recv().unwrap();
    let length = format!("content-length: {}", small.len());
    assert_eq!(
        lines(&seen),
        (
            "POST /v1/chat/completions HTTP/1.1",
            vec![
                "accept-encoding: identity",
                "accept: application/json",
                &*length,
                "content-type: application/json",
                "host: 127.0.0.1:11434",
                "user-agent: piecrust",
            ]
        )
    );
    assert_eq!(seen.body, small.as_bytes());
    // No name was looked up for it.
    assert!(world.asked().is_empty());
    assert_eq!(world.dialed(), [written]);

    // A model of one is not asked for at the other.
    assert_eq!(world.chat_status(TO_LOCAL, &big).await, 400);
    world.makers.choose(Some(team));
    assert_eq!(world.chat_status(TO_TEAM, &big).await, 200);
    let seen = of_team.try_recv().unwrap();
    let (first, headers) = lines(&seen);
    assert_eq!(first, "POST /api/chat/completions HTTP/1.1");
    let key = format!("authorization: Bearer {OTHER_KEY}");
    assert!(headers.contains(&&*key) && headers.contains(&"host: llm.example.com"));
    assert_eq!(world.asked(), ["llm.example.com."]);
    assert_eq!(world.dialed(), [written, team_address]);

    assert_eq!(world.chat_status(TO_TEAM, &small).await, 400);
    assert!(of_local.try_recv().is_err() && of_team.try_recv().is_err());
    assert!(requests.try_recv().is_err());
}

/// A name that the user has written down may lead there today or later.
#[tokio::test]
async fn cp30_own_address_leads_into_the_local_network() {
    let [_, team] = own_servers();
    let authority = Authority::new();
    let (there, mut of_team) = llm(authority.server("llm.example.com"), OK).await;
    let inside: IpAddr = Ipv4Addr::new(192, 168, 0, 9).into();
    let mut fake = outside(&authority, there);
    fake.names
        .insert("llm.example.com.".to_owned(), vec![inside]);
    fake.routes.insert(SocketAddr::new(inside, 443), there);
    let world = World::new("", fake).await;
    world.makers.open(team, OTHER_KEY.into()).unwrap();
    world.makers.choose(Some(team));
    let body = own_body("big");
    assert_eq!(world.chat_status(TO_TEAM, &body).await, 403);
    assert_eq!(world.asked(), ["llm.example.com."]);
    assert!(world.dialed().is_empty() && of_team.try_recv().is_err());
}

/// xAI takes a fee for a request that its rules block, and nothing says that this API is free of it.
#[tokio::test]
async fn cp26_refused_request_at_xai_costs_nothing_and_goes_past_the_limit() {
    const FEE: u64 = 50_000;
    let asked = async |maker: &'static Maker, status: &str, limit: Option<u64>, times: usize| {
        let authority = Authority::new();
        let (first, _requests) = llm(authority.server("api.anthropic.com"), OK).await;
        let answer = format!("HTTP/1.1 {status}\r\ncontent-length: 2\r\n\r\n{{}}").leak();
        let (second, mut requests) = llm(authority.server(maker.host), answer).await;
        let mut fake = outside(&authority, first);
        let ip = IpAddr::V4(Ipv4Addr::new(47, 252, 72, 230));
        fake.names.insert(format!("{}.", maker.host), vec![ip]);
        fake.routes.insert(SocketAddr::new(ip, 443), second);
        let world = World::new("", fake).await;
        world.makers.open(maker, OTHER_KEY.into()).unwrap();
        world.makers.choose(Some(maker));
        if let Some(limit) = limit {
            world.limit(limit);
        }
        let body = format!(
            r#"{{"model":"{}","input":[{{"role":"user","content":"hi"}}],"stream":true,"max_output_tokens":10}}"#,
            maker.models[0].id
        );
        let target = format!("POST /llm/{}{}", maker.id, maker.way.target());
        for _ in 0..times {
            world.chat_status(&target, &body).await;
            world.settled().await;
        }
        let account = world.settled().await;
        let left = std::iter::from_fn(|| requests.try_recv().ok()).count();
        (account.spent, account.guessed, left)
    };
    for status in ["400 No", "403 No", "422 No"] {
        assert_eq!(asked(&XAI, status, None, 1).await, (FEE, 1, 1), "{status}");
    }
    for status in ["401 No", "402 No", "404 No", "429 No", "500 No", "529 No"] {
        assert_eq!(asked(&XAI, status, None, 1).await, (0, 0, 1), "{status}");
    }
    assert_eq!(asked(&OPENAI, "400 No", None, 1).await, (0, 0, 1));
    // A request there holds its longest answer, about $3.15. The third one is not sent.
    let limit = Some(3_200_000);
    assert_eq!(asked(&XAI, "400 No", limit, 3).await, (2 * FEE, 2, 2));
}

/// pi itself waits for ever, because a request may wait for money here. So every kind of API has to
/// end by itself when it is dead, and then nothing is held for it any more.
#[tokio::test]
async fn cp26_silent_api_keeps_the_turn_and_the_money_for_ever() {
    let makers = [
        &ANTHROPIC,
        &MINIMAX,
        &OPENAI,
        &DEEPSEEK,
        &MISTRAL,
        &GOOGLE,
        &OPENROUTER,
    ];
    let begun = format!("{STREAM}{}", chunk("data: {}\n\n"));
    for (maker, answer) in makers
        .iter()
        .flat_map(|maker| [(maker, ""), (maker, &*begun)])
    {
        let case = format!("{} {answer:?}", maker.id);
        let authority = Authority::new();
        let acceptor = authority.server(maker.host);
        let (address, mut events) = watched(acceptor, answer.to_owned()).await;
        let mut fake = outside(&authority, address);
        let ip = fake.names.remove("api.anthropic.com.").unwrap();
        fake.names.insert(format!("{}.", maker.host), ip);
        let world = World::new("", fake).await;
        world.makers.open(maker, OTHER_KEY.into()).unwrap();
        world.makers.choose(Some(maker));

        let model = maker.models[0].id;
        let field = maker.way.maximum();
        let (target, body) = match maker.way {
            Way::Messages { .. } => (
                maker.way.target().to_owned(),
                BODY.replace("claude-opus-5-5", model),
            ),
            Way::Responses => (
                maker.way.target().to_owned(),
                format!(
                    r#"{{"model":"{model}","input":[{{"role":"user","content":"hi"}}],"stream":true,"{field}":10}}"#
                ),
            ),
            Way::Chat { .. } | Way::Mistral { .. } => (
                maker.way.target().to_owned(),
                format!(
                    r#"{{"model":"{model}","messages":[{{"role":"user","content":"hi"}}],"stream":true,"store":false,"{field}":10}}"#
                ),
            ),
            Way::Google => (
                format!("/models/{model}:streamGenerateContent?alt=sse"),
                r#"{"contents":[{"role":"user","parts":[{"text":"hi"}]}],"generationConfig":{"maxOutputTokens":10}}"#.to_owned(),
            ),
        };
        let headers = match maker.way {
            Way::Messages { .. } => world.pi(body.len()),
            Way::Google => world.google(body.len()),
            _ => world.chat(body.len()),
        };
        let target = format!("POST /llm/{}{target}", maker.id);
        let mut client = world.connect().await;
        let request = render(&target, &headers, &body);
        client.write_all(&request).await.unwrap();
        let mut arrived = Vec::new();
        while !answer.is_empty() && find(&arrived, b"data: {}").is_none() {
            assert!(client.read_buf(&mut arrived).await.unwrap() > 0, "{case}");
        }
        assert_eq!(events.recv().await, Some("request"), "{case}");

        // From here on the clock moves only when nobody has anything left to do.
        time::pause();
        let since = Instant::now();
        client.read_to_end(&mut arrived).await.unwrap();
        let waited = since.elapsed().as_secs();
        time::resume();
        assert!((299..=310).contains(&waited), "{case}: {waited} s");
        let reply = Reply::parse(&arrived);
        if answer.is_empty() {
            assert_eq!(reply.status, 504, "{case}");
            // pi tries again after these words.
            assert!(reply.body.contains("timed out"), "{case}: {reply:?}");
        } else {
            assert!(
                !arrived.ends_with(b"0\r\n\r\n"),
                "{case}: as if it were whole"
            );
        }
        assert_eq!(events.recv().await, Some("closed"), "{case}");
        world.settled().await;
    }
}

/// The API goes on and on, and nobody takes what it says.
#[tokio::test]
async fn cp26_client_that_reads_nothing_keeps_the_money_for_ever() {
    let authority = Authority::new();
    let (events, mut watching) = mpsc::channel(1);
    let serve = move |mut stream: TlsStream<TcpStream>| {
        let events = events.clone();
        async move {
            read_request(&mut stream).await;
            stream.write_all(STREAM.as_bytes()).await.unwrap();
            events.send("request").await.unwrap();
            let piece = chunk(&"data: {}\n\n".repeat(1_000));
            while stream.write_all(piece.as_bytes()).await.is_ok() {}
            events.send("closed").await.unwrap();
        }
    };
    let address = tls_server(authority.server("api.anthropic.com"), serve).await;
    let world = World::new("", outside(&authority, address)).await;
    let mut client = world.connect().await;
    client.write_all(&world.request(BODY)).await.unwrap();
    assert_eq!(watching.recv().await, Some("request"));
    time::pause();
    let since = Instant::now();
    assert_eq!(watching.recv().await, Some("closed"));
    let waited = since.elapsed().as_secs();
    time::resume();
    assert!((299..=310).contains(&waited), "{waited} s");
    assert!(world.settled().await.spent > 0);
}
