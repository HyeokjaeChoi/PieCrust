import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('arch-check.mjs', import.meta.url));
const source = 'registry+https://github.com/rust-lang/crates.io-index';
const proptest = { name: 'proptest', kind: 'dev', source };
const check = (input) =>
  spawnSync(process.execPath, [script], {
    input: typeof input === 'string' ? input : JSON.stringify({ packages: input }),
    encoding: 'utf8',
  });
// The other listed crates must be in the workspace too. Here they depend on nothing.
const others = [...readFileSync(script, 'utf8').matchAll(/^  '(piecrust-[a-z]+)': \{/gm)]
  .map(([, name]) => ({ name, dependencies: [] }))
  .filter(({ name }) => name !== 'piecrust-policy');
const policy = (...dependencies) => [{ name: 'piecrust-policy', dependencies }, ...others];
const fake = { name: 'piecrust-proxy', kind: null, source: null, features: ['fake-outside'] };

test('accepts the listed dependencies', () => {
  const { status, stderr } = check(policy(proptest));
  assert.deepEqual({ status, stderr }, { status: 0, stderr: '' });
});

for (const [name, input, message] of [
  ['a dependency that is not listed', policy({ name: 'rand', kind: null, source }), /rand \(normal\): not allowed/],
  ['a test dependency in normal code', policy({ ...proptest, kind: null }), /proptest \(normal\): not allowed/],
  ['a test dependency in a build script', policy({ ...proptest, kind: 'build' }), /proptest \(build\): not allowed/],
  ['a git source', policy({ ...proptest, source: 'git+https://example.com/x' }), /not from crates\.io/],
  ['a path outside the workspace', policy({ ...proptest, source: null }), /not from crates\.io/],
  ['a fake outside in normal code', policy(fake), /piecrust-proxy: fake-outside is for tests/],
  ['a crate that is not listed', [...policy(), { name: 'new', dependencies: [] }], /new: not listed/],
  ['an empty workspace', [], /not in the workspace/],
  ['unreadable input', '', /SyntaxError/],
]) {
  test(`rejects ${name}`, () => {
    const { status, stderr } = check(input);
    assert.equal(status, 1);
    assert.match(stderr, message);
  });
}
