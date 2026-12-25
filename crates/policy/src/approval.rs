//! The approval protocol: from what the sandbox asks for to what happens outside it.
//!
//! `specs/approval.qnt` is the rule book. Its header has the rules in Korean, TLC checks it in
//! every order of events within a bound, and `approval/tests/replay.rs` replays runs of it on
//! [`step`]. Names match, except that the spec has one `Start` where Rust has one variant per
//! type, and `RecordIntent` and `RecordResult` where Rust has [`Effect::Record`].
//!
//! [`step`] decides and does nothing else. The caller carries out the effects **in their
//! order**, and reports back with an event once all effects of the step are carried out:
//!
//! | Effect | What the caller does | Event that reports back |
//! |---|---|---|
//! | [`Respond`](Effect::Respond) | answers the submission of this very step | |
//! | [`StartTimer`](Effect::StartTimer) | waits for the expiry time. Drops the timer at the `Withdraw` or `Announce` of this ID | [`TimerFired`](Event::TimerFired) |
//! | [`Show`](Effect::Show) | puts the question on this UI's screen, in place of any other. The screen takes no approval yet, see there | [`Answered`](Event::Answered) |
//! | [`Withdraw`](Effect::Withdraw) | takes the question off every screen | |
//! | [`Record`](Effect::Record) | writes it into the journal and waits until it is on the disk: `Journal::record` in `piecrust-boundary`, which returns the event | `IntentRecorded` or `IntentFailed`, `ResultRecorded` or `ResultFailed` |
//! | [`StartPush`](Effect::StartPush), [`StartHostCommand`](Effect::StartHostCommand), [`StartMcpCall`](Effect::StartMcpCall) | does it, once | [`ActionFinished`](Event::ActionFinished) |
//! | [`AllowHost`](Effect::AllowHost) | [`Policy::approve_host`](crate::Policy::approve_host) in the policy that the proxy reads | |
//! | [`Announce`](Effect::Announce) | tells every UI and whoever waits for the request; its question leaves the screens | |
//! | [`CannotApprove`](Effect::CannotApprove) | tells this UI that the approval did not count, because nothing can be approved now. The question stays | |
//! | [`AbortTooLate`](Effect::AbortTooLate) | knows by it that the action has started. Ends a command that still runs | `ActionFinished`, as without the abort |
//! | [`RepairRecording`](Effect::RepairRecording) | says that nothing can be approved now. Tries until the journal takes a write, and waits longer before each try | [`RecordingRepaired`](Event::RecordingRepaired) |
//!
//! Every event is safe at any time. One about a request that is not open, or that does not fit
//! where the request is, does nothing. The one promise that this module cannot check is that a
//! report is true: `IntentRecorded` must mean that the record is on the disk.
//!
//! # A loop that keeps the order
//!
//! The effects hold on to the state, so a `step` in the middle of another does not compile. It
//! would put its question on a screen before the older one of the outer step.
//!
//! ```
//! # use std::collections::VecDeque;
//! # use piecrust_policy::approval::{Approvals, Event, step};
//! # fn carry_out(effect: piecrust_policy::approval::Effect) -> Option<Event> { None }
//! fn handle(approvals: &mut Approvals, event: Event) {
//!     let mut events = VecDeque::from([event]);
//!     while let Some(event) = events.pop_front() {
//!         for effect in step(approvals, event) {
//!             events.extend(carry_out(effect));
//!         }
//!     }
//! }
//! ```
//!
//! ```compile_fail,E0499
//! # use piecrust_policy::approval::{Approvals, Event, step};
//! # fn carry_out(effect: piecrust_policy::approval::Effect) -> Option<Event> { None }
//! fn handle(approvals: &mut Approvals, event: Event) {
//!     for effect in step(approvals, event) {
//!         if let Some(event) = carry_out(effect) {
//!             handle(approvals, event);
//!         }
//!     }
//! }
//! ```
//!
//! # What to know as the caller
//!
//! - A request that ended is not kept, so an abort of one gets no effect at all. The caller has
//!   had its [`Announce`](Effect::Announce).
//! - An abort is about one request. To stop a turn, send one per open request without handling
//!   another event in between. What the harness asks after that is a new question to the user.
//! - A UI gets each question once, and once more whenever the number of unknown results on it
//!   changes. Give every connection its own [`UiId`].
//! - A push or a call of an MCP tool whose requester is gone goes on if it has started: it cannot
//!   be taken back. A host command that runs is [ended](Effect::EndCommand).
//! - Limit how fast one session submits. A request that is submitted and left at once costs
//!   every UI a [`Show`](Effect::Show) and an [`Announce`](Effect::Announce), as often as the
//!   sandbox likes.
//!
//! # What this does not decide
//!
//! What a request means and whether it is well formed is decided before it is submitted, by the
//! module that parses it: [`push`](crate::push), [`host_command`](crate::host_command),
//! [`mcp`](crate::mcp) and [`domain`](crate::domain).
//! How long the expiry time is belongs to the caller, and so does every clock.
//!
//! What the sandbox alone can make this module keep is bounded: [`QUEUE_LIMIT`] requests of
//! [`SIZE_LIMIT`]. The rest grows only with the answers of a person: what they approved and is
//! still running, the hosts they decided about, and the unknown results, which also come from
//! the journal.

mod action;
mod approved;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::mem;

use crate::domain::{Host, HostDenial, HostRules};
use crate::host_command::HostCommand;
use crate::mcp::McpCall;
use crate::push::Push;
use crate::recovery::Record;

pub use action::Action;
pub use approved::Approved;
use approved::Grant;

/// Requests that may wait for an answer at once, the one on screen among them. A further one
/// is refused. Each holds what the harness sent.
pub const QUEUE_LIMIT: usize = 16;

/// The bytes that the fields of one request may take together, with one more for each field. A
/// larger one is refused with [`Reply::TooLarge`].
///
/// A push takes a few hundred bytes. A command line of Windows has at most 32767 characters, and
/// a script of a thousand lines still fits, which is more than anybody reads before a yes.
pub const SIZE_LIMIT: usize = 64 << 10;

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
    /// A host command that was [ended](Effect::EndCommand) before it was done, and nothing of
    /// it is left.
    Cut(Stop),
}

/// Why a request ended that nobody answered with no.
///
/// If this happens while the intent is on its way to the disk, a second record says that it did
/// not run. If that one cannot be written, the next process calls the request unknown, although
/// this one said that it was stopped.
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
    /// It ran or may have run. The executor cannot tell how it went, or the result could not be
    /// written.
    Unknown,
}

/// What the journal can say about an action whose intent it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conclusion {
    Ran(Outcome),
    DidNotRun(Stop),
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
        /// The one of the [`Effect::Show`] that this screen drew. An approval counts only if it
        /// still is the number. A refusal always counts.
        unknown: usize,
        answer: Answer,
    },
    TimerFired(RequestId),
    AbortRequested(RequestId),
    /// The intent is on the disk and survives a crash.
    IntentRecorded(RequestId),
    IntentFailed(RequestId),
    ActionFinished {
        id: RequestId,
        /// `None` if the executor cannot tell: the connection broke off after the push was sent,
        /// or the command was killed. The request is then unknown. Never guess `Failed` here.
        outcome: Option<Outcome>,
    },
    ResultRecorded(RequestId),
    ResultFailed(RequestId),
    /// The journal took a write again, in the repair with this number.
    RecordingRepaired(u64),
}

/// The answer to a submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// Wait for the [`Effect::Announce`] with this ID. Connections to one host share one.
    Waiting(RequestId),
    QueueFull,
    /// Above [`SIZE_LIMIT`]. Like a full queue this never becomes a question: the requester gets
    /// the reason, and the user sees it where the output of the requester is shown.
    TooLarge,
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
    /// Draw this question. **For [`Action::hold`] from then on the screen takes no approval**,
    /// also if it had the same question before with another number. A key pressed in that time
    /// is dropped, not kept for later. A refusal counts at once. The user may have been about to
    /// answer the question that was there a moment ago, and the requester can choose that moment.
    Show {
        ui: UiId,
        id: RequestId,
        action: Action,
        /// How many pushes, host commands and MCP calls ran or may have run without a known result. This
        /// action may be one of them again, in whatever spelling. Always 0 for a host. Draw it
        /// if it is not 0, and send it back in [`Event::Answered`].
        unknown: usize,
        /// How the question before this one ended if nobody answered it: `Expired` or `Stopped`.
        /// Say so with this question, which may not be the one that the user was reading.
        unanswered: Option<Settlement>,
    },
    /// Approved. The request goes on, its question does not.
    Withdraw(RequestId),
    Record(Record),
    StartPush(Approved<Push>),
    StartHostCommand(Approved<HostCommand>),
    StartMcpCall(Approved<McpCall>),
    AllowHost(Approved<Host>),
    /// The request has ended. Unless it completed or is unknown, it did not start and never will.
    Announce {
        id: RequestId,
        settlement: Settlement,
    },
    /// The approval did not count, because the journal cannot be written.
    CannotApprove {
        ui: UiId,
        id: RequestId,
    },
    /// End this host command, which runs, with everything that it started. This can come twice,
    /// and the first reason counts. The request goes on until its [`Event::ActionFinished`]: with
    /// [`Outcome::Cut`], with another outcome if the command was done before, or with none.
    EndCommand {
        id: RequestId,
        why: Stop,
    },
    /// The action of this request has started and cannot be taken back, or is done already. The
    /// request goes on until its end is announced.
    AbortTooLate(RequestId),
    /// Each has a higher number than the one before. Only the report about the highest counts.
    RepairRecording(u64),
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
    /// Failed writes, and with that the number of the last repair that was asked for.
    failures: u64,
    requests: BTreeMap<RequestId, Request>,
    unknown: BTreeMap<RequestId, Action>,
    /// How the last question that left the screens ended, if nobody answered it.
    unanswered: Option<Settlement>,
}

/// Takes one event and says what to do about it. The state has changed when this returns; the
/// iterator only holds on to it until every effect is carried out.
pub fn step(state: &mut Approvals, event: Event) -> impl Iterator<Item = Effect> {
    let on_screen = state.question();
    let had_it = state.uis.clone();
    let mut effects = state.decide(event);
    if let Some((id, _)) = on_screen
        && state.front() != Some(id)
    {
        state.unanswered = effects
            .iter()
            .find_map(|effect| effect.end_without_answer(id));
    }
    // Whatever changed, every attached UI shows the front of the queue. This comes last, so
    // that the old question is off the screens first.
    let question = state.question();
    if question != on_screen {
        state.show(&state.uis, &mut effects);
    } else {
        state.show(&(&state.uis - &had_it), &mut effects);
    }
    effects.into_iter()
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
            failures: 0,
            requests: BTreeMap::new(),
            unknown,
            unanswered: None,
        }
    }

    /// The pushes, host commands and MCP calls that ran or may have run, and nobody knows how it went: from
    /// before the last start of the session process, and from this one. To be shown as such.
    /// None of them is carried out again unless it is asked for and approved again.
    pub fn unknown(&self) -> &BTreeMap<RequestId, Action> {
        &self.unknown
    }

    fn decide(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::Submitted(action) => self.submit(action),
            Event::RequesterGone(id) => match self.requests.get(&id).map(|r| &r.action) {
                Some(Action::Push(_) | Action::HostCommand(_) | Action::McpCall(_)) => {
                    self.stop(id, Stop::Abandoned)
                }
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
            Event::Answered {
                ui,
                id,
                unknown,
                answer,
            } => self.answer(ui, id, unknown, answer),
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
                Some(Phase::Running) if !self.is_command(id) => vec![Effect::AbortTooLate(id)],
                Some(Phase::RecordingResult(_)) => vec![Effect::AbortTooLate(id)],
                Some(
                    Phase::Pending | Phase::RecordingIntent(_) | Phase::Closing(_) | Phase::Running,
                )
                | None => self.stop(id, Stop::Aborted),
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
                        let Some(outcome) = outcome else {
                            // There is nothing to record. After a restart the intent alone says
                            // the same.
                            return self.lose_result(id);
                        };
                        *phase = Phase::RecordingResult(outcome);
                        let conclusion = Conclusion::Ran(outcome);
                        vec![Effect::Record(Record::Result { id, conclusion })]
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
                    Some(Phase::RecordingResult(_)) => self.lose_result(id),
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
            Event::RecordingRepaired(number) => {
                // An older one may have been done before the last write failed.
                if number == self.failures {
                    self.recording = Recording::Working;
                }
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
        if action.size() > SIZE_LIMIT {
            return vec![Effect::Respond(Reply::TooLarge)];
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
    fn answer(&mut self, ui: UiId, id: RequestId, unknown: usize, answer: Answer) -> Vec<Effect> {
        if !self.uis.contains(&ui) || self.front() != Some(id) {
            return vec![];
        }
        let as_drawn = self.question() == Some((id, unknown));
        let Some(request) = self.requests.get_mut(&id) else {
            return vec![];
        };
        match (Grant::given_by(answer), self.recording) {
            // Another result became unknown meanwhile. The question with the new number is on
            // its way to this UI.
            (Some(_), Recording::Working | Recording::Broken) if !as_drawn => vec![],
            (Some(grant), Recording::Working) => {
                request.phase = Phase::RecordingIntent(grant);
                let action = request.action.clone();
                let intent = Record::Intent { id, action };
                vec![Effect::Withdraw(id), Effect::Record(intent)]
            }
            // Nothing is approved now. The question stays.
            (Some(_), Recording::Broken) => vec![Effect::CannotApprove { ui, id }],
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
                Action::McpCall(call) => {
                    vec![Effect::StartMcpCall(Approved::new(grant, id, call))]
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
                vec![Effect::Record(Record::Result { id, conclusion })]
            }
            other @ (Phase::Pending | Phase::Running | Phase::RecordingResult(_)) => {
                request.phase = other;
                vec![]
            }
        }
    }

    fn is_command(&self, id: RequestId) -> bool {
        let action = self.requests.get(&id).map(|r| &r.action);
        matches!(action, Some(Action::HostCommand(_)))
    }

    /// Ends a request that has not started, or has the command ended that runs. A push or an MCP
    /// call that runs is on its way.
    fn stop(&mut self, id: RequestId, stop: Stop) -> Vec<Effect> {
        let settlement = Settlement::Stopped(stop);
        let is_command = self.is_command(id);
        match self.requests.get_mut(&id).map(|r| &mut r.phase) {
            Some(Phase::Pending) => self.settle(id, settlement),
            Some(phase @ Phase::RecordingIntent(_)) => {
                *phase = Phase::Closing(stop);
                vec![Effect::Announce { id, settlement }]
            }
            Some(Phase::Running) if is_command => vec![Effect::EndCommand { id, why: stop }],
            Some(Phase::Closing(_) | Phase::Running | Phase::RecordingResult(_)) | None => vec![],
        }
    }

    fn settle(&mut self, id: RequestId, settlement: Settlement) -> Vec<Effect> {
        self.requests.remove(&id);
        vec![Effect::Announce { id, settlement }]
    }

    /// It ran or may have run, and nobody will know how it went.
    fn lose_result(&mut self, id: RequestId) -> Vec<Effect> {
        let request = self.requests.remove(&id);
        self.unknown.extend(request.map(|r| (id, r.action)));
        self.settle(id, Settlement::Unknown)
    }

    /// Any failed write counts, whoever it was for. Each asks for a repair of its own, since one
    /// that is under way may have been done before this write.
    fn break_recording(&mut self, effects: &mut Vec<Effect>) {
        self.recording = Recording::Broken;
        self.failures += 1;
        effects.push(Effect::RepairRecording(self.failures));
    }

    fn phase(&self, id: RequestId) -> Option<&Phase> {
        self.requests.get(&id).map(|request| &request.phase)
    }

    /// The request on screen: the oldest that waits.
    fn front(&self) -> Option<RequestId> {
        let mut requests = self.requests.iter();
        requests.find(|(_, r)| r.is_pending()).map(|(id, _)| *id)
    }

    /// What tells one question from another: the request, whose action never changes, and the
    /// number of unknown results to draw with it. That number does not depend on whether an
    /// unknown action is this same one. The requester chooses the spelling, so it could avoid a
    /// comparison.
    fn question(&self) -> Option<(RequestId, usize)> {
        let id = self.front()?;
        let unknown = match self.requests.get(&id)?.action {
            Action::Push(_) | Action::HostCommand(_) | Action::McpCall(_) => self.unknown.len(),
            Action::OpenHost(_) => 0,
        };
        Some((id, unknown))
    }

    fn show(&self, uis: &BTreeSet<UiId>, effects: &mut Vec<Effect>) {
        let Some((id, unknown)) = self.question() else {
            return;
        };
        if let Some(Request { action, .. }) = self.requests.get(&id) {
            effects.extend(uis.iter().map(|&ui| Effect::Show {
                ui,
                id,
                action: action.clone(),
                unknown,
                unanswered: self.unanswered,
            }));
        }
    }
}

impl Effect {
    /// How this question ended, if this effect tells that and nobody answered it. An approval
    /// announces nothing yet, so of a question on screen only a refusal is left out.
    fn end_without_answer(&self, question: RequestId) -> Option<Settlement> {
        if let Self::Announce { id, settlement } = self
            && *id == question
            && *settlement != Settlement::Refused
        {
            Some(*settlement)
        } else {
            None
        }
    }
}

impl Request {
    fn is_pending(&self) -> bool {
        matches!(self.phase, Phase::Pending)
    }
}
