// Formats the file that was just edited, with the gate of the tree the file is in.
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

const file = JSON.parse(readFileSync(0, 'utf8')).tool_input.file_path;
const root = spawnSync('git', ['-C', dirname(file), 'rev-parse', '--show-toplevel'], { encoding: 'utf8' }).stdout?.trim();
if (root && existsSync(join(root, 'scripts/gate.sh'))) {
  const run = spawnSync('bash', ['scripts/gate.sh', 'format', file], { cwd: root, encoding: 'utf8' });
  if (run.status !== 0) {
    console.error(run.stderr || String(run.error));
    process.exit(2);
  }
}
