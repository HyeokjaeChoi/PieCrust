// What the app leaves out of pi, and that pi starts without it.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { prune } from './prune-pi.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const pi = join(root, 'packages/pi-extension/node_modules/@earendil-works/pi-coding-agent');
const left = (folder) => readdirSync(folder, { recursive: true }).map((path) => path.replaceAll('\\', '/')).sort();

test('leaves out examples and pictures and keeps the rest', (t) => {
  const at = mkdtempSync(join(tmpdir(), 'prune-'));
  t.after(() => rmSync(at, { recursive: true }));
  const files = ['node_modules/a/examples/game/build/doom.wasm', 'node_modules/a/docs/images/a.PNG', 'node_modules/a/docs/a.md', 'node_modules/a/dist/a.wasm', 'node_modules/examples/index.js', 'node_modules/@b/examples/index.js'];
  for (const file of files) {
    mkdirSync(dirname(join(at, file)), { recursive: true });
    writeFileSync(join(at, file), '');
  }
  prune(join(at, 'node_modules'));
  assert.deepEqual(
    left(join(at, 'node_modules')).filter((path) => /\.\w+$/.test(path)),
    ['@b/examples/index.js', 'a/dist/a.wasm', 'a/docs/a.md', 'examples/index.js'],
  );
});

// CI installs pi before it runs this, except on Windows, which builds no app.
const missing = !existsSync(pi) && (!process.env.CI || process.platform === 'win32');

test('pi starts without what is left out', { skip: missing && 'pi is not installed' }, (t) => {
  const at = mkdtempSync(join(tmpdir(), 'pruned-'));
  t.after(() => rmSync(at, { recursive: true, force: true }));
  // A copy of pi itself, beside links to what it needs.
  const real = realpathSync(pi);
  const beside = join(real, '../..');
  const modules = join(at, 'node_modules/.pnpm/pi/node_modules');
  const copy = join(modules, relative(beside, real));
  cpSync(real, copy, { recursive: true, verbatimSymlinks: true, filter: (from) => !/[\\/]node_modules$/.test(from) });
  for (const name of readdirSync(beside)) {
    const scoped = name.startsWith('@') ? readdirSync(join(beside, name)).map((n) => `${name}/${n}`) : [name];
    for (const entry of scoped.filter((e) => e !== '.bin' && !existsSync(join(modules, e)))) {
      mkdirSync(dirname(join(modules, entry)), { recursive: true });
      symlinkSync(realpathSync(join(beside, entry)), join(modules, entry), 'junction');
    }
  }
  assert.ok(existsSync(join(copy, 'examples/extensions/doom-overlay/doom/build/doom.wasm')), 'the game has moved: look at what pi brings');
  prune(join(at, 'node_modules'));
  assert.deepEqual(left(copy).filter((path) => /(^|\/)examples(\/|$)|doom\.wasm$|\.(png|jpe?g|gif|svg)$/i.test(path)), []);
  // pi's prompt names these to the model.
  assert.ok(existsSync(join(copy, 'README.md')) && existsSync(join(copy, 'docs/codemode.md')));

  const agent = join(at, 'agent');
  const run = spawnSync(process.execPath, [join(copy, 'dist/bundle/cli.js'), '--mode', 'rpc', '--offline', '--no-approve', '--no-extensions', '--no-context-files', '--no-session', '--agent-dir', agent], {
    input: '{"id":"1","type":"get_state"}\n',
    env: { PATH: process.env.PATH, HOME: at, SystemRoot: process.env.SystemRoot },
    cwd: at,
    encoding: 'utf8',
    timeout: 60_000,
  });
  const answers = run.stdout.split('\n').filter(Boolean).map((line) => JSON.parse(line));
  assert.ok(answers.some((a) => a.type === 'response' && a.command === 'get_state' && a.success), `${run.status} ${run.stdout} ${run.stderr}`);
});

test('the bundle prunes pi before it lists what is in it', () => {
  const script = readFileSync(join(root, 'scripts/bundle-macos.sh'), 'utf8');
  const pruned = script.indexOf('node scripts/prune-pi.mjs "$resources/pi/node_modules"');
  assert.ok(pruned > 0 && pruned < script.indexOf('node scripts/notices.mjs "$resources/pi"'));
  assert.match(script, /-path '\*\/examples\/\*' -o -name doom\.wasm/);
});

test('refuses missing, extra, non-directory, or non-node_modules CLI targets', (t) => {
  const at = mkdtempSync(join(tmpdir(), 'prune-cli-'));
  t.after(() => rmSync(at, { recursive: true, force: true }));
  const cli = join(root, 'scripts/prune-pi.mjs');
  const other = join(at, 'not_modules');
  const file = join(at, 'node_modules_file');
  mkdirSync(other);
  writeFileSync(file, '');
  const linked = join(at, 'node_modules');
  symlinkSync(other, linked);

  for (const args of [[], [other, other], [join(at, 'missing/node_modules')], [other], [file], [linked]]) {
    const run = spawnSync(process.execPath, [cli, ...args], { encoding: 'utf8' });
    assert.notEqual(run.status, 0, `expected failure for ${JSON.stringify(args)}`);
  }
});
