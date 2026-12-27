// Determinism and boundary checks for scripts/notices.mjs.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

import { crateFiles, filesBelow, npm } from './notices.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const cli = join(root, 'scripts/notices.mjs');

test('filesBelow returns paths in sorted order', (t) => {
  const at = mkdtempSync(join(tmpdir(), 'notices-order-'));
  t.after(() => rmSync(at, { recursive: true, force: true }));
  for (const file of ['z.txt', 'a.txt', 'b/d.txt', 'b/c.txt', 'examples/ignored.txt', 'node_modules/ignored.txt']) {
    mkdirSync(dirname(join(at, file)), { recursive: true });
    writeFileSync(join(at, file), '');
  }
  const found = filesBelow(at).map((p) => p.slice(at.length + 1).replaceAll('\\', '/'));
  assert.deepEqual(found, ['a.txt', 'b/c.txt', 'b/d.txt', 'z.txt']);
});

test('crateFiles ignores a LICENSE directory at git repository root', (t) => {
  const at = mkdtempSync(join(tmpdir(), 'notices-crate-'));
  t.after(() => rmSync(at, { recursive: true, force: true }));
  mkdirSync(join(at, '.git'), { recursive: true });
  mkdirSync(join(at, 'LICENSE'), { recursive: true });
  writeFileSync(join(at, 'LICENSE-MIT'), 'mit');
  const crateDir = join(at, 'crates/demo');
  mkdirSync(crateDir, { recursive: true });
  writeFileSync(join(crateDir, 'Cargo.toml'), '');

  const found = crateFiles({ manifest_path: join(crateDir, 'Cargo.toml'), source: 'git+https://example.com/repo' });
  assert.deepEqual(found, [join(at, 'LICENSE-MIT')]);
});

test('npm does not walk up into node_modules above root', (t) => {
  const outer = mkdtempSync(join(tmpdir(), 'notices-outer-'));
  t.after(() => rmSync(outer, { recursive: true, force: true }));
  const leak = join(outer, 'node_modules/leaked-pkg');
  mkdirSync(leak, { recursive: true });
  writeFileSync(join(leak, 'package.json'), JSON.stringify({ name: 'leaked-pkg', version: '1.0.0', license: 'MIT' }));

  const appRoot = join(outer, 'app');
  const piDir = join(appRoot, 'packages/pi-extension/node_modules/@earendil-works/pi-coding-agent');
  mkdirSync(piDir, { recursive: true });
  writeFileSync(
    join(piDir, 'package.json'),
    JSON.stringify({
      name: '@earendil-works/pi-coding-agent',
      version: '0.0.1',
      license: 'MIT',
      optionalDependencies: { 'leaked-pkg': '1.0.0' },
    }),
  );

  const found = npm(appRoot).map((p) => p.pkg);
  assert.deepEqual(found, ['@earendil-works/pi-coding-agent']);
});

test('CLI validates arguments before reading root', () => {
  for (const args of [[], ['--bogus', '/no/such/root'], ['--inventory'], ['a', 'b']]) {
    const run = spawnSync(process.execPath, [cli, ...args], { encoding: 'utf8' });
    assert.notEqual(run.status, 0, `expected failure for ${JSON.stringify(args)}`);
  }
});
