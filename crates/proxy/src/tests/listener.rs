//! The listener when this process has no descriptor left. Each test starts itself again,
//! alone in a process with a low limit: in this one it would starve its neighbours, and here
//! the limit can be the whole system's.
//!
//! macOS closes a connection that it has no descriptor for. Linux leaves it in the queue,
//! so only there do these tests show that the proxy closes it.

use std::fs::File;
use std::process::{Command, Stdio};
use std::time::Duration;

use piecrust_policy::push::Outcome;
use tokio::sync::mpsc;
use tokio::time::timeout;

use super::git::{well, world_with};
use super::push::{carry_out, held};
use super::{Authority, BODY, Limits, OK, Reply, Seen, World, llm, outside};

const ALONE: &str = "PIECRUST_TEST_ALONE";

/// `true` in the process that is to run the test. In the first one it starts that process
/// and checks that it ended well.
#[expect(
    clippy::disallowed_methods,
    reason = "starts this test again and tells it so; only a shell can lower its limit"
)]
fn alone(name: &str) -> bool {
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let ran = Command::new("/bin/sh")
        .args(["-c", r#"ulimit -n 100 && exec "$0" "$@""#])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(ALONE, "")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains("1 passed"),
        "{said}{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    false
}

/// Takes every descriptor that is left.
fn take_all() -> Vec<File> {
    std::iter::from_fn(|| File::open("/dev/null").ok()).collect()
}

/// No request is made here: its descriptors would come back while a test takes them all.
async fn world(limits: Limits) -> (World, mpsc::Receiver<Seen>) {
    let authority = Authority::new();
    let (address, requests) = llm(authority.server("api.anthropic.com"), OK).await;
    let world = World::with("", outside(&authority, address), limits).await;
    (world, requests)
}

/// Whether the owner of the proxy has been told.
async fn told(world: &World) -> bool {
    timeout(Duration::ZERO, world.proxy.stalled()).await.is_ok()
}

#[tokio::test]
async fn cp06_listener_gives_up_its_port_while_the_proxy_lives() {
    if !alone("tests::listener::cp06_listener_gives_up_its_port_while_the_proxy_lives") {
        return;
    }
    let (world, _requests) = world(Limits::PRODUCT).await;
    // Right after the start, before the task that accepts has run for the first time.
    let mut taken = take_all();
    assert!(taken.len() > 20, "{}", taken.len());
    // One for the client. None is left to accept it, with no other connection open.
    drop(taken.pop());
    let mut client = world.connect().await;
    // It is not left to wait for an answer that nobody writes.
    let answer = timeout(Duration::from_secs(20), Reply::read(&mut client)).await;
    assert_eq!(answer.expect("a new connection hangs").status, 0);
    drop(taken);
    // The port still belongs to this proxy, and it serves again.
    assert_eq!(world.exchange(&world.request(BODY)).await.status, 200);
    // This was too short to end a session for.
    assert!(!told(&world).await);
}

#[tokio::test]
async fn cp06_new_connection_hangs_when_others_want_the_last_descriptor() {
    if !alone("tests::listener::cp06_new_connection_hangs_when_others_want_the_last_descriptor") {
        return;
    }
    let (world, _requests) = world(Limits::PRODUCT).await;
    let mut taken = take_all();
    for _ in 0..3 {
        drop(taken.pop());
        let mut client = world.connect().await;
        let answer = timeout(Duration::from_secs(20), Reply::read(&mut client)).await;
        assert_eq!(answer.expect("a new connection hangs").status, 0);
        // The rest of a process that is short of descriptors takes each one that it can get.
        taken.extend(take_all());
        drop(client);
        taken.extend(take_all());
    }
}

#[tokio::test]
async fn cp06_listener_that_cannot_accept_is_hidden_from_its_owner() {
    if !alone("tests::listener::cp06_listener_that_cannot_accept_is_hidden_from_its_owner") {
        return;
    }
    let limits = Limits {
        stall_time: Duration::from_millis(300),
        ..Limits::PRODUCT
    };
    let (world, _requests) = world(limits).await;
    assert!(!told(&world).await);
    let mut taken = take_all();
    drop(taken.pop());
    let mut client = world.connect().await;
    let owner = timeout(Duration::from_secs(20), world.proxy.stalled()).await;
    assert!(owner.is_ok(), "nobody is told");
    assert_eq!(Reply::read(&mut client).await.status, 0);
    // New connections are still closed at once while the owner makes up its mind.
    drop(client);
    let mut client = world.connect().await;
    let answer = timeout(Duration::from_secs(20), Reply::read(&mut client)).await;
    assert_eq!(answer.expect("a new connection hangs").status, 0);

    // An owner that asks later hears it too, even when the proxy works again.
    drop(taken);
    assert_eq!(world.exchange(&world.request(BODY)).await.status, 200);
    assert!(told(&world).await);
}

/// The pack of a waiting push takes a descriptor, but not the one that is kept for this moment.
#[tokio::test]
async fn cp06_waiting_push_takes_the_reserve_of_the_listener() {
    if !alone("tests::listener::cp06_waiting_push_takes_the_reserve_of_the_listener") {
        return;
    }
    let (world, mut questions, _seen) = world_with(Limits::PRODUCT, well).await;
    let mut waiting = world.start_push().await;
    let held = held(&mut questions).await;
    let mut taken = take_all();
    drop(taken.pop());
    let mut client = world.connect().await;
    let answer = timeout(Duration::from_secs(20), Reply::read(&mut client)).await;
    assert_eq!(answer.expect("a new connection hangs").status, 0);
    // An approval that comes now has no way out, and git is told that nothing was sent.
    let reason = "GitHub could not be reached, and nothing was sent";
    assert_eq!(carry_out(held).await, Outcome::Refused(reason.to_owned()));
    let told = Reply::read(&mut waiting).await;
    assert!(told.body.contains(reason), "{told:?}");
}
