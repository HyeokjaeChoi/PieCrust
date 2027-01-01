//! Side questions. The extension answers them inside pi; what is known of them is here and in no
//! [`Session`], so nothing of them is kept, sent to the model later, or drawn as the conversation.
//!
//! What the extension says counts only for a question that the user has put and that is still open.

use std::sync::Arc;
use std::time::Duration;

use piecrust_core::{Session, Text, Turn};
use piecrust_pi::aside::{self, Says};
use piecrust_protocol::aside::{
    Aside, AsideAsk, Asides, MAX_ANSWER, MAX_QUESTION, MOST_KEPT, MOST_OPEN, State,
};
use tokio::sync::watch;
use tokio::time::timeout;

/// How long pi has to take a question. It answers at once that it did.
const TAKES: Duration = Duration::from_secs(10);

const ALL_OPEN: &str = "곁질문은 한 번에 셋까지 답합니다. 하나가 끝난 뒤에 다시 물으세요";
const NOT_TAKEN: &str = "pi가 질문을 받지 않았습니다. 잠시 뒤에 다시 물으세요";
const OVER: &str = "세션이 끝났습니다";

/// Every clone is the same one.
#[derive(Debug, Clone)]
pub(crate) struct Side {
    all: Arc<watch::Sender<Asides>>,
    takes: Duration,
}

impl Default for Side {
    fn default() -> Self {
        let all = Arc::new(watch::Sender::new(Asides::default()));
        Self { all, takes: TAKES }
    }
}

impl Side {
    pub(crate) fn now(&self) -> Asides {
        self.all.borrow().clone()
    }

    /// Returns once there is something newer than this version.
    pub(crate) async fn follow(&self, version: u64) {
        let mut all = self.all.subscribe();
        // The sender is here.
        drop(all.wait_for(|all| all.version != version).await);
    }

    /// Returns what pi has to be told. `Err` says why it is not asked.
    pub(crate) fn asked(&self, ask: &AsideAsk, session: &Session) -> Result<Vec<u8>, String> {
        match ask {
            AsideAsk::Look | AsideAsk::Follow(_) => Ok(Vec::new()),
            AsideAsk::Put { id, question } => self.put(*id, question.trim(), session),
            AsideAsk::Drop(id) => Ok(self.drop(*id)),
        }
    }

    fn put(&self, id: u64, question: &str, session: &Session) -> Result<Vec<u8>, String> {
        let all = self.now().all;
        if all.iter().any(|aside| aside.id == id) {
            return Ok(Vec::new());
        }
        may_ask(question, session)?;
        if all.iter().filter(|aside| aside.state.is_open()).count() >= MOST_OPEN {
            return Err(ALL_OPEN.to_owned());
        }
        self.change(|all| {
            if all.len() >= MOST_KEPT {
                // Fewer than that are open.
                let oldest = all.iter().position(|aside| !aside.state.is_open());
                drop(oldest.map(|oldest| all.remove(oldest)));
            }
            all.push(Aside {
                id,
                question: Text::new(question),
                answer: Text::default(),
                state: State::Asked,
            });
            true
        });
        let side = self.clone();
        let mut watch = side.all.subscribe();
        drop(tokio::spawn(async move {
            let left_asked = timeout(
                side.takes,
                watch.wait_for(|all| {
                    let mut all = all.all.iter();
                    all.find(|aside| aside.id == id)
                        .is_none_or(|aside| aside.state != State::Asked)
                }),
            )
            .await;
            if left_asked.is_err() {
                side.end(id, |state| *state == State::Asked, NOT_TAKEN);
            }
        }));
        Ok(aside::put(id, question))
    }

    fn drop(&self, id: u64) -> Vec<u8> {
        let mut stops = false;
        self.change(|all| {
            let Some(at) = all.iter().position(|aside| aside.id == id) else {
                return false;
            };
            match all.get_mut(at) {
                Some(aside) if aside.state.is_open() => {
                    aside.state = State::Stopped;
                    stops = true;
                }
                _ => drop(all.remove(at)),
            }
            true
        });
        if stops { aside::stop(id) } else { Vec::new() }
    }

    /// What the extension said.
    pub(crate) fn said(&self, note: &str) {
        let Some(said) = aside::said(note) else {
            return;
        };
        self.change(|all| {
            let mut open = all.iter_mut().filter(|aside| aside.state.is_open());
            let Some(aside) = open.find(|aside| aside.id == said.id) else {
                return false;
            };
            let end = said.answer.floor_char_boundary(MAX_ANSWER);
            let is_whole = end == said.answer.len();
            aside.answer = Text::new(said.answer.get(..end).unwrap_or_default());
            aside.state = match said.state {
                Says::Answers => State::Answers,
                Says::Done if is_whole => State::Done,
                Says::Done | Says::Cut => State::Cut,
                Says::Failed => {
                    let end = said.why.floor_char_boundary(1 << 10);
                    State::Failed(Text::new(said.why.get(..end).unwrap_or_default()))
                }
            };
            true
        });
    }

    /// pi is gone.
    pub(crate) fn close(&self) {
        let open = self
            .now()
            .all
            .into_iter()
            .filter(|aside| aside.state.is_open());
        for aside in open {
            self.end(aside.id, State::is_open, OVER);
        }
    }

    fn end(&self, id: u64, if_so: impl Fn(&State) -> bool, why: &str) {
        self.change(|all| {
            let mut all = all.iter_mut();
            let Some(aside) = all.find(|aside| aside.id == id && if_so(&aside.state)) else {
                return false;
            };
            aside.state = State::Failed(Text::new(why));
            true
        });
    }

    fn change(&self, change: impl FnOnce(&mut Vec<Aside>) -> bool) {
        self.all.send_if_modified(|asides| {
            let changed = change(&mut asides.all);
            asides.version += u64::from(changed);
            changed
        });
    }
}

fn may_ask(question: &str, session: &Session) -> Result<(), String> {
    let why = match session.turn() {
        _ if !(1..=MAX_QUESTION).contains(&question.len()) => "질문이 비었거나 너무 깁니다",
        Turn::Ended => OVER,
        Turn::Stopping => "작업을 멈추는 중입니다. 잠시 뒤에 다시 물으세요",
        _ if session.status().compacting.is_some() => {
            "대화를 압축하는 중입니다. 끝난 뒤에 다시 물으세요"
        }
        Turn::Idle | Turn::Waiting | Turn::Running => return Ok(()),
    };
    Err(why.to_owned())
}

#[cfg(test)]
mod tests {
    use piecrust_core::status::{Compacting, Report};
    use piecrust_core::{Event, step};

    use super::*;

    fn put(side: &Side, id: u64) -> Result<Vec<u8>, String> {
        let question = "why\n\"this\"?".to_owned();
        side.asked(&AsideAsk::Put { id, question }, &Session::default())
    }

    fn says(side: &Side, id: u64, state: &str, answer: &str) {
        side.said(&format!(
            r#"{{"id":"{id}","state":"{state}","answer":"{answer}","why":"no"}}"#
        ));
    }

    fn all(side: &Side) -> Vec<(u64, String, State)> {
        let all = side.now().all.into_iter();
        all.map(|aside| (aside.id, aside.answer.as_str().to_owned(), aside.state))
            .collect()
    }

    #[tokio::test]
    async fn cp32_code_inside_begins_or_changes_a_side_question() {
        let side = Side::default();
        says(&side, 7, "answers", "forged");
        assert_eq!(side.now(), Asides::default());

        let told = String::from_utf8(put(&side, 7).unwrap()).unwrap();
        assert!(told.contains("/piecrust-aside {"), "{told}");
        says(&side, 8, "done", "of another");
        side.said("{}");
        assert_eq!(all(&side), [(7, String::new(), State::Asked)]);
        says(&side, 7, "answers", "be");
        says(&side, 7, "done", "because");
        // It is over.
        says(&side, 7, "failed", "");
        assert_eq!(all(&side), [(7, "because".to_owned(), State::Done)]);
    }

    #[tokio::test]
    async fn cp32_side_question_is_asked_twice_or_without_end() {
        let side = Side::default();
        assert!(!put(&side, 0).unwrap().is_empty());
        assert_eq!(put(&side, 0), Ok(Vec::new()));
        for id in 1..MOST_OPEN as u64 {
            assert!(!put(&side, id).unwrap().is_empty());
        }
        assert_eq!(put(&side, 99), Err(ALL_OPEN.to_owned()));
        for id in 0..20 {
            says(&side, id, "done", "x");
            put(&side, 100 + id).unwrap();
            says(&side, 100 + id, "done", "x");
        }
        assert_eq!(side.now().all.len(), MOST_KEPT);

        let long = "가".repeat(MAX_ANSWER);
        put(&side, 200).unwrap();
        says(&side, 200, "done", &long);
        let last = side.now().all.pop().unwrap();
        assert_eq!(last.state, State::Cut);
        assert!(last.answer.as_str().len() <= MAX_ANSWER);
    }

    #[tokio::test]
    async fn cp32_stopped_side_question_goes_on() {
        let side = Side::default();
        put(&side, 1).unwrap();
        let stop = side.asked(&AsideAsk::Drop(1), &Session::default());
        let stop = String::from_utf8(stop.unwrap()).unwrap();
        assert!(stop.contains("/piecrust-aside-stop 1"), "{stop}");
        says(&side, 1, "answers", "still");
        assert_eq!(all(&side), [(1, String::new(), State::Stopped)]);
        // The second one takes it away.
        assert_eq!(
            side.asked(&AsideAsk::Drop(1), &Session::default()),
            Ok(Vec::new())
        );
        assert_eq!(all(&side), []);
    }

    #[tokio::test]
    async fn cp32_question_that_pi_did_not_take_waits_for_ever() {
        let side = Side {
            takes: Duration::from_millis(20),
            ..Side::default()
        };
        put(&side, 1).unwrap();
        put(&side, 2).unwrap();
        says(&side, 2, "answers", "x");
        let version = side.now().version;
        side.follow(version).await;
        let failed = State::Failed(Text::new(NOT_TAKEN));
        let answers = (2, "x".to_owned(), State::Answers);
        assert_eq!(all(&side), [(1, String::new(), failed), answers]);
        side.close();
        assert!(!side.now().all.iter().any(|aside| aside.state.is_open()));
    }

    #[test]
    fn cp32_side_question_is_lost_without_a_word() {
        let mut session = Session::default();
        assert_eq!(may_ask("x", &session), Ok(()));
        assert!(may_ask("", &session).is_err());
        assert!(may_ask(&"x".repeat(MAX_QUESTION + 1), &session).is_err());
        let compacts = Report::Compacting(Compacting::Ordered);
        step(&mut session, Event::Reported(compacts));
        assert!(may_ask("x", &session).unwrap_err().contains("압축"));
        for event in [Event::Abort, Event::HarnessExited] {
            step(&mut session, event);
            assert!(may_ask("x", &session).is_err());
        }
    }
}
