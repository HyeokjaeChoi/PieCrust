//! The approval protocol: from what the sandbox asks for to what happens outside it.
//!
//! `specs/approval.qnt` is the rule book. Its header has the rules in Korean, TLC checks it in
//! every order of events within a bound, and `approval/tests/replay.rs` replays runs of it on
//! [`step`]. Names match, except that the spec has one `Start` where Rust has one variant per
//! type.
//!
//! [`step`] decides and does nothing else. The caller carries out the effects **in their
//! order** and reports back with an event:
//!
//! | Effect | What the caller does | Event that reports back |
//! |---|---|---|
//! | [`Respond`](Effect::Respond) | answers the submission of this very step | |
//! | [`StartTimer`](Effect::StartTimer) | waits for the expiry time | [`TimerFired`](Event::TimerFired) |
//! | [`Show`](Effect::Show) | puts the question on this UI's screen, in place of any other | [`Answered`](Event::Answered) |
//! | [`Withdraw`](Effect::Withdraw) | takes the question off every screen | |
//! | [`RecordIntent`](Effect::RecordIntent), [`RecordResult`](Effect::RecordResult) | writes the journal and waits until it is on the disk | `IntentRecorded` or `IntentFailed`, `ResultRecorded` or `ResultFailed` |
//! | [`StartPush`](Effect::StartPush), [`StartHostCommand`](Effect::StartHostCommand) | does it, once | [`ActionFinished`](Event::ActionFinished) |
//! | [`AllowHost`](Effect::AllowHost) | [`Policy::approve_host`](crate::Policy::approve_host) in the policy that the proxy reads | |
//! | [`Announce`](Effect::Announce) | tells every UI and whoever waits for the request; its question leaves the screens | |
//! | [`AbortTooLate`](Effect::AbortTooLate) | ends the running action | |
//! | [`RepairRecording`](Effect::RepairRecording) | says that nothing can be approved now, and tries until the journal takes a write | [`RecordingRepaired`](Event::RecordingRepaired) |
//!
//! Every event is safe at any time. One about a request that is not open, or that does not fit
//! where the request is, does nothing. The one promise that this module cannot check is that a
//! report is true: `IntentRecorded` must mean that the record is on the disk.
//!
//! # What to know as the caller
//!
//! - A request that ended is not kept, so an abort of one gets no effect at all. The caller has
//!   had its [`Announce`](Effect::Announce).
//! - An abort is about one request. To stop a turn, send one per open request without handling
//!   another event in between. What the harness asks after that is a new question to the user.
//! - A UI that is told of a question once is not told again. Give every connection its own
//!   [`UiId`].
//! - A push or host command whose requester is gone ends only if it has not started.
//!
//! # What this does not decide
//!
//! What a request means and whether it is well formed is decided before it is submitted, by the
//! module that parses it. [`Push`] and [`HostCommand`] are placeholders for its types.
//! How long the expiry time is belongs to the caller. Memory is bounded by [`QUEUE_LIMIT`] and
//! by the number of times a person answered: hosts they refused and unknown results stay for
//! the life of the process.

mod action;
mod approved;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::mem;

use crate::domain::{Host, HostDenial, HostRules};

pub use action::{Action, Directory, HostCommand, Push};
pub use approved::Approved;
use approved::Grant;

/// Requests that may wait for an answer at once, the one on screen among them. A further one
/// is refused. Each holds what the harness sent.
pub const QUEUE_LIMIT: usize = 16;

/// Names one request, for ever: `process` differs for every start of the session process
/// (see [`recovery`](crate::recovery)). Knowing one allows nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RequestId {
    pub process: u64,
    pub number: u64,
}

/// One connection of a UI, numbered by the caller. Never reuse a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct UiId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Approve,
    Deny,
}

/// How an action went that ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    Failed,
}

/// Why a request ended that nobody answered with no.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Aborted,
    /// The requester is gone.
    Abandoned,
}

/// How a request ended. Only [`Completed`](Self::Completed) and [`Unknown`](Self::Unknown) can
/// have run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settlement {
    /// A UI said no.
    Refused,
    Expired,
    Stopped(Stop),
    /// Approved, but the intent could not be written, so it did not run.
    NotRecorded,
    Completed(Outcome),
    /// It ran, and the result could not be written.
    Unknown,
}

/// What the journal can say about an action whose intent it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conclusion {
    Ran(Outcome),
    DidNotRun(Stop),
}

/// Whether the action of a question has a result that nobody knows, from before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Earlier {
    NothingUnknown,
    /// The same action ran or may have run before. Approving may do it a second time.
    ResultUnknown,
}

#[derive(Debug, Clone)]
pub enum Event {
    /// The harness asks. The first effect answers it.
    Submitted(Action),
    /// The connection that asked is gone.
    RequesterGone(RequestId),
    UiAttached(UiId),
    UiDetached(UiId),
    Answered {
        ui: UiId,
        id: RequestId,
        answer: Answer,
    },
    TimerFired(RequestId),
    AbortRequested(RequestId),
    /// The intent is on the disk and survives a crash.
    IntentRecorded(RequestId),
    IntentFailed(RequestId),
    ActionFinished {
        id: RequestId,
        outcome: Outcome,
    },
    ResultRecorded(RequestId),
    ResultFailed(RequestId),
    /// The journal took a write again.
    RecordingRepaired,
}

/// The answer to a submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// Wait for the [`Effect::Announce`] with this ID. Connections to one host share one.
    Waiting(RequestId),
    QueueFull,
    HostAllowed,
    HostDenied,
}

/// What the caller has to do. An effect that acts outside the sandbox holds an [`Approved`],
/// which nothing but an approval makes and which cannot be copied. Neither can the effect.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum Effect {
    Respond(Reply),
    StartTimer(RequestId),
    Show {
        ui: UiId,
        id: RequestId,
        action: Action,
        earlier: Earlier,
    },
    /// Approved. The request goes on, its question does not.
    Withdraw(RequestId),
    RecordIntent {
        id: RequestId,
        action: Action,
    },
    StartPush(Approved<Push>),
    StartHostCommand(Approved<HostCommand>),
    AllowHost(Approved<Host>),
    RecordResult {
        id: RequestId,
        conclusion: Conclusion,
    },
    /// The request has ended. Unless it completed or is unknown, it did not start and never will.
    Announce {
        id: RequestId,
        settlement: Settlement,
    },
    /// The abort came after the start.
    AbortTooLate(RequestId),
    RepairRecording,
}

/// Where an open request is. One that ended is not kept.
#[derive(Debug)]
enum Phase {
    Pending,
    /// Approved. The start takes the grant.
    RecordingIntent(Grant),
    /// It has ended, but its intent is still on the way to the disk.
    Closing(Stop),
    Running,
    RecordingResult(Outcome),
}

#[derive(Debug)]
struct Request {
    action: Action,
    phase: Phase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recording {
    Working,
    /// A write failed, and none has succeeded since. Nothing is approved.
    Broken,
}

/// The state of all approvals of one session process. [`recovery::recover`](crate::recovery::recover)
/// makes it, and only [`step`] changes it.
#[derive(Debug)]
pub struct Approvals {
    process: u64,
    next: u64,
    queue_limit: usize,
    uis: BTreeSet<UiId>,
    /// The policy file, and what the user answered since this process started.
    hosts: HostRules,
    recording: Recording,
    requests: BTreeMap<RequestId, Request>,
    unknown: BTreeMap<RequestId, Action>,
}

/// Takes one event and says what to do about it.
#[must_use]
pub fn step(state: &mut Approvals, event: Event) -> Vec<Effect> {
    let on_screen = state.question();
    let had_it = state.uis.clone();
    let mut effects = state.decide(event);
    // Whatever changed, every attached UI shows the front of the queue. This comes last, so
    // that the old question is off the screens first.
    let question = state.question();
    if question != on_screen {
        state.show(&state.uis, &mut effects);
    } else {
        state.show(&(&state.uis - &had_it), &mut effects);
    }
    effects
}

impl Approvals {
    pub(crate) fn new(
        process: u64,
        hosts: HostRules,
        unknown: BTreeMap<RequestId, Action>,
    ) -> Self {
        Self {
            process,
            next: 1,
            queue_limit: QUEUE_LIMIT,
            uis: BTreeSet::new(),
            hosts,
            recording: Recording::Working,
            requests: BTreeMap::new(),
            unknown,
        }
    }

    /// The push and host commands that ran or may have run, and nobody knows how it went: from
    /// before the last start of the session process, and from this one. To be shown as such.
    /// None of them is carried out again unless it is asked for and approved again.
    pub fn unknown(&self) -> &BTreeMap<RequestId, Action> {
        &self.unknown
    }

    fn decide(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Submitted(action) => self.submit(action),
            Event::RequesterGone(id) => match self.requests.get(&id).map(|r| &r.action) {
                Some(Action::Push(_) | Action::HostCommand(_)) => self.stop(id, Stop::Abandoned),
                // The answer about a host still serves the next connection.
                Some(Action::OpenHost(_)) | None => vec![],
            },
            Event::UiAttached(ui) => {
                self.uis.insert(ui);
                vec![]
            }
            Event::UiDetached(ui) => {
                self.uis.remove(&ui);
                vec![]
            }
            Event::Answered { ui, id, answer } => self.answer(ui, id, answer),
            Event::TimerFired(id) => match self.phase(id) {
                Some(Phase::Pending) => self.settle(id, Settlement::Expired),
                Some(
                    Phase::RecordingIntent(_)
                    | Phase::Closing(_)
                    | Phase::Running
                    | Phase::RecordingResult(_),
                )
                | None => vec![],
            },
            Event::AbortRequested(id) => match self.phase(id) {
                Some(Phase::Running | Phase::RecordingResult(_)) => vec![Effect::AbortTooLate(id)],
                Some(Phase::Pending | Phase::RecordingIntent(_) | Phase::Closing(_)) | None => {
                    self.stop(id, Stop::Aborted)
                }
            },
            Event::IntentRecorded(id) => self.intent_recorded(id),
            Event::IntentFailed(id) => {
                let mut effects = match self.phase(id) {
                    Some(Phase::RecordingIntent(_)) => self.settle(id, Settlement::NotRecorded),
                    // It ended before, and there is no intent on the disk to close.
                    Some(Phase::Closing(_)) => {
                        self.requests.remove(&id);
                        vec![]
                    }
                    Some(Phase::Pending | Phase::Running | Phase::RecordingResult(_)) | None => {
                        vec![]
                    }
                };
                self.break_recording(&mut effects);
                effects
            }
            Event::ActionFinished { id, outcome } => {
                match self.requests.get_mut(&id).map(|r| &mut r.phase) {
                    Some(phase @ Phase::Running) => {
                        *phase = Phase::RecordingResult(outcome);
                        let conclusion = Conclusion::Ran(outcome);
                        vec![Effect::RecordResult { id, conclusion }]
                    }
                    Some(
                        Phase::Pending
                        | Phase::RecordingIntent(_)
                        | Phase::Closing(_)
                        | Phase::RecordingResult(_),
                    )
                    | None => vec![],
                }
            }
            Event::ResultRecorded(id) => match self.phase(id) {
                Some(&Phase::RecordingResult(outcome)) => {
                    self.settle(id, Settlement::Completed(outcome))
                }
                Some(
                    Phase::Pending | Phase::RecordingIntent(_) | Phase::Closing(_) | Phase::Running,
                )
                | None => vec![],
            },
            Event::ResultFailed(id) => {
                let mut effects = match self.phase(id) {
                    Some(Phase::RecordingResult(_)) => {
                        let request = self.requests.remove(&id);
                        self.unknown.extend(request.map(|r| (id, r.action)));
                        self.settle(id, Settlement::Unknown)
                    }
                    // The result of one that did not run, or nothing that was asked for.
                    Some(
                        Phase::Pending
                        | Phase::RecordingIntent(_)
                        | Phase::Closing(_)
                        | Phase::Running,
                    )
                    | None => vec![],
                };
                self.break_recording(&mut effects);
                effects
            }
            Event::RecordingRepaired => {
                self.recording = Recording::Working;
                vec![]
            }
        }
    }

    fn submit(&mut self, action: Action) -> Vec<Effect> {
        if let Action::OpenHost(host) = &action {
            let known = match self.hosts.check(host) {
                Ok(()) => Some(Reply::HostAllowed),
                Err(HostDenial::DeniedByPolicy | HostDenial::RefusedThisSession) => {
                    Some(Reply::HostDenied)
                }
                // A question is about a host, not about a connection.
                Err(HostDenial::NotListed) => self.asked_about(host).map(Reply::Waiting),
            };
            if let Some(reply) = known {
                return vec![Effect::Respond(reply)];
            }
        }
        let pending = self.requests.values().filter(|r| r.is_pending()).count();
        if pending >= self.queue_limit {
            return vec![Effect::Respond(Reply::QueueFull)];
        }
        let id = RequestId {
            process: self.process,
            number: self.next,
        };
        self.next += 1;
        let phase = Phase::Pending;
        self.requests.insert(id, Request { action, phase });
        vec![Effect::Respond(Reply::Waiting(id)), Effect::StartTimer(id)]
    }

    /// The request about this host whose end a new connection can wait for. One that is
    /// `Closing` has had its end.
    fn asked_about(&self, host: &Host) -> Option<RequestId> {
        let waits = |request: &Request| {
            matches!(&request.action, Action::OpenHost(asked) if asked == host)
                && matches!(request.phase, Phase::Pending | Phase::RecordingIntent(_))
        };
        let mut requests = self.requests.iter();
        requests.find(|(_, r)| waits(r)).map(|(id, _)| *id)
    }

    /// Only an attached UI answers, and only the question that is on its screen.
    fn answer(&mut self, ui: UiId, id: RequestId, answer: Answer) -> Vec<Effect> {
        if !self.uis.contains(&ui) || self.front() != Some(id) {
            return vec![];
        }
        let Some(request) = self.requests.get_mut(&id) else {
            return vec![];
        };
        match (Grant::given_by(answer), self.recording) {
            (Some(grant), Recording::Working) => {
                request.phase = Phase::RecordingIntent(grant);
                let action = request.action.clone();
                vec![Effect::Withdraw(id), Effect::RecordIntent { id, action }]
            }
            // Nothing is approved now. The question stays.
            (Some(_), Recording::Broken) => vec![],
            (None, Recording::Working | Recording::Broken) => {
                if let Action::OpenHost(host) = &request.action {
                    self.hosts.refuse(host.clone());
                }
                self.settle(id, Settlement::Refused)
            }
        }
    }

    fn intent_recorded(&mut self, id: RequestId) -> Vec<Effect> {
        let Some(request) = self.requests.get_mut(&id) else {
            return vec![];
        };
        // `Running` is the next phase of all but a host. A phase that this event does not
        // concern is put back.
        match mem::replace(&mut request.phase, Phase::Running) {
            Phase::RecordingIntent(grant) => match request.action.clone() {
                Action::Push(push) => vec![Effect::StartPush(Approved::new(grant, id, push))],
                Action::HostCommand(command) => {
                    vec![Effect::StartHostCommand(Approved::new(grant, id, command))]
                }
                // The list of hosts is this state itself: it is done at once, and it ends with
                // the process. So a host has no result on the disk.
                Action::OpenHost(host) => {
                    self.hosts.approve(host.clone());
                    let mut effects = vec![Effect::AllowHost(Approved::new(grant, id, host))];
                    effects.extend(self.settle(id, Settlement::Completed(Outcome::Succeeded)));
                    effects
                }
            },
            // Say on the disk that it did not run, so that a restart does not call it unknown.
            Phase::Closing(stop) => {
                self.requests.remove(&id);
                let conclusion = Conclusion::DidNotRun(stop);
                vec![Effect::RecordResult { id, conclusion }]
            }
            other @ (Phase::Pending | Phase::Running | Phase::RecordingResult(_)) => {
                request.phase = other;
                vec![]
            }
        }
    }

    /// Ends a request that has not started. Does nothing to any other.
    fn stop(&mut self, id: RequestId, stop: Stop) -> Vec<Effect> {
        let settlement = Settlement::Stopped(stop);
        match self.requests.get_mut(&id).map(|r| &mut r.phase) {
            Some(Phase::Pending) => self.settle(id, settlement),
            Some(phase @ Phase::RecordingIntent(_)) => {
                *phase = Phase::Closing(stop);
                vec![Effect::Announce { id, settlement }]
            }
            Some(Phase::Closing(_) | Phase::Running | Phase::RecordingResult(_)) | None => vec![],
        }
    }

    fn settle(&mut self, id: RequestId, settlement: Settlement) -> Vec<Effect> {
        self.requests.remove(&id);
        vec![Effect::Announce { id, settlement }]
    }

    /// Any failed write counts, whoever it was for.
    fn break_recording(&mut self, effects: &mut Vec<Effect>) {
        if self.recording == Recording::Working {
            self.recording = Recording::Broken;
            effects.push(Effect::RepairRecording);
        }
    }

    fn phase(&self, id: RequestId) -> Option<&Phase> {
        self.requests.get(&id).map(|request| &request.phase)
    }

    /// The request on screen: the oldest that waits.
    fn front(&self) -> Option<RequestId> {
        let mut requests = self.requests.iter();
        requests.find(|(_, r)| r.is_pending()).map(|(id, _)| *id)
    }

    /// What tells one question from another. The action of an ID never changes.
    fn question(&self) -> Option<(RequestId, Earlier)> {
        let id = self.front()?;
        let action = &self.requests.get(&id)?.action;
        let repeats = self.unknown.values().any(|unknown| unknown == action);
        let earlier = if repeats {
            Earlier::ResultUnknown
        } else {
            Earlier::NothingUnknown
        };
        Some((id, earlier))
    }

    fn show(&self, uis: &BTreeSet<UiId>, effects: &mut Vec<Effect>) {
        let Some((id, earlier)) = self.question() else {
            return;
        };
        if let Some(Request { action, .. }) = self.requests.get(&id) {
            effects.extend(uis.iter().map(|&ui| Effect::Show {
                ui,
                id,
                action: action.clone(),
                earlier,
            }));
        }
    }
}

impl Request {
    fn is_pending(&self) -> bool {
        matches!(self.phase, Phase::Pending)
    }
}
