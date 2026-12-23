//! The user's yes and no on their way: from a real session to real UIs in other processes, and
//! back.

use std::time::Duration;

use piecrust_client::approval::{Answer, Ending, Event, Question, RequestId, What};
use piecrust_client::{Command, Open, Update, connect};
use piecrust_core::{Session, Turn};
use piecrust_protocol::{SessionId, ToSession, ToUi};

use super::fixture::{Root, Tried, bash, done, output, same};
use super::ui::{Home, Played, Ui};

/// The user may have been looking at a screen that was not true any more.
pub(crate) fn cp11_answer_goes_over_a_link_that_did_not_bring_the_question() -> Tried {
    let root = Root::new()?;
    let home = Home::new(&root, [])?;
    let id = SessionId::new(11);
    let played = Played::new(&home, id.clone())?;
    let question = |number| Question {
        id: RequestId { process: 1, number },
        what: What::Host("new.example".to_owned()),
        warnings: Vec::new(),
        unknown: 0,
        unanswered: None,
        hold: Duration::ZERO,
    };
    let asks = |number| ToUi::Approval(Event::Asked(question(number)));
    let approves = |number| ToSession::Answer {
        id: question(number).id,
        unknown: 0,
        answer: Answer::Approve,
    };
    let next_is = |ui: &mut Ui, text: &str| -> Tried<ToSession> {
        ui.send(Command::Submit(text.to_owned()))?;
        Ok(ToSession::Submit(text.to_owned()))
    };

    let link = connect(home.config.clone(), Some(Open::Existing(id.to_string())));
    let mut first = played.accept()?;
    first.send(&played.whole(0, Session::default()))?;
    let mut ui = Ui::attached(link)?;
    // Nobody has asked.
    ui.answer(&question(1), Answer::Approve)?;
    first.expect(&next_is(&mut ui, "one")?)?;
    first.send(&asks(1))?;
    same("the question", ui.asked()?, question(1))?;
    // Somebody else was faster.
    first.send(&ToUi::Approval(Event::Approved(question(1).id)))?;
    ui.approval()?;
    ui.answer(&question(1), Answer::Approve)?;
    first.expect(&next_is(&mut ui, "two")?)?;
    // The twin.
    first.send(&asks(2))?;
    ui.asked()?;
    ui.answer(&question(2), Answer::Approve)?;
    first.expect(&approves(2))?;

    // The link is lost, and nobody knows whether the session process has read that.
    drop(first);
    let mut second = played.accept()?;
    ui.answer(&question(2), Answer::Approve)?;
    let next = next_is(&mut ui, "three")?;
    second.send(&played.whole(0, Session::default()))?;
    second.send(&asks(2))?;
    second.expect(&next)?;
    // It is asked again, and answered again.
    loop {
        if let Update::Attached { .. } = ui.next()? {
            break;
        }
    }
    same("the question again", ui.asked()?, question(2))?;
    ui.answer(&question(2), Answer::Approve)?;
    second.expect(&approves(2))
}

pub(crate) fn cp11_question_or_its_answer_reaches_only_some_uis() -> Tried {
    let root = Root::new()?;
    let script = "curl -s https://new.example; echo $?";
    let home = Home::new(&root, [bash(script), done()])?;
    let mut first = home.open(home.new_session())?;
    let id = first.id.clone();
    first.submit("go on")?;
    let question = first.asked()?;
    let what = What::Host("new.example".to_owned());
    same("the question", &question.what, &what)?;
    first.until_listed(&id, 1)?;

    // The only UI goes. The question waits for the next ones.
    drop(first);
    let mut second = home.open(Open::Existing(id.clone()))?;
    let mut third = home.open(Open::Existing(id.clone()))?;
    same("the second UI", second.asked()?, question.clone())?;
    same("the third UI", third.asked()?, question.clone())?;
    second.answer(&question, Answer::Deny)?;
    let (id_, ending) = (question.id, Ending::Refused);
    let ended = Event::Ended { id: id_, ending };
    same("the second UI", second.approval()?, ended.clone())?;
    same("the third UI", third.approval()?, ended)?;
    second.until_listed(&id, 0)?;
    second.until_turn(Turn::Idle)?;
    // The tunnel was refused.
    same("curl", &*output(&second.session)?, "56")?;
    second.send(Command::End)?;
    same("at the end", third.approval()?, Event::Over)?;
    third.until_turn(Turn::Ended)
}
