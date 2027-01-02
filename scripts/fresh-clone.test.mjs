// The workflow "Fresh clone" runs what README.md says. This holds that nothing that the README
// tells a user to run or to install is left out of it.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (file) => readFileSync(join(root, file), 'utf8').replaceAll('\r\n', '\n');
const readme = read('README.md');
const workflow = read('.github/workflows/fresh-clone.yml');

// The lines of the first shell block below a heading, without comments.
const block = (heading) =>
  readme.split(`\n${heading}\n`)[1].match(/```sh\n([\s\S]*?)```/)[1].replaceAll('\\\n', ' ').split('\n').map((line) => line.replace(/\s+#.*$/, '').trim()).filter(Boolean);

function check(workflow) {
  const jobs = Object.fromEntries(['linux', 'macos', 'wsl'].map((name) => [name, workflow.split(`\n  ${name}:\n`)[1].split(/\n  (?:# .*\n  )?[a-z]+:\n/)[0].replaceAll('\\\n', ' ')]));
  // Not the lines that go to the project of the user and start a UI there.
  const commands = block('## Run').filter((line) => !line.startsWith('cd ') && !line.startsWith('<'));
  assert.ok(commands.length >= 3, commands.join());
  const packages = block('### Linux').filter((line) => line.startsWith('sudo apt install ')).flatMap((line) => line.split(/\s+/).slice(3));
  assert.ok(packages.includes('bubblewrap'));
  for (const [name, job] of Object.entries(jobs)) {
    for (const command of commands) {
      // In WSL, root enables corepack and the user runs the rest.
      for (const part of command.split('; ')) assert.ok(job.includes(part), `${name} does not run: ${part}`);
    }
    if (name === 'macos') continue;
    const installed = new Set(job.split(/\s+/));
    for (const wanted of packages) assert.ok(installed.has(wanted), `${name} does not install ${wanted}`);
  }
  for (const command of block('## Use as an app (macOS)')) if (command.startsWith('scripts/')) assert.ok(jobs.macos.includes(command), `macos does not run: ${command}`);
  assert.doesNotMatch(workflow, /rust-cache|actions\/cache|secrets\./);
}

test('the fresh clone runs what the README says', () => check(workflow));

test('notices what is left out', () => {
  for (const gone of ['cargo build --workspace --release', 'mesa-vulkan-drivers', 'scripts/bundle-macos.sh']) {
    assert.throws(() => check(workflow.replace(gone, '')), gone);
  }
});
