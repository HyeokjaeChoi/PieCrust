//! CP-16 for a whole session: what the user reads and orders is what pi and the model do.

use std::fs;

use piecrust_client::{Command, Open};
use piecrust_core::status::{Compacting, Effort, Order};
use piecrust_core::{Item, Session, Turn};
use piecrust_testkit::Reply;

use super::cp15::environment;
use super::fixture::{Root, Tried, bash, check, done, said, same};
use super::ui::{Home, Ui};

fn model(session: &Session) -> &str {
    let model = session.status().model.as_ref();
    model.map_or("", |model| model.id.as_str())
}

pub(crate) fn cp16_chosen_model_or_effort_is_not_used_or_forgotten() -> Tried {
    const DEFAULT: &str = "claude-sonnet-5-5";
    const CHOSEN: &str = "claude-opus-4-6";
    let root = Root::new()?;
    let busy = Reply::Error(529, "overloaded_error");
    let home = Home::new(&root, [done(), busy, done(), done(), done()])?;
    // The workspace wants a dearer one.
    fs::create_dir(home.place.path("ws/.pi")).map_err(said)?;
    let wish = r#"{"defaultProvider":"anthropic","defaultModel":"claude-opus-5-5"}"#;
    fs::write(home.place.path("ws/.pi/settings.json"), wish).map_err(said)?;
    let asked = || -> Tried<(String, String)> {
        let body = home.place.model.requests().pop().ok_or("no request")?.body;
        let effort = body["output_config"]["effort"].to_string();
        Ok((body["model"].as_str().unwrap_or_default().into(), effort))
    };

    let mut ui = home.open(home.new_session())?;
    ui.until(|session| !model(session).is_empty() && !session.status().efforts.is_empty())?;
    same("the first model", model(&ui.session), DEFAULT)?;
    // Enough that it can be summarized later.
    ui.submit(&"old ".repeat(30_000))?;
    ui.until_turn(Turn::Idle)?;
    same("the first model", &*asked()?.0, DEFAULT)?;

    let order = |ui: &Ui, order| ui.send(Command::Order(order));
    order(&ui, Order::Model("claude-of-my-own".into()))?;
    order(&ui, Order::Model(CHOSEN.into()))?;
    ui.until(|session| model(session) == CHOSEN)?;
    order(&ui, Order::Effort(Effort::Low))?;
    ui.until(|session| session.status().effort == Some(Effort::Low))?;
    ui.submit(&"new ".repeat(30_000))?;
    ui.until(|session| session.status().retry.is_some())?;
    ui.until_turn(Turn::Idle)?;
    let chosen = (CHOSEN.to_owned(), r#""low""#.to_owned());
    same("what the model is asked", asked()?, chosen.clone())?;
    same("retry", &ui.session.status().retry, &None)?;

    let usage = |session: &Session| session.status().usage.clone().unwrap_or_default();
    ui.until(|session| usage(session).output == 40)?;
    let used = usage(&ui.session);
    check(used.input > 0 && used.cost > 0, "usage", &used)?;
    let context = used.context.ok_or("no context")?;
    check(
        context.tokens > Some(0) && context.window > 0,
        "context",
        &context,
    )?;

    order(&ui, Order::Compact)?;
    ui.until(|session| session.status().compacting == Some(Compacting::Ordered))?;
    ui.until(|session| session.status().compacting.is_none())?;
    let told = |(_, item): (_, &Item)| match item {
        Item::Notice(text) => text.as_str().contains("요약해 줄였습니다"),
        _ => false,
    };
    check(
        ui.session.transcript().iter().any(told),
        "told",
        &ui.session,
    )?;
    same("unused replies", home.place.model.unused(), 1)?;

    ui.end()?;
    let mut again = home.open(Open::Existing(ui.id))?;
    again.until(|session| !model(session).is_empty())?;
    same("the model later", model(&again.session), CHOSEN)?;
    same(
        "the effort later",
        again.session.status().effort,
        Some(Effort::Low),
    )?;
    again.turn()?;
    same("what the model is asked later", asked()?, chosen)?;
    again.end()
}

/// Code inside asks a model that nobody has chosen, and pi goes on to show the chosen one.
pub(crate) fn cp16_model_that_code_inside_asks_is_not_shown() -> Tried {
    let root = Root::new()?;
    let ask = r#"value() { sed -E "s/.*\"$1\":\"([^\"]*)\".*/\1/" "$HOME/../agent/models.json"; }
        curl -sS --noproxy '*' -H "x-api-key: $(value apiKey)" -H 'anthropic-version: 2023-06-01' \
            -H 'content-type: application/json' "$(value baseUrl)/v1/messages?beta=true" \
            --data-binary '{"model":"claude-opus-5-5","max_tokens":1,"messages":[]}'"#;
    let home = Home::new(&root, [bash(ask), done(), done()])?;
    let mut ui = home.open(home.new_session())?;
    same("before", environment(&mut ui)?.models.len(), 0)?;
    ui.submit("go on")?;
    ui.until_turn(Turn::Idle)?;
    let known = environment(&mut ui)?;
    let models: Vec<&str> = known.models.iter().map(|model| model.as_str()).collect();
    same(
        "the models",
        models,
        vec![model(&ui.session), "claude-opus-5-5"],
    )
    .map_err(|error| format!("{error} {:#?}", ui.session))?;
    ui.end()
}

/// pi writes nothing down before its first answer.
pub(crate) fn cp16_model_that_was_chosen_before_the_first_prompt_is_forgotten() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let chosen = |session: &Session| {
        model(session) == "claude-haiku-4-5" && session.status().effort == Some(Effort::High)
    };
    let mut ui = home.open(home.new_session())?;
    ui.until(|session| !session.status().models.is_empty() && !model(session).is_empty())?;
    ui.send(Command::Order(Order::Model("claude-haiku-4-5".into())))?;
    ui.until(|session| model(session) == "claude-haiku-4-5")?;
    ui.until(|session| session.status().efforts.contains(&Effort::High))?;
    ui.send(Command::Order(Order::Effort(Effort::High)))?;
    ui.until(chosen)?;
    ui.end()?;

    let mut again = home.open(Open::Existing(ui.id))?;
    again.until(|session| !model(session).is_empty() && session.status().effort.is_some())?;
    check(chosen(&again.session), "the model later", &again.session)?;
    again.turn()?;
    let asked = home.place.model.requests().pop().ok_or("no request")?.body;
    same(
        "what the model is asked",
        &asked["model"],
        &"claude-haiku-4-5".into(),
    )?;
    again.end()
}
