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
  ['a restart asks again under the old ID', 'nothingFromBeforeRestartStarts',
    '    requests: Map(),\n    unknown: mayHaveRun(j),',
    '    requests: mayHaveRun(j).keys().mapBy(id => { act: mayHaveRun(j).get(id), phase: Pending }),\n    unknown: Map(),'],
  ['an aborted request goes on', 'confirmedAbortNeverStarts',
    'else if (m.isIn(id, RecordingIntent)) m.move(id, Closing(why)).announce(id, Stopped(why))',
    'else if (m.isIn(id, RecordingIntent)) m.announce(id, Stopped(why))'],
  ['an abort that is too late is confirmed', 'abortIsAnswered',
    '| Running => ignore(m).also(AbortTooLate(id))', '| Running => m.settle(id, Stopped(Aborted))'],
  ['the expiry overrules an approval', 'firstAnswerDecides',
    '| TimerFired(id) => if (m.isIn(id, Pending))', '| TimerFired(id) => if (m.isIn(id, Pending) or m.isIn(id, RecordingIntent))'],
  ['only a new UI gets the next question', 'uisShowTheSame',
    'if (now == question(m)) d.manager.uis.exclude(m.uis) else d.manager.uis', 'd.manager.uis.exclude(m.uis)'],
  ['a question does not say that the action may have run', 'uisShowTheSame',
    'earlier: if (repeats) ResultUnknown else NothingUnknown }\n  })\n\n  pure def enqueue', 'earlier: NothingUnknown }\n  })\n\n  pure def enqueue'],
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
    'if (m.recording == Broken) ignore(m)\n', 'if (false) ignore(m)\n'],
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
    'vec![Effect::RecordResult { id, conclusion }]\n            }\n            other', 'drop(conclusion);\n                vec![]\n            }\n            other'],
  ['the expiry overrules an approval', STEP,
    'Some(Phase::Pending) => self.settle(id, Settlement::Expired),\n                Some(\n                    Phase::RecordingIntent(_)\n                    | Phase::Closing(_)',
    'Some(Phase::Pending | Phase::RecordingIntent(_)) => self.settle(id, Settlement::Expired),\n                Some(\n                    Phase::Closing(_)'],
  ['a host question ends with its connection', STEP,
    'Some(Action::Push(_) | Action::HostCommand(_)) => self.stop(id, Stop::Abandoned),\n', 'Some(_) => self.stop(id, Stop::Abandoned),\n                #[expect(unreachable_patterns, reason = "a bug")]\n'],
  ['a connection waits for a question that was aborted', STEP,
    'Phase::Pending | Phase::RecordingIntent(_))\n        };', 'Phase::Pending | Phase::RecordingIntent(_) | Phase::Closing(_))\n        };'],
  ['an approval counts while writes fail', STEP,
    '(Some(grant), Recording::Working) =>', '(Some(grant), _) =>'],
  ['a failed intent is not told', STEP,
    'Some(Phase::RecordingIntent(_)) => self.settle(id, Settlement::NotRecorded),',
    'Some(Phase::RecordingIntent(_)) => {\n                        self.requests.remove(&id);\n                        vec![]\n                    }'],
  ['a failed result is not kept', STEP,
    'self.unknown.extend(request.map(|r| (id, r.action)));', 'drop(request);'],
  ['every failed write asks for a repair', STEP,
    'if self.recording == Recording::Working {', 'if true {'],
  ['one more than the limit waits', STEP,
    'pending >= self.queue_limit', 'pending > self.queue_limit'],
  ['a new UI does not get the question', STEP,
    'state.show(&(&state.uis - &had_it), &mut effects);', 'drop(had_it);'],
  ['a question does not change when a result becomes unknown', STEP,
    'if question != on_screen {', 'if question.map(|q| q.0) != on_screen.map(|q| q.0) {'],
  ['any unknown result marks a question', STEP,
    '.any(|unknown| unknown == action)', '.any(|_| action == action)'],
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
  for (const part of ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'clippy.toml', '.cargo', '.config', 'crates']) {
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
