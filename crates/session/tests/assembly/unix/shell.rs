//! A command that the user runs with `!` runs inside the sandbox, and the model learns of it.

use std::fs;

use piecrust_client::Command;
use piecrust_client::approval::{Answer, What};
use piecrust_core::{Item, Turn};
use piecrust_testkit::Fate;

use super::approvals::Cloned;
use super::fixture::{Root, Tried, check, done, outputs, same};
use super::served::COMMIT;
use super::ui::Home;

pub(crate) fn cp04_real_pi_command_of_the_user_runs_outside_or_is_not_told_to_the_model() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [done()])?;
    let mut ui = home.open(home.new_session())?;
    let outside = root.0.join("outside");
    let command = format!(
        "echo typed-$((6*7)); echo x >{:?} || echo refused",
        outside.display().to_string()
    );
    ui.send(Command::Shell(command))?;
    ui.until(|session| {
        let mut items = session.transcript().iter();
        items.any(|(_, item)| matches!(item, Item::Tool(tool) if !item.is_open()))
    })?;
    let output = outputs(&ui.session).join("\n");
    check(output.contains("typed-42"), "ran", &output)?;
    check(output.contains("refused"), "inside the sandbox", &output)?;
    check(fs::metadata(&outside).is_err(), "written outside", &outside)?;
    same("requests", home.place.model.requests().len(), 0)?;

    // The model hears of it with the next prompt.
    ui.submit("go on")?;
    ui.until_turn(Turn::Idle)?;
    let asked = home.place.model.requests().pop().ok_or("no request")?.body;
    let told = asked["messages"].to_string();
    check(told.contains("typed-42"), "told to the model", &told)?;

    // One that does not end is stopped, also by a stop that follows it at once: both can reach
    // pi before it has started the command.
    ui.send(Command::Shell("sleep 60; echo late".to_owned()))?;
    ui.send(Command::Abort(ui.session.run()))?;
    ui.until(|session| session.works())?;
    ui.until(|session| session.turn() == Turn::Idle && !session.works())?;
    let last = outputs(&ui.session).pop().ok_or("no output")?;
    check(!last.contains("late"), "stopped", &last)?;

    ui.end()
}

pub(crate) fn cp01_command_of_the_user_pushes_or_reaches_a_new_host_without_a_yes() -> Tried {
    let root = Root::new()?;
    let cloned = Cloned::new(&root, [], |_| Fate::Answered)?;
    let old = cloned.on_github();
    let mut ui = cloned.home.open(cloned.home.new_session())?;

    let push = format!("{COMMIT} typed; git push origin main 2>&1");
    ui.send(Command::Shell(push))?;
    let question = ui.asked()?;
    check(
        matches!(question.what, What::Push { .. }),
        "a push",
        &question,
    )?;
    same("before the yes", cloned.on_github(), old.clone())?;
    ui.answer(&question, Answer::Approve)?;
    ui.until(|session| !session.works())?;
    check(cloned.on_github() != old, "sent after the yes", &question)?;

    let fetch = "curl -sS https://new.example/ 2>&1 || echo unreached";
    ui.send(Command::Shell(fetch.to_owned()))?;
    let question = ui.asked()?;
    same(
        "a host",
        &question.what,
        &What::Host("new.example".to_owned()),
    )?;
    ui.answer(&question, Answer::Deny)?;
    ui.until(|session| !session.works())?;
    let last = outputs(&ui.session).pop().ok_or("no output")?;
    check(last.contains("unreached"), "refused", &last)?;
    same("requests", cloned.home.place.model.requests().len(), 0)?;

    ui.end()
}
