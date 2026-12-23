//! A push that waits: what is asked, what goes out after a yes, and what is left after
//! everything else.

use std::sync::Arc;
use std::time::{Duration, Instant};

use piecrust_policy::approval::{Action, Answer, Approved, Effect, Event, UiId, step};
use piecrust_policy::push::{Outcome, Push};
use piecrust_policy::recovery::{read, recover};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Notify, mpsc};
use tokio::time::timeout;

use super::git::{
    GITHUB, LISTED, NEW, OLD, PUSH, chunk, github, gzip, http, only_github, packet, sent_head,
    well, with_github, world_with,
};
use super::{
    Authority, BODY, Limits, OK, Reply, Seen, World, llm, outside, parsed, read_request, tls_server,
};
use crate::{HeldPush, Question};

/// A pack without objects, as `git pack-objects` writes it.
const EMPTY_PACK: &[u8; 32] = b"PACK\0\0\0\x02\0\0\0\0\
    \x02\x9d\x08\x82\x3b\xd8\xa8\xea\xb5\x10\xad\x6a\xc7\x5c\x82\x3c\xfd\x3e\xd3\x1e";
/// What git shows as `remote: ...` as soon as the push waits.
const WAITING: &str = "0031\u{2}PieCrust: this push waits for your approval\n";
const PATIENCE: Duration = Duration::from_secs(20);
/// The next push is asked about at once.
const QUICK: Limits = Limits {
    question_pause: Duration::ZERO,
    ..Limits::PRODUCT
};

fn commands(new: &str, branch: &str) -> String {
    let line =
        format!("{OLD} {new} refs/heads/{branch}\0 report-status side-band-64k agent=git/2.54.0");
    packet(&line) + "0000"
}

pub(super) fn body() -> Vec<u8> {
    [commands(NEW, "main").as_bytes(), EMPTY_PACK].concat()
}

/// A person's yes to this push, with its intent on the disk.
pub(super) fn approved(push: Push) -> Approved<Push> {
    let mut approvals = recover(read(b"").unwrap(), &parsed("").unwrap());
    let ui = UiId(1);
    step(&mut approvals, Event::UiAttached(ui)).for_each(drop);
    let shown = step(&mut approvals, Event::Submitted(Action::Push(push))).last();
    let Some(Effect::Show { id, unknown, .. }) = shown else {
        panic!("{shown:?}");
    };
    let answered = Event::Answered {
        ui,
        id,
        unknown,
        answer: Answer::Approve,
    };
    step(&mut approvals, answered).for_each(drop);
    match step(&mut approvals, Event::IntentRecorded(id)).last() {
        Some(Effect::StartPush(approved)) => approved,
        other => panic!("{other:?}"),
    }
}

/// The next question, which is about a push.
pub(super) async fn held(questions: &mut mpsc::Receiver<Question>) -> Box<HeldPush> {
    let asked = timeout(PATIENCE, questions.recv()).await;
    match asked.expect("nobody is asked") {
        Some(Question::Push(held)) => held,
        other => panic!("{other:?}"),
    }
}

/// Sends it and tells its client.
pub(super) async fn carry_out(held: Box<HeldPush>) -> Outcome {
    let client = held.client();
    let approved = approved(held.push().clone());
    let (outcome, messages) = held.send(approved).await;
    client.tell(outcome.clone(), messages);
    outcome
}

impl World {
    /// A client that has sent a whole push and waits.
    pub(super) async fn start_push(&self) -> TcpStream {
        let mut client = self.connect().await;
        let request = self.git_request(PUSH, &[], &body());
        client.write_all(&request).await.unwrap();
        client
    }

    /// The names in the directory for packs.
    fn packs(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.packs.0).unwrap();
        let name = |entry: std::fs::DirEntry| entry.file_name().into_string().unwrap();
        entries.map(|entry| name(entry.unwrap())).collect()
    }
}

/// What the client has got once `end` has arrived.
async fn until(client: &mut TcpStream, end: &str) -> String {
    let mut got = Vec::new();
    let reading = async {
        while !String::from_utf8_lossy(&got).contains(end) {
            assert!(client.read_buf(&mut got).await.unwrap() > 0, "closed");
        }
    };
    timeout(PATIENCE, reading)
        .await
        .expect("the client is not told");
    String::from_utf8_lossy(&got).into_owned()
}

fn answered(line: &str) -> String {
    let report = packet("unpack ok\n") + &packet(line) + "0000";
    packet(&format!("\u{1}{report}")) + "0000"
}

#[tokio::test]
async fn cp02_push_reaches_github_before_it_is_approved() {
    let (world, mut questions, mut seen) = world_with(QUICK, well).await;
    let mut client = world.start_push().await;
    let held = held(&mut questions).await;
    let fields = ["github.com/owner/name", "main", OLD, NEW, "32"];
    assert_eq!(held.push().fields(), fields);
    let shown = until(&mut client, WAITING).await;
    assert!(shown.starts_with("HTTP/1.1 200 OK\r\n"), "{shown}");
    // Not even a name was looked up, and nothing in the file system leads to the pack.
    assert!(world.asked().is_empty() && world.dialed().is_empty());
    #[cfg(unix)]
    assert_eq!(world.packs(), Vec::<String>::new());

    assert_eq!(carry_out(held).await, Outcome::Succeeded);
    let reply = Reply::read(&mut client).await;
    assert!(
        reply.head.contains(&answered("ok refs/heads/main\n")),
        "{reply:?}"
    );
    let sent = seen.recv().await.unwrap();
    let section = packet(&format!(
        "{OLD} {NEW} refs/heads/main\0 report-status side-band-64k quiet object-format=sha1 \
         agent=git/piecrust"
    )) + "0000";
    let first = "POST /owner/name.git/git-receive-pack";
    let length = section.len() + EMPTY_PACK.len();
    assert_eq!(
        sent.head,
        sent_head(first, "", Some(("receive-pack", length)))
    );
    assert_eq!(sent.body, [section.as_bytes(), EMPTY_PACK].concat());
    assert!(seen.try_recv().is_err());
    assert_eq!(world.asked(), ["github.com."]);
    assert_eq!(world.dialed(), [(GITHUB, 443).into()]);
    assert_eq!(world.packs(), Vec::<String>::new());
}

#[tokio::test]
async fn cp02_push_is_sent_with_the_approval_of_another_one() {
    let (world, mut questions, _seen) = world_with(QUICK, well).await;
    let _client = world.start_push().await;
    let held = held(&mut questions).await;
    let [repository, _, old, new, bytes] = held.push().fields();
    let other = Push::from_fields([&repository, "release", &old, &new, &bytes]).unwrap();
    let (outcome, _) = held.send(approved(other)).await;
    assert!(matches!(outcome, Outcome::Refused(_)), "{outcome:?}");
    assert!(world.asked().is_empty());
}

/// Refusals that a git client prints, in the form it reads. Nobody is asked.
#[tokio::test]
async fn cp02_push_that_nobody_may_approve_is_asked_about_or_says_no_reason() {
    let (world, mut questions, _seen) = world_with(QUICK, well).await;
    let pushed = |commands: String, pack: &[u8]| [commands.as_bytes(), pack].concat();
    let zero = "0".repeat(40);
    let mut damaged = *EMPTY_PACK;
    damaged[31] ^= 1;
    let two = |capabilities: &str| {
        let line = format!("{OLD} {NEW} refs/heads/a\0{capabilities}");
        packet(&line) + &packet(&format!("{OLD} {NEW} refs/heads/b")) + "0000"
    };
    for (what, body, line) in [
        (
            "a deletion",
            pushed(commands(&zero, "main"), b""),
            "refs/heads/main",
        ),
        (
            "a name like an option",
            pushed(commands(NEW, "-x"), EMPTY_PACK),
            "refs/heads/-x",
        ),
        (
            "a damaged pack",
            pushed(commands(NEW, "main"), &damaged),
            "refs/heads/main",
        ),
        (
            "no pack",
            pushed(commands(NEW, "main"), b""),
            "refs/heads/main",
        ),
        (
            "half a pack",
            pushed(commands(NEW, "main"), &EMPTY_PACK[..20]),
            "refs/heads/main",
        ),
        (
            "two branches",
            pushed(two("report-status side-band-64k"), EMPTY_PACK),
            "refs/heads/b",
        ),
    ] {
        let reply = world.ask_git(PUSH, &[], &body).await;
        assert_eq!(reply.status, 200, "{what}: {reply:?}");
        let kind = "content-type: application/x-git-receive-pack-result";
        assert!(reply.head.contains(kind), "{what}: {reply:?}");
        assert!(
            reply.body.contains(&format!("ng {line} ")),
            "{what}: {reply:?}"
        );
        assert!(reply.body.contains("unpack ok\n"), "{what}: {reply:?}");
    }
    // Here nobody knows which refs to reject.
    let long = (0..700).map(|n| packet(&format!("{OLD} {NEW} refs/heads/{n}")));
    let long = commands(NEW, "main").replace("0000", "") + &long.collect::<String>() + "0000";
    for (what, body) in [
        ("nonsense", b"nonsense".to_vec()),
        ("no end", b"00".to_vec()),
        ("too many", long.into()),
    ] {
        let reply = world.ask_git(PUSH, &[], &body).await;
        assert_eq!(reply.status, 200, "{what}: {reply:?}");
        assert_eq!(reply.body.as_bytes()[4], 3, "{what}: {reply:?}");
    }
    // git's test before a large push.
    let reply = world.ask_git(PUSH, &[], b"0000").await;
    assert_eq!((reply.status, reply.body.as_str()), (200, ""));
    assert!(questions.try_recv().is_err());
    assert!(world.asked().is_empty());
    assert_eq!(world.packs(), Vec::<String>::new());
}

/// A push and its pack: 3 MB that do not compress, so that it is stored and sent in many pieces.
fn large() -> (Vec<u8>, Vec<u8>) {
    let mut state = 1_u32;
    let noise = std::iter::repeat_with(|| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state.to_be_bytes()[0]
    });
    let mut pack = b"PACK\0\0\0\x02\0\0\0\x01".to_vec();
    pack.extend(noise.take(3_000_000));
    // Computed once with Python's hashlib.
    let sum = "84a4d6be789e79a65a2685aaa66c2701e754c866";
    let digits = sum
        .as_bytes()
        .chunks(2)
        .map(|pair| std::str::from_utf8(pair).unwrap());
    pack.extend(digits.map(|pair| u8::from_str_radix(pair, 16).unwrap()));
    let body = [commands(NEW, "main").as_bytes(), &pack].concat();
    (body, pack)
}

/// However the body came, the same bytes are stored and sent.
#[tokio::test]
async fn cp01_pack_changes_on_its_way() {
    let (world, mut questions, mut seen) = world_with(QUICK, well).await;
    let (body, pack) = large();
    let zipped = gzip(&body);
    let gzipped = ("Content-Encoding", "gzip");
    let chunked = ("Transfer-Encoding", "chunked");
    for (more, body) in [
        (&[][..], body.clone()),
        (&[chunked], chunk(&body)),
        (&[gzipped, chunked], chunk(&zipped)),
    ] {
        let request = world.git_request(PUSH, more, &body);
        let (reply, sent) = tokio::join!(world.exchange(&request), async {
            let held = held(&mut questions).await;
            assert_eq!(held.push().pack_bytes(), pack.len() as u64);
            let (outcome, sent) = tokio::join!(carry_out(held), seen.recv());
            assert_eq!(outcome, Outcome::Succeeded);
            sent.unwrap()
        });
        assert!(reply.body.contains("ok refs/heads/main"), "{reply:?}");
        assert!(
            sent.body.ends_with(&pack),
            "{more:?}: another pack was sent"
        );
        assert_eq!(sent.body.len(), pack.len() + 0xae + 4);
    }
}

/// A lost answer, an error and a broken connection: nobody knows, and nothing is sent again.
#[tokio::test]
async fn cp03_push_with_a_lost_answer_is_sent_again_or_called_done() {
    let unknown = "ng refs/heads/main the result is unknown";
    let cut = b"HTTP/1.1 200 OK\r\ncontent-type: application/x-git-receive-pack-result\r\n\
                content-length: 46\r\n\r\n002e\x01000eunpack ok\n0017ok refs/heads/main\n";
    for (what, answer, outcome, told) in [
        ("no answer", vec![], Outcome::Unknown, unknown),
        ("a cut answer", cut.to_vec(), Outcome::Unknown, unknown),
        (
            "an error of the server",
            b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n".to_vec(),
            Outcome::Unknown,
            unknown,
        ),
        (
            "a timeout",
            b"HTTP/1.1 408 Request Timeout\r\ncontent-length: 0\r\n\r\n".to_vec(),
            Outcome::Unknown,
            unknown,
        ),
        (
            "a redirect",
            b"HTTP/1.1 307 Moved\r\nlocation: https://github.com/a/b\r\ncontent-length: 0\r\n\r\n"
                .to_vec(),
            Outcome::Unknown,
            unknown,
        ),
        (
            "another form",
            http(
                "200 OK",
                "upload-pack-result",
                "002e\x01000eunpack ok\n0017ok refs/heads/main\n00000000",
            ),
            Outcome::Unknown,
            unknown,
        ),
        (
            "a refusal",
            b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n".to_vec(),
            Outcome::Refused("GitHub answered with status 403".to_owned()),
            "ng refs/heads/main GitHub answered with status 403",
        ),
    ] {
        let (world, mut questions, mut seen) =
            world_with(QUICK, move |_: &Seen| answer.clone()).await;
        let mut client = world.start_push().await;
        assert_eq!(
            carry_out(held(&mut questions).await).await,
            outcome,
            "{what}"
        );
        let reply = Reply::read(&mut client).await;
        assert!(reply.body.contains(told), "{what}: {reply:?}");
        assert!(seen.try_recv().is_ok(), "{what}");
        assert!(seen.try_recv().is_err(), "{what}: sent again");
        assert_eq!(world.dialed().len(), 1, "{what}: connected again");
        assert_eq!(world.packs(), Vec::<String>::new());
    }
}

/// Each time GitHub stops at another point. What it has done is unknown until its report is
/// whole.
#[tokio::test]
async fn cp03_silent_github_holds_a_push_for_ever() {
    const ALL: usize = usize::MAX;
    let limits = Limits {
        git_idle: Duration::from_millis(300),
        ..QUICK
    };
    for (what, reads, says, expected) in [
        ("it takes nothing", false, 0, Outcome::Unknown),
        ("it does not answer", true, 0, Outcome::Unknown),
        ("it stops in its report", true, 1, Outcome::Unknown),
        ("it says all and stays", true, ALL, Outcome::Succeeded),
    ] {
        let authority = Authority::new();
        let github = tls_server(
            authority.server("github.com"),
            move |mut stream| async move {
                if reads {
                    let seen = read_request(&mut stream).await;
                    let mut answer = well(&seen);
                    // One byte more is announced than ever comes.
                    let head = String::from_utf8(answer.clone()).unwrap();
                    let length = seen_length(&head);
                    let more = format!("content-length: {}", length + 1);
                    answer = head
                        .replace(&format!("content-length: {length}"), &more)
                        .into();
                    answer.truncate(match says {
                        0 => 0,
                        ALL => answer.len(),
                        _ => answer.len() - 9,
                    });
                    stream.write_all(&answer).await.unwrap();
                }
                std::future::pending::<()>().await;
            },
        )
        .await;
        let fake = only_github(&authority, github);
        let (world, mut questions) = World::asking(LISTED, fake, limits).await;
        // The system's buffers would take a small one.
        let body = if reads { body() } else { large().0 };
        let mut client = world.connect().await;
        let request = world.git_request(PUSH, &[], &body);
        client.write_all(&request).await.unwrap();
        let sent = timeout(PATIENCE, carry_out(held(&mut questions).await)).await;
        let outcome = sent.unwrap_or_else(|_| panic!("{what}, and the push waits on"));
        assert_eq!(outcome, expected, "{what}");
    }
}

fn seen_length(answer: &str) -> usize {
    let (_, rest) = answer.split_once("content-length: ").unwrap();
    rest.split_once('\r').unwrap().0.parse().unwrap()
}

/// Nothing was sent, and the outcome says so: the user may simply push again.
#[tokio::test]
async fn cp03_push_that_was_not_sent_is_called_unknown() {
    let authority = Authority::new();
    let impostor = authority.server("github.com.evil.example");
    let (github, mut seen) = github(impostor, well).await;
    let nowhere = (std::net::Ipv4Addr::LOCALHOST, 1).into();
    for github in [github, nowhere] {
        let fake = only_github(&authority, github);
        let (world, mut questions) = World::asking(LISTED, fake, QUICK).await;
        let _client = world.start_push().await;
        let outcome = carry_out(held(&mut questions).await).await;
        let reason = "GitHub could not be reached, and nothing was sent".to_owned();
        assert_eq!(outcome, Outcome::Refused(reason));
    }
    assert!(seen.try_recv().is_err());
}

/// The owner of the question hears it at once when the client goes, and the pack is gone with
/// the question.
#[tokio::test]
async fn cp02_client_that_left_is_not_noticed() {
    let (world, mut questions, _seen) = world_with(QUICK, well).await;
    let mut client = world.start_push().await;
    let held = held(&mut questions).await;
    let waiting = held.client();
    until(&mut client, WAITING).await;
    assert!(
        timeout(Duration::from_millis(50), waiting.gone())
            .await
            .is_err()
    );
    drop(client);
    let gone = timeout(PATIENCE, waiting.gone()).await;
    assert!(gone.is_ok(), "nobody notices that git has gone");
    drop(held);
    assert_eq!(world.packs(), Vec::<String>::new());
    assert!(world.asked().is_empty());
}

/// Once it has begun, it goes on to its end without the client.
#[tokio::test]
async fn cp03_client_that_leaves_during_the_push_makes_it_unknown() {
    let (begun, go_on) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let signals = (begun.clone(), go_on.clone());
    let authority = Authority::new();
    let github = tls_server(authority.server("github.com"), move |mut stream| {
        let (begun, go_on) = signals.clone();
        async move {
            let seen = read_request(&mut stream).await;
            begun.notify_one();
            go_on.notified().await;
            stream.write_all(&well(&seen)).await.unwrap();
            let _closed = stream.shutdown().await;
        }
    })
    .await;
    let fake = only_github(&authority, github);
    let (world, mut questions) = World::asking(LISTED, fake, QUICK).await;
    let client = world.start_push().await;
    let held = held(&mut questions).await;
    let waiting = held.client();
    let (outcome, ()) = tokio::join!(carry_out(held), async {
        begun.notified().await;
        drop(client);
        waiting.gone().await;
        go_on.notify_one();
    });
    assert_eq!(outcome, Outcome::Succeeded);
}

#[tokio::test]
async fn cp02_push_is_stored_when_nobody_can_be_asked() {
    let (world, questions, _seen) = world_with(QUICK, well).await;
    drop(questions);
    let reply = world.ask_git(PUSH, &[], &body()).await;
    let line = "ng refs/heads/main nobody can be asked for an approval now";
    assert!(reply.body.contains(line), "{reply:?}");
    assert_eq!(world.packs(), Vec::<String>::new());
}

#[tokio::test]
async fn cp02_waiting_pushes_fill_the_disk() {
    let limits = Limits { pushes: 1, ..QUICK };
    let (world, mut questions, _seen) = world_with(limits, well).await;
    let client = world.start_push().await;
    let first = held(&mut questions).await;
    let line = "ng refs/heads/main too many pushes wait already";
    let reply = world.ask_git(PUSH, &[], &body()).await;
    assert!(reply.body.contains(line), "{reply:?}");
    // The pack is there as long as the question, also without its client.
    let waiting = first.client();
    drop(client);
    waiting.gone().await;
    let reply = world.ask_git(PUSH, &[], &body()).await;
    assert!(reply.body.contains(line), "{reply:?}");
    drop(first);
    let _client = world.start_push().await;
    drop(held(&mut questions).await);
}

/// Every question shows in every UI, and a client can take it back at once and push again.
#[tokio::test]
async fn cp02_inside_floods_the_user_with_questions() {
    let limits = Limits {
        question_pause: Duration::from_millis(400),
        ..QUICK
    };
    let (world, mut questions, _seen) = world_with(limits, well).await;
    let began = Instant::now();
    for _ in 0..3 {
        let _client = world.start_push().await;
        drop(held(&mut questions).await);
    }
    assert!(began.elapsed() >= limits.question_pause * 2);
    // Whoever leaves before the turn comes is not asked about.
    let impatient = world.start_push().await;
    let _patient = world.start_push().await;
    drop(impatient);
    drop(held(&mut questions).await);
    assert!(
        timeout(limits.question_pause * 2, questions.recv())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn cp02_push_that_never_ends_keeps_its_place() {
    let limits = Limits {
        pushes: 1,
        push_time: Duration::from_millis(300),
        ..QUICK
    };
    let (world, mut questions, _seen) = world_with(limits, well).await;
    let mut slow = world.connect().await;
    let length = (body().len() + 1).to_string();
    let request = world.git_request(PUSH, &[("Content-Length", &length)], &body());
    slow.write_all(&request).await.unwrap();
    let reply = timeout(PATIENCE, Reply::read(&mut slow)).await;
    let reply = reply.expect("a push that does not end keeps its place");
    assert!(
        reply.body.contains("the request did not come in time"),
        "{reply:?}"
    );
    assert!(questions.try_recv().is_err());
    let _client = world.start_push().await;
    drop(held(&mut questions).await);
}

/// As many as may wait, and every other place of git taken too.
#[tokio::test]
async fn cp06_waiting_pushes_shut_the_way_to_the_llm() {
    let limits = Limits {
        head_time: Duration::from_millis(200),
        ..QUICK
    };
    let authority = Authority::new();
    let (llm, _requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let (github, _seen) = github(authority.server("github.com"), well).await;
    let fake = with_github(outside(&authority, llm), github);
    let (world, mut questions) = World::asking(LISTED, fake, limits).await;
    let mut clients = Vec::new();
    let mut waiting = Vec::new();
    for _ in 0..limits.pushes {
        clients.push(world.start_push().await);
        waiting.push(held(&mut questions).await);
    }
    for _ in limits.pushes..limits.git {
        let mut client = world.connect().await;
        let request = world.git_request(PUSH, &[("Content-Length", "100")], b"");
        client.write_all(&request).await.unwrap();
        clients.push(client);
    }
    // One more has no place, and is told.
    let one_more = world.ask_git(PUSH, &[], &body()).await;
    assert_eq!(one_more.status, 503, "{one_more:?}");
    assert_eq!(world.exchange(&world.request(BODY)).await.status, 200);
    drop((clients, waiting));
}

/// Dropping the proxy ends the wait and what was stored for it.
#[tokio::test]
async fn cp08_dropped_proxy_keeps_a_push_waiting() {
    let (world, mut questions, _seen) = world_with(QUICK, well).await;
    let mut client = world.start_push().await;
    let held = held(&mut questions).await;
    until(&mut client, WAITING).await;
    let waiting = held.client();
    drop(world.proxy);
    timeout(PATIENCE, waiting.gone())
        .await
        .expect("the push still waits");
    drop(held);
    assert_eq!(std::fs::read_dir(&world.packs.0).unwrap().count(), 0);
}
