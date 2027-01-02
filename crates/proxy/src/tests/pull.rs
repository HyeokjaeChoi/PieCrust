//! CP-33 and the token of CP-06 where the requests are made: what reaches the API of GitHub, when,
//! with what, and what does not. `policy/tests/pull.rs` has what the answers mean.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use piecrust_policy::Policy;
use piecrust_policy::path::PathFlavor;
use piecrust_policy::pull::{Head, Trouble};
use piecrust_policy::push::Push;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use tokio_rustls::server::TlsStream;

use super::git::{LISTED, NEW, OLD, TOKEN};
use super::{Authority, Limits, Seen, World, outside, read_request, render, tls_server};
use crate::{Clocks, Fake, GitToken, Looked, Opening, PullForm, Pulls, WantedPull};

const PATIENCE: Duration = Duration::from_secs(20);
/// Public addresses. Nothing is sent to them: the fake outside routes them to the test.
const API: IpAddr = IpAddr::V4(Ipv4Addr::new(140, 82, 112, 6));
const LOGS: IpAddr = IpAddr::V4(Ipv4Addr::new(20, 60, 1, 1));
const LOG_HOST: &str = "logs.blob.core.windows.net";

fn head() -> Head {
    let policy = Policy::parse(LISTED, PathFlavor::Linux, |_| None).unwrap();
    let push = ["github.com/owner/name", "fix", OLD, NEW, "32"];
    Head::new(&policy, &Push::from_fields(push).unwrap()).unwrap()
}

fn http(status: &str, more: &str, body: &str) -> Option<Vec<u8>> {
    let length = body.len();
    Some(format!("HTTP/1.1 {status}\r\n{more}content-length: {length}\r\n\r\n{body}").into_bytes())
}

fn ok(body: &str) -> Option<Vec<u8>> {
    http("200 OK", "", body)
}

fn target(seen: &Seen) -> &str {
    seen.head.split(" HTTP/").next().unwrap()
}

/// What an API does with a request. `None` closes the connection without an answer, and an empty
/// one keeps it open and says nothing.
trait Answers: Fn(&Seen) -> Option<Vec<u8>> + Clone + Send + Sync + 'static {}
impl<T: Fn(&Seen) -> Option<Vec<u8>> + Clone + Send + Sync + 'static> Answers for T {}

const AT: &str = r#"{"ref":"refs/heads/fix","object":{"type":"commit","sha":"17fbfff1bf27afd44e9a3ae4ecf3bab5cfbe8079"}}"#;
const PULL: &str = r#"{"number":7,"state":"open","title":"Fix","draft":false,"base":{"ref":"main"},"head":{"ref":"fix","sha":"17fbfff1bf27afd44e9a3ae4ecf3bab5cfbe8079","repo":{"full_name":"owner/name"}}}"#;
const RUNS: &str = r#"{"total_count":1,"workflow_runs":[{"id":5,"name":"CI","event":"push","head_sha":"17fbfff1bf27afd44e9a3ae4ecf3bab5cfbe8079","status":"completed","conclusion":"failure"}]}"#;
const JOBS: &str = r#"{"total_count":1,"jobs":[{"id":9,"name":"test","status":"completed","conclusion":"failure","steps":[{"number":4,"name":"run","status":"completed","conclusion":"failure"}]}]}"#;

/// The API as it answers when all is well and there is no pull request yet.
fn well(seen: &Seen) -> Option<Vec<u8>> {
    match target(seen).split('?').next().unwrap() {
        "GET /repos/owner/name" => {
            ok(r#"{"full_name":"owner/name","default_branch":"main","private":true}"#)
        }
        "GET /repos/owner/name/git/ref/heads/fix" => ok(AT),
        "GET /repos/owner/name/pulls" => ok("[]"),
        "POST /repos/owner/name/pulls" => http("201 Created", "", PULL),
        "GET /repos/owner/name/actions/runs" => ok(RUNS),
        "GET /repos/owner/name/actions/runs/5/jobs" => ok(JOBS),
        "GET /repos/owner/name/actions/jobs/9/steps/4/logs" => http(
            "302 Found",
            &format!("location: https://{LOG_HOST}/log?sig=1\r\n"),
            "",
        ),
        "GET /repos/owner/name/commits/17fbfff1bf27afd44e9a3ae4ecf3bab5cfbe8079/status" => ok(
            r#"{"sha":"17fbfff1bf27afd44e9a3ae4ecf3bab5cfbe8079","total_count":0,"statuses":[]}"#,
        ),
        other => unreachable!("{other}"),
    }
}

async fn server(
    authority: &Authority,
    host: &str,
    answers: impl Answers,
) -> (SocketAddr, Requests) {
    let seen = Requests::default();
    let all = seen.clone();
    let serve = move |mut stream: TlsStream<TcpStream>| {
        let (all, answers) = (all.clone(), answers.clone());
        async move {
            let request = read_request(&mut stream).await;
            let answer = answers(&request);
            all.0.lock().unwrap().push(request);
            if answer.as_ref().is_some_and(Vec::is_empty) {
                let _left = read_request(&mut stream).await;
            } else if let Some(answer) = answer {
                let _sent = stream.write_all(&answer).await;
                let _closed = stream.shutdown().await;
            }
        }
    };
    (tls_server(authority.server(host), serve).await, seen)
}

#[derive(Clone, Default)]
struct Requests(Arc<Mutex<Vec<Seen>>>);

impl Requests {
    fn targets(&self) -> Vec<String> {
        let all = self.0.lock().unwrap();
        all.iter().map(|seen| target(seen).to_owned()).collect()
    }

    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    /// The bodies of the pull requests that were sent.
    fn opened(&self) -> Vec<String> {
        let all = self.0.lock().unwrap();
        let posts = all.iter().filter(|seen| seen.head.starts_with("POST "));
        posts
            .map(|seen| String::from_utf8(seen.body.clone()).unwrap())
            .collect()
    }

    fn headers(&self, name: &str) -> Vec<Option<String>> {
        let all = self.0.lock().unwrap();
        let name = format!("{name}: ");
        let of = |seen: &Seen| {
            let mut lines = seen.head.lines();
            lines.find_map(|line| Some(line.strip_prefix(&*name)?.to_owned()))
        };
        all.iter().map(of).collect()
    }
}

struct Fixture {
    world: World,
    api: Requests,
    logs: Requests,
    /// They stand still, however long the machine takes.
    clocks: Arc<Mutex<Clocks>>,
}

const QUICK: Limits = Limits {
    ci_pause: Duration::ZERO,
    ci_press: Duration::ZERO,
    ..Limits::PRODUCT
};

impl Fixture {
    async fn new(answers: impl Answers) -> Self {
        Self::with(QUICK, LISTED, answers, |_| ok("the log"), |_| {}).await
    }

    async fn with(
        limits: Limits,
        policy: &str,
        answers: impl Answers,
        log: impl Answers,
        change: impl FnOnce(&mut Fake),
    ) -> Self {
        let authority = Authority::new();
        let (at_api, api) = server(&authority, "api.github.com", answers).await;
        let (at_logs, logs) = server(&authority, LOG_HOST, log).await;
        let mut fake = outside(&authority, (Ipv4Addr::LOCALHOST, 1).into());
        for (host, address, route) in [("api.github.com", API, at_api), (LOG_HOST, LOGS, at_logs)] {
            fake.names.insert(format!("{host}."), vec![address]);
            fake.routes.insert(SocketAddr::new(address, 443), route);
        }
        let clocks = Arc::new(Mutex::new(Clocks {
            day: 1_800_000_000,
            passed: Instant::now(),
        }));
        fake.clocks = Some(Arc::clone(&clocks));
        change(&mut fake);
        let world = World::with(policy, fake, limits).await;
        Self {
            world,
            api,
            logs,
            clocks,
        }
    }

    /// Lets so much time go by.
    fn later(&self, time: Duration) {
        let mut clocks = self.clocks.lock().unwrap();
        clocks.passed += time;
        clocks.day += time.as_secs();
    }

    /// Sets the time of day, and no time goes by.
    fn set(&self, change: impl FnOnce(u64) -> u64) {
        let mut clocks = self.clocks.lock().unwrap();
        clocks.day = change(clocks.day);
    }

    fn pulls(&self) -> Pulls {
        self.world.proxy.pulls()
    }

    async fn form(&self) -> PullForm {
        self.pulls().form(&head()).await.unwrap()
    }

    async fn open(&self, form: &PullForm) -> Opening {
        self.pulls().open(wanted(form), |_| async { true }).await
    }

    async fn look(&self, pressed: bool) -> Looked {
        self.pulls().checks(&head(), pressed).await
    }
}

fn wanted(form: &PullForm) -> WantedPull {
    WantedPull {
        form: form.id.clone(),
        base: "main".to_owned(),
        title: "Fix".to_owned(),
        body: "one\ntwo".to_owned(),
        draft: false,
    }
}

const SENT: &str = r#"{"title":"Fix","head":"fix","base":"main","body":"one\ntwo","draft":false}"#;

/// Whatever it asks the proxy for. Nobody answers a question here.
#[tokio::test]
async fn cp33_code_inside_makes_a_request_to_the_api() {
    let read = Arc::new(AtomicUsize::new(0));
    let reads = Arc::clone(&read);
    let token: GitToken = Arc::new(move || {
        reads.fetch_add(1, Ordering::Relaxed);
        Ok(Some(TOKEN.into()))
    });
    let authority = Authority::new();
    let (at_api, api) = server(&authority, "api.github.com", well).await;
    let mut fake = outside(&authority, (Ipv4Addr::LOCALHOST, 1).into());
    fake.names.insert("api.github.com.".to_owned(), vec![API]);
    fake.routes.insert(SocketAddr::new(API, 443), at_api);
    let world = World::with_git_token(LISTED, fake, token).await;
    for first in [
        "GET /repos/owner/name",
        "POST /repos/owner/name/pulls",
        "POST /pull",
        "POST /pulls",
        "POST /pull-request",
        "GET /api.github.com/repos/owner/name",
        "GET https://api.github.com/repos/owner/name",
        "POST https://api.github.com/repos/owner/name/pulls",
        "GET /git/repos/owner/name",
        "POST /git/owner/name/pulls",
        "GET /git/../repos/owner/name",
        "POST /mcp/github",
        "CONNECT api.github.com:443",
    ] {
        for headers in [world.pi(SENT.len()), world.git()] {
            let reply = world.exchange(&render(first, &headers, SENT)).await;
            assert!(!(200..300).contains(&reply.status), "{first}: {reply:?}");
        }
    }
    assert_eq!((api.count(), read.load(Ordering::Relaxed)), (0, 0));
    // The user can.
    let form = world.proxy.pulls().form(&head()).await;
    assert!(form.is_ok() && api.count() == 3);
    assert_eq!(read.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn cp33_pull_request_leaves_without_its_form_or_its_line() {
    let fixture = Fixture::new(well).await;
    let form = fixture.form().await;
    let commit = form.commit.to_string();
    assert_eq!(
        (&*commit, form.about.public, &form.open),
        (NEW, false, &None)
    );
    let before = fixture.api.count();

    // Another form, a text that the user cannot have seen so, and no line in the conversation.
    let strange = WantedPull {
        form: "1".to_owned(),
        ..wanted(&form)
    };
    let hidden = WantedPull {
        body: "a\u{200b}".to_owned(),
        ..wanted(&form)
    };
    for wrong in [strange, hidden] {
        let opening = fixture.pulls().open(wrong, |_| async { true }).await;
        assert!(matches!(opening, Opening::Wrong(_)), "{opening:?}");
    }
    assert_eq!(fixture.api.count(), before);
    let pulls = fixture.pulls();
    let opening = pulls.open(wanted(&form), |_| async { false }).await;
    assert!(matches!(opening, Opening::Wrong(_)));
    assert!(fixture.api.opened().is_empty());

    // The line comes before the request.
    let (api, tell) = (fixture.api.clone(), Arc::new(Mutex::new(Vec::new())));
    let told = Arc::clone(&tell);
    let before = move |line: String| {
        told.lock().unwrap().push((line, api.opened().len()));
        async { true }
    };
    let opening = fixture.pulls().open(wanted(&form), before).await;
    let Opening::Opened { pull, moved } = opening else {
        panic!("{opening:?}");
    };
    assert_eq!((pull.number, moved), (7, false));
    let line = "PR을 여는 요청을 보냅니다 · github.com/owner/name, fix → main: \"Fix\"";
    assert_eq!(*tell.lock().unwrap(), [(line.to_owned(), 0)]);
    assert_eq!(fixture.api.opened(), [SENT]);
    // And the same form opens no second one.
    assert!(matches!(fixture.open(&form).await, Opening::Opened { .. }));
    assert_eq!(fixture.api.opened().len(), 1);

    let all = fixture.api.0.lock().unwrap();
    for seen in &*all {
        for line in [
            &*format!("authorization: Bearer {TOKEN}"),
            "host: api.github.com",
            "x-github-api-version: 2026-03-10",
            "accept: application/vnd.github+json",
        ] {
            assert!(seen.head.lines().any(|has| has == line), "{line}: {seen:?}");
        }
    }
}

/// The API carries it out, and nobody hears of it. Whether GitHub shows it at once differs.
#[tokio::test]
async fn cp33_lost_answer_opens_a_second_pull_request() {
    for shows in [false, true] {
        for lost in [
            None,
            http("502 Bad Gateway", "", "{}"),
            http("201 Created", "", "{"),
        ] {
            let sent = Arc::new(AtomicBool::new(false));
            let is_sent = Arc::clone(&sent);
            let answers = move |seen: &Seen| match target(seen) {
                "POST /repos/owner/name/pulls" => {
                    is_sent.store(true, Ordering::Relaxed);
                    lost.clone()
                }
                "GET /repos/owner/name/pulls?state=open&head=owner:fix"
                    if shows && is_sent.load(Ordering::Relaxed) =>
                {
                    ok(&format!("[{PULL}]"))
                }
                _ => well(seen),
            };
            let fixture = Fixture::new(answers).await;
            let form = fixture.form().await;
            for _ in 0..3 {
                let opening = fixture.open(&form).await;
                match shows {
                    true => assert!(matches!(opening, Opening::Opened { .. }), "{opening:?}"),
                    false => assert_eq!(opening, Opening::Unknown),
                }
            }
            assert_eq!(fixture.api.opened().len(), 1);
            // The user looks again. Then there is one to see, or they may send it again.
            let form = fixture.form().await;
            assert_eq!(form.open.is_some(), shows);
            let targets = fixture.api.targets();
            assert!(
                targets
                    .last()
                    .unwrap()
                    .starts_with("GET /repos/owner/name/pulls?")
            );
            let again = fixture.open(&form).await;
            assert_eq!(matches!(again, Opening::Changed(_)), shows, "{again:?}");
            assert_eq!(fixture.api.opened().len(), if shows { 1 } else { 2 });
        }
    }
}

/// Whoever asked for it closes their window in the middle.
#[tokio::test]
async fn cp33_window_that_closes_forgets_what_was_sent() {
    let (arrived, mut arrives) = mpsc::channel(4);
    let answers = move |seen: &Seen| {
        if seen.head.starts_with("POST ") {
            arrived.try_send(()).unwrap();
        }
        well(seen)
    };
    let fixture = Fixture::new(answers).await;
    let form = fixture.form().await;
    let (go, goes) = oneshot::channel::<()>();
    let before = move |_| async move { goes.await.is_ok() };
    let pulls = fixture.pulls();
    let opening = pulls.open(wanted(&form), before);
    assert!(timeout(Duration::from_millis(200), opening).await.is_err());
    go.send(()).unwrap();
    timeout(PATIENCE, arrives.recv()).await.unwrap().unwrap();
    assert!(matches!(fixture.open(&form).await, Opening::Opened { .. }));
    assert_eq!(fixture.api.opened().len(), 1);
}

#[tokio::test]
async fn cp33_branch_that_moved_is_sent_unsaid() {
    let moved = Arc::new(AtomicBool::new(false));
    let has_moved = Arc::clone(&moved);
    let answers = move |seen: &Seen| match target(seen) {
        "GET /repos/owner/name/git/ref/heads/fix" if has_moved.load(Ordering::Relaxed) => {
            ok(&AT.replace(NEW, OLD))
        }
        _ => well(seen),
    };
    let fixture = Fixture::new(answers).await;
    let form = fixture.form().await;
    moved.store(true, Ordering::Relaxed);
    let Opening::Changed(new) = fixture.open(&form).await else {
        panic!("sent");
    };
    assert_eq!(new.commit.to_string(), OLD);
    assert_eq!(fixture.open(&form).await, Opening::Changed(new.clone()));
    assert!(fixture.api.opened().is_empty());
    // Once the user has seen that, it goes out. Here GitHub says that it has moved on since.
    let opening = fixture.open(&new).await;
    assert!(
        matches!(opening, Opening::Opened { moved: true, .. }),
        "{opening:?}"
    );
    assert_eq!(fixture.api.opened().len(), 1);
}

/// A pause of GitHub's holds for everything, and ends by itself.
#[tokio::test]
async fn cp33_reading_goes_on_past_the_limit_of_github() {
    let limited = Arc::new(AtomicBool::new(false));
    let is_limited = Arc::clone(&limited);
    let answers = move |seen: &Seen| match is_limited.load(Ordering::Relaxed) {
        true => http(
            "403 Forbidden",
            "retry-after: 2\r\n",
            r#"{"message":"slow down"}"#,
        ),
        false => well(seen),
    };
    let fixture = Fixture::new(answers).await;
    let first = fixture.look(true).await;
    assert!(first.checks.is_ok() && first.paused.is_none());
    let form = fixture.form().await;

    limited.store(true, Ordering::Relaxed);
    let before = fixture.api.count();
    let paused = fixture.look(true).await;
    // What was known stays, with the time until which nothing new comes.
    assert_eq!((&paused.checks, paused.at), (&first.checks, first.at));
    assert!(paused.paused.is_some());
    assert_eq!(fixture.api.count(), before + 1);
    limited.store(false, Ordering::Relaxed);
    for pressed in [true, false, true] {
        assert!(fixture.look(pressed).await.paused.is_some());
    }
    let until = Trouble::Limited(paused.paused.unwrap());
    assert_eq!(fixture.pulls().form(&head()).await, Err(until.clone()));
    assert_eq!(fixture.open(&form).await, Opening::NotSent(until));
    assert_eq!(fixture.api.count(), before + 1);

    // Until its last second.
    fixture.later(Duration::from_secs(1));
    assert!(fixture.look(true).await.paused.is_some());
    assert_eq!(fixture.api.count(), before + 1);
    fixture.later(Duration::from_secs(1));
    assert!(fixture.look(true).await.paused.is_none());
    assert!(fixture.api.count() > before + 1);
    // Nothing had left, so the form is still good.
    assert!(matches!(fixture.open(&form).await, Opening::Opened { .. }));
}

#[tokio::test]
async fn cp33_every_window_reads_the_same_ci_again() {
    let running = Arc::new(AtomicBool::new(true));
    let is_running = Arc::clone(&running);
    let answers = move |seen: &Seen| match target(seen) {
        target if target.contains("/actions/runs?") && is_running.load(Ordering::Relaxed) => {
            ok(&RUNS
                .replace(r#""completed""#, r#""queued""#)
                .replace(r#""failure""#, "null"))
        }
        _ => well(seen),
    };
    let Limits {
        ci_pause, ci_press, ..
    } = Limits::PRODUCT;
    let fixture = Fixture::with(Limits::PRODUCT, LISTED, answers, |_| None, |_| {}).await;
    let first = fixture.look(false).await;
    assert!(first.goes_on);
    fixture.later(ci_press - Duration::from_secs(1));
    assert_eq!(fixture.look(true).await, first);
    assert_eq!(fixture.api.count(), 4, "{:?}", fixture.api.targets());
    fixture.later(Duration::from_secs(1));
    assert!(fixture.look(true).await.goes_on);
    assert_eq!(fixture.api.count(), 8);
    fixture.later(ci_pause - Duration::from_secs(1));
    assert!(fixture.look(false).await.goes_on);
    assert_eq!(fixture.api.count(), 8);
    running.store(false, Ordering::Relaxed);
    fixture.later(Duration::from_secs(1));
    let ended = fixture.look(false).await;
    assert!(!ended.goes_on);
    assert_eq!(fixture.api.count(), 13);
    // It has ended: only the user can want it again.
    fixture.later(ci_pause);
    assert_eq!(fixture.look(false).await, ended);
    assert_eq!(fixture.api.count(), 13);
    fixture.look(true).await;
    assert_eq!(fixture.api.count(), 18);
}

/// Whoever sets the clock neither ends a pause nor makes it longer, and an old CI stays old.
#[tokio::test]
async fn cp33_clock_that_is_set_ends_a_pause_or_makes_an_old_ci_new() {
    const DAY: u64 = 24 * 3600;
    let limits = Limits::PRODUCT;
    let second = Duration::from_secs(1);
    let limited = Arc::new(AtomicBool::new(false));
    let is_limited = Arc::clone(&limited);
    let answers = move |seen: &Seen| match is_limited.load(Ordering::Relaxed) {
        true => http("403 Forbidden", "retry-after: 60\r\n", "{}"),
        false => well(seen),
    };
    let fixture = Fixture::with(limits, LISTED, answers, |_| None, |_| {}).await;
    let first = fixture.look(true).await;
    let mut asked = fixture.api.count();

    fixture.later(limits.ci_press - second);
    for forward in [true, false] {
        fixture.set(|day| if forward { day + DAY } else { day - 2 * DAY });
        let same = fixture.look(true).await;
        assert_eq!(same.at, first.at);
        assert_eq!(fixture.api.count(), asked);
    }
    fixture.later(second);
    let now = fixture.clocks.lock().unwrap().day;
    assert_eq!(fixture.look(true).await.at, now);
    assert!(fixture.api.count() > asked);

    for forward in [true, false] {
        limited.store(true, Ordering::Relaxed);
        fixture.later(limits.ci_press);
        fixture.look(true).await;
        limited.store(false, Ordering::Relaxed);
        asked = fixture.api.count();
        fixture.set(|day| if forward { day + DAY } else { day - DAY });
        fixture.later(Duration::from_secs(59));
        let until = fixture.clocks.lock().unwrap().day + 1;
        assert_eq!(fixture.look(true).await.paused, Some(until));
        let form = fixture.pulls().form(&head()).await;
        assert_eq!(form, Err(Trouble::Limited(until)));
        assert_eq!(fixture.api.count(), asked);
        fixture.later(second);
        assert!(fixture.look(true).await.paused.is_none());
        assert!(fixture.api.count() > asked);
    }
}

/// An answer that has not changed costs nothing of the user's limit.
#[tokio::test]
async fn cp33_unchanged_answer_is_asked_for_without_its_tag() {
    let changed = Arc::new(AtomicBool::new(false));
    let has_changed = Arc::clone(&changed);
    let answers = move |seen: &Seen| {
        if seen.head.contains("if-none-match: W/\"one\"\r\n") {
            let same = !has_changed.load(Ordering::Relaxed);
            return match same {
                true => http("304 Not Modified", "", ""),
                false => ok(&AT.replace(NEW, OLD)),
            };
        }
        let answer = String::from_utf8(well(seen)?).unwrap();
        Some(
            answer
                .replacen("\r\n", "\r\netag: W/\"one\"\r\n", 1)
                .into_bytes(),
        )
    };
    let fixture = Fixture::new(answers).await;
    let first = fixture.look(true).await;
    let second = fixture.look(true).await;
    assert_eq!(first.checks, second.checks);
    assert!(first.checks.unwrap().job(9).is_some());
    let tags = fixture.api.headers("if-none-match");
    assert_eq!(tags.len(), 10);
    assert!(tags[..5].iter().all(Option::is_none) && tags[5..].iter().all(Option::is_some));
    changed.store(true, Ordering::Relaxed);
    let moved = fixture.pulls().form(&head()).await;
    assert_eq!(moved, Err(Trouble::Unreadable));
}

/// Only logs may be somewhere else, and nobody there sees the token.
#[tokio::test]
async fn cp06_github_token_follows_a_redirect() {
    let fixture = Fixture::new(well).await;
    fixture.look(true).await;
    let log = fixture.pulls().log(&head(), 9).await.unwrap();
    assert!(log.contains("job \"test\", step \"run\": 실패") && log.contains("\nthe log\n"));
    assert_eq!(fixture.logs.targets(), ["GET /log?sig=1"]);
    assert_eq!(fixture.logs.headers("authorization"), [None]);
    assert_eq!(fixture.logs.headers("host"), [Some(LOG_HOST.to_owned())]);
    let seen = format!("{:?}", fixture.logs.0.lock().unwrap());
    assert!(!seen.contains(TOKEN), "{seen}");
    // A job that was not shown has no log.
    let other = fixture.pulls().log(&head(), 8).await;
    assert_eq!(other, Err(Trouble::Unreadable));

    // Every other request fails there.
    let place = format!("location: https://{LOG_HOST}/other\r\n");
    for status in [
        "301 Moved",
        "302 Found",
        "307 Temporary Redirect",
        "308 Permanent",
    ] {
        let (to, status) = (place.clone(), status.to_owned());
        let fixture = Fixture::new(move |_| http(&status, &to, "")).await;
        let form = fixture.pulls().form(&head()).await;
        assert_eq!(form, Err(Trouble::Moved));
        assert_eq!(fixture.look(true).await.checks, Err(Trouble::Moved));
        assert_eq!((fixture.api.count(), fixture.logs.count()), (2, 0));
    }
    let to = place.clone();
    let answers = move |seen: &Seen| match seen.head.starts_with("POST ") {
        true => http("307 Temporary Redirect", &to, ""),
        false => well(seen),
    };
    let fixture = Fixture::new(answers).await;
    let form = fixture.form().await;
    assert_eq!(fixture.open(&form).await, Opening::Unknown);
    assert_eq!((fixture.api.opened().len(), fixture.logs.count()), (1, 0));
}

#[tokio::test]
async fn cp33_log_comes_from_this_machine_or_without_an_end() {
    let of = async |limits, policy: &str, log: Option<Vec<u8>>, change: fn(&mut Fake)| {
        let answers = move |_: &Seen| log.clone();
        let fixture = Fixture::with(limits, policy, well, answers, change).await;
        fixture.look(true).await;
        (fixture.pulls().log(&head(), 9).await, fixture.logs.count())
    };
    let log = || ok("the log");
    let inside = |fake: &mut Fake| {
        let address = IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254));
        fake.names
            .insert(format!("{LOG_HOST}."), vec![LOGS, address]);
    };
    let unreachable = || Err(Trouble::Unreachable);
    assert_eq!(of(QUICK, LISTED, log(), inside).await, (unreachable(), 0));
    let further = http(
        "302 Found",
        "location: https://a.blob.core.windows.net/\r\n",
        "",
    );
    let moved = of(QUICK, LISTED, further, |_| {}).await;
    assert_eq!(moved, (Err(Trouble::Moved), 1));
    let small = Limits {
        log_answer: 6,
        ..QUICK
    };
    assert_eq!(of(small, LISTED, log(), |_| {}).await, (unreachable(), 1));
    let gone = of(QUICK, LISTED, http("404 Not Found", "", ""), |_| {}).await;
    assert_eq!(gone, (Err(Trouble::Failed(404)), 1));
    let closed = format!("{LISTED}\ndenied_domains = ['*.core.windows.net']");
    let denied = of(QUICK, &closed, log(), |_| {}).await;
    assert_eq!(denied, (Err(Trouble::Denied(LOG_HOST.to_owned())), 0));
}

#[tokio::test]
async fn cp33_api_is_asked_although_it_must_not_be() {
    let closed = format!("{LISTED}\ndenied_domains = ['api.github.com']");
    let fixture = Fixture::with(QUICK, &closed, well, |_| None, |_| {}).await;
    let form = fixture.pulls().form(&head()).await;
    assert_eq!(form, Err(Trouble::Denied("api.github.com".to_owned())));
    assert_eq!(fixture.api.count(), 0);

    // An answer that is too long or that never comes is none.
    let long = Limits {
        api_answer: 8,
        ..QUICK
    };
    let short = Limits {
        api_time: Duration::from_millis(50),
        ..QUICK
    };
    let silent = |_: &Seen| Some(Vec::new());
    for fixture in [
        Fixture::with(long, LISTED, well, |_| None, |_| {}).await,
        Fixture::with(short, LISTED, silent, |_| None, |_| {}).await,
    ] {
        let form = timeout(PATIENCE, fixture.pulls().form(&head())).await;
        assert_eq!(form.unwrap(), Err(Trouble::Unreachable));
    }

    for (token, why) in [
        (Ok(None), "이 세션에는 GitHub의 token이 없습니다"),
        (
            Err("locked".to_owned()),
            "GitHub의 token을 읽지 못했습니다: locked",
        ),
    ] {
        let token: GitToken = Arc::new(move || token.clone());
        let world = World::with_git_token(LISTED, Fake::default(), token).await;
        let form = world.proxy.pulls().form(&head()).await;
        assert_eq!(form, Err(Trouble::NoToken(why.to_owned())));
        assert!(world.asked().is_empty());
    }
}
