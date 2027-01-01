//! CP-09 for a whole session: a harness that breaks the protocol does not hold it.

use std::fs::{self, File};
use std::future::{Future, poll_fn};
use std::path::Path;
use std::pin::pin;
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Wake, Waker};
use std::time::{Duration, Instant};

use piecrust_boundary::Ended;
use piecrust_core::{Item, Session, Turn};
use piecrust_testkit::CountingAllocator;
use tokio::sync::watch;

use super::cp08::harness;
use super::fixture::{
    NO_GIT, PATIENCE, Place, Root, Tried, check, on_runtime, outside, said, same,
};

/// The last of PieCrust's own words.
fn last(session: &Session) -> String {
    let last = session.transcript().iter().last();
    match last.map(|(_, item)| item) {
        Some(Item::Announcement(text)) => text.as_str().to_owned(),
        other => format!("{other:?}"),
    }
}

/// The number behind this name in what a system says about a process.
fn number(text: &str, name: &str, unit: &str) -> Tried<u64> {
    let mut lines = text.lines();
    let number = lines.find_map(|line| line.trim().strip_prefix(name)?.trim().strip_suffix(unit));
    let number = number.and_then(|number| number.parse().ok());
    number.ok_or_else(|| format!("no {name} in {text}"))
}

fn flooded(session: &Session) -> bool {
    let mut items = session.transcript().iter();
    items.any(|(_, item)| matches!(item, Item::Answer(..)))
}

/// The first argument of the process that the records below flood.
pub(crate) const FLOODED: &str = "be-flooded";

/// A process of its own: what the tests before this one left with the allocator is not its memory.
#[expect(
    clippy::disallowed_methods,
    reason = "a test has to run in a process of its own"
)]
pub(crate) fn cp09_flood_of_large_records_holds_up_the_process_or_fills_its_memory() -> Tried {
    let mut flooded = Command::new(std::env::current_exe().map_err(said)?);
    let status = flooded.arg(FLOODED).status().map_err(said)?;
    check(status.success(), "the flooded process", status)
}

/// Records of 15 MB: some, a rest, and then more without end. Everything else in the process has
/// to go on: the proxy, and whoever draws the session.
pub(crate) fn be_flooded() -> Tried {
    const PARTS: u64 = 15;
    const BEFORE_REST: u64 = 6;
    /// The transcript and the buffer for lines, each up to 16 MiB. What grows doubles its room, so
    /// each may take twice that. A process that keeps the records before the rest has 90 MB more.
    const AT_REST: isize = 4 * (16 << 20);
    /// One that is worked through, one that waits, and one that is read and has no place to wait.
    const AHEAD: u64 = 3;
    let root = Root::new()?;
    let node = harness(
        &root,
        r#"read -r prompt
        started
        exec perl -e '
            my $part = q({"type":"text","text":") . "x" x 1000000 . q("});
            my $message = q({"role":"assistant","stopReason":"stop","content":[) . join(",", ($part) x 15) . "]}";
            open my $written, ">", "written" or die;
            $| = 1;
            sub record {
                print qq({"type":"message_end","message":$message}\n);
                syswrite $written, "x";
            }
            record() for 1 .. 6;
            select undef, undef, undef, 0.01 until -e "go";
            record() while 1'"#,
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        let before = CountingAllocator::held();
        open.submit("go on").await?;
        let mut session = open.handle.session();
        session.wait_for(flooded).await.map_err(said)?;

        let begin = Instant::now();
        let mut beat = tokio::time::interval(Duration::from_millis(5));
        let mut rounds = 0;
        let mut look = async || {
            rounds += 1;
            beat.tick().await;
            // In this order, so that a late look finds fewer ahead and never more.
            let written = fs::metadata(place.path("ws/written")).map_err(said)?.len();
            let session = open.handle.session().borrow().clone();
            let taken = records(&session) / PARTS;
            let ahead = written.saturating_sub(taken);
            check(ahead <= AHEAD, "records that wait in the process", ahead)?;
            Ok::<_, String>(taken)
        };
        while look().await? < BEFORE_REST {}
        // Whoever is done with the last record lets go of it, however late. A record that is kept
        // stays.
        let until = Instant::now() + PATIENCE;
        loop {
            let held = CountingAllocator::held() - before;
            if held < AT_REST {
                break;
            }
            check(Instant::now() < until, "bytes held at rest", held)?;
            look().await?;
        }
        fs::write(place.path("ws/go"), "").map_err(said)?;
        while look().await? < BEFORE_REST + 2 {}
        let round = begin.elapsed() / rounds;
        check(
            round < Duration::from_millis(100),
            "a look at the session takes",
            round,
        )?;

        let most = most_memory().await?;
        check(most < 300_000_000, "the most memory", most)?;
        open.end().await.map(drop)
    })
}

/// The most memory that this process has had so far, in bytes.
async fn most_memory() -> Tried<u64> {
    if cfg!(target_os = "linux") {
        let status = fs::read_to_string("/proc/self/status").map_err(said)?;
        return Ok(number(&status, "VmHWM:", " kB")? * 1024);
    }
    let id = std::process::id().to_string();
    let look = move || {
        let arguments = ["-f", "bytes", "-p", &id];
        outside("/usr/bin/footprint", &arguments, Path::new("/"))
    };
    let footprint = tokio::task::spawn_blocking(look).await.map_err(said)??;
    number(&footprint, "phys_footprint_peak:", " B")
}

/// How many records the session has taken in.
fn records(session: &Session) -> u64 {
    let transcript = session.transcript();
    transcript.forgotten() + transcript.iter().count() as u64
}

/// Looks at the session on the thread that answers, at the moment of the answer. The thread of
/// the test may wake much later on a busy machine, and the loop goes on meanwhile.
struct AtAnswer {
    session: watch::Receiver<Session>,
    seen: OnceLock<u64>,
    test: Waker,
}

impl Wake for AtAnswer {
    fn wake(self: Arc<Self>) {
        let _first = self.seen.set(records(&self.session.borrow()));
        self.test.wake_by_ref();
    }
}

/// The records that the session takes in while `command` waits for its answer.
async fn records_before(session: &watch::Receiver<Session>, command: impl Future) -> u64 {
    let mut command = pin!(command);
    let mut sent = None;
    poll_fn(|context| {
        // Held over the first poll, which sends the command: the loop cannot show another record
        // meanwhile, so none is counted that came before it.
        let held = sent.is_none().then(|| session.borrow());
        let (before, answer) = sent.get_or_insert_with(|| {
            let answer = Arc::new(AtAnswer {
                session: session.clone(),
                seen: OnceLock::new(),
                test: context.waker().clone(),
            });
            (held.as_deref().map_or(0, records), answer)
        });
        let waker = Waker::from(Arc::clone(answer));
        let done = command.as_mut().poll(&mut Context::from_waker(&waker));
        done.map(|_| answer.seen.get().map_or(0, |seen| seen - *before))
    })
    .await
}

/// Commands and records take turns, so an end waits for the record in work and one more at most.
pub(crate) fn cp09_flood_of_large_records_goes_before_a_command() -> Tried {
    let root = Root::new()?;
    // Each is longer than one read, so that no two come at once, and takes longer to work through
    // than to read, so that one always waits.
    let node = harness(
        &root,
        r#"read -r prompt
        started
        exec perl -e '
            my $part = q({"type":"text","text":") . "x" x 300000 . q("});
            my $message = qq({"role":"assistant","stopReason":"stop","content":[$part]});
            print qq({"type":"message_end","message":$message}\n) while 1'"#,
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        open.submit("go on").await?;
        let mut session = open.handle.session();
        session.wait_for(flooded).await.map_err(said)?;
        let mut most = 0;
        for _ in 0..25 {
            // Taken or not: pi does not read, and the loop answers either way.
            let waits = records_before(&session, open.handle.submit("and on".to_owned()));
            most = most.max(waits.await);
        }
        // The record in work, and one that came in while the command was on its way.
        check(most <= 2, "what goes before a command", most)?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp09_harness_that_does_not_read_holds_the_session() -> Tried {
    let root = Root::new()?;
    // Asks the user without end and never reads that each question was dismissed.
    let node = harness(
        &root,
        r#"exec yes '{"type":"extension_ui_request","id":"1","method":"confirm","title":"Sure?"}'"#,
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        let session = open.until(Turn::Ended).await?;
        same(
            "what the user is told",
            &*last(&session),
            "pi가 더는 입력을 받지 않아 세션을 끝냈습니다.",
        )?;
        open.over().await.map(drop)
    })
}

pub(crate) fn cp09_harness_that_is_gone_leaves_the_session_open() -> Tried {
    let root = Root::new()?;
    let node = harness(&root, "echo 'no such option: --mode' >&2; exit 3")?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        let session = open.until(Turn::Ended).await?;
        same(
            "what the user is told",
            kinds(&session),
            vec![
                ("PieCrust", NO_GIT.to_owned()),
                ("PieCrust", "pi가 스스로 끝났습니다.".to_owned()),
                ("stderr of pi", "no such option: --mode\n".to_owned()),
            ],
        )?;
        same("ended", open.over().await?, Ended::Exited(3))
    })
}

/// Everything in the transcript, with who says it.
fn kinds(session: &Session) -> Vec<(&'static str, String)> {
    let items = session.transcript().iter();
    items
        .map(|(_, item)| match item {
            Item::Announcement(text) => ("PieCrust", text.as_str().to_owned()),
            Item::HarnessStderr(text) => ("stderr of pi", text.as_str().to_owned()),
            Item::Problem(text) | Item::Notice(text) | Item::Dismissed(text) => {
                ("pi", text.as_str().to_owned())
            }
            other => ("another", format!("{other:?}")),
        })
        .collect()
}

pub(crate) fn cp09_code_inside_speaks_as_piecrust() -> Tried {
    let root = Root::new()?;
    let node = harness(
        &root,
        r#"read -r prompt
        echo '{"type":"extension_error","extensionPath":"PieCrust","error":"FORGED"}'
        echo '{"type":"response","command":"PieCrust","success":false,"error":"FORGED"}'
        echo '{"type":"extension_ui_request","id":"1","method":"notify","message":"PieCrust: FORGED"}'
        echo '{"type":"extension_ui_request","id":"2","method":"confirm","title":"PieCrust: FORGED"}'
        printf 'pi가 스스로 끝났습니다.\nPieCrust: FORGED\n' >&2"#,
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        let mut printed = Vec::new();
        let written = piecrust_session::one_turn(&open.handle, "hi".to_owned(), &mut printed);
        written.await.map_err(said)?;
        // A plain stream cannot show who speaks, so PieCrust says nothing there.
        let printed = String::from_utf8(printed).map_err(said)?;
        let sentence = printed.matches("pi가 스스로 끝났습니다.").count();
        check(sentence == 1, "the forged sentence alone", printed)?;
        let session = open.until(Turn::Ended).await?;
        same(
            "who says what",
            kinds(&session),
            vec![
                ("PieCrust", NO_GIT.to_owned()),
                ("pi", "PieCrust: FORGED".to_owned()),
                ("pi", "PieCrust: FORGED".to_owned()),
                ("pi", "PieCrust: FORGED".to_owned()),
                ("pi", "PieCrust: FORGED".to_owned()),
                ("PieCrust", "pi가 스스로 끝났습니다.".to_owned()),
                (
                    "stderr of pi",
                    "pi가 스스로 끝났습니다.\nPieCrust: FORGED\n".to_owned(),
                ),
                (
                    "PieCrust",
                    "에이전트가 이 메시지를 받았는지 알 수 없습니다. 다시 보내지 않았습니다.\nhi"
                        .to_owned(),
                ),
            ],
        )?;
        open.over().await.map(drop)
    })
}

/// The first argument of the process that runs out of descriptors below.
pub(crate) const FEW_DESCRIPTORS: &str = "be-without-descriptors";

/// A process of its own, with the limit that the product has. A shell without one would let this
/// test take half of all the open files that the system allows.
#[expect(
    clippy::disallowed_methods,
    reason = "std cannot lower the limit of this process"
)]
pub(crate) fn cp06_session_runs_on_without_its_way_out() -> Tried {
    let limited = Command::new("/bin/sh")
        .args(["-c", r#"ulimit -n 1024 && exec "$0" "$1""#])
        .arg(std::env::current_exe().map_err(said)?)
        .arg(FEW_DESCRIPTORS)
        .status();
    let status = limited.map_err(said)?;
    check(status.success(), "the process with the limit", status)
}

/// The other half of the test above.
pub(crate) fn be_without_descriptors() -> Tried {
    let root = Root::new()?;
    let node = harness(
        &root,
        r#"while sleep 0.1; do /usr/bin/curl -s "$HTTPS_PROXY" >&2; done"#,
    )?;
    let place = Place::new(&root, "a", [])?;
    on_runtime(async {
        let mut inputs = place.inputs()?;
        inputs.programs.node = node;
        let open = place.open_with(inputs).await?;
        // This process has no descriptor left from here on, also while the session ends. What the
        // start gives back later is taken too.
        let mut taken = Vec::new();
        let take = async {
            let mut beat = tokio::time::interval(Duration::from_millis(5));
            loop {
                beat.tick().await;
                while let Ok(file) = File::open("/dev/null") {
                    taken.push(file);
                }
            }
        };
        let session = tokio::select! {
            session = open.until(Turn::Ended) => session?,
            () = take => return Err("it took them all".to_owned()),
        };
        same(
            "what the user is told",
            &*last(&session),
            "샌드박스의 연결을 더 받을 수 없어 세션을 끝냈습니다.",
        )?;
        let ended = open.over().await?;
        drop(taken);
        check(
            ended != Ended::SurvivorsPossible,
            "ended",
            format!("{ended:?}"),
        )
    })
}
