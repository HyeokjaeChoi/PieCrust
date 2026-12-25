import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const hooks = dirname(fileURLToPath(import.meta.url));
const run = (hook, input, ...args) =>
  spawnSync(process.execPath, [join(hooks, hook), ...args], {
    input: typeof input === 'string' ? input : JSON.stringify(input),
    encoding: 'utf8',
    env: { ...process.env, CLAUDE_PROJECT_DIR: '' },
  });

const bash = (command) => run('guard-bash.mjs', { tool_input: { command } }).status;
for (const command of [
  'git commit --no-verify -m x',
  'git commit --no-verif -m x',
  'git push --no-v',
  'git commit -n -m x',
  'git -C dir commit -anm x',
  'GIT_CONFIG_COUNT=1 git push',
  'git -c core.hooksPath=/dev/null push',
  'git -c CORE.HOOKSPATH= push',
  'git config core.hooksPath /dev/null',
  'git config --unset core.hooksPath',
  'git config core.hooksPath .githooks; git config core.hooksPath x',
  'git -c hook.gate.enabled=false push',
]) {
  test(`guard-bash blocks: ${command}`, () => assert.equal(bash(command), 2));
}
for (const command of [
  'git commit --amend --no-edit',
  'git commit -m "add a gate" && git push',
  'git log --grep commit -n 5',
  'git config core.hooksPath .githooks',
  'npm install --no-verbose',
]) {
  test(`guard-bash allows: ${command}`, () => assert.equal(bash(command), 0));
}

const edit = (file_path) => run('guard-files.mjs', { tool_input: { file_path } }).status;
for (const file of ['/r/Cargo.lock', 'Cargo.lock', 'C:\\r\\Cargo.lock', '/r/cargo.LOCK']) {
  test(`guard-files blocks: ${file}`, () => assert.equal(edit(file), 2));
}
for (const file of ['/r/Cargo.toml', '/r/Cargo.lock.md']) {
  test(`guard-files allows: ${file}`, () => assert.equal(edit(file), 0));
}

for (const hook of ['guard-bash.mjs', 'guard-files.mjs']) {
  for (const input of ['', 'not json', '{}', '{"tool_input":{}}']) {
    test(`${hook} blocks unreadable input: ${input}`, () => assert.equal(run(hook, input).status, 2));
  }
}

test('settings.json names hooks that exist, and guards block when they fail', () => {
  const settings = JSON.parse(readFileSync(join(hooks, '../settings.json'), 'utf8')).hooks;
  const handlers = Object.values(settings).flat().flatMap((group) => group.hooks);
  const scripts = handlers.map((h) => /\.claude\/hooks\/([\w-]+\.mjs)/.exec(h.command)?.[1]).filter(Boolean);
  assert.deepEqual(scripts.sort(), ['format-lint.mjs', 'guard-bash.mjs', 'guard-files.mjs', 'stop-gate.mjs']);
  for (const script of scripts) assert.ok(existsSync(join(hooks, script)));
  for (const { hooks: guards } of settings.PreToolUse) assert.equal(guards[0].onFailure, 'block');
});

// Runs a hook against a scratch repository whose gate.sh is `script`.
function withGate(script, body) {
  const dir = mkdtempSync(join(tmpdir(), 'piecrust-hook-'));
  try {
    spawnSync('git', ['init', '-q', dir]);
    mkdirSync(join(dir, 'scripts'));
    mkdirSync(join(dir, 'sub'));
    writeFileSync(join(dir, 'scripts/gate.sh'), script);
    return body(dir);
  } finally {
    rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
  }
}
const stop = (script, seconds = '60') =>
  withGate(script, (dir) => run('stop-gate.mjs', { cwd: join(dir, 'sub') }, seconds));

test('stop-gate lets the agent stop when the gate passes', () => {
  const { status, stdout } = stop('[ "$1" = check ]');
  assert.deepEqual({ status, stdout }, { status: 0, stdout: '' });
});
test('stop-gate blocks through JSON, so that "No such file" cannot hide a failure', () => {
  const { status, stdout } = stop('echo "No such file or directory" >&2; exit 1');
  assert.equal(status, 0);
  const { decision, reason } = JSON.parse(stdout);
  assert.equal(decision, 'block');
  assert.match(reason, /No such file/);
});
test('stop-gate blocks when the gate is too slow', () => {
  const { decision, reason } = JSON.parse(stop('echo started; sleep 5', '1').stdout);
  assert.equal(decision, 'block');
  assert.match(reason, /did not finish in 1 s\.\nstarted/);
});
test('stop-gate blocks when it cannot run', () => {
  assert.equal(JSON.parse(run('stop-gate.mjs', 'not json', '60').stdout).decision, 'block');
  assert.equal(JSON.parse(run('stop-gate.mjs', { cwd: tmpdir() }, '60').stdout).decision, 'block');
});

test('format-lint formats with the gate of the edited file and reports a failure', () => {
  const lint = (script) =>
    withGate(script, (dir) => run('format-lint.mjs', { tool_input: { file_path: join(dir, 'sub', 'a.rs') } }));
  assert.equal(lint('[ "$1" = format ] && [ -n "$2" ]').status, 0);
  const failed = lint('echo broken >&2; exit 1');
  assert.equal(failed.status, 2);
  assert.match(failed.stderr, /broken/);
});
