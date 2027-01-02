//! CP-26 where the requests run: what they cost is held, counted and written down out here, and
//! nothing inside can leave that out.

mod model;

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll};
use std::thread;
use std::time::Duration;

use http_body_util::BodyExt as _;
use hyper::body::{Body, Bytes, Frame};
use piecrust_policy::cost::{Ledger, MODELS, Model, NotSent};
use piecrust_policy::llm;
use piecrust_policy::makers::{ANTHROPIC, Maker, of};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::{self, Instant, timeout};
use tokio_rustls::server::TlsStream;

use super::llm::{STREAM, chunk, watched_llm};
use super::{
    Authority, BODY, OK, Records, Reply, Seen, World, find, llm as fake_llm, outside, read_request,
    tls_server, world_with_llm,
};
use crate::git::stream;
use crate::llm::pass;
use crate::spending::{Open, Place};
use crate::{Account, News, Spending};

pub(super) const DOLLAR: u64 = 1_000_000;
const PATIENCE: Duration = Duration::from_secs(10);
const OPUS: &str = "claude-opus-5-5";
const FABLE: &str = "claude-fable-5-2";

fn event(name: &str, rest: &str) -> String {
    chunk(&format!(
        "event: {name}\ndata: {{\"type\":\"{name}\"{rest}}}\n\n"
    ))
}

/// 1,000 tokens of input at 4 cents for 10,000, so 0.4 cents.
fn start(model: &str) -> String {
    let usage = r#""usage":{"input_tokens":1000,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":1,"inference_geo":"global"}"#;
    event(
        "message_start",
        &format!(r#","message":{{"model":"{model}",{usage}}}"#),
    )
}

fn answer(model: &str, reason: &str, usage: &str) -> &'static str {
    let delta = format!(r#","delta":{{"stop_reason":"{reason}"}},"usage":{{{usage}}}"#);
    let events = [
        start(model),
        event("message_delta", &delta),
        event("message_stop", ""),
    ];
    format!("{STREAM}{}0\r\n\r\n", events.concat()).leak()
}

impl World {
    pub(super) fn account(&self) -> Account {
        self.spending.account().borrow().clone()
    }

    /// Until so many requests wait.
    async fn waits(&self, number: usize) -> Account {
        let mut account = self.spending.account();
        let waits = account.wait_for(|account| account.waiting == number);
        timeout(PATIENCE, waits).await.unwrap().unwrap().clone()
    }

    /// Waits until nothing runs any more, as this counts it, and it is written down.
    pub(super) async fn settled(&self) -> Account {
        let mut account = self.spending.account();
        let rests = account.wait_for(|account| account.held == 0);
        let account = timeout(PATIENCE, rests).await.unwrap().unwrap().clone();
        let spending = self.spending.clone();
        tokio::task::spawn_blocking(move || spending.finish())
            .await
            .unwrap();
        account
    }

    pub(super) fn news(&mut self) -> Vec<News> {
        std::iter::from_fn(|| self.news.try_recv().ok()).collect()
    }

    pub(super) fn limit(&self, limit: u64) {
        self.spending.change(|ledger| ledger.set_limit(Some(limit)));
    }
}

fn asks(model: &str) -> String {
    BODY.replace(OPUS, model)
}

/// One of any number of names that the API may know.
fn dated(number: u64) -> String {
    asks(&format!("{OPUS}-{}", 20_000_000 + number))
}

/// Asks for as little as a request can cost.
const SMALL: &str = r#"{"model":"claude-haiku-5-5","max_tokens":1,"messages":[{"role":"user","content":[{"type":"text","text":"hi"}]}],"stream":true}"#;

fn past_the_limit(news: &News) -> bool {
    let limit = |why| matches!(why, NotSent::Limit { .. });
    matches!(news, News::NotSent { why, .. } if limit(*why))
}

fn sent(requests: &mut mpsc::Receiver<Seen>) -> (String, String) {
    let seen = requests.try_recv().unwrap();
    (seen.head, String::from_utf8(seen.body).unwrap())
}

#[tokio::test]
async fn cp26_answer_is_not_counted() {
    let answer = answer(OPUS, "end_turn", r#""output_tokens":500"#);
    let (mut world, _requests) = world_with_llm(answer).await;
    for times in 1..=2 {
        assert_eq!(world.exchange(&world.request(BODY)).await.status, 200);
        let account = world.settled().await;
        assert_eq!(account.spent, times * (4_000 + 10_000));
        assert_eq!(
            (account.held, account.guessed, account.uncounted),
            (0, 0, 0)
        );
        assert_eq!(account.last, Some((OPUS.to_owned(), OPUS.to_owned())));
        assert_eq!(world.records.last().unwrap().spent, account.spent);
    }
    assert_eq!(world.news(), [News::Asked(OPUS.to_owned())]);

    // One that has come as a whole and says nothing that is read here costs all that it can.
    let whole = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\n\r\n{}";
    let (world, _requests) = world_with_llm(whole).await;
    assert_eq!(world.exchange(&world.request(BODY)).await.status, 200);
    let account = world.settled().await;
    assert!(
        account.spent > 1_024 * 20 && account.guessed == 1,
        "{account:?}"
    );
}

#[tokio::test]
async fn cp26_request_over_the_limit_reaches_the_llm() {
    let (mut world, _requests) = world_with_llm(OK).await;
    world.limit(1);
    let request = world.request(BODY);
    let mut told = Vec::new();
    for round in 0..2 {
        // Whatever inside tries again and again.
        for _ in 0..3 {
            let reply = world.exchange(&request).await;
            let (status, kind, message) = reply.error();
            assert_eq!((status, kind), (403, "permission_error"));
            assert!(message.contains("out of budget"), "{message}");
        }
        told.extend(world.news());
        assert_eq!(told.len(), round + 1);
        assert!(world.account().over);
        // The user writes again, and hears again why nothing comes.
        world.spending.asked_again();
        assert!(!world.account().over);
    }
    for news in told {
        let News::NotSent { model, why } = news else {
            panic!("{news:?}");
        };
        assert_eq!(model, OPUS);
        assert!(
            matches!(
                why,
                NotSent::Limit {
                    needs: 20_000..,
                    left: 1
                }
            ),
            "{why:?}"
        );
    }
    assert!(world.asked().is_empty() && world.dialed().is_empty());
    assert_eq!((world.account().spent, world.account().held), (0, 0));
    // Nobody has asked for that model yet, as far as the API knows.
    assert_eq!(world.proxy.models().seen(), [""; 0]);

    world.limit(DOLLAR);
    assert_eq!(world.exchange(&request).await.status, 200);
}

/// Code inside can ask for any number of names, which costs nothing.
#[tokio::test]
async fn cp26_code_inside_silences_what_is_told_of_the_limit() {
    let (mut world, mut requests) = world_with_llm(OK).await;
    let ask = async |world: &World, body: &str| {
        let status = world.exchange(&world.request(body)).await.status;
        world.settled().await;
        status
    };
    // Nobody reads the news meanwhile.
    for number in 0..80 {
        assert_eq!(ask(&world, &dated(number)).await, 200);
        assert!(requests.try_recv().is_ok());
    }
    for round in 0..3 {
        world.limit(1);
        assert_eq!(ask(&world, BODY).await, 403);
        let news = world.news();
        let told = news.iter().filter(|news| past_the_limit(news)).count();
        assert_eq!(told, 1, "{round}: {news:?}");
        world.spending.asked_again();
        assert_eq!(ask(&world, BODY).await, 403);
        assert!(matches!(&*world.news(), [news] if past_the_limit(news)));
    }
}

/// Whoever reads the news may be slow. Then some are lost, but not for good.
#[test]
fn cp26_news_without_room_are_never_told() {
    let (spending, mut news) = Spending::new(Ledger::default(), Records::default().keep());
    let refuse = |limit| {
        spending.change(|ledger| ledger.set_limit(Some(limit)));
        assert!(matches!(admit(&spending), Err(NotSent::Limit { .. })));
        for number in 0..20 {
            let unknown = asks(&format!("{UNPRICED}-{}", 20_000_000 + number));
            assert_eq!(ask(&spending, &unknown).err(), Some(NotSent::Unpriced));
        }
    };
    (0..20).for_each(refuse);
    let mut read = || std::iter::from_fn(|| news.try_recv().ok()).collect::<Vec<_>>();
    assert!(read().len() < 20 * 10, "there is room for all of them");
    // Nothing was forgotten that has found no room.
    for number in 0..20 {
        let unknown = asks(&format!("{UNPRICED}-{}", 20_000_000 + number));
        drop(ask(&spending, &unknown));
    }
    assert!(matches!(admit(&spending), Err(NotSent::Limit { .. })));
    let told = read();
    assert!(told.iter().any(past_the_limit), "{told:?}");
}

#[tokio::test]
async fn cp26_small_request_takes_back_that_the_limit_was_reached() {
    let (world, _requests) = world_with_llm(OK).await;
    let ask = async |body: &str| world.exchange(&world.request(body)).await.status;
    for user in [Spending::asked_again, |spending: &Spending| {
        spending.change(|ledger| ledger.set_limit(Some(5_000)));
    }] {
        world.limit(5_000);
        // Somebody who looks only now and then.
        let mut late = world.spending.account();
        assert!(!late.borrow_and_update().over);
        assert_eq!(ask(BODY).await, 403);
        assert_eq!(ask(SMALL).await, 200);
        assert!(late.borrow_and_update().over);
        assert!(world.settled().await.over);
        user(&world.spending);
        assert!(!world.account().over);
        assert_eq!(ask(SMALL).await, 200);
        assert!(!world.account().over);
    }
}

#[tokio::test]
async fn cp26_code_inside_chooses_what_the_user_pays_for() {
    let (world, mut requests) = world_with_llm(OK).await;
    let ask = async |world: &World, body: &str| world.exchange(&world.request(body)).await.status;
    let fast = BODY.replace("\"stream\"", "\"speed\":\"fast\",\"stream\"");
    assert_eq!(ask(&world, &fast).await, 400);
    let instead = r#""fallbacks":[{"model":"claude-opus-5"}],"stream""#;
    let wanted = asks(FABLE).replace("\"stream\"", instead);
    assert_eq!(ask(&world, &wanted).await, 200);
    let (head, body) = sent(&mut requests);
    assert!(!head.contains("anthropic-beta"), "{head}");
    assert_eq!(body, asks(FABLE));
    assert_eq!(world.proxy.models().instead(), [""; 0]);

    // The user does, and pi knows nothing of it.
    world.spending.change(|ledger| {
        ledger.choices().switch_fast(FABLE, true);
        ledger.choices().switch_fallback("claude-opus-4-8", true);
    });
    assert_eq!(ask(&world, &asks(FABLE)).await, 200);
    let (head, body) = sent(&mut requests);
    assert!(
        head.contains("anthropic-beta: server-side-fallback-2026-07-01\r\n"),
        "{head}"
    );
    let written = r#","speed":"fast","fallbacks":[{"model":"claude-opus-4-8","speed":null}]}"#;
    assert_eq!(
        body,
        asks(FABLE).replace("true}", &format!("true{written}"))
    );
    assert_eq!(world.proxy.models().seen(), [FABLE]);
    assert_eq!(world.proxy.models().instead(), ["claude-opus-4-8"]);

    // The user hears of each other model once, and of any number of names that there are more.
    let (mut world, mut requests) = world_with_llm(OK).await;
    for more in [9, 1] {
        let mut told = Vec::new();
        for number in (0..40).chain([0]) {
            let request = world.request(&dated(number));
            assert_eq!(world.exchange(&request).await.status, 200);
            world.settled().await;
            assert!(requests.try_recv().is_ok());
            // The answer says nothing of its cost.
            let mut news = world.news();
            news.retain(|news| !matches!(news, News::Unsaid(_)));
            told.extend(news);
        }
        assert_eq!(told.len(), more);
        assert_eq!(told.last(), Some(&News::More));
        world.spending.asked_again();
    }
}

#[tokio::test]
async fn cp26_other_model_answers_and_nobody_says_so() {
    let refused = r#""input_tokens":1000,"output_tokens":0"#;
    let (mut world, _requests) = world_with_llm(answer(FABLE, "refusal", refused)).await;
    let model = FABLE.to_owned();
    let asked = News::Asked(model.clone());
    for (chosen, expected) in [(false, vec![asked]), (true, vec![])] {
        if chosen {
            // It refuses too, and that is what pi shows.
            let choose = |ledger: &mut Ledger| {
                ledger.choices().switch_fallback("claude-opus-5", true);
            };
            world.spending.change(choose);
        }
        assert_eq!(
            world.exchange(&world.request(&asks(FABLE))).await.status,
            200
        );
        world.settled().await;
        let mut expected = expected;
        if !chosen {
            expected.push(News::Refused {
                model: model.clone(),
                chosen,
            });
        }
        assert_eq!(world.news(), expected);
    }
    // One that is chosen, and cannot be paid any more: Fable 5.2 may cost about 5 cents here, and
    // Opus 5 about 4 more.
    world.limit(world.account().spent + 70_000);
    assert_eq!(
        world.exchange(&world.request(&asks(FABLE))).await.status,
        200
    );
    world.settled().await;
    assert_eq!(
        world.news(),
        [News::Refused {
            model: model.clone(),
            chosen: true
        }]
    );
    // There is none to choose for this one.
    let last = "claude-opus-4-8";
    let (mut world, _requests) = world_with_llm(answer(last, "refusal", refused)).await;
    world.exchange(&world.request(&asks(last))).await;
    world.settled().await;
    assert_eq!(world.news(), [News::Asked(last.to_owned())]);

    let attempt = |kind, model, output| {
        format!(
            r#"{{"type":"{kind}","model":"{model}","input_tokens":1000,"cache_creation_input_tokens":0,"cache_read_input_tokens":0,"output_tokens":{output}}}"#
        )
    };
    let both = format!(
        r#""input_tokens":1000,"output_tokens":9,"iterations":[{},{}]"#,
        attempt("message", FABLE, 0),
        attempt("fallback_message", "claude-opus-5", 9),
    );
    let (mut world, _requests) = world_with_llm(answer("claude-opus-5", "end_turn", &both)).await;
    world
        .spending
        .change(|ledger| ledger.choices().switch_fallback("claude-opus-5", true));
    for _ in 0..2 {
        world.exchange(&world.request(&asks(FABLE))).await;
        world.settled().await;
    }
    let by = "claude-opus-5".to_owned();
    assert_eq!(world.account().last, Some((model.clone(), by.clone())));
    let asked = News::Asked(model.clone());
    assert_eq!(world.news(), [asked, News::Instead { asked: model, by }]);
}

#[tokio::test]
async fn cp26_request_that_the_api_refuses_costs_something() {
    for answer in [
        "HTTP/1.1 429 Too Many Requests\r\ncontent-length: 2\r\n\r\n{}",
        "HTTP/1.1 529 Overloaded\r\ncontent-length: 2\r\n\r\n{}",
        "HTTP/1.1 400 Bad Request\r\ncontent-length: 2\r\n\r\n{}",
        "HTTP/1.1 307 Temporary Redirect\r\ncontent-length: 0\r\n\r\n",
    ] {
        let (world, _requests) = world_with_llm(answer).await;
        world.exchange(&world.request(BODY)).await;
        let account = world.settled().await;
        assert_eq!((account.spent, account.guessed), (0, 0), "{answer}");
    }
    // Nor does one that has not got there.
    let mut fake = outside(&Authority::new(), ([127, 0, 0, 1], 9).into());
    fake.names.clear();
    let world = World::new("", fake).await;
    world.exchange(&world.request(BODY)).await;
    assert_eq!(world.settled().await.spent, 0);
}

/// Sends the request and leaves once the answer has begun.
async fn leave(world: &World, events: &mut mpsc::Receiver<&'static str>) {
    let stream = begin(world, events).await;
    drop(stream);
    assert_eq!(events.recv().await, Some("closed"));
}

async fn begin(world: &World, events: &mut mpsc::Receiver<&'static str>) -> TcpStream {
    let mut stream = world.connect().await;
    stream.write_all(&world.request(BODY)).await.unwrap();
    assert_eq!(events.recv().await, Some("request"));
    let mut arrived = Vec::new();
    let mut buffer = [0; 1024];
    while find(&arrived, b"message_start\"").is_none() {
        let count = stream.read(&mut buffer).await.unwrap();
        assert!(count > 0, "closed before the first event");
        arrived.extend_from_slice(&buffer[..count]);
    }
    stream
}

async fn world_that_goes_on(model: &str) -> (World, mpsc::Receiver<&'static str>) {
    let authority = Authority::new();
    let first = format!("{STREAM}{}", start(model));
    let (address, events) = watched_llm(&authority, first).await;
    (World::new("", outside(&authority, address)).await, events)
}

#[tokio::test]
async fn cp26_answers_that_are_cut_off_cost_nothing() {
    let (mut world, mut events) = world_that_goes_on(OPUS).await;
    world.limit(DOLLAR);
    let mut before = 0;
    let mut costs = Vec::new();
    for _ in 0..5 {
        leave(&world, &mut events).await;
        let spent = world.settled().await.spent;
        costs.push(spent - before);
        before = spent;
    }
    // The input that the API has counted, and what it can have written in that time. Then as much
    // as the request can cost at all.
    let guess = |cost: &u64| (4_020..10_000).contains(cost);
    assert!(costs[..3].iter().all(guess), "{costs:?}");
    assert!(costs[3..].iter().all(|cost| *cost > 20_480), "{costs:?}");
    assert_eq!(world.account().guessed, 5);
    assert_eq!(world.news(), [News::Asked(OPUS.to_owned()), News::InFull]);
}

/// It has counted more than anybody here would guess.
#[tokio::test]
async fn cp26_what_the_api_has_counted_of_an_answer_that_is_cut_off_is_not_read() {
    let authority = Authority::new();
    let first = start(OPUS).replace(r#""input_tokens":1000"#, r#""input_tokens":9000"#);
    let (address, mut events) = watched_llm(&authority, format!("{STREAM}{first}")).await;
    let world = World::new("", outside(&authority, address)).await;
    leave(&world, &mut events).await;
    let account = world.settled().await;
    assert!(
        account.spent > 9_000 * 4 && account.guessed == 1,
        "{account:?}"
    );
}

#[tokio::test]
async fn cp26_request_is_sent_before_its_cost_is_written_down() {
    let (world, mut events) = world_that_goes_on(OPUS).await;
    let stream = begin(&world, &mut events).await;
    let account = world.account();
    assert!(account.spent == 0 && account.held > 20_480, "{account:?}");
    // What a process leaves that is killed now.
    assert_eq!(world.records.last().unwrap().spent, account.held);
    drop(stream);
    world.settled().await;
    assert!(world.records.last().unwrap().spent < account.held);
}

#[tokio::test]
async fn cp26_answer_that_the_session_ends_with_is_lost() {
    let (world, mut events) = world_that_goes_on(OPUS).await;
    let _stream = begin(&world, &mut events).await;
    let World {
        proxy,
        spending,
        records,
        ..
    } = world;
    spending.stopped();
    drop(proxy);
    tokio::task::spawn_blocking(move || spending.finish())
        .await
        .unwrap();
    let kept = records.last().unwrap();
    assert!((4_020..10_000).contains(&kept.spent), "{kept:?}");
    assert_eq!(kept.guessed, 1);

    // The end waits for as long as something runs, and what does not end in time counts in full.
    let records = Records::default();
    let (spending, _news) = Spending::new(Ledger::default(), records.keep());
    let other = spending.clone();
    let finish = move || {
        let begun = Instant::now();
        other.finish();
        begun.elapsed()
    };
    let open = admit(&spending).unwrap();
    let waits = thread::spawn(finish.clone());
    thread::park_timeout(Duration::from_millis(100));
    drop(open);
    assert!(waits.join().unwrap() < Duration::from_secs(2));
    assert!(finish() < Duration::from_secs(2));
    let _open = admit(&spending).unwrap();
    assert!(finish() >= Duration::from_secs(2));
    assert_eq!(
        records.last().unwrap().spent,
        spending.account().borrow().held
    );
}

#[tokio::test]
async fn cp26_request_runs_beside_another_one_that_holds_the_rest() {
    let (mut world, mut events) = world_that_goes_on(OPUS).await;
    // Enough for one and not for two.
    world.limit(40_000);
    let stream = begin(&world, &mut events).await;
    let held = world.account().held;
    let mut next = world.connect().await;
    next.write_all(&world.request(BODY)).await.unwrap();
    assert_eq!(world.waits(1).await.held, held);
    // One that leaves was never sent and costs nothing.
    // That holds too when something lies behind its body, which nothing reads.
    for behind in ["", "x"] {
        let mut leaves = world.connect().await;
        let request = [&world.request(BODY), behind.as_bytes()].concat();
        leaves.write_all(&request).await.unwrap();
        world.waits(2).await;
        drop(leaves);
        let account = world.waits(1).await;
        assert_eq!((account.held, account.spent), (held, 0));
        assert!(events.try_recv().is_err(), "sent beside the other one");
    }

    // It goes by itself once the other one has ended.
    drop(stream);
    assert_eq!(events.recv().await, Some("closed"));
    assert_eq!(events.recv().await, Some("request"));
    assert!(world.waits(0).await.held > 0);
    drop(next);
    let model = OPUS.to_owned();
    let why = NotSent::Busy { needs: 0 };
    let waits = News::NotSent { model, why };
    assert_eq!(world.news(), [waits, News::Asked(OPUS.to_owned())]);
}

/// Nothing is sent as the user has chosen it before, however long it has waited.
#[tokio::test]
async fn cp26_request_that_has_waited_is_sent_with_an_older_choice() {
    let authority = Authority::new();
    let (address, mut requests) = fake_llm(authority.server("api.anthropic.com"), OK).await;
    let world = World::new("", outside(&authority, address)).await;
    let fast = |on| {
        let change = |ledger: &mut Ledger| ledger.choices().switch_fast(OPUS, on);
        world.spending.change(change);
    };
    fast(true);
    world.limit(80_000);
    let runs = ask(&world.spending, BODY).unwrap();
    let mut next = world.connect().await;
    next.write_all(&world.request(BODY)).await.unwrap();
    world.waits(1).await;
    fast(false);
    drop(runs);
    assert_eq!(Reply::read(&mut next).await.status, 200);
    let (_, body) = sent(&mut requests);
    assert!(!body.contains("speed"), "{body}");
}

/// The user has gone to another company meanwhile, and the one before hears nothing more.
#[tokio::test]
async fn cp26_request_that_has_waited_goes_to_a_maker_that_is_not_chosen() {
    let (world, mut requests) = world_with_llm(OK).await;
    world.limit(40_000);
    let runs = ask(&world.spending, BODY).unwrap();
    let mut next = world.connect().await;
    next.write_all(&world.request(BODY)).await.unwrap();
    world.waits(1).await;
    world.makers.choose(None);
    drop(runs);
    assert_eq!(Reply::read(&mut next).await.status, 403);
    assert!(world.dialed().is_empty() && requests.try_recv().is_err());
    assert_eq!(world.settled().await.spent, 0);
}

/// An API that says something now and then is not silent, however long its answer takes, and who
/// waits for the end of it does not wait for an API.
#[tokio::test]
async fn cp26_long_answer_or_a_long_wait_is_taken_for_silence() {
    let authority = Authority::new();
    let (say, orders) = mpsc::channel::<()>(1);
    let orders = Mutex::new(Some(orders));
    let serve = move |mut stream: TlsStream<TcpStream>| {
        // Only the first answer is a long one.
        let orders = orders.lock().unwrap().take();
        async move {
            read_request(&mut stream).await;
            let whole = answer(OPUS, "end_turn", r#""output_tokens":7"#);
            let (begin, end) = whole.split_at(STREAM.len() + start(OPUS).len());
            stream.write_all(begin.as_bytes()).await.unwrap();
            if let Some(mut orders) = orders {
                while orders.recv().await.is_some() {
                    let ping = event("ping", "");
                    stream.write_all(ping.as_bytes()).await.unwrap();
                }
            }
            stream.write_all(end.as_bytes()).await.unwrap();
        }
    };
    let address = tls_server(authority.server("api.anthropic.com"), serve).await;
    let world = World::new("", outside(&authority, address)).await;
    world.limit(40_000);
    let [mut runs, mut waits] = [world.connect().await, world.connect().await];
    runs.write_all(&world.request(BODY)).await.unwrap();
    let mut arrived = Vec::new();
    hears(&mut runs, &mut arrived, "message_start").await;
    waits.write_all(&world.request(BODY)).await.unwrap();
    world.waits(1).await;

    // The clock moves only where the test says so: tokio lets it jump while nothing but sockets is
    // waited for, and not while a blocking task runs.
    time::pause();
    let (_still, until_the_end) = std::sync::mpsc::sync_channel::<()>(0);
    spawn_blocking(move || until_the_end.recv());
    for _ in 0..6 {
        time::advance(Duration::from_secs(200)).await;
        say.send(()).await.unwrap();
        hears(&mut runs, &mut arrived, "ping").await;
    }
    drop(say);
    runs.read_to_end(&mut arrived).await.unwrap();
    assert!(find(&arrived, b"message_stop").is_some(), "it was cut");
    let reply = Reply::read(&mut waits).await;
    assert_eq!(reply.status, 200);
    assert!(reply.body.contains("message_stop"), "{}", reply.body);
    time::resume();
    assert_eq!(world.settled().await.guessed, 0);
}

/// Reads on until one more event with this name has come whole.
async fn hears(client: &mut TcpStream, arrived: &mut Vec<u8>, name: &str) {
    let from = arrived.len();
    let end = format!("event: {name}\n");
    while find(&arrived[from..], end.as_bytes()).is_none() || !arrived.ends_with(b"\n\n\r\n") {
        assert_ne!(client.read_buf(arrived).await.unwrap(), 0, "it was cut");
    }
}

/// All of an answer whose length is known, from an API that has not closed it yet.
struct Unclosed(Option<Bytes>);

impl Body for Unclosed {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let piece = self.0.take();
        piece.map_or(Poll::Pending, |piece| {
            Poll::Ready(Some(Ok(Frame::data(piece))))
        })
    }

    fn is_end_stream(&self) -> bool {
        self.0.is_none()
    }
}

/// An answer that has ended and does not say what it cost counts as all that was held. Who knows its
/// length can leave with the last piece, before the API has closed it.
#[tokio::test]
async fn cp26_client_that_leaves_with_the_last_piece_pays_a_guess() {
    let (spending, _news) = Spending::new(Ledger::default(), Records::default().keep());
    let mut open = ask(&spending, BODY).unwrap();
    open.sent();
    let held = spending.account().borrow().held;
    let begun = start(OPUS);
    let piece = begun.split_once("\r\n").unwrap().1.to_owned();
    let from = Unclosed(Some(piece.into()));
    let silence = Duration::from_secs(300);
    let mut answer = stream("", move |to| pass(silence, from, JoinSet::new(), to, open));
    assert!(answer.body_mut().frame().await.unwrap().is_ok());
    drop(answer);
    let mut account = spending.account();
    let account = account.wait_for(|now| now.held == 0).await.unwrap().clone();
    assert_eq!(account.spent, held);
}

/// The user hears of it once, and reads in the account for how long it lasts.
#[test]
fn cp26_request_that_waits_for_others_is_not_told() {
    let (spending, mut news) = Spending::new(Ledger::default(), Records::default().keep());
    let mut told = || std::iter::from_fn(|| news.try_recv().ok()).count();
    let waiting = || spending.account().borrow().waiting;
    // Enough for one and not for two.
    spending.change(|ledger| ledger.set_limit(Some(40_000)));
    let runs = admit(&spending).unwrap();
    let mut first = spending.place();
    let mut second = spending.place();
    for more in [1, 0] {
        assert!(ask_at(&spending, BODY, &mut first).unwrap().is_none());
        assert!(ask_at(&spending, SMALL, &mut second).unwrap().is_none());
        assert_eq!((waiting(), told()), (2, more));
        assert!(!second.has_changed(), "it wakes itself");
    }
    spending.asked_again();
    assert!(ask_at(&spending, SMALL, &mut second).unwrap().is_none());
    assert_eq!((waiting(), told()), (2, 1));
    // A search or an image does not take what they wait for.
    let own = spending.admit_own(&ANTHROPIC, |_| panic!("it was asked"));
    assert!(matches!(own, Err(NotSent::Busy { .. })));
    drop(runs);
    assert!(first.has_changed() && second.has_changed());
    assert!(ask_at(&spending, SMALL, &mut second).unwrap().is_none());
    let runs = ask_at(&spending, BODY, &mut first).unwrap().unwrap();
    assert_eq!(waiting(), 1);
    drop((runs, second));
    assert_eq!(waiting(), 0);
    assert!(!spending.account().borrow().over);
    assert_eq!(told(), 0);
}

#[tokio::test]
async fn cp26_cost_that_cannot_be_written_down_is_forgotten() {
    let (mut world, _requests) = world_with_llm(OK).await;
    world.records.full.store(true, Ordering::Relaxed);
    // Without a limit nothing has to hold.
    assert_eq!(world.exchange(&world.request(BODY)).await.status, 200);
    assert!(world.settled().await.unkept);
    let model = OPUS.to_owned();
    assert_eq!(
        world.news(),
        [News::Asked(model.clone()), News::Unsaid(model)]
    );

    world.limit(DOLLAR);
    let before = world.account().spent;
    let reply = world.exchange(&world.request(BODY)).await;
    assert_eq!(reply.status, 403);
    assert!(reply.error().2.contains("cannot be written down"));
    let model = OPUS.to_owned();
    assert_eq!(
        world.news(),
        [News::NotSent {
            model,
            why: NotSent::NotKept
        }]
    );
    let account = world.settled().await;
    assert_eq!((account.spent, account.limit), (before, Some(DOLLAR)));

    world.records.full.store(false, Ordering::Relaxed);
    assert_eq!(world.exchange(&world.request(BODY)).await.status, 200);
    let account = world.settled().await;
    assert!(!account.unkept);
    assert_eq!(world.records.last().unwrap().limit, Some(DOLLAR));
}

fn admit(spending: &Spending) -> Result<Open, NotSent> {
    ask(spending, BODY)
}

pub(super) const UNPRICED: &str = "claude-opus-9";

/// Has a model that no table has a price for.
pub(super) static OTHER: Maker = Maker {
    models: &[Model {
        id: UNPRICED,
        ..MODELS[0]
    }],
    ..ANTHROPIC
};

/// `None` if it has to wait.
fn ask_at(spending: &Spending, body: &str, place: &mut Place) -> Result<Option<Open>, NotSent> {
    let request = llm::Request {
        method: "POST",
        target: llm::TARGET,
        headers: &[
            ("content-type", b"application/json"),
            ("anthropic-version", b"2023-06-01"),
        ],
        body: body.as_bytes(),
    };
    let model = body.split('"').nth(3).unwrap();
    let maker = of(model).unwrap_or(&OTHER);
    let checked = llm::check(maker, &request, &spending.rules()).unwrap();
    let admitted = spending.admit(checked, place)?;
    Ok(admitted.map(|(_, open)| open))
}

/// Nothing is in its way, or else the user.
fn ask(spending: &Spending, body: &str) -> Result<Open, NotSent> {
    let open = ask_at(spending, body, &mut spending.place())?;
    Ok(open.expect("it has to wait"))
}

#[test]
fn cp26_damaged_record_is_replaced_before_the_user_has_said_how_to_go_on() {
    for limit in [None, Some(DOLLAR)] {
        let records = Records::default();
        let (spending, mut news) = Spending::new(Ledger::damaged(), records.keep());
        assert!(spending.account().borrow().damaged);
        assert_eq!(admit(&spending).err(), Some(NotSent::Damaged));
        spending.change(|ledger| ledger.choices().switch_fast(OPUS, true));
        spending.finish();
        assert_eq!(admit(&spending).err(), Some(NotSent::Damaged));
        assert_eq!(records.last(), None);
        assert!(matches!(
            news.try_recv(),
            Ok(News::NotSent {
                why: NotSent::Damaged,
                ..
            })
        ));

        spending.change(|ledger| ledger.set_limit(limit));
        assert!(!spending.account().borrow().damaged);
        assert_eq!(records.last().unwrap().limit, limit);
        assert!(admit(&spending).is_ok());
    }
}

#[test]
fn cp26_code_inside_hides_behind_a_user_who_has_stopped_the_work() {
    // How many of the requests that broke off cost all that they can.
    let in_full = |patience: Duration, stopped_before: bool| {
        let records = Records::default();
        let (spending, _news) = Spending::with(Ledger::default(), records.keep(), patience);
        spending.change(|ledger| ledger.set_limit(Some(100 * DOLLAR)));
        let cut = |stops: bool| {
            let mut open = admit(&spending).unwrap();
            let most = spending.account().borrow().held;
            let before = spending.account().borrow().spent;
            // The clock may stand still between two calls.
            let tick = || {
                let now = Instant::now();
                while Instant::now() == now {}
            };
            if stops && stopped_before {
                spending.stopped();
                tick();
            }
            open.sent();
            if stops && !stopped_before {
                tick();
                spending.stopped();
            }
            drop(open);
            let spent = spending.account().borrow().spent;
            usize::from(spent - before == most)
        };
        // The three that a bad connection explains.
        assert_eq!(cut(false) + cut(false) + cut(false), 0);
        assert_eq!(cut(false), 1);
        (0..5).map(|_| cut(true)).sum::<usize>()
    };
    assert_eq!(in_full(PATIENCE, false), 0);
    // It was sent after the user had stopped the work, or broke off much later.
    assert_eq!(in_full(PATIENCE, true), 5);
    assert_eq!(in_full(Duration::ZERO, false), 5);
}

/// What a part gets is on the disk before there is a part, and not out of the limit if it could
/// not be written.
#[test]
fn cp34_killed_division_leaves_more_to_spend() {
    let records = Records::default();
    let (spending, _news) = Spending::new(Ledger::default(), records.keep());
    spending.change(|ledger| ledger.set_limit(Some(DOLLAR)));
    assert_eq!(spending.share(3), Ok(Some(DOLLAR / 4)));
    for given in [DOLLAR / 4, DOLLAR / 2] {
        assert_eq!(spending.give(DOLLAR / 4), Ok(()));
        // The next process begins with this.
        assert_eq!(records.last().map(|kept| kept.given), Some(given));
        assert_eq!(spending.account().borrow().given, given);
    }
    records.full.store(true, Ordering::Relaxed);
    assert_eq!(spending.give(DOLLAR / 4), Err(NotSent::NotKept));
    assert_eq!(spending.account().borrow().given, DOLLAR / 2);
    records.full.store(false, Ordering::Relaxed);
    assert_eq!(spending.give(DOLLAR / 4), Ok(()));
    spending.take_back(DOLLAR / 4);
    assert_eq!(records.last().map(|kept| kept.given), Some(DOLLAR / 2));
}

#[test]
fn cp32_stopped_aside_marks_the_main_run() {
    let records = Records::default();
    let (spending, _news) = Spending::with(Ledger::default(), records.keep(), PATIENCE);
    spending.change(|ledger| ledger.set_limit(Some(100 * DOLLAR)));
    let tick = || {
        let now = Instant::now();
        while Instant::now() == now {}
    };
    let cut = |aside: bool, stop: Option<bool>| {
        let mut open = admit(&spending).unwrap();
        if aside {
            open.mark_aside();
        }
        let most = spending.account().borrow().held;
        let before = spending.account().borrow().spent;
        open.sent();
        tick();
        match stop {
            Some(true) => spending.stopped_aside(),
            Some(false) => spending.stopped(),
            None => {}
        }
        drop(open);
        spending.account().borrow().spent - before == most
    };
    // Exhaust the three unstopped cuts.
    for _ in 0..3 {
        assert!(!cut(false, None));
    }
    assert!(cut(false, None));
    // Aborting the main run does not excuse a side question.
    assert!(cut(true, Some(false)));
    // Dropping a side question does not excuse the main run.
    assert!(cut(false, Some(true)));
    // A second side-question cut does not reuse the token consumed by the first.
    let records = Records::default();
    let (spending, _news) = Spending::with(Ledger::default(), records.keep(), PATIENCE);
    spending.change(|ledger| ledger.set_limit(Some(100 * DOLLAR)));
    let cut_main = || {
        let mut open = admit(&spending).unwrap();
        let most = spending.account().borrow().held;
        let before = spending.account().borrow().spent;
        open.sent();
        drop(open);
        spending.account().borrow().spent - before == most
    };
    for _ in 0..3 {
        assert!(!cut_main());
    }
    assert!(cut_main());
    let mut first = admit(&spending).unwrap();
    first.mark_aside();
    first.sent();
    let mut completed = admit(&spending).unwrap();
    completed.mark_aside();
    completed.sent();
    let mut second = admit(&spending).unwrap();
    second.mark_aside();
    second.sent();
    let most = spending.account().borrow().held / 3;
    tick();
    spending.stopped_aside();
    // A side question that finishes normally must not eat the dropped question's token.
    completed.feed(
        br#"{"type":"message","model":"claude-opus-5-5","usage":{"input_tokens":1,"output_tokens":1}}"#,
    );
    completed.whole();
    drop(completed);
    let before = spending.account().borrow().spent;
    drop(first);
    assert_ne!(spending.account().borrow().spent - before, most);
    let before = spending.account().borrow().spent;
    drop(second);
    assert_eq!(spending.account().borrow().spent - before, most);
}
