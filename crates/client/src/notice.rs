//! What a UI tells the user of while it is not in front. The words are PieCrust's own: a
//! notification shows outside the window, so nothing of the session is in one, and none can answer
//! anything.

use piecrust_core::{Event, MessageEnd, PromptAnswer, Session, Turn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// An approval waits.
    Approval,
    /// The model has asked something, and its run waits.
    Question,
    /// The run is over and its plan waits for an answer.
    Plan,
    Done,
    Failed,
}

impl Notice {
    pub fn words(self) -> &'static str {
        match self {
            Self::Approval => "승인을 기다립니다",
            Self::Question => "질문이 답을 기다립니다",
            Self::Plan => "제안한 계획이 답을 기다립니다",
            Self::Done => "작업이 끝났습니다",
            Self::Failed => "작업이 실패했습니다",
        }
    }
}

/// Follows the events of one session, to say what a run waits for and how it has ended.
#[derive(Debug, Default)]
pub struct Watch {
    failed: bool,
}

/// How the session was before an event.
#[derive(Debug, Clone, Copy)]
pub struct Before {
    turn: Turn,
    asked: bool,
}

impl Watch {
    /// Call it with each event before the session takes it in, and [`Self::after`] behind that.
    pub fn before(&mut self, session: &Session, event: &Event) -> Before {
        match event {
            Event::RunStarted => self.failed = false,
            Event::MessageFinished { end, .. } => {
                self.failed = matches!(end, MessageEnd::Failed(_));
            }
            Event::PromptAnswered(_, PromptAnswer::Refused(_)) => self.failed = true,
            _ => {}
        }
        Before {
            turn: session.turn(),
            asked: session.question().is_some(),
        }
    }

    /// What the user is told of what the event did.
    pub fn after(&mut self, before: Before, session: &Session) -> Option<Notice> {
        if !before.asked && session.question().is_some() {
            return Some(Notice::Question);
        }
        // A run that the user stops ends before their eyes.
        if !matches!(before.turn, Turn::Waiting | Turn::Running) {
            return None;
        }
        let notice = match session.turn() {
            Turn::Ended => Notice::Failed,
            Turn::Idle if self.failed => Notice::Failed,
            Turn::Idle if session.proposal().is_some() => Notice::Plan,
            Turn::Idle => Notice::Done,
            Turn::Waiting | Turn::Running | Turn::Stopping => return None,
        };
        self.failed = false;
        Some(notice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cp12_notice_says_the_wrong_end_of_a_run_or_none() {
        let told = |events: Vec<Event>| {
            let (mut session, mut watch) = (Session::default(), Watch::default());
            let mut told = Vec::new();
            for event in events {
                let before = watch.before(&session, &event);
                drop(piecrust_core::step(&mut session, event));
                told.extend(watch.after(before, &session));
            }
            told
        };
        let asked = || Event::Submit("secret words".into());
        let started = || Event::PromptAnswered(0, PromptAnswer::Started);
        let failed = Event::MessageFinished {
            blocks: Vec::new(),
            end: MessageEnd::Failed("529".into()),
        };
        assert_eq!(
            told(vec![asked(), started(), Event::RunSettled]),
            [Notice::Done]
        );
        assert_eq!(
            told(vec![asked(), started(), failed, Event::RunSettled]),
            [Notice::Failed]
        );
        assert_eq!(
            told(vec![asked(), started(), Event::HarnessExited]),
            [Notice::Failed]
        );
        let settled = Event::RunSettled;
        let stopped = vec![
            asked(),
            started(),
            Event::Abort,
            settled,
            Event::AbortConfirmed,
        ];
        assert_eq!(told(stopped), []);
        let question = Event::Asked {
            id: "1".into(),
            question: "secret words".into(),
            choices: Vec::new(),
        };
        // It is said once, and the end of its run after it.
        let asking = vec![
            asked(),
            started(),
            Event::RunStarted,
            question,
            Event::RunSettled,
        ];
        assert_eq!(told(asking), [Notice::Question, Notice::Done]);
    }
}
