//! How much of the reachable `step` do the traces in TRACE_DIR take? The totals
//! come from a search over the real `step` with the environment of the spec.
//! With CHOSEN=<file>, also names the fewest traces that take every arm.
//! TRACE_DIR=... cargo test --release coverage -- --ignored --nocapture

use super::replay::{SpecAction, policy, replay_all};
use super::*;
use std::collections::VecDeque;

/// What a transition does, without IDs: kind and phase of the request (and if a
/// pending one is on screen), the event, the new phase and the effects.
fn arm(before: &Approvals, event: &Event, after: &Approvals, effects: &[Effect]) -> String {
    let word = |debug: String| debug.split([' ', '(']).next().unwrap().to_string();
    let about = |state: &Approvals, id: &RequestId| match state.requests.get(id) {
        None => "none".to_string(),
        Some(r) => {
            let place = if r.phase != Phase::Pending { "" } else if state.front() == Some(*id) { " on screen" } else { " queued" };
            format!("{} {:?}{place}", word(format!("{:?}", r.action)), r.phase)
        }
    };
    let attached = |ui| if before.uis.contains(ui) { "attached" } else { "detached" };
    let (what, id) = match event {
        Event::Submitted(action) => (format!("submit {}", word(format!("{action:?}"))), None),
        Event::UiAttached(ui) => (format!("attach {}", attached(ui)), None),
        Event::UiDetached(ui) => (format!("detach {}", attached(ui)), None),
        Event::Answered { ui, id, answer } => (format!("{answer:?} by {}", attached(ui)), Some(id)),
        Event::ActionFinished { id, outcome } => (format!("finished {outcome:?}"), Some(id)),
        Event::RequesterGone(id) | Event::TimerFired(id) | Event::AbortRequested(id)
        | Event::IntentRecorded(id) | Event::ResultRecorded(id) => (word(format!("{event:?}")), Some(id)),
    };
    let mut out: Vec<_> = effects
        .iter()
        .map(|e| match e {
            Effect::Respond(reply) => word(format!("{reply:?}")),
            _ => word(format!("{e:?}")),
        })
        .collect();
    out.sort();
    let (from, to) = id.map_or_else(Default::default, |id| (about(before, id), about(after, id)));
    format!("{from} --{what}--> {to} {out:?}")
}

fn exact(before: &Approvals, event: &Event) -> String {
    format!("{before:?} {event:?}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Job {
    Intent,
    Run,
    Result(Settlement),
}

/// The environment of the spec. A pending request has a timer.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct World {
    state: Approvals,
    jobs: BTreeSet<(RequestId, Job)>,
    journal: BTreeMap<RequestId, (Action, JournalEntry)>,
    stale: Option<RequestId>,
    stored: u32,
}

const REQUESTS: u32 = 2;

impl World {
    fn events(&self) -> Vec<Event> {
        let hosts = ["new.example", "allowed.example", "denied.example"];
        let mut events = vec![
            Event::Submitted(SpecAction::Push.into()),
            Event::Submitted(SpecAction::HostCommand.into()),
        ];
        events.extend(hosts.map(|h| Event::Submitted(SpecAction::OpenHost(h.into()).into())));
        for ui in [UiId(0), UiId(1)] {
            events.extend([Event::UiAttached(ui), Event::UiDetached(ui)]);
            for id in self.state.requests.keys().copied().chain(self.stale) {
                events.extend([Answer::Approve, Answer::Deny].map(|answer| Event::Answered { ui, id, answer }));
            }
        }
        for &id in self.state.requests.keys() {
            events.extend([Event::RequesterGone(id), Event::TimerFired(id), Event::AbortRequested(id)]);
        }
        events.extend(self.stale.map(Event::AbortRequested));
        for &(id, job) in &self.jobs {
            match job {
                Job::Intent => events.push(Event::IntentRecorded(id)),
                Job::Run => events.extend(
                    [Outcome::Succeeded, Outcome::Failed].map(|outcome| Event::ActionFinished { id, outcome }),
                ),
                Job::Result(_) => events.push(Event::ResultRecorded(id)),
            }
        }
        events
    }

    fn write(&mut self, id: RequestId, job: Job) {
        match job {
            Job::Intent => {
                self.journal.insert(id, (self.state.requests[&id].action.clone(), JournalEntry::IntentOnly));
            }
            Job::Result(s) => self.journal.get_mut(&id).unwrap().1 = JournalEntry::Concluded(s),
            Job::Run => {}
        }
    }

    fn after(&self, event: &Event) -> (World, Vec<Effect>) {
        let mut next = self.clone();
        if let Event::IntentRecorded(id) | Event::ActionFinished { id, .. } | Event::ResultRecorded(id) = event {
            let done = *next.jobs.iter().find(|job| job.0 == *id).unwrap();
            next.jobs.remove(&done);
            next.write(done.0, done.1);
        }
        let effects = step(&mut next.state, event.clone());
        next.stored += next.state.next - self.state.next;
        next.jobs.extend(effects.iter().filter_map(|e| match e {
            Effect::RecordIntent { id, .. } => Some((*id, Job::Intent)),
            Effect::Start(approved) => Some((approved.id, Job::Run)),
            Effect::RecordResult { id, settlement } => Some((*id, Job::Result(*settlement))),
            _ => None,
        }));
        (next, effects)
    }

    fn crashes(&self) -> Vec<World> {
        if self.state.process != ProcessId(0) {
            return vec![];
        }
        let jobs: Vec<_> = self.jobs.iter().copied().collect();
        (0..1u32 << jobs.len())
            .map(|landed| {
                let mut next = self.clone();
                for (_, &(id, job)) in jobs.iter().enumerate().filter(|(i, _)| landed >> i & 1 == 1) {
                    next.write(id, job);
                }
                next.stale = self.state.front().filter(|_| !self.state.uis.is_empty());
                next.jobs.clear();
                let journal = next.journal.iter().map(|(id, (action, entry))| (*id, action.clone(), *entry));
                next.state = recover(ProcessId(1), policy(), journal);
                next
            })
            .collect()
    }
}

#[test]
#[ignore = "measurement, and the choice of the checked-in traces"]
fn coverage() {
    let (mut all_exact, mut all_arms) = (BTreeSet::new(), BTreeSet::new());
    let start = World {
        state: recover(ProcessId(0), policy(), []),
        jobs: BTreeSet::new(),
        journal: BTreeMap::new(),
        stale: None,
        stored: 0,
    };
    let mut seen = BTreeSet::from([start.clone()]);
    let mut queue = VecDeque::from([start]);
    while let Some(world) = queue.pop_front() {
        let mut found = world.crashes();
        for event in world.events() {
            let (next, effects) = world.after(&event);
            if next.stored <= REQUESTS {
                all_exact.insert(exact(&world.state, &event));
                all_arms.insert(arm(&world.state, &event, &next.state, &effects));
                found.push(next);
            }
        }
        for next in found {
            if seen.insert(next.clone()) {
                queue.push_back(next);
            }
        }
    }
    println!("reachable with {REQUESTS} requests: {} states, {} exact transitions, {} arms", seen.len(), all_exact.len(), all_arms.len());

    let (mut hit_exact, mut hit_arms) = (BTreeSet::new(), BTreeSet::new());
    let mut per_file: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut steps = 0;
    replay_all(|file, before, event, after, effects| {
        steps += 1;
        let files = per_file.len();
        let arms = per_file.entry(file.to_string()).or_default();
        if arms.is_empty() && [10, 100, 1000, 5000].contains(&files) {
            println!("{files:>6} traces: {} exact, {} arms", hit_exact.len(), hit_arms.len());
        }
        let arm = arm(before, event, after, effects);
        arms.insert(arm.clone());
        hit_arms.insert(arm);
        hit_exact.insert(exact(before, event));
    });
    println!("{:>6} traces, {steps} steps: {} exact, {} arms", per_file.len(), hit_exact.len(), hit_arms.len());
    println!("of the reachable: {} exact, {} arms", hit_exact.intersection(&all_exact).count(), hit_arms.intersection(&all_arms).count());
    for arm in all_arms.difference(&hit_arms) {
        println!("missed: {arm}");
    }

    let Some(out) = std::env::var_os("CHOSEN") else { return };
    let mut left = hit_arms;
    let mut chosen = vec![];
    while !left.is_empty() {
        let (file, arms) = per_file.iter().max_by_key(|(_, arms)| arms.intersection(&left).count()).unwrap();
        left.retain(|arm| !arms.contains(arm));
        chosen.push(file.clone());
    }
    println!("fewest traces: {}", chosen.len());
    std::fs::write(out, chosen.join("\n") + "\n").unwrap();
}
