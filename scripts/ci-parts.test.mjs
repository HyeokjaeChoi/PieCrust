// The CI job `rust` runs the tests in parts. A part that no entry of its matrix runs is a share of
// the tests that nothing runs, and CI would still be green.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const ci = readFileSync(join(dirname(fileURLToPath(import.meta.url)), '../.github/workflows/ci.yml'), 'utf8')
  .replaceAll('\r\n', '\n');

// Throws unless every OS runs the whole list of tests: in one entry, or in all of its N parts.
function check(workflow) {
  const job = workflow.split('\n  rust:\n')[1].split(/\n  [a-z-]+:\n/)[0];
  const matrix = job.match(/\n        include:\n((?: {10}.*\n)+)/)[1];
  const parts = {};
  for (const entry of matrix.split(/^ {10}- /m).slice(1)) {
    const [, os, part = 'whole'] = entry.match(/^os: (\S+)\n(?: {12}part: (\S+)\n)?$/);
    (parts[os] ??= []).push(part);
  }
  assert.deepEqual(Object.keys(parts).sort(), ['macos-26', 'ubuntu-26.04', 'windows-2025']);
  for (const [os, found] of Object.entries(parts)) {
    const n = found.length;
    const all = found[0] === 'whole' ? ['whole'] : found.map((_, i) => `${i + 1}/${n}`);
    assert.deepEqual(found.sort(), all, `${os} does not run all its tests`);
  }
  assert.match(job, /\n      - run: scripts\/gate\.sh full beside-jobs "\$PART"\n        env:\n          PART: \$\{\{ matrix\.part \}\}\n/);
}

test('accepts the parts of CI as they are', () => check(ci));

const entries = [...ci.matchAll(/^ {10}- os: \S+\n {12}part: \S+\n/gm)].map(([entry]) => entry);
test('finds parts to leave out', () => assert.ok(entries.length >= 2));
for (const entry of entries) {
  test(`rejects CI without ${entry.replace(/\s+/g, ' ').trim()}`, () => {
    assert.throws(() => check(ci.replace(entry, '')), /does not run all its tests/);
  });
}
