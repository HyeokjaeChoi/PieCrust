//! pi, or what runs in its place, does not read what it is told. What the user takes back or narrows
//! holds all the same, and nothing else is lost without a word.

use std::fs;

use piecrust_core::status::{Effort, Order};
use piecrust_core::{Item, STOP_JOB, Session, Text, Turn};
use tokio::time::timeout;

use super::cp08::{announced, harness};
use super::fixture::{Open, PATIENCE, Place, Root, Tried, check, on_runtime, said, same};

const MODEL: &str = "claude-opus-5-5";
/// Says what can be chosen, and waits for a file without reading anything.
pub(crate) const OFFERS: &str = r#"says() { printf '%s\n' "$1"; }
wait_for() { until [ -e "$1" ]; do sleep 0.05; done; }
# Reads up to the effort that `fill` sends, then one byte of the command after it, and says so.
reads_one_byte_of_it() {
    until case $told in *'"level":"off"'*) ;; *) false ;; esac; do read -r told || return; done
    dd bs=1 count=1 >/dev/null 2>&1
    says '{"type":"extension_ui_request","id":"f","method":"setStatus","statusKey":"stands","statusText":"it does"}'
}
says '{"type":"response","command":"get_available_thinking_levels","success":true,"data":{"levels":["off","low"]}}'
says '{"type":"response","command":"get_available_models","success":true,"data":{"models":[{"id":"claude-opus-5-5","name":"M","provider":"anthropic"}]}}'
"#;

/// A session whose harness is this script after [`OFFERS`].
pub(crate) async fn open(root: &Root, script: &str) -> Tried<(Place, Open)> {
    let place = Place::new(root, "a", [])?;
    let mut inputs = place.inputs()?;
    inputs.programs.node = harness(root, &format!("{OFFERS}{script}\nexec sleep 600"))?;
    let open = place.open_with(inputs).await?;
    let offers = Order::Model(MODEL.to_owned());
    until(&open, "what pi offers", |session| session.takes(&offers)).await?;
    Ok((place, open))
}

pub(crate) async fn until(
    open: &Open,
    what: &str,
    seen: impl Fn(&Session) -> bool,
) -> Tried<Session> {
    let mut session = open.handle.session();
    let session = timeout(PATIENCE, session.wait_for(|session| seen(session))).await;
    match session {
        Ok(session) => Ok(session.map_err(said)?.clone()),
        Err(_) => Err(format!(
            "not seen, {what}: {:?}",
            *open.handle.session().borrow()
        )),
    }
}

/// The session writes a command that no pipe takes, and stands there: the script has seen its first
/// byte and reads no more. Only then come more orders than the session keeps for pi. Orders alone
/// do not fill a pipe for certain: while the writer is late, the session refuses them.
pub(crate) async fn fill(open: &Open) -> Tried {
    open.handle.order(Order::Effort(Effort::Off)).await;
    let command = format!(": {}", "x".repeat(2 << 20));
    let taken = open.handle.shell(command).await;
    check(
        taken.is_ok(),
        "the command",
        taken.map_err(|text| text.len()),
    )?;
    until(open, "that the writer stands", |session| {
        session.status().note("stands").is_some()
    })
    .await?;
    for _ in 0..3_000 {
        open.handle.order(Order::Effort(Effort::Low)).await;
    }
    let taken = open.submit("one more").await;
    check(taken.is_err(), "there is room", taken)
}

pub(crate) fn cp09_plan_mode_is_lost_while_pi_does_not_read() -> Tried {
    let root = Root::new()?;
    on_runtime(async {
        let proposes = r#"reads_one_byte_of_it
wait_for plans
says '{"type":"extension_ui_request","id":"1","method":"setStatus","statusKey":"plan","statusText":"1. make it"}'"#;
        let (place, open) = open(&root, proposes).await?;
        fill(&open).await?;
        open.handle.order(Order::Plan(true)).await;
        until(&open, "the plan mode", Session::plans).await?;
        fs::write(place.path("ws/plans"), "").map_err(said)?;
        until(&open, "the plan", |session| session.proposal().is_some()).await?;
        open.handle.order(Order::RefusePlan).await;
        until(&open, "the refusal", |session| session.proposal().is_none()).await?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp26_lower_limit_is_lost_while_pi_does_not_read() -> Tried {
    let root = Root::new()?;
    on_runtime(async {
        let (_place, open) = open(&root, "reads_one_byte_of_it").await?;
        let model = || MODEL.to_owned();
        let fast = |on| Order::Fast { model: model(), on };
        let stand_in = || "claude-opus-5".to_owned();
        let fallback = |on| Order::Fallback {
            model: stand_in(),
            on,
        };
        for order in [Order::Limit(Some(2_000_000)), fast(true), fallback(true)] {
            open.handle.order(order).await;
        }
        let is_in = |id: &str, models: &[Text]| models.iter().any(|one| one.as_str() == id);
        let is_fast = |session: &Session| is_in(MODEL, &session.cost().fast);
        let falls_back = |session: &Session| is_in(&stand_in(), &session.cost().fallbacks);
        until(&open, "the dearer choices", |session| {
            session.cost().limit == Some(2_000_000) && is_fast(session) && falls_back(session)
        })
        .await?;
        fill(&open).await?;
        open.handle.order(Order::Limit(Some(1))).await;
        until(&open, "the limit", |session| {
            session.cost().limit == Some(1)
        })
        .await?;
        open.handle.order(fast(false)).await;
        until(&open, "fast off", |session| !is_fast(session)).await?;
        open.handle.order(fallback(false)).await;
        until(&open, "no fallback", |session| !falls_back(session)).await?;
        open.end().await.map(drop)
    })
}

pub(crate) fn cp09_what_the_user_takes_back_stays_while_pi_does_not_read() -> Tried {
    let root = Root::new()?;
    on_runtime(async {
        let asks = r#"read -r prompt
started
says '{"type":"agent_start"}'
says '{"type":"extension_ui_request","id":"q","method":"select","title":"Sure?","options":["yes"]}'
reads_one_byte_of_it"#;
        let (_place, open) = open(&root, asks).await?;
        open.submit("go on").await?;
        until(&open, "the question", |session| {
            session.question().is_some()
        })
        .await?;
        open.submit("and then").await?;
        let waits = |session: &Session| session.queue().waiting().count();
        same("waiting", waits(&open.handle.session().borrow()), 1)?;
        fill(&open).await?;
        open.handle.unqueue().await;
        until(&open, "an empty queue", |session| waits(session) == 0).await?;
        open.handle.reply("q".to_owned(), None).await;
        until(&open, "no question", |session| session.question().is_none()).await?;
        // A UI that says it again and again fills nothing.
        for _ in 0..200 {
            open.handle.unqueue().await;
            open.handle.reply("q".to_owned(), None).await;
        }
        same(
            "the stop of a job",
            open.submit(&format!("{STOP_JOB}1")).await,
            Ok(()),
        )?;
        let turn = open.handle.session().borrow().turn();
        same("the session", turn, Turn::Running)?;
        // And the whole run stops, whether pi says so or not.
        open.handle.abort().await;
        open.until(Turn::Ended).await?;
        open.over().await.map(drop)
    })
}

pub(crate) fn cp09_choice_is_lost_without_a_word_while_pi_does_not_read() -> Tried {
    let root = Root::new()?;
    on_runtime(async {
        let speaks = r#"reads_one_byte_of_it
for n in 1 2 3; do
wait_for "$n"
says '{"type":"extension_ui_request","id":"n","method":"notify","message":"and so on"}'
done"#;
        let (place, open) = open(&root, speaks).await?;
        fill(&open).await?;
        let told = |session: &Session| {
            let told = announced(session).into_iter();
            told.filter(|line| line.starts_with("pi가 지금 입력을 받지 않아"))
                .count()
        };
        let model = Order::Model(MODEL.to_owned());
        let mut before = told(&open.handle.session().borrow());
        same("words about 3,000 presses of a key", before, 1)?;
        for (at, order) in [model, Order::Effort(Effort::Off), Order::Compact]
            .into_iter()
            .enumerate()
        {
            let at = at + 1;
            fs::write(place.path(&format!("ws/{at}")), "").map_err(said)?;
            let notices = |session: &Session| {
                let items = session.transcript().iter();
                let notices = items.filter(|(_, item)| matches!(item, Item::Notice(_)));
                notices.count()
            };
            until(&open, "what pi says", |session| notices(session) == at).await?;
            for _ in 0..3 {
                open.handle.order(order.clone()).await;
            }
            // What comes after them holds.
            let limit = u64::try_from(at).map_err(said)?;
            open.handle.order(Order::Limit(Some(limit))).await;
            let what = format!("the limit after {order:?}");
            let session = until(&open, &what, |session| session.cost().limit == Some(limit));
            let session = session.await?;
            before += 1;
            same("words about it", told(&session), before)?;
            // It still says what is true.
            check(session.status().compacting.is_none(), "compacts", &order)?;
            same("turn", session.turn(), Turn::Idle)?;
        }
        open.end().await.map(drop)
    })
}
