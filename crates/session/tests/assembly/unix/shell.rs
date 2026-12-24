//! A command that the user runs with `!` runs inside the sandbox, and the model learns of it.

use std::fs;

use piecrust_client::Command;
use piecrust_core::{Item, Turn};

use super::fixture::{Root, Tried, check, done, outputs, same};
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
