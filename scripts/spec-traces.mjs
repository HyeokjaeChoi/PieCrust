// Makes the traces of specs/approval_replay.qnt that `policy::approval::tests::replay` replays.
//   spec-traces.mjs                       rewrites specs/traces: every named run, and the ten of
//                                         1000 random ones that add the most
//   spec-traces.mjs <dir> <seed> <count>  random ones only, for TRACE_DIR. Same seed, same traces.
// Sample i uses seed + i, so keep two seeds at least <count> apart. More than a few thousand
// traces in one call exhaust the memory of Node. Needs QUINT_HOME, see spec-setup.sh.
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
// SPECS is for spec-bugs.mjs, which breaks a copy. Random runs check the invariants too, with more
// requests than the model checker, but a broken copy has to give its traces all the same.
const specs = resolve(process.env.SPECS ?? join(root, 'specs'));
const replay = join(specs, 'approval_replay.qnt');

function quint(...args) {
  const { status, error } = spawnSync(join(root, 'specs/node_modules/.bin/quint'), args, {
    stdio: ['ignore', 'ignore', 'inherit'],
  });
  if (error) throw error;
  if (status !== 0) throw new Error(`quint ${args[0]} ended with ${status}`);
}

// The replay reads these. The rest is the environment of the spec.
const PREFIX = 'approval_replay::approval::';
const KEEP = ['input', 'manager', 'effects', 'disk'];
const read = (file) =>
  JSON.parse(readFileSync(file, 'utf8')).states.map((state) =>
    Object.fromEntries(KEEP.map((name) => [name, state[PREFIX + name]])),
  );
const write = (file, states) =>
  writeFileSync(file, `[\n${states.map((state) => JSON.stringify(state)).join(',\n')}\n]\n`);

function random(dir, seed, count) {
  const raw = mkdtempSync(join(tmpdir(), 'traces-'));
  quint('run', replay, '--main', 'approval_replay', '--step', 'traceStep', '--seed', seed, '--n-threads', '1',
    '--max-samples', count, '--n-traces', count, '--max-steps', '40', '--out-itf', join(raw, '{seq}.itf.json'),
    '--verbosity', '0', ...(process.env.SPECS ? ['--no-invariant'] : []));
  const files = readdirSync(raw);
  if (files.length !== Number(count)) throw new Error(`asked for ${count} traces, got ${files.length}`);
  for (const file of files) write(join(dir, `random_${file.split('.')[0].padStart(4, '0')}.json`), read(join(raw, file)));
  rmSync(raw, { recursive: true });
}

function named(dir) {
  const raw = mkdtempSync(join(tmpdir(), 'traces-'));
  quint('test', replay, '--main', 'approval_replay', '--seed', '1', '--max-samples', '1',
    '--out-itf', join(raw, '{test}.itf.json'), '--verbosity', '0');
  const runs = [...readFileSync(replay, 'utf8').matchAll(/^ {2}run (\w+Test)\b/gm)].map(([, name]) => name);
  if (runs.length === 0) throw new Error(`no named runs in ${replay}`);
  for (const run of runs) write(join(dir, `${run}.json`), read(join(raw, `${run}.itf.json`)));
  rmSync(raw, { recursive: true });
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

function checkedIn() {
  const dir = join(specs, 'traces');
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir);
  named(dir);
  const pool = mkdtempSync(join(tmpdir(), 'pool-'));
  random(pool, '1000000', '1000');
  const seen = new Set(readdirSync(dir).flatMap((file) => arms(JSON.parse(readFileSync(join(dir, file))))));
  const left = new Map(readdirSync(pool).sort().map((file) => {
    const states = JSON.parse(readFileSync(join(pool, file)));
    return [file, { states, arms: new Set(arms(states)) }];
  }));
  const all = new Set([...seen, ...[...left.values()].flatMap((trace) => [...trace.arms])]);
  const byName = seen.size;
  for (let i = 0; i < 10; i++) {
    const gain = ([, trace]) => [...trace.arms].filter((arm) => !seen.has(arm)).length;
    const [file, best] = [...left].reduce((a, b) => (gain(b) > gain(a) ? b : a));
    for (const arm of best.arms) seen.add(arm);
    left.delete(file);
    write(join(dir, basename(file)), best.states);
  }
  rmSync(pool, { recursive: true });
  console.log(`arms of ${all.size}: ${byName} in the named runs, ${seen.size} with the ten random ones`);
}

const [dir, seed, count] = process.argv.slice(2);
if (dir === undefined) {
  checkedIn();
} else {
  if (!/^\d+$/.test(seed) || !/^\d+$/.test(count)) throw new Error('usage: spec-traces.mjs [<dir> <seed> <count>]');
  mkdirSync(dir, { recursive: true });
  random(dir, seed, count);
}
