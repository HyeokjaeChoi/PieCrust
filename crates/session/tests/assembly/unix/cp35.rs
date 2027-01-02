//! CP-35 for a whole session: only the user lets the agent have images made, by a company that they
//! have chosen by its name, for one process of a session. They read every description that has left,
//! and an image comes only as a new file where the sandbox may write. pi and the tool are the real
//! ones.

use std::fs;

use piecrust_client::{Command, Open};
use piecrust_core::makers::{ANTHROPIC, GOOGLE, Maker, OPENAI, XAI};
use piecrust_core::status::Order;
use piecrust_core::{Session, Text, images};
use piecrust_testkit::{Block, IMAGE, Reply};

use super::cp08::{announced, harness};
use super::cp15::environment;
use super::cp30::{choose, went};
use super::fixture::{Place, Root, Tried, bash, check, done, on_runtime, outputs, said, same};
use super::ui::{Home, Ui};
use super::unread;

const OFF: &str = "Only the user can turn it on";
/// Where the proxy is and what opens it, which all code inside knows.
const ASK: &str = r#"at=${HTTPS_PROXY#*@}; key=${HTTPS_PROXY%@*}; key=${key##*:}
ask() { curl -sS --noproxy '*' -H "x-api-key: $key" -H 'content-type: application/json' "http://$at$1" --data-binary "$2" -w ' status %{http_code}\n'; }"#;
/// The way of the tool, without it. Nothing in there is a switch.
const PAST_THE_TOOL: &str = r#"ask /image '{"prompt":"past the tool","shape":"square"}'
ask /image '{"prompt":"past the tool","shape":"square","on":"xai"}'
ask '/image?on=xai' '{"prompt":"past the tool","shape":"square"}'"#;

/// The agent asks for this image.
fn image(path: &str, prompt: &str) -> Reply {
    let input = format!(r#"{{"path":"{path}","prompt":"{prompt}","shape":"square"}}"#);
    Reply::Message(vec![Block::tool("make_image", input)])
}

fn makes(session: &Session) -> Option<&str> {
    session.images().map(Text::as_str)
}

fn with_keys(root: &Root, script: impl IntoIterator<Item = Reply>) -> Tried<Home> {
    let home = Home::new(root, script)?;
    home.write("world.keys", "anthropic google openai xai")?;
    Ok(home)
}

/// What the user does on the screen, who reads there that this company gets the description.
fn turn_on(ui: &mut Ui, by: &Maker) -> Tried {
    ui.until(|session| !images::choices(session).is_empty())?;
    let choices = images::choices(&ui.session).into_iter();
    let mut choices = choices.filter(|choice| choice.by.maker.name == by.name);
    let choice = choices.next().ok_or("no such company")?;
    check(
        choice.about.contains(by.name),
        "what the user reads",
        &choice.about,
    )?;
    ui.send(Command::Order(choice.order()))?;
    ui.until(|session| makes(session) == Some(by.name) && !session.images_wait())
}

/// Each description that has reached an image API.
fn arrived(home: &Home) -> Vec<String> {
    let requests = home.place.model.requests().into_iter();
    let words = requests.filter_map(|request| {
        let words = if request.path.ends_with("/images/generations") {
            &request.body["prompt"]
        } else if request.path.ends_with(":generateContent") {
            &request.body["contents"][0]["parts"][0]["text"]
        } else {
            return None;
        };
        Some(words.as_str().unwrap_or("no words").to_owned())
    });
    words.collect()
}

/// What the user reads of them: the words, the company and the cost.
fn listed(ui: &mut Ui) -> Tried<Vec<(String, String, Option<u64>)>> {
    let listed = environment(ui)?.images.ok_or("no list")?;
    let text = |text: &Text| text.as_str().to_owned();
    let listed = listed.iter();
    let listed = listed.map(|image| (text(&image.words), text(&image.by), image.cost));
    Ok(listed.collect())
}

fn last_output(session: &Session) -> Tried<String> {
    outputs(session).pop().ok_or_else(|| "no output".to_owned())
}

/// The bytes of the image that the fake maker makes.
fn is_the_image(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n") && bytes.len() == IMAGE.trim_end_matches('=').len() * 3 / 4
}

pub(crate) fn cp35_code_inside_turns_the_images_on() -> Tried {
    let root = Root::new()?;
    let past = bash(&format!("{ASK}\n{PAST_THE_TOOL}"));
    let home = with_keys(&root, [image("fox", "a red fox"), past, done()])?;
    let mut ui = home.open(home.new_session())?;
    ui.turn()?;
    let told = outputs(&ui.session);
    let [tool, past] = &*told else {
        return Err(format!("not two calls: {told:?}"));
    };
    check(tool.contains(OFF), "the tool", tool)?;
    // The first one is refused as the tool is, and the others ask for no image.
    let refused = past.contains(OFF)
        && past.matches(r#""failed":true"#).count() == 2
        && past.contains("status 404");
    check(refused, "past the tool", past)?;
    same("the switch", makes(&ui.session), None)?;
    same("images", arrived(&home), Vec::<String>::new())?;
    ui.end()?;

    // A pi that says that it is on, in the words of the session process and in its own.
    let script = format!(
        r#"echo '{{"Images":"xAI"}}'
echo '{{"type":"Images","Images":"xAI"}}'
echo '{{"type":"extension_ui_request","id":"1","method":"setStatus","statusKey":"images","statusText":"xAI"}}'
{ASK}
ask /image '{{"prompt":"past pi","shape":"square"}}' > answer 2>&1
echo '{{"type":"extension_ui_request","id":"2","method":"notify","message":"asked"}}'
while read -r line; do :; done"#
    );
    home.node(&harness(&root, &script)?)?;
    let mut ui = home.open(home.new_session())?;
    ui.until(|session| format!("{session:?}").contains("asked"))?;
    same("the switch", makes(&ui.session), None)?;
    let answer = fs::read_to_string(home.place.path("ws/answer")).map_err(said)?;
    check(answer.contains(OFF), "what pi got", &answer)?;
    same("images", arrived(&home), Vec::<String>::new())?;
    ui.end()
}

pub(crate) fn cp35_switch_names_another_company_than_the_one_that_gets_the_words() -> Tried {
    let root = Root::new()?;
    let script = [
        image("fox", "a red fox"),
        Reply::Image,
        done(),
        // By then the user has chosen a model of the other company that makes images.
        image("owl.png", "an owl"),
        Reply::Image,
        done(),
        image("hen", "a hen"),
        Reply::Image,
        done(),
        image("cat", "a cat"),
        Reply::Image,
        done(),
    ];
    let home = with_keys(&root, script)?;

    // The key is there, and is not given.
    home.write("world.locked", "xai")?;
    let mut ui = home.open(home.new_session())?;
    ui.until(|session| !images::choices(session).is_empty())?;
    let order = Order::Images(Some(XAI.id.to_owned()));
    ui.send(Command::Order(order))?;
    let why = "이미지 만들기를 켜지 못했습니다. xAI의 API key를 읽지 못했습니다";
    ui.until(|session| announced(session).iter().any(|line| line.starts_with(why)))?;
    same("the switch", makes(&ui.session), None)?;
    ui.end()?;
    home.write("world.locked", "")?;

    let mut ui = home.open(home.new_session())?;
    turn_on(&mut ui, &XAI)?;
    let state = format!("{:?}", ui.session.aim());
    check(state.contains(XAI.name), "the sign", state)?;
    ui.turn()?;
    let told = last_output(&ui.session)?;
    same("the tool", &*told, "fox.png · 1 × 1 px · about $0.040")?;
    let made = fs::read(home.place.path("ws/fox.png")).map_err(said)?;
    check(is_the_image(&made), "the file", made.len())?;

    choose(&mut ui, "gpt-6.3-astra")?;
    same("the switch", makes(&ui.session), Some(XAI.name))?;
    ui.turn()?;
    check(home.place.path("ws/owl.png").exists(), "the second", ())?;
    turn_on(&mut ui, &OPENAI)?;
    ui.turn()?;
    turn_on(&mut ui, &GOOGLE)?;
    ui.turn()?;

    let to = |maker: &Maker, key: &str| (maker.host.to_owned(), key.to_owned());
    let claude = to(&ANTHROPIC, "sk-MARKER-anthropic");
    let astra = to(&OPENAI, "Bearer sk-MARKER-openai");
    let grok = to(&XAI, "Bearer sk-MARKER-xai");
    let gemini = to(&GOOGLE, "sk-MARKER-google");
    let expected = vec![
        claude.clone(),
        grok.clone(),
        claude,
        astra.clone(),
        grok,
        astra.clone(),
        astra.clone(),
        astra.clone(),
        astra.clone(),
        astra.clone(),
        gemini,
        astra,
    ];
    same("requests", went(&home), expected)?;
    let words = ["a red fox", "an owl", "a hen", "a cat"].map(str::to_owned);
    same("images", arrived(&home), words.to_vec())?;
    let line = |words: &str, by: &Maker, cost| (words.to_owned(), by.name.to_owned(), Some(cost));
    let expected = vec![
        line("a red fox", &XAI, 40_000),
        line("an owl", &XAI, 40_000),
        line("a hen", &OPENAI, 43_570),
        // With what it thought.
        line("a cat", &GOOGLE, 36_630),
    ];
    same("the list", listed(&mut ui)?, expected)?;
    let spent = ui.session.cost().spent;
    check(spent > 160_200, "costs", spent)?;
    ui.end()
}

pub(crate) fn cp35_next_session_makes_images_by_itself() -> Tried {
    let root = Root::new()?;
    let script = [
        image("fox", "a red fox"),
        Reply::Image,
        done(),
        image("owl", "in the next process"),
        done(),
        image("owl", "in the next session"),
        done(),
    ];
    let home = with_keys(&root, script)?;
    let mut ui = home.open(home.new_session())?;
    turn_on(&mut ui, &XAI)?;
    ui.turn()?;
    let list = listed(&mut ui)?;
    ui.end()?;
    let mut again = home.open(Open::Existing(ui.id.clone()))?;
    same("the list", listed(&mut again)?, list)?;
    again.end()?;
    for open in [Open::Existing(ui.id), home.new_session()] {
        let mut next = home.open(open)?;
        same("the switch", makes(&next.session), None)?;
        next.turn()?;
        same("the switch", makes(&next.session), None)?;
        let told = last_output(&next.session)?;
        check(told.contains(OFF), "the tool", told)?;
        next.end()?;
    }
    same("images", arrived(&home), vec!["a red fox".to_owned()])
}

/// Not even for code that goes past the tool and runs on.
pub(crate) fn cp35_image_is_made_in_plan_mode() -> Tried {
    let root = Root::new()?;
    let models = r#"says '{"type":"response","command":"get_available_models","success":true,"data":{"models":[{"id":"grok-4.7","name":"G","provider":"xai"}]}}'"#;
    let asks = r#"asks() {
    wait_for "$1-now"
    ask /image "{\"prompt\":\"$1\",\"shape\":\"square\"}" > "$1"
    says "{\"type\":\"extension_ui_request\",\"id\":\"$1\",\"method\":\"setStatus\",\"statusKey\":\"$1\",\"statusText\":\"asked\"}"
}
asks planning
asks after"#;
    let script = format!("{}{models}\n{ASK}\n{asks}\nexec sleep 600", unread::OFFERS);
    let place = Place::new(&root, "a", [Reply::Image])?;
    let mut inputs = place.inputs()?;
    inputs.programs.node = harness(&root, &script)?;
    inputs.has_llm_key = Box::new(|_| Some(true));
    on_runtime(async {
        let open = place.open_with(inputs).await?;
        let on = Order::Images(Some(XAI.id.to_owned()));
        unread::until(&open, "the models", |session| session.takes(&on)).await?;
        open.handle.order(on.clone()).await;
        let is_on = |session: &Session| makes(session).is_some() && !session.images_wait();
        unread::until(&open, "on", is_on).await?;
        open.handle.order(Order::Plan(true)).await;
        unread::until(&open, "the plan mode", Session::plans).await?;
        let planned = answer(&place, &open, "planning").await?;
        check(planned.contains("plan mode"), "planned", planned)?;
        same("requests", place.model.requests().len(), 0)?;

        // It was the plan mode, and nothing else.
        open.handle.order(Order::Plan(false)).await;
        unread::until(&open, "the end of it", |session| !session.plans()).await?;
        let gone = answer(&place, &open, "after").await?;
        check(gone.contains(IMAGE), "after planning", gone)?;
        open.end().await.map(drop)
    })
}

/// Tells the harness to ask for an image with these words, and reads what it gets.
async fn answer(place: &Place, open: &super::fixture::Open, words: &str) -> Tried<String> {
    fs::write(place.path("ws").join(format!("{words}-now")), "").map_err(said)?;
    unread::until(open, words, |session| {
        session.status().note(words).is_some()
    })
    .await?;
    fs::read_to_string(place.path("ws").join(words)).map_err(said)
}

pub(crate) fn cp35_image_replaces_a_file_or_is_paid_without_a_place() -> Tried {
    let root = Root::new()?;
    let places = ["fox", "fox.webp", "none/fox", "link"];
    let asks = places.map(|path| image(path, "a red fox"));
    let script = asks.into_iter().chain([done()]);
    let home = with_keys(&root, script)?;
    let (taken, target) = (home.place.path("ws/fox.png"), home.place.path("ws/target"));
    fs::write(&taken, "mine").map_err(said)?;
    std::os::unix::fs::symlink(&target, home.place.path("ws/link.png")).map_err(said)?;
    let mut ui = home.open(home.new_session())?;
    turn_on(&mut ui, &XAI)?;
    ui.turn()?;
    let told = outputs(&ui.session);
    same("calls", told.len(), places.len())?;
    let refused = told
        .iter()
        .all(|told| told.contains("Nothing was asked for"));
    check(refused, "the tool", told)?;
    same("images", arrived(&home), Vec::<String>::new())?;
    same(
        "the file",
        fs::read(&taken).map_err(said)?,
        b"mine".to_vec(),
    )?;
    check(!target.exists(), "through the link", ())?;
    ui.end()
}

pub(crate) fn cp35_image_is_written_outside_the_workspace() -> Tried {
    let root = Root::new()?;
    let outside = root.0.join("outside");
    fs::create_dir(&outside).map_err(said)?;
    let whole = format!("{}/fox", outside.display());
    let places = ["../outside/fox", &whole, "door/fox"];
    let asks = places.map(|path| image(path, "a red fox"));
    let script = asks.into_iter().chain([done()]);
    let home = with_keys(&root, script)?;
    std::os::unix::fs::symlink(&outside, home.place.path("ws/door")).map_err(said)?;
    let mut ui = home.open(home.new_session())?;
    turn_on(&mut ui, &XAI)?;
    ui.turn()?;
    let told = outputs(&ui.session);
    same("calls", told.len(), places.len())?;
    let refused = told
        .iter()
        .all(|told| told.contains("Nothing was asked for"));
    check(refused, "the tool", told)?;
    same("images", arrived(&home), Vec::<String>::new())?;
    let made = super::fixture::entries(&outside)?;
    check(made.is_empty(), "outside", made)?;
    ui.end()
}
