//! The model asks the user by the tool of our extension, and the answer comes back to it.

use piecrust_client::Command;
use piecrust_core::Turn;
use piecrust_testkit::{Block, Reply};

use super::fixture::{Root, Tried, check, done, outputs, same};
use super::ui::Home;

pub(crate) fn cp09_real_pi_question_of_the_model_gets_no_answer_or_a_wrong_one() -> Tried {
    let root = Root::new()?;
    let ask = || {
        let input = r#"{"question":"Which one?","choices":["parser","lexer"]}"#;
        Reply::Message(vec![Block::tool("ask_user", input)])
    };
    let home = Home::new(&root, [ask(), done(), ask(), done()])?;
    let mut ui = home.open(home.new_session())?;
    for answer in [Some("the lexer, then the rest"), None] {
        ui.submit("go")?;
        ui.until(|session| session.question().is_some())?;
        let asked = ui.session.question().ok_or("no question")?.clone();
        same("words", asked.text.as_str(), "Which one?")?;
        let choices: Vec<_> = asked.choices.iter().map(|choice| choice.as_str()).collect();
        same("choices", choices, vec!["parser", "lexer"])?;
        same("turn", ui.session.turn(), Turn::Running)?;
        let answer = answer.map(str::to_owned);
        ui.send(Command::Reply {
            id: asked.id,
            answer,
        })?;
        ui.until_turn(Turn::Idle)?;
    }

    let outputs = outputs(&ui.session);
    let expected = [
        "The user answered: the lexer, then the rest",
        "The user did not answer.",
    ];
    same("results", outputs, expected.map(str::to_owned).to_vec())?;
    let asked = home.place.model.requests().pop().ok_or("no request")?.body;
    let told = asked["messages"].to_string();
    check(told.contains(expected[0]), "told to the model", &told)?;

    ui.end()
}
