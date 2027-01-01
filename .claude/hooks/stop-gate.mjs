// Runs `gate.sh check` when the agent stops and sends it back to work if that fails.
// Usage: stop-gate.mjs <seconds>, a little less than the hook's own timeout.
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

// Not exit 2: Claude Code ignores that when stderr contains "No such file", as many compile errors do.
let blocked = false;
const block = (reason) => {
  if (blocked) return;
  blocked = true;
  process.stdout.write(JSON.stringify({ decision: 'block', reason }), () => process.exit(0));
};
process.on('uncaughtException', (e) => block(`stop-gate failed: ${e.stack}`));

const { cwd } = JSON.parse(readFileSync(0, 'utf8'));
// CLAUDE_PROJECT_DIR stays at the main checkout when the agent works in a worktree, so cwd goes first.
const root = [cwd, process.env.CLAUDE_PROJECT_DIR]
  .filter(Boolean)
  .map((dir) => spawnSync('git', ['-C', dir, 'rev-parse', '--show-toplevel'], { encoding: 'utf8' }).stdout?.trim())
  .find((dir) => dir && existsSync(join(dir, 'scripts/gate.sh')));
if (!root) throw new Error('scripts/gate.sh not found');

const posix = process.platform !== 'win32';
const gate = spawn('bash', ['scripts/gate.sh', 'check'], { cwd: root, detached: posix });
let output = '';
for (const stream of [gate.stdout, gate.stderr]) stream.on('data', (d) => (output = (output + d).slice(-8000)));

// A hook that times out passes without a word, so stop first and say so.
const seconds = Number(process.argv[2]);
setTimeout(() => {
  if (posix) process.kill(-gate.pid, 'SIGKILL');
  else if (gate.pid) spawnSync('taskkill', ['/pid', String(gate.pid), '/T', '/F'], { stdio: 'ignore' });
  block(`gate.sh check did not finish in ${seconds} s.\n${output}`);
}, seconds * 1000);
gate.on('close', (code) => {
  if (code === 0) process.exit(0);
  block(`gate.sh check failed. Fix this before you stop.\n${output}`);
});
