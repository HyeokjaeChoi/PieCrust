//! What a UI tells the user of while it is not in front. The words are PieCrust's own: a
//! notification shows outside the window, so nothing of the session is in one, and none can answer
//! anything.

use piecrust_core::{Event, MessageEnd, PromptAnswer, Session, Turn, step};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// An approval waits.
    Approval,
    /// The run is over and its plan waits for an answer.
    Question,
    Done,
    Failed,
}

impl Notice {
    pub fn words(self) -> &'static str {
        match self {
            Self::Approval => "승인을 기다립니다",
            Self::Question => "제안한 계획이 답을 기다립니다",
            Self::Done => "작업이 끝났습니다",
            Self::Failed => "작업이 실패했습니다",
        }
    }
}

/// Follows the events of one session, to say how a run has ended.
#[derive(Debug, Default)]
pub struct Watch {
    failed: bool,
}

impl Watch {
    /// `core::step`, and what of it the user is told of.
    pub fn step(&mut self, session: &mut Session, event: Event) -> Option<Notice> {
        match &event {
            Event::RunStarted => self.failed = false,
            Event::MessageFinished { end, .. } => {
                self.failed = matches!(end, MessageEnd::Failed(_));
            }
            Event::PromptAnswered(PromptAnswer::Refused(_)) => self.failed = true,
            _ => {}
        }
        let before = session.turn();
        // A UI carries out no effects.
        drop(step(session, event));
        // A run that the user stops ends before their eyes.
        if !matches!(before, Turn::Waiting | Turn::Running) {
            return None;
        }
        let notice = match session.turn() {
            Turn::Ended => Notice::Failed,
            Turn::Idle if self.failed => Notice::Failed,
            Turn::Idle if session.proposal().is_some() => Notice::Question,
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
                told.extend(watch.step(&mut session, event));
            }
            told
        };
        let asked = || Event::Submit("secret words".into());
        let started = || Event::PromptAnswered(PromptAnswer::Started);
        let failed = Event::MessageFinished {
            blocks: Vec::new(),
            end: MessageEnd::Failed("529".into()),
        };
        assert_eq!(told(vec![asked(), started(), Event::RunSettled]), [Notice::Done]);
        assert_eq!(
            told(vec![asked(), started(), failed, Event::RunSettled]),
            [Notice::Failed]
        );
        assert_eq!(
            told(vec![asked(), started(), Event::HarnessExited]),
            [Notice::Failed]
        );
        let stopped = vec![asked(), started(), Event::Abort, Event::RunSettled];
        assert_eq!(told(stopped), []);
    }
}
