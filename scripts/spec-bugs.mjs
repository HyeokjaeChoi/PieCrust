// Shows that the checks of the approval protocol can fail. Puts one bug at a time into a copy:
//   of the specification: the model checker has to find it by the invariant named here, and
//     random runs of the broken specification must not replay on the real `step`
//   of the Rust code: the runs in specs/traces must not replay on it
// Usage: spec-bugs.mjs [part of a bug's name]      Needs QUINT_HOME, see spec-setup.sh.
import { spawnSync } from 'node:child_process';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');

// name, invariant, text, replacement
const SPEC = [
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
const RUST = [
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
    '&& intents.get_mut(&id).is_some_and(|a| a.take().is_some())', '&& intents.get_mut(&id).is_some()'],
];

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
  const before = readFileSync(join(dir, file), 'utf8');
  if (before.split(text).length !== 2) throw new Error(`${file} does not have this exactly once:\n${text}`);
  writeFileSync(join(dir, file), before.replace(text, () => replacement));
}

/// True if the traces do not replay. A build that fails is a bad bug, not a caught one.
function replayFails(dir, traces) {
  const { status, output } = run('cargo', ['nextest', 'run', '-p', 'piecrust-policy', '--locked', 'recorded_run'], {
    cwd: dir,
    env: { ...process.env, CARGO_TARGET_DIR: join(root, 'target/spec-bugs'), TRACE_DIR: traces },
  });
  if (!output.includes('1 test run')) throw new Error(output);
  return status !== 0;
}

const only = process.argv[2] ?? '';
const missed = [];
const report = (side, name, found) => {
  console.log(`${Object.values(found).every(Boolean) ? 'caught' : 'MISSED'} ${side}: ${name} ${JSON.stringify(found)}`);
  if (!Object.values(found).every(Boolean)) missed.push(name);
};

const sound = copyOfCode();
if (replayFails(sound, join(root, 'specs/traces'))) throw new Error('the traces do not replay on the code without a bug');

for (const [name, invariant, text, replacement] of SPEC.filter(([name]) => name.includes(only))) {
  const dir = mkdtempSync(join(tmpdir(), 'spec-bug-'));
  for (const file of ['approval.qnt', 'approval_check.qnt', 'approval_replay.qnt']) cpSync(join(root, 'specs', file), join(dir, file));
  plant(dir, 'approval.qnt', text, replacement);
  const { status, output } = run(join(root, 'specs/node_modules/.bin/quint'),
    ['verify', '--backend', 'tlc', '--main', 'approval_small',
      ...(invariant === 'everyRequestEnds' ? ['--no-invariant', '--temporal'] : ['--invariant']), invariant,
      'approval_check.qnt'], { cwd: dir });
  const model = status !== 0 && output.includes('[violation]');
  if (status !== 0 && !model) throw new Error(output);
  const traces = join(dir, 'traces');
  const made = run('node', [join(root, 'scripts/spec-traces.mjs'), traces, '5000000', '300'], { env: { ...process.env, SPECS: dir } });
  if (made.status !== 0) throw new Error(made.output);
  report('specification', name, { [invariant]: model, replay: replayFails(sound, traces) });
  rmSync(dir, { recursive: true });
}

for (const [name, file, text, replacement] of RUST.filter(([name]) => name.includes(only))) {
  const dir = copyOfCode();
  plant(dir, file, text, replacement);
  report('Rust', name, { replay: replayFails(dir, join(root, 'specs/traces')) });
  rmSync(dir, { recursive: true });
}

rmSync(sound, { recursive: true });
if (missed.length > 0) {
  console.error(`spec-bugs: ${missed.length} not caught`);
  process.exit(1);
}
