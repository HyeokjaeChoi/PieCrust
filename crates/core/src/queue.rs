//! Messages that are sent while a run goes on, until the harness takes them. Their words are the
//! user's own, as a UI sent them, so they can go back into an input. Only that the harness holds
//! them, and when it takes one, is reported from inside.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::session::{Event, STOP_JOB};

/// Messages that can wait at once. Each of them is kept and sent to every UI.
const MOST: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub text: String,
    /// It changes the direction of the run, instead of following it.
    pub steers: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    /// Sent and not answered, oldest first. The flag says that a run was going on. `None` for one
    /// that was taken back: its answer still comes, and is not for the next one.
    sent: VecDeque<Option<(Waiting, bool)>>,
    /// In the harness, oldest first.
    waiting: VecDeque<Waiting>,
    /// How many the harness last said that it holds: to steer with, and to follow up.
    held: [u32; 2],
}

impl Queue {
    pub(crate) fn takes_more(&self) -> bool {
        self.sent.len() + self.waiting.len() < MOST
    }

    pub(crate) fn sent(&mut self, text: &str, steers: bool, during_run: bool) {
        let text = text.to_owned();
        let message = Waiting { text, steers };
        self.sent.push_back(Some((message, during_run)));
    }

    /// The harness has answered the oldest one.
    pub(crate) fn answered(&mut self, queued: bool) {
        if let Some(Some((message, _))) = self.sent.pop_front()
            && queued
        {
            self.waiting.push_back(message);
        }
    }

    /// The harness holds so many now. Fewer than before means that it took the oldest ones.
    pub(crate) fn held(&mut self, steering: u32, follow_up: u32) {
        for (steers, now) in [(true, steering), (false, follow_up)] {
            let [steering, follow_up] = &mut self.held;
            let before = if steers { steering } else { follow_up };
            for _ in now..*before {
                if let Some(at) = self.waiting.iter().position(|one| one.steers == steers) {
                    self.waiting.remove(at);
                }
            }
            *before = now;
        }
    }

    /// What the harness has not taken up yet, as far as is known, oldest first. This is what goes
    /// back to the user when it is taken out of the queue.
    pub fn waiting(&self) -> impl Iterator<Item = &Waiting> {
        let unanswered = self.sent.iter().flatten().filter(|(message, during_run)| {
            // The stop of a job is no word of the user: the extension takes it.
            *during_run && !message.text.starts_with(STOP_JOB)
        });
        self.waiting
            .iter()
            .chain(unanswered.map(|(message, _)| message))
    }

    /// The words that this event is about to take out of the queue without a run for them. A UI
    /// asks before it applies the event, and puts them back into its input.
    pub fn returned_by(&self, event: &Event) -> Vec<String> {
        let empties = matches!(event, Event::Abort | Event::Unqueue | Event::HarnessExited);
        let waiting = self.waiting().filter(|_| empties);
        waiting.map(|message| message.text.clone()).collect()
    }

    /// The queue is emptied. Answers to what was sent before may still come.
    pub(crate) fn clear(&mut self) {
        self.sent.iter_mut().for_each(|message| *message = None);
        self.waiting.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PromptAnswer, Session, step};

    fn waiting(session: &Session) -> Vec<(&str, bool)> {
        let waiting = session.queue().waiting();
        waiting.map(|one| (one.text.as_str(), one.steers)).collect()
    }

    fn run(events: impl IntoIterator<Item = Event>) -> Session {
        let mut session = Session::default();
        let started = [
            Event::Submit("first".into()),
            Event::PromptAnswered(PromptAnswer::Started),
            Event::RunStarted,
        ];
        for event in started.into_iter().chain(events) {
            step(&mut session, event);
        }
        session
    }

    #[test]
    fn cp12_message_that_waits_is_lost_or_kept_after_it_was_taken() {
        let queued = Event::PromptAnswered(PromptAnswer::Queued);
        let held = |steering, follow_up| Event::QueueHeld {
            steering,
            follow_up,
        };
        let mut session = run([Event::Submit("later".into())]);
        // Not answered yet, and it is there already. The one that started the run is not.
        assert_eq!(waiting(&session), [("later", false)]);
        for event in [
            held(0, 1),
            queued.clone(),
            Event::Steer("turn".into()),
            held(1, 1),
            queued.clone(),
        ] {
            step(&mut session, event);
        }
        assert_eq!(waiting(&session), [("later", false), ("turn", true)]);
        // The harness takes the one that steers.
        step(&mut session, held(0, 1));
        assert_eq!(waiting(&session), [("later", false)]);
        for event in [Event::Abort, Event::Unqueue, Event::HarnessExited] {
            assert_eq!(session.queue().returned_by(&event), ["later"], "{event:?}");
            let mut session = session.clone();
            step(&mut session, event);
            assert_eq!(waiting(&session), []);
        }
        let settled = Event::RunSettled;
        assert_eq!(session.queue().returned_by(&settled), [""; 0]);

        let session = run([Event::Submit(format!("{STOP_JOB}1"))]);
        assert_eq!(waiting(&session), []);

        // An answer that says started or refused is for nothing that waits.
        for answer in [PromptAnswer::Started, PromptAnswer::Handled] {
            let session = run([Event::Submit("x".into()), Event::PromptAnswered(answer)]);
            assert_eq!(waiting(&session), []);
        }
    }

    #[test]
    fn issue_127_answer_to_words_taken_back_is_paired_with_later_ones() {
        let mut session = run([
            Event::Submit("taken back".into()),
            Event::Unqueue,
            Event::Submit("later".into()),
            // This is for the one that the user has back.
            Event::PromptAnswered(PromptAnswer::Handled),
        ]);
        assert_eq!(waiting(&session), [("later", false)]);
        step(&mut session, Event::PromptAnswered(PromptAnswer::Queued));
        assert_eq!(waiting(&session), [("later", false)]);
    }

    #[test]
    fn cp12_queue_grows_without_end() {
        let mut session = run([]);
        for _ in 0..MOST {
            assert!(session.takes_prompts());
            step(&mut session, Event::Submit("x".into()));
        }
        assert!(!session.takes_prompts());
        assert_eq!(step(&mut session, Event::Steer("y".into())), []);
        assert_eq!(waiting(&session).len(), MOST);
    }
}
