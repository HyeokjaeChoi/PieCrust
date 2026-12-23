import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('arch-check.mjs', import.meta.url));
const source = 'registry+https://github.com/rust-lang/crates.io-index';
const proptest = { name: 'proptest', kind: 'dev', source };
const repo = fileURLToPath(new URL('..', import.meta.url));
const check = (input, root = repo) =>
  spawnSync(process.execPath, [script, root], {
    input: typeof input === 'string' ? input : JSON.stringify({ packages: input }),
    encoding: 'utf8',
  });
// The other listed crates must be in the workspace too. Here they depend on nothing.
const others = [...readFileSync(script, 'utf8').matchAll(/^  '(piecrust-[a-z]+)': \{/gm)]
  .map(([, name]) => ({ name, dependencies: [] }))
  .filter(({ name }) => name !== 'piecrust-policy');
const policy = (...dependencies) => [{ name: 'piecrust-policy', dependencies }, ...others];
const withDeps = (crate, ...dependencies) =>
  policy().map((p) => (p.name === crate ? { name: crate, dependencies } : p));
const rune = (name, at = `rev=${'a'.repeat(40)}`) =>
  ({ name, kind: null, source: `git+https://github.com/anomalyco/rune?${at}` });
const withFeatures = (features) => [{ ...policy()[0], features }, ...others];
const fake = { name: 'piecrust-proxy', kind: null, source: null, features: ['fake-outside'] };

test('accepts the listed dependencies', () => {
  const { status, stderr } = check(policy(proptest));
  assert.deepEqual({ status, stderr }, { status: 0, stderr: '' });
});

test('accepts one revision of rune', () => {
  const { status, stderr } = check(withDeps('piecrust-gui', rune('rune'), rune('rune-kit')));
  assert.deepEqual({ status, stderr }, { status: 0, stderr: '' });
});

test('accepts a crate that only declares the fake outside', () => {
  assert.equal(check(withFeatures({ 'fake-outside': [], other: ['policy/std'] })).status, 0);
});

for (const [name, input, message] of [
  ['a dependency that is not listed', policy({ name: 'rand', kind: null, source }), /rand \(normal\): not allowed/],
  ['a test dependency in normal code', policy({ ...proptest, kind: null }), /proptest \(normal\): not allowed/],
  ['a test dependency in a build script', policy({ ...proptest, kind: 'build' }), /proptest \(build\): not allowed/],
  ['a git source', policy({ ...proptest, source: 'git+https://example.com/x' }), /not from crates\.io/],
  ['a path outside the workspace', policy({ ...proptest, source: null }), /not from crates\.io/],
  ['a fake outside in normal code', policy(fake), /piecrust-proxy: fake-outside is for tests/],
  ['a branch of rune', withDeps('piecrust-gui', rune('rune', 'branch=dev')), /rune: not from a full revision/],
  ['two revisions of rune', withDeps('piecrust-gui', rune('rune'), rune('rune-kit', `rev=${'b'.repeat(40)}`)), /more than one revision/],
  ['a UI that links a trusted crate', withDeps('piecrust-gui', { name: 'piecrust-pi', kind: null, source: null }), /piecrust-gui links piecrust-pi/],
  [
    'a UI that links a trusted crate through another',
    withDeps('piecrust-core', { name: 'piecrust-pi', kind: null, source: null }).map((p) =>
      p.name === 'piecrust-tui' ? { ...p, dependencies: [{ name: 'piecrust-core', kind: null, source: null }] } : p),
    /piecrust-tui links piecrust-pi/,
  ],
  // `cargo metadata` gives every package's own features as a map from name to what it turns on.
  ['a fake outside by default', withFeatures({ 'fake-outside': [], default: ['fake-outside'] }), /piecrust-policy: feature default turns on fake-outside/],
  ['a fake outside through a feature', withFeatures({ demo: ['piecrust-proxy/fake-outside'] }), /piecrust-policy: feature demo turns on fake-outside/],
  ['a fake outside through a weak feature', withFeatures({ demo: ['piecrust-proxy?/fake-outside'] }), /piecrust-policy: feature demo turns on fake-outside/],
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

// One app with these files, and whatever else the check needs.
const checkApp = (files) => {
  const root = mkdtempSync(join(tmpdir(), 'piecrust-arch-'));
  for (const [name, text] of Object.entries(files)) {
    const file = join(root, 'apps/tui/src', name);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, text);
  }
  mkdirSync(join(root, 'apps/tui/src'), { recursive: true });
  const { status, stderr } = check(policy(), root);
  rmSync(root, { recursive: true, force: true });
  return { status, stderr };
};

test('accepts imports that go down', () => {
  const files = {
    'lib.rs': 'mod app;\npub use app::run;',
    'app/mod.rs': 'use crate::pages::chat::Chat;\nuse crate::{pages::{diff::Diff}, shared::{link::{Link, Update}, text}};',
    'pages/mod.rs': 'pub(crate) mod chat;',
    'pages/chat/mod.rs': 'mod model;\npub(crate) use model::Chat;\n// use crate::app::App;',
    'pages/chat/ui.rs': 'use super::model::Chat;\nuse crate::pages::chat::model::Row;\nfn f() { crate::shared::text::width("crate::app::x"); }',
    'shared/text.rs': 'use super::theme;',
    'shared/kit/mod.rs': 'pub(crate) use rune::El;\npub(crate) use rune_kit::Kit;',
  };
  assert.deepEqual(checkApp(files), { status: 0, stderr: '' });
});

for (const [name, file, text, message] of [
  ['a page that uses the app', 'pages/chat/ui.rs', 'use crate::app::App;', /pages uses app::App of a layer above/],
  ['shared code that uses a page', 'shared/text.rs', 'fn f() { crate::pages::chat::Chat::new() }', /of a layer above/],
  ['a page that uses another', 'pages/chat/ui.rs', 'use crate::{shared::text, pages::diff::Diff};', /pages::diff::Diff of another slice/],
  ['a page that reaches another by super', 'pages/chat/ui.rs', 'use super::super::diff::Diff;', /pages::diff::Diff of another slice/],
  ['a feature that uses a page', 'features/approval/mod.rs', 'use crate::pages::chat::Chat;', /of a layer above/],
  ['an app that reaches into a page', 'app/mod.rs', 'use crate::pages::chat::{Chat, model::Row};', /chat::model::Row from inside a slice/],
  ['an alias of a layer', 'app/mod.rs', 'use crate::pages as p;', /hides which slice/],
  ['a page that opens its segment', 'pages/chat/mod.rs', 'pub(crate) mod model;', /opens its segment model/],
  ['a page that names the window toolkit', 'pages/chat/ui.rs', 'fn f() -> rune_kit::Kit {}', /names rune outside of shared\/kit/],
  ['a module that is no layer', 'utils/mod.rs', '', /utils is not a layer/],
]) {
  test(`rejects ${name}`, () => {
    const { status, stderr } = checkApp({ [file]: text });
    assert.equal(status, 1);
    assert.match(stderr, message);
  });
}

test('rejects an app without source', () => {
  const { status, stderr } = checkApp({});
  assert.equal(status, 1);
  assert.match(stderr, /found no source/);
});
