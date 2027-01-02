// Shows that the checks of the specifications can fail. Puts one bug at a time into a copy:
//   of the specification: the model checker has to find it by the invariant named here, and
//     random runs of the broken specification must not replay on the real code, if it has a pure one.
//     `ONLY_FEWER` marks the bugs for which they must replay, and says why
//   of the Rust code: the checked-in runs must not replay on it
// Usage: spec-bugs.mjs <specification> [part of a bug's name]      Needs QUINT_HOME, see spec-setup.sh.
//        spec-bugs.mjs --check      Only that each text to break is there once. The gate runs this.
import { spawnSync } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');

// name, invariant, text, replacement
const APPROVAL_SPEC = [
  ['an answer counts for a request that is not on screen', 'startsWhatWasApproved',
    'not(front(m).contains(a.id))', 'not(m.isIn(a.id, Pending))'],
  ['a connection waits for the question about another host', 'waitsForItsOwnRequest',
    'm.requests.get(id).act == act and (m.isIn(id, Pending)', 'isHost(act) and (m.isIn(id, Pending)'],
  ['an unknown result is carried out again', 'startsOnce',
    '{ ...m, unknown: m.unknown.put(id, m.requests.get(id).act) }.settle(id, Unknown)',
    'ignore(m).also(Start({ id: id, act: m.requests.get(id).act }))'],
  ['a request without its requester goes on', 'endedNeverStarts',
    'else if (m.isIn(id, RecordingIntent)) m.move(id, Closing(why)).announce(id, Stopped(why))',
    'else if (m.isIn(id, RecordingIntent) and why == Abandoned) m.announce(id, Stopped(why))\n' +
    '    else if (m.isIn(id, RecordingIntent)) m.move(id, Closing(why)).announce(id, Stopped(why))'],
  ['a restart repeats the request IDs', 'nothingFromBeforeRestartStarts',
    '    process: process,\n    next: 1,', '    process: 1,\n    next: 1,'],
  ['an aborted request goes on', 'confirmedAbortNeverStarts',
    'else if (m.isIn(id, RecordingIntent)) m.move(id, Closing(why)).announce(id, Stopped(why))',
    'else if (m.isIn(id, RecordingIntent)) m.announce(id, Stopped(why))'],
  ['an abort that is too late is confirmed', 'abortIsAnswered',
    'else ignore(m).also(AbortTooLate(id))\n', 'else m.settle(id, Stopped(Aborted))\n'],
  ['the expiry overrules an approval', 'firstAnswerDecides',
    '| TimerFired(id) => if (m.isIn(id, Pending))', '| TimerFired(id) => if (m.isIn(id, Pending) or m.isIn(id, RecordingIntent))'],
  ['only a new UI gets the next question', 'uisShowTheSame',
    'if (now == question(m)) after.uis.exclude(m.uis) else after.uis', 'after.uis.exclude(m.uis)'],
  ['a question does not say that an action may have run', 'uisShowTheSame',
    'unknown: if (isHost(act)) 0 else m.unknown.keys().size()', 'unknown: 0'],
  ['an aborted request ends twice', 'endsAreAnnouncedOnce',
    'ignore(m.forget(id)).also(RecordResult({ id: id, conclusion: DidNotRun(why) }))',
    'm.settle(id, Stopped(why)).also(RecordResult({ id: id, conclusion: DidNotRun(why) }))'],
  ['a refused host is asked about again', 'allowedHostsWereApproved',
    '{ ...m, hosts: m.hosts.put(host, Denied) }.settle(a.id, Refused)', 'm.settle(a.id, Refused)'],
  ['an action starts while its intent is being written', 'intentBeforeStart',
    'effects: Set(Withdraw(a.id), RecordIntent({ id: a.id, act: act })),',
    'effects: Set(Withdraw(a.id), RecordIntent({ id: a.id, act: act }), Start({ id: a.id, act: act })),'],
  ['a failed result counts as completed', 'unknownIsWhatMayHaveRun',
    '{ ...m, unknown: m.unknown.put(id, m.requests.get(id).act) }.settle(id, Unknown)', 'm.settle(id, Completed(Succeeded))'],
  ['a restart forgets what may have run', 'unknownIsWhatMayHaveRun',
    '    unknown: mayHaveRun(j),', '    unknown: Map(),'],
  ['a request has no timer', 'idleMeansEnded',
    'effects: Set(Respond(Waiting(id)), StartTimer(id)),', 'effects: Set(Respond(Waiting(id))),'],
  ['a request has no timer and stays open for ever', 'everyRequestEnds',
    'effects: Set(Respond(Waiting(id)), StartTimer(id)),', 'effects: Set(Respond(Waiting(id))),'],
  ['one more than the limit waits', 'queueIsBounded',
    'pending(m).size() >= QUEUE_LIMIT', 'pending(m).size() > QUEUE_LIMIT'],
  ['a failed intent starts its action', 'failedIntentNeverStarts',
    'if (m.isIn(id, RecordingIntent)) m.settle(id, NotRecorded)',
    'if (m.isIn(id, RecordingIntent)) ignore(m.move(id, Running)).also(Start({ id: id, act: m.requests.get(id).act }))'],
  ['an approval counts while writes fail', 'noApprovalWhileWritesFail',
    'else if (m.recording == Broken) ignore(m).also(CannotApprove({ ui: a.ui, id: a.id }))\n', ''],
  // The review of M3 found the next three. No invariant noticed them then.
  ['an action that runs counts as stopped when its requester leaves', 'recordsAreTrue',
    'else m.stop(id, Abandoned)',
    'else if (m.isIn(id, Running)) m.settle(id, Stopped(Abandoned)).also(RecordResult({ id: id, conclusion: DidNotRun(Abandoned) }))\n' +
    '          else m.stop(id, Abandoned)'],
  ['an action that runs is stopped like one that waits', 'notRunIsTrue',
    'if (m.isIn(id, Pending)) m.settle(id, Stopped(why))',
    'if (m.isIn(id, Pending) or m.isIn(id, Running)) m.settle(id, Stopped(why))'],
  ['a stopped request leaves its intent open', 'stoppedIsRecorded',
    'ignore(m.forget(id)).also(RecordResult({ id: id, conclusion: DidNotRun(why) }))', 'ignore(m.forget(id))'],
  ['a request above the size limit is stored', 'queueIsBounded',
    '          | Oversized => m.reply(TooLarge)\n', ''],
  ['an approval counts for a screen that said less', 'startsWhatWasApproved',
    'if (question(m).exists(q => q.unknown != a.unknown)) ignore(m)', 'if (false) ignore(m)'],
  ['an approval that cannot count vanishes', 'noApprovalVanishes',
    'ignore(m).also(CannotApprove({ ui: a.ui, id: a.id }))', 'ignore(m)'],
  ['the report of an older repair counts', 'noApprovalWhileWritesFail',
    'if (number == m.failures)', 'if (number <= m.failures)'],
  ['a second failed write asks for no repair', 'brokenIsUnderRepair',
    '    { ...d, manager: { ...d.manager, recording: Broken, failures: number } }',
    '    if (d.manager.recording == Broken) d\n' +
    '    else { ...d, manager: { ...d.manager, recording: Broken, failures: number } }'],
  ['a question does not say how the one before it ended', 'uisShowTheSame',
    'unanswered: endsWithoutAnswer(d.effects, left)', 'unanswered: Set()'],
  ['only an equal action is marked', 'uisShowTheSame',
    'm.unknown.keys().size()', 'm.unknown.keys().filter(old => m.unknown.get(old) == act).size()'],
  ['an executor that cannot tell counts as failed', 'unknownIsWhatMayHaveRun',
    '| NotKnown => m.loseResult(f.id)', '| NotKnown => m.settle(f.id, Completed(Failed))'],
  ['a command that runs outlives its requester', 'leavingEndsTheRequest',
    'else if (m.isIn(id, Running) and m.requests.get(id).act == HostCommand)',
    'else if (why == Aborted and m.isIn(id, Running) and m.requests.get(id).act == HostCommand)'],
  ['a command that was cut counts as failed', 'resultsAreTrue',
    '| Known(outcome) => ignore(m.move(f.id, RecordingResult(outcome)))\n' +
    '                .also(RecordResult({ id: f.id, conclusion: Ran(outcome) }))',
    '| Known(outcome) => {\n' +
    '                val told = if (outcome == Succeeded) Succeeded else Failed\n' +
    '                ignore(m.move(f.id, RecordingResult(told)))\n' +
    '                  .also(RecordResult({ id: f.id, conclusion: Ran(told) }))\n' +
    '              }'],
];

// name, file, text, replacement
const STEP = 'crates/policy/src/approval.rs';
const RECOVERY = 'crates/policy/src/recovery.rs';
const APPROVAL_RUST = [
  ['an answer counts for a request that is not on screen', STEP,
    '|| self.front() != Some(id)', '|| !self.requests.get(&id).is_some_and(Request::is_pending)'],
  ['an answer counts from a UI that has left', STEP,
    'if !self.uis.contains(&ui) || ', 'if '],
  ['an aborted request goes on', STEP,
    '                *phase = Phase::Closing(stop);\n', '                let _ = phase;\n'],
  ['an aborted request leaves its intent open', STEP,
    'vec![Effect::Record(Record::Result { id, conclusion })]\n            }\n            other', 'let _ = conclusion;\n                vec![]\n            }\n            other'],
  ['the expiry overrules an approval', STEP,
    'Some(Phase::Pending) => self.settle(id, Settlement::Expired),\n                Some(\n                    Phase::RecordingIntent(_)\n                    | Phase::Closing(_)',
    'Some(Phase::Pending | Phase::RecordingIntent(_)) => self.settle(id, Settlement::Expired),\n                Some(\n                    Phase::Closing(_)'],
  ['a host question ends with its connection', STEP,
    'Some(Action::OpenHost(_)) | None => vec![],', 'Some(Action::OpenHost(_)) => self.stop(id, Stop::Abandoned),\n                None => vec![],'],
  ['an MCP call goes on without its requester', STEP,
    'Some(Action::Push(_) | Action::HostCommand(_) | Action::McpCall(_)) => {\n',
    'Some(Action::McpCall(_)) => vec![],\n                Some(Action::Push(_) | Action::HostCommand(_)) => {\n'],
  ['an MCP call is not marked', STEP,
    'Action::Push(_) | Action::HostCommand(_) | Action::McpCall(_) => self.unknown.len(),',
    'Action::McpCall(_) => 0,\n            Action::Push(_) | Action::HostCommand(_) => self.unknown.len(),'],
  ['a restart forgets an MCP call', RECOVERY,
    'Action::Push(_) | Action::HostCommand(_) | Action::McpCall(_) => true,',
    'Action::McpCall(_) => false,\n        Action::Push(_) | Action::HostCommand(_) => true,'],
  ['a connection waits for a question that was aborted', STEP,
    'Phase::Pending | Phase::RecordingIntent(_))\n        };', 'Phase::Pending | Phase::RecordingIntent(_) | Phase::Closing(_))\n        };'],
  ['an approval counts while writes fail', STEP,
    '(Some(grant), Recording::Working) =>', '(Some(grant), _) =>'],
  ['a failed intent is not told', STEP,
    'Some(Phase::RecordingIntent(_)) => self.settle(id, Settlement::NotRecorded),',
    'Some(Phase::RecordingIntent(_)) => {\n                        self.requests.remove(&id);\n                        vec![]\n                    }'],
  ['a failed result is not kept', STEP,
    'self.unknown.extend(request.map(|r| (id, r.action)));', 'drop(request);'],
  ['a second failed write asks for no repair', STEP,
    '        self.recording = Recording::Broken;\n',
    '        if self.recording == Recording::Broken {\n            return;\n        }\n        self.recording = Recording::Broken;\n'],
  ['the report of an older repair counts', STEP,
    'if number == self.failures {', 'if number <= self.failures {'],
  ['one more than the limit waits', STEP,
    'pending >= self.queue_limit', 'pending > self.queue_limit'],
  ['a new UI does not get the question', STEP,
    'state.show(&(&state.uis - &had_it), &mut effects);', 'drop(had_it);'],
  ['a question does not change when a result becomes unknown', STEP,
    'if question != on_screen {', 'if question.map(|q| q.0) != on_screen.map(|q| q.0) {'],
  ['only an equal action is marked', STEP,
    '=> self.unknown.len(),', '=> self.unknown.values().filter(|a| Some(*a) == self.requests.get(&id).map(|r| &r.action)).count(),'],
  ['a host is marked', STEP,
    'Action::OpenHost(_) => 0,', 'Action::OpenHost(_) => self.unknown.len(),'],
  ['an approval counts for a screen that said less', STEP,
    'let as_drawn = self.question() == Some((id, unknown));', 'let as_drawn = unknown < usize::MAX;'],
  ['an approval that cannot count vanishes', STEP,
    'vec![Effect::CannotApprove { ui, id }]', 'vec![]'],
  ['a request above the size limit is stored', STEP,
    'action.size() > SIZE_LIMIT', 'action.size() > 2 * SIZE_LIMIT'],
  ['a refused question counts as one that nobody answered', STEP,
    '            && *settlement != Settlement::Refused\n', ''],
  ['an executor that cannot tell counts as failed', STEP,
    'return self.lose_result(id);', 'return self.settle(id, Settlement::Completed(Outcome::Failed));'],
  ['a command that runs outlives its requester', STEP,
    'Some(Phase::Running) if is_command =>', 'Some(Phase::Running) if is_command && stop == Stop::Aborted =>'],
  ['a refused host is asked about again', STEP,
    'self.hosts.refuse(host.clone());', 'drop(host.clone());'],
  ['an approved host is asked about again', STEP,
    'self.hosts.approve(host.clone());', ''],
  ['a restart repeats the request IDs', RECOVERY,
    'last_process.checked_add(1)', 'last_process.max(1).checked_add(0)'],
  ['a restart calls an approved host unknown', RECOVERY,
    'Action::OpenHost(_) => false,', 'Action::OpenHost(_) => true,'],
  ['a restart takes an aborted request for unknown', RECOVERY,
    'result.is_none() && may_have_run(action)', '(result.is_none() || true) && may_have_run(action)'],
];

// `shown` only says who looks again. Without a part of it somebody who waits does not look, and that
// is a run of the sound specification too: there anybody may look later. So no run can differ from the
// code. That the code wakes whoever waits is what the bugs of the same names in `SPENDING_RUST` show.
const ONLY_FEWER = 'only fewer runs';

// The first two are rules that the code had until they were found in review, and the next two are
// faults that this specification found.
const SPENDING_SPEC = [
  ['made-up names silence the limit', 'refusalIsTold',
    '    val one = if (told.filter(other => alike(other, n)).size() < EACH) n else More\n' +
    '    if (told.contains(gist(n)) or told.contains(one)) d\n',
    '    val one = n\n    if (told.contains(gist(n)) or told.size() >= EACH) d\n'],
  ['a cheap request takes the mark away', 'overUntilTheUserActs',
    'ignore(hold(l, ask)).save', 'ignore({ ...hold(l, ask), over: false }).save'],
  ['a killed process forgets a request without a price', 'restartForgetsNothing',
    'uncounted: l.uncounted + l.pending', 'uncounted: l.uncounted'],
  ['a restart forgets how many cut answers were guessed', 'everyEndIsCounted',
    'cuts: k.cuts, stopped', 'cuts: 0, stopped'],
  ['a killed process forgets what ran', 'restartForgetsNothing',
    'spent: l.spent + l.held, uncounted', 'spent: l.spent, uncounted'],
  ['a restart forgets the limit', 'limitIsTheUsers', 'limit: k.limit, spent', 'limit: NoLimit, spent'],
  ['requests beside each other pass the limit', 'limitHolds',
    'l.spent + l.held + ask.needs <= limit', 'l.spent + ask.needs <= limit'],
  ['a request that has to wait is over the limit', 'refusedForAReason',
    'else if (l.spent + ask.needs <= limit)', 'else if (false)'],
  ['a model without a price runs under a limit', 'limitHolds',
    'if (ask.needs == 0) refuse(l, ask, Unpriced)\n          else if (l.spent', 'if (l.spent'],
  ['a request is sent though its cost is not written', 'writtenBeforeSent',
    'if (not(works) and l.limit != NoLimit)', 'if (false)'],
  ['an answer that says nothing costs nothing', 'everyEndIsCounted',
    'ignore(spend({ ...l, guessed: l.guessed + 1 }, ask, ask.needs))', 'ignore({ ...l, guessed: l.guessed + 1 })'],
  ['a request that the API refused stays held', 'everyEndIsCounted', '| Free => ignore(l)', '| Free => ignore(before)'],
  ['one more cut answer is guessed', 'everyEndIsCounted', 'l.cuts >= CUTS', 'l.cuts > CUTS'],
  ['a request after the stop is taken for a stopped one', 'everyEndIsCounted', 'not(l.stopped.contains(id))', 'l.stopped == Set()'],
  ['an answer that the user stopped counts as cut inside', 'everyEndIsCounted', 'not(l.stopped.contains(id)) and l.limit', 'l.limit'],
  ['nobody hears that cut answers count in full', 'fullCountIsTold',
    'ignore(spend(after, ask, ask.needs)).tell(InFull)', 'ignore(spend(after, ask, ask.needs))'],
  ['a damaged record is replaced', 'damagedRecordStays',
    '    if (d.ledger.damaged) d\n    else {', '    {'],
  ['a session with a damaged record goes on', 'limitHolds',
    'if (l.damaged) refuse(l, ask, Damaged)\n    else match', 'match'],
  ['a damaged record is taken for a new session', 'limitIsTheUsers', 'damaged: r == Unreadable', 'damaged: false'],
  ['a failed write is not shown', 'failedWriteIsShown', 'unkept: not(works)', 'unkept: false'],
  ['a failed write is shown for ever', 'failedWriteIsShown', 'unkept: not(works)', 'unkept: d.ledger.unkept or not(works)'],
  ['a new limit is not written', 'recordSaysWhatIsTrue', 'damaged: false }).save(s.works)', 'damaged: false })'],
  ['what an answer cost is not written', 'recordSaysWhatIsTrue', '.save(e.works)', ''],
  ['a request that waits holds its money', 'everyEndIsCounted',
    'stand({ ...l, waiting: l', 'stand({ ...hold(l, place.ask), waiting: l'],
  ['nobody hears that a request waits', 'refusalIsTold', 'ignore(l).also(Wait).tell(NotSent({ model: ask.model, why: Busy }))', 'ignore(l).also(Wait)'],
  ['a new request goes before those that wait', 'servedInOrder',
    'if (l.waiting.length() > 0) wait(l, place) else decide(l, place, works)', 'decide(l, place, works)'],
  ['one that waits goes before an earlier one', 'servedInOrder',
    'if (l.waiting.head().id != place.id or d.effects', 'if (d.effects'],
  ['one that has to wait on loses its place', 'servedInOrder', ' or d.effects.contains(Wait)', ''],
  ['a request whose client has left still waits', 'whoLeftIsGone', 'ignore(leave(l, id))', 'ignore(l)'],
  ['a stop while a request waits costs something', 'everyEndIsCounted',
    'ignore(leave(l, id))', 'ignore({ ...leave(l, id), spent: l.spent + 1 })'],
  ['nobody looks again when one before it has left', 'nobodyWaitsForNothing',
    'waiting: l.waiting.length(),', 'waiting: 0,', ONLY_FEWER],
  ['nobody looks again when a request has ended', 'nobodyWaitsForNothing',
    'spent: l.spent, held: l.held,', 'spent: l.spent, held: 0,', ONLY_FEWER],
  ['nobody looks again when the user changes the limit', 'nobodyWaitsForNothing',
    'limit: l.limit, spent: l.spent, held', 'limit: NoLimit, spent: l.spent, held', ONLY_FEWER],
  ['one that no longer fits at all waits on', 'nobodyWaitsForNothing', 'refuse({ ...l, over: true }, ask, OverLimit)', 'wait(l, place)'],
  ['a refusal is not told again after the user has spoken', 'refusalIsTold',
    'told: l.told.filter(n => alike(n, Asked(Own)))', 'told: l.told'],
  ['every message tells of the same models', 'newsAreFew',
    'told: l.told.filter(n => alike(n, Asked(Own)))', 'told: Set()'],
  ['one more of a kind is told', 'newsAreFew',
    'told.filter(other => alike(other, n)).size() < EACH', 'told.filter(other => alike(other, n)).size() <= EACH'],
  ['nobody hears that there are more', 'modelsAreTold', 'if (told.contains(gist(n)) or told.contains(one)) d',
    'if (told.contains(gist(n)) or one == More) d'],
  ['a refused model without a price stands for all', 'refusalIsTold', 'if (it.why == Unpriced) n else', 'if (false) n else'],
];

const LEDGER = 'crates/policy/src/cost.rs';
const NOTICES = 'crates/proxy/src/spending.rs';
const SPENDING_RUST = [
  ['made-up names silence the limit', NOTICES,
    '        let kind = now.told.iter().filter(|told| told.kind() == news.kind());\n        if kind.count() >= EACH {\n            return self.tell(now, News::More);\n        }\n',
    '        if now.told.len() >= EACH {\n            return;\n        }\n'],
  ['a cheap request takes the mark away', NOTICES, 'now.over |= matches!(admitted,', 'now.over = matches!(admitted,'],
  ['a killed process forgets a request without a price', LEDGER,
    'None => self.uncounted = self.uncounted.saturating_add(1),\n            }\n            self.held', 'None => {}\n            }\n            self.held'],
  ['one that came later goes first', NOTICES, 'let is_next = first.is_none() || first == place.number;', 'let is_next = first.is_none() || true;'],
  ['nobody hears that a request waits', NOTICES, '            self.tell(&mut now, News::NotSent { model, why });\n            // What changes', '            // What changes'],
  ['whoever asks again goes to the end', NOTICES, '        if self.number.is_none() {\n', '        self.leave(now);\n        if self.number.is_none() {\n'],
  ['whoever leaves keeps the place', NOTICES, 'now.waiting.retain(|other| *other != number);', 'let _ = (now, number);'],
  ['nobody hears that one has left', NOTICES, 'self.leave(&mut now);\n            spending.show(&now);', 'self.leave(&mut now);'],
  ['nobody looks again when one before it has left', NOTICES,
    'let changed = *shown != account;', 'let changed = *shown != Account { waiting: shown.waiting, ..account.clone() };'],
  ['nobody looks again when a request has ended', NOTICES,
    'let changed = *shown != account;', 'let changed = *shown != Account { held: shown.held, ..account.clone() };'],
  ['nobody looks again when the user changes the limit', NOTICES,
    'let changed = *shown != account;', 'let changed = *shown != Account { limit: shown.limit, ..account.clone() };'],
  ['whoever is sent keeps the place', NOTICES, '        place.leave(&mut now);\n', ''],
  ['requests beside each other pass the limit', LEDGER, 'let free = left.saturating_sub(self.held);', 'let free = left;'],
  ['a request that has to wait is over the limit', LEDGER, 'match needs <= left {', 'match needs <= free {'],
  ['a killed process forgets what ran', LEDGER, 'spent: self.spent.saturating_add(self.held),', 'spent: self.spent,'],
  ['a restart forgets how many cut answers were guessed', LEDGER, '            cuts: kept.cuts.into(),\n', ''],
  ['an answer that says nothing costs nothing', LEDGER,
    'hold.most(hold.max_tokens)\n            }\n            End::Cut {', 'Some(0)\n            }\n            End::Cut {'],
  ['one more cut answer is guessed', LEDGER, 'self.cuts.len() < CUTS', 'self.cuts.len() <= CUTS'],
  ['an answer that the user stopped counts as cut inside', LEDGER, 'in_full = !by_user && ', 'let _ = by_user;\n                in_full = '],
  ['a session with a damaged record goes on', LEDGER,
    '    pub(crate) fn admit(&mut self, ask: &Ask) -> Result<Hold, NotSent> {\n        if self.damaged {\n            return Err(NotSent::Damaged);\n        }\n',
    '    pub(crate) fn admit(&mut self, ask: &Ask) -> Result<Hold, NotSent> {\n'],
  ['what was held is not given back', LEDGER, '        self.held = self.held.saturating_sub(hold.amount);\n', ''],
  ['a request after the stop is taken for a stopped one', NOTICES, 'sent < stopped && ', 'sent <= Instant::now() && '],
  ['a request is sent though its cost is not written', NOTICES, 'match self.save() || !limited {', 'match self.save() || !limited || true {'],
  ['a cost is not written before the request is sent', NOTICES, 'match self.save() || !limited {', 'match true || self.save() || !limited {'],
  ['a damaged record is replaced', NOTICES, 'if now.ledger.is_damaged() {', 'if false {'],
  ['a failed write is not shown', NOTICES, 'now.unkept = !saved;', 'now.unkept = false;'],
  ['a new limit is not written', NOTICES, 'drop(now);\n        self.save_aside();', 'drop(now);'],
  ['what an answer cost is not written', NOTICES, 'drop(now);\n        spending.save_aside();', 'drop(now);'],
  ['nobody hears that cut answers count in full', NOTICES, 'spending.tell(&mut now, News::InFull);', ''],
  ['a refusal is not told again after the user has spoken', NOTICES,
    '        self.told.retain(|news| matches!(news, News::Asked(_)));\n', ''],
  ['every message tells of the same models', NOTICES,
    'self.told.retain(|news| matches!(news, News::Asked(_)));', 'self.told.clear();'],
  ['one more of a kind is told', NOTICES, 'if kind.count() >= EACH {', 'if kind.count() > EACH {'],
  ['nobody hears that there are more', NOTICES, 'return self.tell(now, News::More);', 'return;'],
  ['a refused model without a price stands for all', NOTICES,
    'if !matches!(why, NotSent::Unpriced | NotSent::Image) => {',
    'if true || !matches!(why, NotSent::Unpriced | NotSent::Image) => {'],
  ['the user does not take the mark away', NOTICES, '    fn begins_anew(&mut self) {\n        self.over = false;\n', '    fn begins_anew(&mut self) {\n'],
];

// The first is a fault that this specification found. Its order is no pure step in Rust, so there
// is nothing to replay.
const UNDO_SPEC = [
  ['a file that somebody else wrote is not told after another stop', 'everyReportIsWhole',
    '{ ...way, elsewhere: since }', '{ ...way, files: way.files.exclude(since), elsewhere: since }'],
  ['a stopped undo goes on by itself', 'onlyWhatWasConfirmed',
    'else if (d.runs.exists(r => r.number == order.number)) Telling(order.number)\n',
    'else if (d.runs.exists(r => r.number == order.number)) Writing({ order: order, left: order.files })\n'],
  ['files are changed though one is not as shown', 'nothingUnlessAsShown',
    'else if (order.files.exists(f => d.files.get(f) != order.shown.get(f)))', 'else if (false)'],
  ['what the user saves meanwhile is overwritten', 'nothingIsOverwritten',
    'if (d.files.get(f) != w.order.shown.get(f)) go(after)\n            else', ''],
  ['all files are changed and not the chosen ones', 'onlyWhatWasConfirmed',
    'left: n.order.files }', 'left: FILES }'],
  ['files are changed before the way back is noted', 'nothingIsOverwritten',
    'else Noting({ order: order, before: d.files })', 'else Writing({ order: order, left: order.files })'],
  ['the way back is not on the disk yet', 'wayBackIsThere',
    'elsewhere: Set(),\n          })) },\n          synced: true,', 'elsewhere: Set(),\n          })) },\n          synced: false,'],
  ['the order goes before the report is there', 'userHearsOfEveryFile',
    'disk: { ...d, runs: d.runs.exclude(Set(way))', 'disk: { ...d, orders: Set(), runs: d.runs.exclude(Set(way))'],
  ['the agent starts beside an open order', 'agentWaits',
    '| Clearing => { phase: Attending, disk: { ...d, orders: Set() }, synced: false }', '| Clearing => go(Attending)'],
  ['the report goes before the screen has it', 'userHearsOfEveryFile',
    'if (d.report.subseteq(d.view))', 'if (true)'],
  ['an undo that was begun is told as none', 'reportIsTrue',
    'number: way.number, begun: true,', 'number: way.number, begun: false,'],
  ['files that are not back are not told', 'everyReportIsWhole',
    'not: way.files.exclude(back) })', 'not: Set() })'],
  ['a new session is in the list without its limit', 'listedMeansWhole',
    'if (not(d.costs)) { phase: Making, disk: { ...d, costs: true }, synced: false }\n          else { phase: Nobody, disk: { ...d, listed: true }, synced: false }',
    'if (not(d.listed)) { phase: Making, disk: { ...d, listed: true }, synced: false }\n          else { phase: Nobody, disk: { ...d, costs: true }, synced: false }'],
  ['a new session is in the list without what it has to do', 'listedMeansWhole',
    'keep({ ...disk, orders: Set(it) }, true)', 'keep(if (begins == Making) disk else { ...disk, orders: Set(it) }, true)'],
  ['the look at the repositories is after the files are back', 'whatComesBackIsNotTheUsers',
    '{ phase: start(d, order), disk: { ...d, look: Set(d.armed) }, synced: false })', 'go(start(d, order)))'],
  ['a start forgets the look of the one that was stopped', 'whatComesBackIsNotTheUsers',
    'armed: d.look.fold(d.armed, (armed, users) => armed.intersect(users)), ', ''],
  ['the agent starts without a look at the repositories', 'agentIsLookedFor',
    'if (d.look == Set()) {', 'if (false) {'],
];

const GROUPS = {
  approval: { crate: 'piecrust-policy', traces: 'traces', spec: APPROVAL_SPEC, rust: APPROVAL_RUST },
  spending: { crate: 'piecrust-proxy', traces: 'spending_traces', spec: SPENDING_SPEC, rust: SPENDING_RUST },
  undo: { spec: UNDO_SPEC, rust: [] },
};

const isOnce = (dir, file, text) => readFileSync(join(dir, file), 'utf8').split(text).length === 2;

if (process.argv[2] === '--check') {
  const planted = Object.entries(GROUPS).flatMap(([group, { spec, rust }]) => [
    ...spec.map(([name, , text]) => [name, `specs/${group}.qnt`, text]),
    ...rust.map(([name, file, text]) => [name, file, text]),
  ]);
  const lost = planted.filter(([, file, text]) => !isOnce(root, file, text));
  for (const [name, file] of lost) console.error(`spec-bugs: ${file} does not have the text of "${name}" exactly once`);
  process.exit(lost.length > 0 ? 1 : 0);
}

const { crate, traces: checkedIn, spec: SPEC, rust: RUST } = GROUPS[process.argv[2]] ?? {};
if (!SPEC) throw new Error('usage: spec-bugs.mjs <specification> [part of a bug\'s name]');
const main = process.argv[2];

function run(command, args, options) {
  const { status, error, stdout, stderr } = spawnSync(command, args, { encoding: 'utf8', maxBuffer: 1 << 30, ...options });
  if (error) throw error;
  return { status, output: stdout + stderr };
}

/// The Rust code in a directory of its own. All copies share one target directory, where Cargo
/// goes by the time of a file: only a new copy is sure to be built.
function copyOfCode() {
  const dir = mkdtempSync(join(tmpdir(), 'spec-bug-'));
  for (const part of ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'clippy.toml', '.cargo', '.config', 'crates', 'apps']) {
    cpSync(join(root, part), join(dir, part), { recursive: true });
  }
  return dir;
}

function plant(dir, file, text, replacement) {
  if (!isOnce(dir, file, text)) throw new Error(`${file} does not have this exactly once:\n${text}`);
  const before = readFileSync(join(dir, file), 'utf8');
  writeFileSync(join(dir, file), before.replace(text, () => replacement));
}

/// True if the traces do not replay. A build that fails is a bad bug, not a caught one.
function replayFails(dir, traces) {
  const { status, output } = run('cargo', ['nextest', 'run', '-p', crate, '--locked', 'recorded_run'], {
    cwd: dir,
    env: { ...process.env, CARGO_TARGET_DIR: join(root, 'target/spec-bugs'), TRACE_DIR: traces },
  });
  if (!output.includes('1 test run')) throw new Error(output);
  return status !== 0;
}

const only = process.argv[3] ?? '';
const missed = [];
const report = (side, name, found) => {
  console.log(`${Object.values(found).every(Boolean) ? 'caught' : 'MISSED'} ${side}: ${name} ${JSON.stringify(found)}`);
  if (!Object.values(found).every(Boolean)) missed.push(name);
};

const sound = crate && copyOfCode();
if (sound && replayFails(sound, join(root, 'specs', checkedIn))) throw new Error('the traces do not replay on the code without a bug');

for (const [name, invariant, text, replacement, runs] of SPEC.filter(([name]) => name.includes(only))) {
  const dir = mkdtempSync(join(tmpdir(), 'spec-bug-'));
  for (const file of [`${main}.qnt`, `${main}_check.qnt`, ...(sound ? [`${main}_replay.qnt`] : [])]) cpSync(join(root, 'specs', file), join(dir, file));
  plant(dir, `${main}.qnt`, text, replacement);
  const { status, output } = run(join(root, 'specs/node_modules/.bin/quint'),
    ['verify', '--backend', 'tlc', '--main', `${main}_small`,
      ...(invariant === 'everyRequestEnds' ? ['--no-invariant', '--temporal'] : ['--invariant']), invariant,
      `${main}_check.qnt`], { cwd: dir });
  const model = status !== 0 && output.includes('[violation]');
  if (status !== 0 && !model) throw new Error(output);
  const found = { [invariant]: model };
  if (sound) {
    const traces = join(dir, 'traces');
    const made = run('node', [join(root, 'scripts/spec-traces.mjs'), main, traces, '5000000', '300'], { env: { ...process.env, SPECS: dir } });
    if (made.status !== 0) throw new Error(made.output);
    const fails = replayFails(sound, traces);
    if (runs === ONLY_FEWER) found.onlyFewerRuns = !fails;
    else found.replay = fails;
  }
  report('specification', name, found);
  rmSync(dir, { recursive: true });
}

for (const [name, file, text, replacement] of RUST.filter(([name]) => name.includes(only))) {
  const dir = copyOfCode();
  plant(dir, file, text, replacement);
  report('Rust', name, { replay: replayFails(dir, join(root, 'specs', checkedIn)) });
  rmSync(dir, { recursive: true });
}

if (sound) rmSync(sound, { recursive: true });
if (missed.length > 0) {
  console.error(`spec-bugs: ${missed.length} not caught`);
  process.exit(1);
}
