// Blocks hand edits of generated files.
import { readFileSync } from 'node:fs';

const block = (why) => {
  console.error(`Blocked: ${why}`);
  process.exit(2);
};

let file;
try {
  const { tool_input } = JSON.parse(readFileSync(0, 'utf8'));
  file = tool_input.file_path ?? tool_input.notebook_path;
} catch {}
if (typeof file !== 'string') block('cannot read the hook input');

// Windows paths arrive with backslashes.
if (/(^|\/)cargo\.lock$/i.test(file.replaceAll('\\', '/'))) block('Cargo.lock is written by cargo, not by hand.');
