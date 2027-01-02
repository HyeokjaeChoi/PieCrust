// Makes the traces of specs/*_replay.qnt that the tests in `SPECS` replay.
//   spec-traces.mjs [<specification>]     rewrites the directory in `SPECS`, or all: every named
//                                         run, and the ten of 1000 random ones that add the most
//   spec-traces.mjs <specification> <dir> <seed> <count>
//                                         random ones only, for TRACE_DIR. Same seed, same traces.
// Sample i uses seed + i, so keep two seeds at least <count> apart. More than a few thousand
// traces in one call exhaust the memory of Node. Needs QUINT_HOME, see spec-setup.sh.
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
// SPECS is for spec-bugs.mjs, which breaks a copy. Random runs check the invariants too, with more
// requests than the model checker, but a broken copy has to give its traces all the same.
const specs = resolve(process.env.SPECS ?? join(root, 'specs'));

function quint(...args) {
  const { status, error } = spawnSync(join(root, 'specs/node_modules/.bin/quint'), args, {
    stdio: ['ignore', 'ignore', 'inherit'],
  });
  if (error) throw error;
  if (status !== 0) throw new Error(`quint ${args[0]} ended with ${status}`);
}

// Of the variables `keep`, which the replay reads, `line` makes the text of one step. The other
// variables are the environment of the spec. `arms` says what is new about a trace.
const json = (state) => JSON.stringify(state);
const SPECS = {
  // policy::approval::tests::replay
  approval: { traces: 'traces', keep: ['input', 'manager', 'effects', 'disk'], line: json, arms },
  // proxy::tests::spending_replay
  spending: { traces: 'spending_traces', keep: ['input', 'ledger', 'effects'], line: spendingLine, arms: spendingArms },
};

const file = (spec) => join(specs, `${spec}_replay.qnt`);
const read = (spec, trace) =>
  JSON.parse(readFileSync(trace, 'utf8')).states.map((state) =>
    Object.fromEntries(SPECS[spec].keep.map((name) => [name, state[`${spec}_replay::${spec}::${name}`]])),
  );
const write = (spec, trace, states) => {
  const { line } = SPECS[spec];
  if (line === json) writeFileSync(`${trace}.json`, `[\n${states.map(line).join(',\n')}\n]\n`);
  else writeFileSync(`${trace}.txt`, `${states.map(line).join('\n')}\n`);
};

/// A pool of random traces, by name.
function randomRuns(spec, seed, count) {
  const raw = mkdtempSync(join(tmpdir(), 'traces-'));
  quint('run', file(spec), '--main', `${spec}_replay`, '--step', 'traceStep', '--seed', seed, '--n-threads', '1',
    '--max-samples', count, '--n-traces', count, '--max-steps', '40', '--out-itf', join(raw, '{seq}.itf.json'),
    '--verbosity', '0', ...(process.env.SPECS ? ['--no-invariant'] : []));
  const files = readdirSync(raw);
  if (files.length !== Number(count)) throw new Error(`asked for ${count} traces, got ${files.length}`);
  const runs = files.map((name) => [`random_${name.split('.')[0].padStart(4, '0')}`, read(spec, join(raw, name))])
    .sort(([a], [b]) => (a < b ? -1 : 1));
  rmSync(raw, { recursive: true });
  return runs;
}

function namedRuns(spec) {
  const raw = mkdtempSync(join(tmpdir(), 'traces-'));
  quint('test', file(spec), '--main', `${spec}_replay`, '--seed', '1', '--max-samples', '1',
    '--out-itf', join(raw, '{test}.itf.json'), '--verbosity', '0');
  const names = [...readFileSync(file(spec), 'utf8').matchAll(/^ {2}run (\w+Test)\b/gm)].map(([, name]) => name);
  if (names.length === 0) throw new Error(`no named runs in ${file(spec)}`);
  const runs = names.map((name) => [name, read(spec, join(raw, `${name}.itf.json`))]);
  rmSync(raw, { recursive: true });
  return runs;
}

const num = (value) => Number(value['#bigint'] ?? value);
const limitText = ({ tag, value }) => (tag === 'NoLimit' ? 'none' : `${num(value)}`);
const modelText = ({ tag, value }) => (tag === 'Own' ? 'own' : `made-${num(value)}`);
const keptText = ({ limit, spent, uncounted, guessed, cuts }) =>
  [limitText(limit), ...[spent, uncounted, guessed, cuts].map(num)].join(' ');

/// `<input> -> <account>, <effects>`: words with one space between them, and what differs from
/// that fails the replay.
function spendingLine({ input, ledger, effects }) {
  const said = effects['#set'].map(({ tag, value }) => ({
    Send: () => 'sent',
    Wait: () => 'waits',
    Refuse: () => `refused ${value.tag}`,
    Write: () => `wrote ${keptText(value)}`,
    Tell: () => ['told', value.tag, ...(value.tag === 'Asked' ? [modelText(value.value)]
      : value.tag === 'NotSent' ? [modelText(value.value.model), value.value.why.tag] : [])].join(' '),
  })[tag]());
  const { limit, spent, held, uncounted, pending, guessed, waiting } = ledger;
  const account = [`limit ${limitText(limit)}`, `spent ${num(spent)}`, `held ${num(held)}`,
    `uncounted ${num(uncounted) + num(pending)}`, `guessed ${num(guessed)}`,
    ...['damaged', 'unkept', 'over'].filter((name) => ledger[name]), ...(waiting.length > 0 ? [`waiting ${waiting.length}`] : [])];
  return `${spendingInput(input)} -> ${[account.join(' '), ...said.sort()].join(', ')}`;
}

function spendingInput({ tag, value }) {
  if (tag === 'Boot') return 'boot';
  if (tag === 'CrashLeaving') return `crash ${value.tag === 'Unreadable' ? 'unreadable' : keptText(value.value)}`;
  const { id, event } = value;
  const disk = event.value.works ?? event.value ? 'works' : 'full';
  switch (event.tag) {
    case 'Arrived':
    case 'Again':
      return [event.tag.toLowerCase(), num(id), modelText(event.value.ask.model), num(event.value.ask.needs), disk].join(' ');
    case 'Ended': {
      const { tag: how, value: it } = event.value.end;
      const cost = how === 'Counted' || how === 'Cut' ? [num(it)] : [];
      return ['ended', num(id), how, ...cost, disk].join(' ');
    }
    case 'Left':
      return `left ${num(id)}`;
    case 'LimitSet':
      return ['limit', limitText(event.value.limit), disk].join(' ');
    case 'Spoke':
      return 'spoke';
    case 'Stopped':
      return 'stopped';
    case 'Closed':
      return ['closed', disk].join(' ');
    default:
      throw new Error(`unknown event ${event.tag}`);
  }
}

/// The event, what holds before it, and the effects, without numbers.
function spendingArms(states) {
  const plain = (line) => line.replaceAll(/ (made)-\d+/g, ' $1').replaceAll(/ \d+/g, '');
  const mark = ({ limit, pending, held, cuts, damaged, unkept, over, waiting }) =>
    [limit.tag, damaged, unkept, over, Math.min(waiting.length, 2), num(held) > 0, num(pending) > 0, num(cuts) > 2].join(' ');
  return states.slice(1).map((state, i) => `${mark(states[i].ledger)} ${plain(spendingLine(state))}`);
}

/// What a step does, without its IDs: the event, the kind and phase of its request before it and
/// whether that is on screen, whether writes work, whether the number in the event is the right
/// one, and the effects. For a crash: what the disk holds.
function arms(states) {
  const tag = (value) => (value?.tag ? value.tag + (value.value?.tag ? `.${value.value.tag}` : '') : '');
  return states.slice(1).flatMap(({ input, effects, disk }, i) => {
    if (input.tag === 'CrashLosing') {
      return disk['#map'].map(([, { act, entry }]) => ['crash', act.tag, tag(entry), entry.value?.value?.tag].join('|'));
    }
    const { requests, recording, failures, unknown } = states[i].manager;
    const event = input.value;
    const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
    const id = JSON.stringify(event.value?.id ?? event.value);
    const at = requests['#map'].findIndex(([key]) => JSON.stringify(key) === id);
    const request = requests['#map'][at]?.[1];
    const waitsBehind = request?.phase.tag === 'Pending'
      && requests['#map'].slice(0, at).some(([, { phase }]) => phase.tag === 'Pending');
    const isNow = event.tag === 'RecordingRepaired' ? same(event.value, failures)
      : same(event.value?.unknown, { '#bigint': `${request?.act.tag === 'OpenHost' ? 0 : unknown['#map'].length}` });
    const said = effects['#set'].map((e) =>
      [e.tag, e.value.tag, e.value.settlement, e.value.conclusion, e.value.why, e.value.question?.unknown['#bigint'],
        e.value.question?.unanswered['#set'][0]]
        .map((part) => (typeof part === 'string' ? part : tag(part))).filter(Boolean).join(' '));
    return [[input.tag, tag(event), event.value?.answer?.tag, tag(event.value?.outcome), request?.act.tag,
      tag(request?.phase), waitsBehind, recording.tag, isNow, ...said.sort()].join('|')];
  });
}

function checkedIn(spec) {
  const { arms, traces } = SPECS[spec];
  const dir = join(specs, traces);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir);
  const named = namedRuns(spec);
  for (const [name, states] of named) write(spec, join(dir, name), states);
  const seen = new Set(named.flatMap(([, states]) => arms(states)));
  const left = new Map(randomRuns(spec, '1000000', '1000')
    .map(([name, states]) => [name, { states, arms: new Set(arms(states)) }]));
  const all = new Set([...seen, ...[...left.values()].flatMap((trace) => [...trace.arms])]);
  const byName = seen.size;
  for (let i = 0; i < 10; i++) {
    const gain = ([, trace]) => [...trace.arms].filter((arm) => !seen.has(arm)).length;
    const [name, best] = [...left].reduce((a, b) => (gain(b) > gain(a) ? b : a));
    for (const arm of best.arms) seen.add(arm);
    left.delete(name);
    write(spec, join(dir, name), best.states);
  }
  console.log(`${spec}: arms of ${all.size}: ${byName} in the named runs, ${seen.size} with the ten random ones`);
}

const [spec, dir, seed, count] = process.argv.slice(2);
if (dir === undefined) {
  if (spec && !SPECS[spec]) throw new Error(`there are ${Object.keys(SPECS).join(' and ')}`);
  for (const each of spec ? [spec] : Object.keys(SPECS)) checkedIn(each);
} else {
  if (!SPECS[spec] || !/^\d+$/.test(seed) || !/^\d+$/.test(count)) {
    throw new Error('usage: spec-traces.mjs [<specification> [<dir> <seed> <count>]]');
  }
  mkdirSync(dir, { recursive: true });
  for (const [name, states] of randomRuns(spec, seed, count)) write(spec, join(dir, name), states);
}
