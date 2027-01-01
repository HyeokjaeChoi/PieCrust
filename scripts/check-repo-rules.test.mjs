// Breaks one thing at a time in a copy of the repository and expects the matching rule to fail.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { appendFileSync, cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..');
const copy = mkdtempSync(join(tmpdir(), 'piecrust-rules-'));
after(() => rmSync(copy, { recursive: true, force: true, maxRetries: 5 }));
const git = (...args) => spawnSync('git', ['-C', copy, ...args], { encoding: 'utf8' });
git('init', '-q');
git('config', 'core.autocrlf', 'false');
for (const path of ['.cargo', '.githooks', '.github', 'apps', 'clippy.toml', 'crates', 'docs/adr', 'docs/critical-paths.md', 'scripts']) {
  cpSync(join(repo, path), join(copy, path), { recursive: true });
}
const lib = 'crates/policy/src/lib.rs';
git('add', '.');
git('update-index', '--chmod=+x', '.githooks/pre-commit', '.githooks/pre-push', 'scripts/gate.sh');

const rules = (args = [], input = '') => {
  const run = spawnSync('bash', ['scripts/check-repo-rules.sh', ...args], { cwd: copy, input, encoding: 'utf8' });
  return { status: run.status, stderr: run.stderr };
};
const rejects = (name, message, damage, restore) =>
  test(`rejects ${name}`, () => {
    damage();
    const { status, stderr } = rules();
    restore();
    assert.equal(status, 1, stderr);
    assert.match(stderr, message);
  });
const edited = (name, message, file, change) => {
  const path = join(copy, file);
  const before = readFileSync(path, 'utf8');
  const changed = change(before);
  assert.notEqual(changed, before, `${name} changes nothing`);
  rejects(name, message, () => writeFileSync(path, changed), () => writeFileSync(path, before));
};
const code = (name, message, text) => edited(name, message, lib, (s) => `${s}${text}\n`);

test('accepts the repository as it is', () => assert.deepEqual(rules(), { status: 0, stderr: '' }));

const allow = /not allow: crates\/policy\/src\/lib\.rs:\d+/;
code('a crate-level allow with a reason', allow, '#![allow(clippy::panic, reason = "x")]');
code('an allow over several lines', allow, '#[allow(\n    clippy::allow_attributes,\n    clippy::panic,\n)]\nfn f() {}');
code('an allow in cfg_attr', allow, '#![cfg_attr(test, allow(clippy::panic, reason = "x"))]');
code('an expected lint group', /not a group/, '#[expect(clippy::restriction, reason = "x")]\nfn f() {}');
code('all warnings expected', /not a group/, '#![expect(warnings, reason = "x")]');
code('code hidden from clippy', /hide code/, '#[cfg(not(clippy))]\nfn f() {}');
code('a lowered unsafe_code lint', /unsafe_code lint/, '#![expect(unsafe_code, reason = "x")]');
code(
  'the sandbox line in another crate',
  /this file may not lower the unsafe_code lint: crates\/policy/,
  '#[expect(unsafe_code, reason = "calls the OS to confine and end processes")]\nmod m {}',
);
code(
  'the testkit line in another crate',
  /this file may not lower/,
  '#[expect(unsafe_code, reason = "counts allocations")]\nmod m {}',
);
code('an ignored test', /skip tests/, '#[test]\n#[ignore = "slow"]\nfn cp07_x() {}');
code('a mutation skipped in code', /mutation exceptions/, '#[mutants::skip]\nfn f() {}');
edited('a crate without forbid(unsafe_code)', /lacks #!\[forbid/, lib, (s) => s.replace('#![forbid(unsafe_code)]\n', ''));
edited('a dropped root clippy entry', /lacks these root entries:\n.*std::env::var"/, 'crates/policy/clippy.toml', (s) =>
  s.replace(/^.*"std::env::var".*\n/m, ''),
);
edited('a commented-out root clippy entry', /lacks these root entries/, 'crates/policy/clippy.toml', (s) =>
  s.replace('  { path = "std::env::var"', '  # { path = "std::env::var"'),
);
edited('a new mutation exception', /more than \d+ mutation/, '.cargo/mutants.toml', (s) =>
  s.replace('exclude_re = [\n', "exclude_re = [\n  'f', # equivalent\n"),
);
edited('a mutation exception without a reason', /unexpected line/, '.cargo/mutants.toml', (s) =>
  s.replace('exclude_re = [\n', "exclude_re = [\n  'f',\n"),
);
edited('a setting that narrows the mutation run', /unexpected line/, '.cargo/mutants.toml', (s) => `exclude_globs = ["*"]\n${s}`);
edited('a CI job that ci-required ignores', /must need every other job/, '.github/workflows/ci.yml', (s) =>
  s.replace('\njobs:\n', '\njobs:\n  extra:\n    runs-on: ubuntu-slim\n'),
);
const adr = 'docs/adr/0010-memory-only-by-the-user.md';
const noSection = /0010-\S+ has no section/;
edited('an ADR without a section on its tests', noSection, adr, (s) => s.replace('\n## Tests\n', '\n'));
const section = (text) => (s) => s.replace(/\n## Tests\n[^]*/, text);
// Until every ADR is in English, the Korean heading and phrase count too.
for (const [heading, none] of [['Tests', 'No test: '], ['검사', '검사 없음: ']]) {
  edited(`an ADR whose "## ${heading}" section says nothing`, noSection, adr, section(`\n## ${heading}\n\n- later\n`));
  test(`accepts an ADR with "## ${heading}" and "${none}"`, () => {
    const path = join(copy, adr);
    const before = readFileSync(path, 'utf8');
    writeFileSync(path, section(`\n## ${heading}\n\n- ${none}a reason\n`)(before));
    const result = rules();
    writeFileSync(path, before);
    assert.deepEqual(result, { status: 0, stderr: '' });
  });
}
edited('an ADR that names a test that is not there', /0010-\S+ names a test that does not exist: cp17_no_such_test\n/, adr, (s) =>
  s.replace('cp17_forgotten_text_comes_back', 'cp17_no_such_test'),
);
const policyConfig = join(copy, 'crates/policy/clippy.toml');
const saved = readFileSync(policyConfig, 'utf8');
rejects('a missing policy clippy.toml', /clippy\.toml is missing/, () => rmSync(policyConfig), () => writeFileSync(policyConfig, saved));
const hidden = join(copy, 'crates/policy/.clippy.toml');
rejects('a .clippy.toml', /name it clippy\.toml/, () => writeFileSync(hidden, ''), () => rmSync(hidden));
rejects(
  'a hook that is not executable',
  /pre-push is not committed as executable/,
  () => git('update-index', '--chmod=-x', '.githooks/pre-push'),
  () => git('update-index', '--chmod=+x', '.githooks/pre-push'),
);

const criticalPaths = readFileSync(join(copy, 'docs/critical-paths.md'), 'utf8');
const os = { darwin: 'macos', linux: 'linux', win32: 'windows' }[process.platform];
const required = [...criticalPaths.matchAll(/^\| CP-\d\d \| `(\w+)` \| (\w+) \|$/gm)]
  .filter(([, , on]) => on === 'all' || on === os)
  .map(([, name]) => name);
const list = (names) => names.map((n) => `piecrust-policy path::tests::${n}\n`).join('');
test('accepts the required tests', () => {
  assert.ok(required.length > 0);
  assert.deepEqual(rules(['tests'], list([...required, 'issue_12_x', 'budget_y'])), { status: 0, stderr: '' });
});
for (const [name, message, names] of [
  ['a missing required test', new RegExp(`required test is missing: ${required[0]}\n`), required.slice(1)],
  ['a test without a reason in its name', /must start with .*: works/, [...required, 'works']],
  ['an empty test list', /required test is missing/, []],
]) {
  test(`rejects ${name}`, () => {
    const { status, stderr } = rules(['tests'], list(names));
    assert.equal(status, 1);
    assert.match(stderr, message);
  });
}
// The GUI's own tests, by where they are: a name need not say it.
const defined = (...where) => new Set(git('grep', '-hoE', 'fn [a-z0-9_]+', '--', ...where).stdout.split(/\n|fn /));
const [inGui, elsewhere] = [defined('apps/gui'), defined('*.rs', ':!apps/gui')];
const ofGui = required.filter((name) => inGui.has(name) && !elsewhere.has(name));
const others = required.filter((name) => !ofGui.includes(name));
// Windows asks for none of them.
test('asks for the GUI tests unless the GUI is left out', { skip: os === 'windows' }, () => {
  assert.ok(ofGui.some((name) => !name.includes('_gui_')));
  assert.deepEqual(rules(['tests', 'without-gui'], list(others)), { status: 0, stderr: '' });
  const { status, stderr } = rules(['tests'], list(others));
  assert.equal(status, 1);
  assert.deepEqual(stderr.match(/(?<=missing: )\w+/g), ofGui);
});
test('asks for every other test when the GUI is left out', () => {
  const { status, stderr } = rules(['tests', 'without-gui']);
  assert.equal(status, 1);
  assert.deepEqual(stderr.match(/(?<=missing: )\w+/g), others);
});
test('asks for a GUI test that is gone, also when the GUI is left out', () => {
  const path = join(copy, 'docs/critical-paths.md');
  writeFileSync(path, criticalPaths.replace(/^\| CP-/m, '| CP-07 | `cp07_gui_gone` | all |\n| CP-'));
  const { status, stderr } = rules(['tests', 'without-gui'], list(others));
  writeFileSync(path, criticalPaths);
  assert.equal(status, 1);
  assert.match(stderr, /required test is missing: cp07_gui_gone\n/);
});
test('rejects a required test row that it cannot read', () => {
  appendFileSync(join(copy, 'docs/critical-paths.md'), '| CP-07 | `cp07_x` | macOS |\n');
  const { status, stderr } = rules(['tests'], list(required));
  writeFileSync(join(copy, 'docs/critical-paths.md'), criticalPaths);
  assert.equal(status, 1);
  assert.match(stderr, /unreadable row/);
});
