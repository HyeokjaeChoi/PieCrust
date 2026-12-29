//! Messages that are sent while a run goes on, until the harness takes them. Their words are the
//! user's own, as a UI sent them, so they can go back into an input. Only that the harness holds
//! them, and when it takes one, is reported from inside.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::goal;
use crate::session::{Event, PromptAnswer, STOP_JOB};

/// Messages that can wait at once. Each of them is kept and sent to every UI.
const MOST: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    pub text: String,
    /// It changes the direction of the run, instead of following it.
    pub steers: bool,
}

impl Waiting {
    /// No word of the user: the stop of a job, which the extension takes, or a run for a goal.
    fn is_ours(&self) -> bool {
        self.text.starts_with(STOP_JOB) || goal::read(&self.text).is_some()
    }
}

/// How far a message has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Place {
    /// Sent to begin a run, and not answered.
    Sent,
    /// Sent while a run went on, and not answered.
    SentInRun,
    /// Taken back, or stopped. Its answer may still come.
    Gone,
    /// The harness has said that it holds it.
    Held,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Queue {
    /// The number of the next message to this harness.
    next: u64,
    /// By their numbers, so in the order in which they were sent. The answers come in any order,
    /// and one may never come.
    messages: BTreeMap<u64, (Waiting, Place)>,
    /// How many the harness last said that it holds: to steer with, and to follow up.
    held: [u32; 2],
}

impl Queue {
    pub(crate) fn takes_more(&self) -> bool {
        self.messages.len() < MOST
    }

    /// Returns the number that its answer has to carry.
    pub(crate) fn sent(&mut self, text: &str, steers: bool, during_run: bool) -> u64 {
        let text = text.to_owned();
        let place = if during_run {
            Place::SentInRun
        } else {
            Place::Sent
        };
        let number = self.next;
        self.next += 1;
        let message = (Waiting { text, steers }, place);
        self.messages.insert(number, message);
        number
    }

    /// Whether every answer has come. One that has not can still start a run after an abort.
    pub(crate) fn all_answered(&self) -> bool {
        self.messages
            .values()
            .all(|(_, place)| *place == Place::Held)
    }

    /// The harness has answered the one with this number, and may hold it now. `false` if none
    /// waits for this answer: code inside can write any.
    pub(crate) fn answered(&mut self, number: u64, holds: bool) -> bool {
        let Some((_, place)) = self.messages.get_mut(&number) else {
            return false;
        };
        match place {
            Place::Held => return false,
            Place::Sent | Place::SentInRun if holds => *place = Place::Held,
            Place::Sent | Place::SentInRun | Place::Gone => {
                self.messages.remove(&number);
            }
        }
        true
    }

    /// The harness holds so many now. Fewer than before means that it took the oldest ones.
    pub(crate) fn held(&mut self, steering: u32, follow_up: u32) {
        for (steers, now) in [(true, steering), (false, follow_up)] {
            let [steering, follow_up] = &mut self.held;
            let before = if steers { steering } else { follow_up };
            for _ in now..*before {
                let taken = self
                    .messages
                    .iter()
                    .find(|(_, (one, place))| *place == Place::Held && one.steers == steers);
                if let Some(number) = taken.map(|(number, _)| *number) {
                    self.messages.remove(&number);
                }
            }
            *before = now;
        }
    }

    /// What the harness has not taken up yet, as far as is known, oldest first. This is what goes
    /// back to the user when it is taken out of the queue.
    pub fn waiting(&self) -> impl Iterator<Item = &Waiting> {
        let waits = |(message, place): &&(Waiting, Place)| {
            matches!(place, Place::SentInRun | Place::Held) && !message.is_ours()
        };
        let waiting = self.messages.values().filter(waits);
        waiting.map(|(message, _)| message)
    }

    /// The words that this event is about to take out of the queue without a run for them. A UI
    /// asks before it applies the event, and puts them back into its input. When the harness ends,
    /// they are in [`Session::untaken`](crate::Session::untaken).
    pub fn returned_by(&self, event: &Event) -> Vec<String> {
        let goes = |(number, (message, place)): &(&u64, &(Waiting, Place))| {
            let returned = if matches!(event, Event::Abort | Event::Unqueue) {
                matches!(place, Place::SentInRun | Place::Held)
            } else if let Event::PromptAnswered(answered, PromptAnswer::Handled) = event {
                // A hook has refused it, or was stopped while it looked at it.
                *number == answered && matches!(place, Place::Sent | Place::SentInRun)
            } else {
                false
            };
            returned && !message.is_ours()
        };
        let returned = self.messages.iter().filter(goes);
        returned
            .map(|(_, (message, _))| message.text.clone())
            .collect()
    }

    /// The queue is emptied. Answers to what was sent before may still come, and one that was to
    /// begin a run is not taken back: its answer says whether the harness has taken it up.
    pub(crate) fn clear(&mut self) {
        self.messages.retain(|_, (_, place)| *place != Place::Held);
        for (_, place) in self.messages.values_mut() {
            if *place == Place::SentInRun {
                *place = Place::Gone;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Session, Turn, step};

    fn waiting(session: &Session) -> Vec<(&str, bool)> {
        let waiting = session.queue().waiting();
        waiting.map(|one| (one.text.as_str(), one.steers)).collect()
    }

    fn run(events: impl IntoIterator<Item = Event>) -> Session {
        let mut session = Session::default();
        let started = [
            Event::Submit("first".into()),
            Event::PromptAnswered(0, PromptAnswer::Started),
            Event::RunStarted,
            Event::UserMessage("first".into()),
        ];
        for event in started.into_iter().chain(events) {
            step(&mut session, event);
        }
        session
    }

    #[test]
    fn cp12_message_that_waits_is_lost_or_kept_after_it_was_taken() {
        let queued = |number| Event::PromptAnswered(number, PromptAnswer::Queued);
        let held = |steering, follow_up| Event::QueueHeld {
            steering,
            follow_up,
        };
        let mut session = run([Event::Submit("later".into())]);
        // Not answered yet, and it is there already. The one that started the run is not.
        assert_eq!(waiting(&session), [("later", false)]);
        for event in [
            held(0, 1),
            queued(1),
            Event::Steer("turn".into()),
            held(1, 1),
            queued(2),
        ] {
            step(&mut session, event);
        }
        assert_eq!(waiting(&session), [("later", false), ("turn", true)]);
        // The harness takes the one that steers.
        step(&mut session, held(0, 1));
        assert_eq!(waiting(&session), [("later", false)]);
        for event in [Event::Abort, Event::Unqueue, Event::HarnessExited] {
            // Those of a harness that is gone stand in the session.
            let mut back = session.queue().returned_by(&event);
            let mut session = session.clone();
            step(&mut session, event.clone());
            back.extend_from_slice(session.untaken());
            assert_eq!(back, ["later"], "{event:?}");
            assert_eq!(waiting(&session), []);
        }
        let settled = Event::RunSettled;
        assert_eq!(session.queue().returned_by(&settled), [""; 0]);

        let session = run([Event::Submit(format!("{STOP_JOB}1"))]);
        assert_eq!(waiting(&session), []);

        // An answer that says started or refused is for nothing that waits.
        for answer in [PromptAnswer::Started, PromptAnswer::Handled] {
            let session = run([Event::Submit("x".into()), Event::PromptAnswered(1, answer)]);
            assert_eq!(waiting(&session), []);
        }
    }

    #[test]
    fn cp12_words_that_a_hook_refused_or_a_stop_held_are_lost() {
        let handled = |number| Event::PromptAnswered(number, PromptAnswer::Handled);
        let after = |events: &[Event]| {
            let mut session = Session::default();
            for event in events {
                step(&mut session, event.clone());
            }
            session
        };
        let none = [""; 0];
        let refused = |events: &[Event]| {
            let mut session = after(events);
            let back = session.queue().returned_by(&handled(0));
            step(&mut session, handled(0));
            assert_eq!(session.queue().returned_by(&handled(0)), none);
            (back, session.turn())
        };
        let first = Event::Submit("first".into());
        let back = (vec!["first".to_owned()], Turn::Idle);
        assert_eq!(refused(std::slice::from_ref(&first)), back);
        // It was with a hook when the user stopped, and nothing but its answer brings it back.
        let stopped = [first.clone(), Event::Abort, Event::AbortConfirmed];
        assert_eq!(refused(&stopped), back);
        assert_eq!(refused(&[first.clone(), Event::Unqueue]), back);
        let session = after(std::slice::from_ref(&first));
        assert_eq!(session.queue().returned_by(&Event::Abort), none);
        // Those behind it are back at the stop, and not once more.
        let two = [first.clone(), Event::Steer("second".into())];
        let session = after(&two);
        assert_eq!(session.queue().returned_by(&Event::Abort), ["second"]);
        assert_eq!(session.queue().returned_by(&handled(1)), ["second"]);
        let session = after(&[&two[..], &[Event::Abort]].concat());
        assert_eq!(session.queue().returned_by(&handled(1)), none);
        // Nobody answers any more: #225 moves them to `Session::untaken`.
        let exited = Event::HarnessExited;
        assert_eq!(session.queue().returned_by(&exited), none);
        let mut single = after(std::slice::from_ref(&first));
        step(&mut single, exited.clone());
        assert_eq!(single.untaken(), ["first"]);
        assert_eq!(single.queue().returned_by(&handled(0)), none);
        let mut session = after(&two);
        assert_eq!(session.queue().returned_by(&exited), none);
        step(&mut session, exited.clone());
        assert_eq!(session.untaken(), ["first", "second"]);
        assert_eq!(session.queue().returned_by(&exited), none);
        // One that the harness has taken up is in the conversation, and a stop of a job is no word.
        let session = run([]);
        assert_eq!(session.queue().returned_by(&handled(0)), none);
        let session = after(&[Event::Submit(format!("{STOP_JOB}1"))]);
        assert_eq!(session.queue().returned_by(&handled(0)), none);
        assert_eq!(session.queue().returned_by(&exited), none);
    }

    #[test]
    fn issue_127_answers_in_another_order_are_paired_with_the_wrong_messages() {
        let answer = Event::PromptAnswered;
        let mut session = run([
            Event::Submit("taken back".into()),
            Event::Unqueue,
            Event::Submit("later".into()),
            Event::Steer("turn".into()),
        ]);
        let both = [("later", false), ("turn", true)];
        assert_eq!(waiting(&session), both);
        // The last is answered first, and the one that the user has back is not there again.
        for event in [
            answer(3, PromptAnswer::Queued),
            answer(1, PromptAnswer::Queued),
            answer(2, PromptAnswer::Queued),
        ] {
            step(&mut session, event);
            assert_eq!(waiting(&session), both);
        }
        // Answered already, and never sent.
        for number in [0, 1, 3, 4, u64::MAX] {
            let before = session.clone();
            for answer in [PromptAnswer::Handled, PromptAnswer::Refused("no".into())] {
                step(&mut session, Event::PromptAnswered(number, answer));
            }
            assert_eq!(session, before);
        }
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
