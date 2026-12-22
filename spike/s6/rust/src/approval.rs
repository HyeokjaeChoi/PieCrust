//! The approval state machine of the session process.
//!
//! Pure and synchronous: the shell delivers events, performs the effects in
//! order, and reports back. The protocol is specified in `spec/approval.qnt`,
//! and the names here match it.

use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod coverage;
#[cfg(test)]
mod replay;

/// A fresh random value for every start of the session process. With it, an
/// answer from before a restart cannot name a request made after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(from = "u64"))]
pub struct ProcessId(pub u128);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct RequestId {
    pub process: ProcessId,
    pub n: u32,
}

/// One attached UI connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(from = "String"))]
pub struct UiId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct Host(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Directory {
    WorkspaceRoot,
    Empty,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(from = "replay::SpecAction"))]
pub enum Action {
    Push { repository: String, branch: String, old: String, new: String },
    HostCommand { program: String, arguments: Vec<String>, directory: Directory },
    OpenHost(Host),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(tag = "tag", content = "value"))]
pub enum Verdict {
    Allowed,
    Denied,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Policy {
    pub hosts: BTreeMap<Host, Verdict>,
    /// Requests that may wait for an answer, with the one on screen.
    pub queue_limit: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(tag = "tag", content = "value"))]
pub enum Answer {
    Approve,
    Deny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(tag = "tag", content = "value"))]
pub enum Outcome {
    Succeeded,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(tag = "tag", content = "value"))]
pub enum Settlement {
    /// A UI said no.
    Refused,
    Expired,
    Aborted,
    /// The requester is gone.
    Abandoned,
    Completed(Outcome),
    /// The intent was recorded and no result was. It may or may not have run.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(tag = "tag", content = "value"))]
pub enum Phase {
    Pending,
    RecordingIntent,
    Running,
    RecordingResult(Outcome),
    Settled(Settlement),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize))]
struct Request {
    #[cfg_attr(test, serde(rename = "act"))]
    action: Action,
    phase: Phase,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct Approvals {
    process: ProcessId,
    next: u32,
    #[cfg_attr(test, serde(skip, default = "replay::queue_limit"))]
    queue_limit: usize,
    uis: BTreeSet<UiId>,
    /// The policy file, then the answers of this process.
    hosts: BTreeMap<Host, Verdict>,
    requests: BTreeMap<RequestId, Request>,
}

/// What the journal holds for one request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(tag = "tag", content = "value"))]
pub enum JournalEntry {
    IntentOnly,
    Concluded(Settlement),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(tag = "tag", content = "value"))]
pub enum Event {
    Submitted(Action),
    /// The connection that asked is closed.
    RequesterGone(RequestId),
    UiAttached(UiId),
    UiDetached(UiId),
    Answered { ui: UiId, id: RequestId, answer: Answer },
    TimerFired(RequestId),
    AbortRequested(RequestId),
    /// The intent is durable.
    IntentRecorded(RequestId),
    ActionFinished { id: RequestId, outcome: Outcome },
    /// The result is durable.
    ResultRecorded(RequestId),
}

/// The immediate reply to a submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(tag = "tag", content = "value"))]
pub enum Reply {
    Waiting(RequestId),
    QueueFull,
    HostAllowed,
    HostDenied,
}

/// Permission to run one action once. Only this module makes it, and it cannot
/// be cloned.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct Approved {
    id: RequestId,
    #[cfg_attr(test, serde(rename = "act"))]
    action: Action,
}

impl Approved {
    pub fn id(&self) -> RequestId {
        self.id
    }
    pub fn into_action(self) -> Action {
        self.action
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(test, derive(serde::Deserialize), serde(tag = "tag", content = "value"))]
pub enum Effect {
    Respond(Reply),
    StartTimer(RequestId),
    Show {
        ui: UiId,
        id: RequestId,
        #[cfg_attr(test, serde(rename = "act"))]
        action: Action,
    },
    /// Approved: every UI takes the question down.
    Withdraw(RequestId),
    RecordIntent {
        id: RequestId,
        #[cfg_attr(test, serde(rename = "act"))]
        action: Action,
    },
    Start(Approved),
    AllowHost { id: RequestId, host: Host },
    RecordResult { id: RequestId, settlement: Settlement },
    Announce { id: RequestId, settlement: Settlement },
    AcknowledgeAbort(RequestId),
    AbortTooLate(RequestId),
}

impl Approvals {
    /// Every request of this process, and what the journal had, oldest first.
    pub fn requests(&self) -> impl Iterator<Item = (RequestId, &Action, Phase)> {
        self.requests.iter().map(|(id, r)| (*id, &r.action, r.phase))
    }

    fn pending(&self) -> impl Iterator<Item = RequestId> {
        self.requests().filter(|(_, _, phase)| *phase == Phase::Pending).map(|(id, ..)| id)
    }

    /// The request on screen: the oldest that waits.
    fn front(&self) -> Option<RequestId> {
        self.pending().next()
    }

    fn enqueue(&mut self, action: Action) -> Vec<Effect> {
        if self.pending().count() >= self.queue_limit {
            return vec![Effect::Respond(Reply::QueueFull)];
        }
        let id = RequestId { process: self.process, n: self.next };
        self.next += 1;
        self.requests.insert(id, Request { action, phase: Phase::Pending });
        vec![Effect::Respond(Reply::Waiting(id)), Effect::StartTimer(id)]
    }
}

/// The state of a new process, from the policy and the journal alone. It asks
/// for nothing to run: an intent without a result is unknown, and stays so.
pub fn recover(
    process: ProcessId,
    policy: Policy,
    journal: impl IntoIterator<Item = (RequestId, Action, JournalEntry)>,
) -> Approvals {
    let requests = journal
        .into_iter()
        .map(|(id, action, entry)| {
            let settlement = match entry {
                JournalEntry::IntentOnly => Settlement::Unknown,
                JournalEntry::Concluded(settlement) => settlement,
            };
            (id, Request { action, phase: Phase::Settled(settlement) })
        })
        .collect();
    Approvals {
        process,
        next: 1,
        queue_limit: policy.queue_limit,
        uis: BTreeSet::new(),
        hosts: policy.hosts,
        requests,
    }
}

pub fn step(state: &mut Approvals, event: Event) -> Vec<Effect> {
    let front_before = state.front();
    let uis_before = state.uis.clone();
    let mut effects = decide(state, event);

    // Whatever changed, every attached UI shows the front of the queue.
    if let Some(id) = state.front() {
        let action = &state.requests[&id].action;
        effects.extend(
            state
                .uis
                .iter()
                .filter(|ui| front_before != Some(id) || !uis_before.contains(ui))
                .map(|&ui| Effect::Show { ui, id, action: action.clone() }),
        );
    }
    effects
}

fn decide(state: &mut Approvals, event: Event) -> Vec<Effect> {
    match event {
        Event::Submitted(action) => {
            let Action::OpenHost(host) = &action else {
                return state.enqueue(action);
            };
            match state.hosts.get(host) {
                Some(Verdict::Allowed) => return vec![Effect::Respond(Reply::HostAllowed)],
                Some(Verdict::Denied) => return vec![Effect::Respond(Reply::HostDenied)],
                None => {}
            }
            // A question is about a host, not about a connection.
            let same = state.requests().find(|(_, asked, phase)| {
                **asked == action && !matches!(phase, Phase::Settled(_))
            });
            match same {
                Some((id, ..)) => vec![Effect::Respond(Reply::Waiting(id))],
                None => state.enqueue(action),
            }
        }
        Event::RequesterGone(id) => match state.requests.get_mut(&id) {
            // The answer about a host still serves the next connection.
            Some(Request { action: Action::OpenHost(_), .. }) | None => vec![],
            Some(request) => match request.phase {
                Phase::Pending | Phase::RecordingIntent => {
                    request.settle(id, Settlement::Abandoned)
                }
                Phase::Running | Phase::RecordingResult(_) | Phase::Settled(_) => vec![],
            },
        },
        Event::UiAttached(ui) => {
            state.uis.insert(ui);
            vec![]
        }
        Event::UiDetached(ui) => {
            state.uis.remove(&ui);
            vec![]
        }
        Event::Answered { ui, id, answer } => {
            if !state.uis.contains(&ui) || state.front() != Some(id) {
                return vec![];
            }
            let Some(request) = state.requests.get_mut(&id) else {
                return vec![];
            };
            match answer {
                Answer::Approve => {
                    request.phase = Phase::RecordingIntent;
                    let action = request.action.clone();
                    vec![Effect::Withdraw(id), Effect::RecordIntent { id, action }]
                }
                Answer::Deny => {
                    if let Action::OpenHost(host) = &request.action {
                        state.hosts.insert(host.clone(), Verdict::Denied);
                    }
                    request.settle(id, Settlement::Refused)
                }
            }
        }
        Event::TimerFired(id) => match state.requests.get_mut(&id) {
            Some(request) if request.phase == Phase::Pending => {
                request.settle(id, Settlement::Expired)
            }
            _ => vec![],
        },
        Event::AbortRequested(id) => {
            let Some(request) = state.requests.get_mut(&id) else {
                return vec![];
            };
            match request.phase {
                Phase::Pending | Phase::RecordingIntent => {
                    let mut effects = request.settle(id, Settlement::Aborted);
                    effects.push(Effect::AcknowledgeAbort(id));
                    effects
                }
                Phase::Settled(Settlement::Aborted) => vec![Effect::AcknowledgeAbort(id)],
                Phase::Running | Phase::RecordingResult(_) | Phase::Settled(_) => {
                    vec![Effect::AbortTooLate(id)]
                }
            }
        }
        Event::IntentRecorded(id) => {
            let Some(request) = state.requests.get_mut(&id) else {
                return vec![];
            };
            match (request.phase, &request.action) {
                // The list of hosts is the state itself, so this is done at once.
                (Phase::RecordingIntent, Action::OpenHost(host)) => {
                    let (host, outcome) = (host.clone(), Outcome::Succeeded);
                    state.hosts.insert(host.clone(), Verdict::Allowed);
                    request.phase = Phase::RecordingResult(outcome);
                    let settlement = Settlement::Completed(outcome);
                    vec![Effect::AllowHost { id, host }, Effect::RecordResult { id, settlement }]
                }
                (Phase::RecordingIntent, Action::Push { .. } | Action::HostCommand { .. }) => {
                    request.phase = Phase::Running;
                    vec![Effect::Start(Approved { id, action: request.action.clone() })]
                }
                // It was aborted or abandoned while the intent was on its way to
                // disk. Close the entry, so that a later restart does not call it
                // unknown.
                (Phase::Settled(settlement), _) => vec![Effect::RecordResult { id, settlement }],
                (Phase::Pending | Phase::Running | Phase::RecordingResult(_), _) => vec![],
            }
        }
        Event::ActionFinished { id, outcome } => match state.requests.get_mut(&id) {
            Some(request) if request.phase == Phase::Running => {
                request.phase = Phase::RecordingResult(outcome);
                vec![Effect::RecordResult { id, settlement: Settlement::Completed(outcome) }]
            }
            _ => vec![],
        },
        Event::ResultRecorded(id) => {
            let Some(request) = state.requests.get_mut(&id) else {
                return vec![];
            };
            match request.phase {
                Phase::RecordingResult(outcome) => {
                    request.settle(id, Settlement::Completed(outcome))
                }
                Phase::Pending | Phase::RecordingIntent | Phase::Running | Phase::Settled(_) => {
                    vec![]
                }
            }
        }
    }
}

impl Request {
    fn settle(&mut self, id: RequestId, settlement: Settlement) -> Vec<Effect> {
        self.phase = Phase::Settled(settlement);
        vec![Effect::Announce { id, settlement }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The spec's environment reports only on what was asked for, so its traces
    /// never take these arms.
    #[test]
    fn stray_reports_change_nothing() {
        let policy = Policy { hosts: BTreeMap::new(), queue_limit: 1 };
        let mut state = recover(ProcessId(7), policy, []);
        let id = RequestId { process: ProcessId(7), n: 1 };
        let unknown = RequestId { process: ProcessId(7), n: 2 };
        step(&mut state, Event::Submitted(Action::OpenHost(Host("a.example".into()))));
        let before = state.clone();
        for event in [
            Event::IntentRecorded(id),
            Event::ActionFinished { id, outcome: Outcome::Succeeded },
            Event::ResultRecorded(id),
            Event::IntentRecorded(unknown),
            Event::ActionFinished { id: unknown, outcome: Outcome::Succeeded },
            Event::ResultRecorded(unknown),
        ] {
            assert_eq!(step(&mut state, event), []);
            assert_eq!(state, before);
        }
    }
}
