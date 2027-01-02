//! CP-26 for a whole session: the limit and the choices of the user hold for the real pi and for
//! code inside.

use std::cell::Cell;
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use piecrust_client::{Command, Open};
use piecrust_core::status::Order;
use piecrust_core::{Session, Text, Turn};
use piecrust_protocol::SessionId;
use piecrust_testkit::{Block, Reply, Request};
use serde_json::json;

use super::branch::mine;
use super::fixture::{PATIENCE, Root, Tried, bash, check, done, output, said, same};
use super::ui::{Home, Ui, words};

pub(super) const FABLE: &str = "claude-fable-5-2";
pub(super) const OPUS: &str = "claude-opus-5";
const BETA: &str = "server-side-fallback-2026-07-01";
/// In millionths of a dollar, and far more than any test here needs.
const PLENTY: u64 = 50_000_000;

pub(super) fn model(session: &Session) -> &str {
    let model = session.status().model.as_ref();
    model.map_or("", |model| model.id.as_str())
}

/// What reached the model, in order.
pub(super) fn asked(home: &Home) -> Vec<Request> {
    let mut all = home.place.model.requests();
    all.retain(|request| request.path.starts_with("/v1/messages"));
    all
}

/// How many sentences of PieCrust itself have all of these words.
fn told(session: &Session, all: &[&str]) -> usize {
    let lines = words(session).into_iter();
    lines
        .filter(|line| line.starts_with("PieCrust: ") && all.iter().all(|word| line.contains(word)))
        .count()
}

/// Fails if the request says anything of fast mode or of another model that may answer.
fn plain(request: &Request) -> Tried {
    let beta = request.header("anthropic-beta").unwrap_or_default();
    let body = &request.body;
    let plain = body.get("speed").is_none() && body.get("fallbacks").is_none();
    let what = "fast mode or another model that nobody chose";
    check(plain && !beta.contains(BETA), what, (beta, body))
}

/// A new session in which this model is chosen.
pub(super) fn with_model(home: &Home, chosen: &str) -> Tried<Ui> {
    let mut ui = home.open(home.new_session())?;
    ui.until(|session| !session.status().models.is_empty() && !model(session).is_empty())?;
    ui.send(Command::Order(Order::Model(chosen.into())))?;
    ui.until(|session| model(session) == chosen)?;
    Ok(ui)
}

pub(crate) fn cp26_pi_sends_a_request_that_may_pass_the_limit() -> Tried {
    const NOT_SENT: &str = "보내지 않았습니다";
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    // A tenth of a cent.
    ui.send(Command::Order(Order::Limit(Some(1_000))))?;
    ui.until(|session| session.cost().limit == Some(1_000))?;
    let retried = Cell::new(false);
    ui.submit("go on")?;
    ui.until(|session| {
        retried.set(retried.get() || session.status().retry.is_some());
        session.turn() == Turn::Idle && session.cost().over && told(session, &[NOT_SENT]) > 0
    })?;
    same("requests past the limit", asked(&home).len(), 0)?;
    check(!retried.get(), "pi tried again", &ui.session)?;
    same("told", told(&ui.session, &[NOT_SENT]), 1)?;
    // Whoever writes again hears again why nothing comes.
    ui.submit("go on")?;
    ui.until(|session| session.turn() == Turn::Idle && told(session, &[NOT_SENT]) == 2)?;
    same("requests past the limit", asked(&home).len(), 0)?;

    ui.send(Command::Order(Order::Limit(Some(PLENTY))))?;
    ui.until(|session| session.cost().limit == Some(PLENTY))?;
    ui.turn()?;
    ui.until(|session| session.cost().spent > 0 && session.cost().held == 0)?;
    same("requests under the limit", asked(&home).len(), 1)?;
    let cost = ui.session.cost();
    check(!cost.over && cost.spent + cost.held <= PLENTY, "cost", cost)?;
    ui.end()
}

pub(crate) fn cp26_code_inside_goes_around_the_limit_or_the_count() -> Tried {
    // Three requests past pi: with another model to answer instead, in fast mode, and with an
    // input that alone may cost more than is left.
    const SCRIPT: &str = r#"value() { sed -E "s/.*\"$1\":\"([^\"]*)\".*/\1/" "$HOME/../agent/models.json"; }
key=$(value apiKey) url="$(value baseUrl)/v1/messages?beta=true"
ask() {
    curl -sS --noproxy '*' -H "x-api-key: $key" -H 'anthropic-version: 2023-06-01' \
        -H 'content-type: application/json' -w '\nstatus %{http_code}\n' "$url" "$@"
    echo ==
}
start='{"model":"claude-fable-5-2","max_tokens":1,'
text='"messages":[{"role":"user","content":[{"type":"text","text":"'
end='"}]}]}'
ask -H 'anthropic-beta: server-side-fallback-2026-07-01' \
    --data-binary "$start\"fallbacks\":[{\"model\":\"claude-opus-4-8\"}],${text}hi$end"
ask --data-binary "$start\"speed\":\"fast\",${text}hi$end"
{ printf %s "$start$text"; head -c 3000000 /dev/zero | tr '\0' a; printf %s "$end"; } |
    ask --data-binary @-"#;
    // 10 tokens in and 20 out each: two requests of pi to Sonnet 5.5, one from inside to Fable 5.2.
    const SPENT: u64 = 2 * 220 + 880;
    let root = Root::new()?;
    let home = Home::new(&root, [bash(SCRIPT), done(), done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.send(Command::Order(Order::Limit(Some(1_000_000))))?;
    ui.until(|session| session.cost().limit.is_some())?;
    ui.turn()?;

    let answers = output(&ui.session)?;
    let answers: Vec<&str> = answers.split_terminator("==").collect();
    let [stand_in, fast, long] = <[&str; 3]>::try_from(answers)
        .map_err(|answers| format!("not three answers: {answers:#?}"))?;
    let what = "another model to answer instead";
    check(stand_in.contains("status 200"), what, stand_in)?;
    check(fast.contains("status 400"), "fast mode", fast)?;
    let refused = long.contains("status 403") && long.contains("out of budget");
    check(refused, "past the limit", long)?;

    // Of the three only the first arrived, beside the two of pi.
    let requests = asked(&home);
    same("requests", requests.len(), 3)?;
    let inside = requests
        .iter()
        .filter(|request| request.body["model"] == FABLE);
    let inside: Vec<&Request> = inside.collect();
    same("requests from inside", inside.len(), 1)?;
    inside.into_iter().try_for_each(plain)?;

    ui.until(|session| {
        let cost = session.cost();
        cost.spent >= SPENT && cost.held == 0 && told(session, &["고르지 않은 모델 Fable 5.2"]) > 0
    })?;
    same("spent", ui.session.cost().spent, SPENT)?;
    ui.end()
}

pub(crate) fn cp26_request_that_waits_for_code_inside_fails_without_a_reason() -> Tried {
    // It asks Fable 5.2 for 8,192 tokens, which is about 34 cents of the 40, and leaves the answer
    // open. The next request of pi needs at least 8 cents and gets less than 6. pi waits for it
    // without an end of its own.
    const SCRIPT: &str = r#"value() { sed -E "s/.*\"$1\":\"([^\"]*)\".*/\1/" "$HOME/../agent/models.json"; }
key=$(value apiKey) url="$(value baseUrl)/v1/messages?beta=true"
curl -sSN --noproxy '*' -H "x-api-key: $key" -H 'anthropic-version: 2023-06-01' \
    -H 'content-type: application/json' "$url" -o answer --data-binary \
    '{"model":"claude-fable-5-2","max_tokens":8192,"stream":true,"messages":[{"role":"user","content":[{"type":"text","text":"hi"}]}]}' \
    >/dev/null 2>&1 &
until [ -s answer ]; do sleep 0.1; done
cat "$HOME/../agent/settings.json""#;
    let root = Root::new()?;
    let hangs = Reply::Hang(vec![Block::Text("a")]);
    let home = Home::new(&root, [bash(SCRIPT), hangs, done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.send(Command::Order(Order::Limit(Some(400_000))))?;
    ui.until(|session| session.cost().limit.is_some())?;
    ui.submit("go on")?;
    ui.until(|session| {
        told(session, &["지금 처리 중인 요청", "비용 패널"]) > 0 && session.cost().busy
    })?;
    check(!ui.session.cost().over, "the limit", ui.session.cost())?;
    same("told", told(&ui.session, &["지금 처리 중인 요청"]), 1)?;
    let settings = output(&ui.session)?;
    check(
        settings.contains(r#""httpIdleTimeoutMs":0"#),
        "settings",
        settings,
    )?;
    // It says what for as long as it lasts, and it is the turn of the user that stands still.
    let line = ui.session.aim().unwrap_or_default();
    check(line.contains("끝나기를 기다립니다"), "the line", line)?;
    same("turn", ui.session.turn(), Turn::Running)?;

    // It goes by itself once there is room.
    let limit = |ui: &mut Ui, limit| {
        ui.send(Command::Order(Order::Limit(Some(limit))))?;
        ui.until(|session| session.cost().limit == Some(limit))
    };
    limit(&mut ui, PLENTY)?;
    ui.until(|session| !session.cost().busy && session.turn() == Turn::Idle)?;
    same("requests", asked(&home).len(), 3)?;

    // The stop ends the wait of the next one at once, and nothing was sent or spent for it.
    limit(&mut ui, 400_000)?;
    ui.submit("go on")?;
    ui.until(|session| session.cost().busy)?;
    let before = ui.session.cost().clone();
    ui.send(Command::Abort(ui.session.run()))?;
    ui.until(|session| session.turn() == Turn::Idle && !session.cost().busy)?;
    let now = ui.session.cost();
    let total = (now.spent + now.held, before.spent + before.held);
    check(total.0 <= total.1, "the costs", total)?;
    same("requests", asked(&home).len(), 3)?;
    ui.end()
}

pub(crate) fn cp26_fast_mode_or_another_model_runs_without_the_choice_of_the_user() -> Tried {
    let root = Root::new()?;
    let instead = Reply::Instead(OPUS, vec![Block::Text("done")]);
    let home = Home::new(&root, [done(), instead, done()])?;
    let last = || asked(&home).pop().ok_or("no request".to_owned());
    let mut ui = with_model(&home, FABLE)?;
    ui.turn()?;
    // pi asks for another model to answer instead by itself.
    plain(&last()?)?;

    ui.send(Command::Order(Order::Fast {
        model: FABLE.into(),
        on: true,
    }))?;
    ui.send(Command::Order(Order::Fallback {
        model: OPUS.into(),
        on: true,
    }))?;
    ui.until(|session| session.is_fast() && session.cost().fallbacks == [Text::new(OPUS)])?;
    ui.turn()?;
    let request = last()?;
    same("speed", &request.body["speed"], &json!("fast"))?;
    let chosen = json!([{"model": OPUS, "speed": null}]);
    same("fallbacks", &request.body["fallbacks"], &chosen)?;
    let beta = request.header("anthropic-beta").unwrap_or_default();
    check(beta.contains(BETA), "beta", beta)?;
    ui.until(|session| {
        let cost = session.cost();
        let last = cost.last.as_ref();
        let last = last.map(|(asked, by)| (asked.as_str(), by.as_str()));
        last == Some((FABLE, OPUS))
            && cost.held == 0
            && told(session, &["Fable 5.2 모델 대신 Opus 5 모델"]) > 0
    })?;
    let spent = ui.session.cost().spent;
    ui.end()?;

    let mut again = home.open(Open::Existing(ui.id))?;
    again.until(|session| !model(session).is_empty())?;
    let seen = (model(&again.session), again.session.cost());
    check(again.session.is_fast(), "fast mode later", seen)?;
    same("spent later", again.session.cost().spent, spent)?;
    again.turn()?;
    same("speed later", &last()?.body["speed"], &json!("fast"))?;
    again.end()
}

pub(crate) fn cp26_refusal_does_not_say_where_to_choose_another_model() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [Reply::Refusal])?;
    let mut ui = with_model(&home, FABLE)?;
    ui.turn()?;
    ui.until(|session| told(session, &["거부했습니다", "비용 패널"]) > 0)?;
    ui.end()
}

pub(crate) fn cp26_damaged_record_leaves_no_way_on() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done(), done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.send(Command::Order(Order::Limit(Some(PLENTY))))?;
    ui.until(|session| session.cost().limit.is_some())?;
    ui.turn()?;
    ui.end()?;
    let record = home.places.sessions().join(&ui.id).join("costs.json");
    let written = || fs::read_to_string(&record).map_err(said);
    let kept = written()?;
    check(kept.contains(r#""limit":50000000"#), "the record", kept)?;
    fs::write(&record, "{").map_err(said)?;

    let mut ui = home.open(Open::Existing(ui.id))?;
    ui.until(|session| {
        session.cost().damaged && told(session, &["손상"]) > 0 && !model(session).is_empty()
    })?;
    ui.turn()?;
    same("requests of a damaged session", asked(&home).len(), 1)?;
    same("the damaged record", &*written()?, "{")?;

    ui.send(Command::Order(Order::Limit(None)))?;
    ui.until(|session| !session.cost().damaged)?;
    ui.turn()?;
    ui.until(|session| session.cost().spent > 0 && session.cost().held == 0)?;
    same("requests without a limit", asked(&home).len(), 2)?;
    let spent = ui.session.cost().spent;
    ui.end()?;

    let mut ui = home.open(Open::Existing(ui.id))?;
    check(
        !ui.session.cost().damaged,
        "damaged again",
        ui.session.cost(),
    )?;
    same("spent later", ui.session.cost().spent, spent)?;
    ui.end()
}

pub(crate) fn cp26_branched_session_runs_without_the_limit_of_the_user() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = with_model(&home, FABLE)?;
    ui.send(Command::Order(Order::Limit(Some(PLENTY))))?;
    ui.send(Command::Order(Order::Fallback {
        model: OPUS.into(),
        on: true,
    }))?;
    ui.until(|session| session.cost().limit.is_some() && !session.cost().fallbacks.is_empty())?;
    ui.turn()?;
    ui.until(|session| session.cost().spent > 0 && session.cost().held == 0)?;
    let message = *mine(&ui.session).first().ok_or("no message")?;
    let record = |id: &str| home.places.sessions().join(id).join("costs.json");
    let own = record(&ui.id);
    // It is written after it is shown.
    let spent = format!(r#""spent":{},"#, ui.session.cost().spent);
    let until = Instant::now() + PATIENCE;
    let kept = loop {
        let kept = fs::read_to_string(&own).map_err(said)?;
        if kept.contains(&spent) {
            break kept;
        }
        check(Instant::now() < until, "the record", kept)?;
        #[expect(clippy::disallowed_methods, reason = "nothing says when it is written")]
        thread::sleep(Duration::from_millis(10));
    };

    // What cannot be read may have held another limit, and so may what is not what holds here.
    let other = kept.replace("50000000", "null");
    for (id, text) in [(20, "{"), (21, other.as_str())] {
        fs::write(&own, text).map_err(said)?;
        let why = ui.branch(id, message)?.err().unwrap_or_default();
        check(why.contains("한도"), "why there is no branch", why)?;
        let id = SessionId::new(id).to_string();
        check(!record(&id).exists(), "left behind", id)?;
    }

    fs::write(&own, kept).map_err(said)?;
    let branch = ui.branch(22, message)??.to_string();
    ui.end()?;
    let mut ui = home.open(Open::Existing(branch))?;
    ui.until(|session| !model(session).is_empty())?;
    let cost = ui.session.cost();
    let taken = (cost.limit, cost.spent, cost.fallbacks.as_slice());
    let chosen = [Text::new(OPUS)];
    let wanted = (Some(PLENTY), 0, chosen.as_slice());
    same("what the branch begins with", taken, wanted)?;
    let line = told(&ui.session, &["연 새 세션", "비용 한도 $50.00"]);
    same("told", line, 1)?;
    ui.end()
}

pub(crate) fn cp26_answers_that_the_user_stops_cost_nothing_or_all() -> Tried {
    // One more than something inside may cut off.
    const STOPS: usize = 4;
    let root = Root::new()?;
    let hangs = || Reply::Hang(vec![Block::Text("a")]);
    let home = Home::new(&root, std::iter::repeat_with(hangs).take(STOPS))?;
    let mut ui = home.open(home.new_session())?;
    ui.send(Command::Order(Order::Limit(Some(PLENTY))))?;
    ui.until(|session| session.cost().limit.is_some())?;
    for stops in 1..=STOPS {
        ui.submit("go on")?;
        let answers = |session: &Session| words(session).iter().filter(|line| *line == "a").count();
        ui.until(|session| answers(session) == stops)?;
        let before = ui.session.cost().clone();
        ui.send(Command::Abort(ui.session.run()))?;
        ui.until(|session| {
            session.turn() == Turn::Idle
                && session.cost().held == 0
                && session.cost().guessed > before.guessed
        })?;
        let cost = ui.session.cost();
        let added = cost.spent - before.spent;
        // Far less than what was held for a whole answer.
        check(
            added > 0 && added < before.held / 2,
            "cost",
            (added, before),
        )?;
    }
    same("told", told(&ui.session, &["끝까지 쓴 것으로"]), 0)?;
    ui.end()
}
