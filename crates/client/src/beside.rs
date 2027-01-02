//! The side questions of the open session, as both UIs follow them.

use std::hash::{BuildHasher, RandomState};

use piecrust_core::Text;
use piecrust_protocol::aside::{Aside, AsideAsk, Asides, MAX_QUESTION, State};
use piecrust_protocol::{Ask, Found};

use crate::provider;

/// What both UIs say about them.
pub const ABOUT: &str = "지금까지의 대화로 답합니다. 도구는 쓰지 않고, 질문과 답은 대화에 남지 \
않습니다. 비용은 이 세션에 더합니다";
pub const NONE: &str = "아직 물은 것이 없습니다";
/// Said when one is over that is not on the screen.
pub const ANSWERED: &str = "곁질문의 답이 있습니다. /곁질문에서 볼 수 있습니다";

/// Begins anew with every session and every link.
#[derive(Debug, Default)]
pub struct Beside {
    now: Option<Asides>,
    /// Why what was asked last did not happen.
    problem: Option<Text>,
    /// The session will say when something has changed.
    follows: bool,
}

impl Beside {
    /// A question, or `None` for one that is empty or too long. **Only a press of the user may
    /// lead here.**
    pub fn put(question: &str) -> Option<Ask> {
        let question = question.trim().to_owned();
        let fits = (1..=MAX_QUESTION).contains(&question.len());
        let id = RandomState::new().hash_one(0_u8);
        fits.then_some(Ask::Aside(AsideAsk::Put { id, question }))
    }

    /// The oldest first. `None` until the session has told.
    pub fn all(&self) -> Option<&[Aside]> {
        Some(&self.now.as_ref()?.all)
    }

    pub fn problem(&self) -> Option<&Text> {
        self.problem.as_ref()
    }

    /// Takes an answer of the session, and returns what to ask next and whether one is over now
    /// that was open before.
    pub fn arrived(&mut self, ask: &Ask, found: &Found) -> (Option<Ask>, bool) {
        let (Ask::Aside(ask), Found::Asides(found)) = (ask, found) else {
            return (None, false);
        };
        let followed = matches!(ask, AsideAsk::Follow(_));
        self.follows &= !followed;
        let found = match found {
            Ok(found) => found,
            Err(why) => {
                self.problem = Some(why.clone());
                return (None, false);
            }
        };
        if !followed {
            self.problem = None;
        }
        // Two answers can come in another order than they were made in.
        let known = self.now.as_ref().map(|now| now.version);
        let ended = |aside: &Aside| {
            let mut before = self.all().unwrap_or_default().iter();
            let was_open = before.any(|old| old.id == aside.id && old.state.is_open());
            was_open && !aside.state.is_open() && aside.state != State::Stopped
        };
        let ended = known < Some(found.version) && found.all.iter().any(ended);
        if known <= Some(found.version) {
            self.now = Some(found.clone());
        }
        let now = self.now.as_ref();
        let open = now.filter(|now| now.all.iter().any(|aside| aside.state.is_open()));
        let next = open.filter(|_| !self.follows).map(|now| now.version);
        self.follows |= next.is_some();
        (
            next.map(|version| Ask::Aside(AsideAsk::Follow(version))),
            ended,
        )
    }
}

/// What is said of one below its question, and what came for an answer, where that says it in the
/// words of somebody else.
pub fn state(state: &State) -> (String, Option<&str>) {
    let words = match state {
        State::Asked => "모델에게 묻는 중입니다".to_owned(),
        State::Answers => "답하는 중입니다".to_owned(),
        State::Done => String::new(),
        State::Cut => "답이 너무 길어 여기서 잘렸습니다".to_owned(),
        State::Stopped => "멈췄습니다".to_owned(),
        State::Failed(why) if why.as_str().is_empty() => "답을 받지 못했습니다".to_owned(),
        State::Failed(why) => match provider::refused(why.as_str()) {
            Some(means) => return (means.to_owned(), Some(why.as_str())),
            None => format!("답을 받지 못했습니다: {}", why.as_str()),
        },
    };
    (words, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asides(version: u64, states: &[State]) -> Found {
        let aside = |(id, state): (usize, &State)| Aside {
            id: id as u64,
            question: Text::new("q"),
            answer: Text::default(),
            state: state.clone(),
        };
        let all = states.iter().enumerate().map(aside).collect();
        Found::Asides(Ok(Asides { version, all }))
    }

    #[test]
    fn cp32_answer_is_never_shown_or_asked_for_without_end() {
        const LOOK: Ask = Ask::Aside(AsideAsk::Look);
        const fn follow(version: u64) -> Ask {
            Ask::Aside(AsideAsk::Follow(version))
        }
        let mut beside = Beside::default();
        // Nothing is open, so nothing will change by itself.
        assert_eq!(beside.arrived(&LOOK, &asides(0, &[])), (None, false));
        let put = Beside::put(" q ").unwrap();
        let next = beside.arrived(&put, &asides(1, &[State::Asked]));
        assert_eq!(next, (Some(follow(1)), false));
        // The session answers that one still.
        let next = beside.arrived(&LOOK, &asides(1, &[State::Asked]));
        assert_eq!(next, (None, false));
        let next = beside.arrived(&follow(1), &asides(3, &[State::Answers]));
        assert_eq!(next, (Some(follow(3)), false));
        // An older answer comes later.
        beside.arrived(&LOOK, &asides(2, &[State::Asked]));
        assert_eq!(
            beside.all().and_then(|all| all.first()).map(|a| &a.state),
            Some(&State::Answers)
        );
        let next = beside.arrived(&follow(3), &asides(4, &[State::Done]));
        assert_eq!(next, (None, true));
        assert_eq!(
            beside.arrived(&LOOK, &asides(4, &[State::Done])),
            (None, false)
        );
    }

    #[test]
    fn cp32_why_a_question_was_refused_is_lost_or_stays() {
        let mut beside = Beside::default();
        let put = Beside::put("q").unwrap();
        beside.arrived(&put, &asides(1, &[State::Asked]));
        let refused = Found::Asides(Err(Text::new("three at once")));
        beside.arrived(&put, &refused);
        assert_eq!(beside.all().unwrap().len(), 1);
        // The answer to another question goes on.
        let follow = Ask::Aside(AsideAsk::Follow(1));
        beside.arrived(&follow, &asides(2, &[State::Answers]));
        assert_eq!(beside.problem().unwrap().as_str(), "three at once");
        beside.arrived(&put, &asides(3, &[State::Answers, State::Asked]));
        assert_eq!(beside.problem(), None);
        assert_eq!(Beside::put(" \n"), None);
        assert_eq!(Beside::put(&"가".repeat(MAX_QUESTION / 3 + 1)), None);
    }
}
