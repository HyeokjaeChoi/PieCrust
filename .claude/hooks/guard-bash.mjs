// Blocks shell commands that switch the git hooks off. It stops mistakes, not a determined agent.
import { readFileSync } from 'node:fs';

const block = (why) => {
  console.error(`Blocked: ${why}`);
  process.exit(2);
};

let command;
try {
  command = JSON.parse(readFileSync(0, 'utf8')).tool_input.command;
} catch {}
if (typeof command !== 'string') block('cannot read the hook input');

const git = /\bgit\b/.test(command);
// git accepts any unambiguous abbreviation of --no-verify; `git commit -n` is the short form.
if (git && /--no-v[a-z-]*/.test(command)) block('--no-verify skips the gates. Fix what they report.');
if (/\bgit(?:\s+-\S+(?:\s+[^-\s]\S*)?)*\s+commit\b[^|;&\n]*\s-[a-zA-Z]*n/.test(command)) block('`git commit -n` skips the gates.');
if (/GIT_CONFIG_/.test(command)) block('GIT_CONFIG_* can switch the git hooks off.');
if (/hook\.[^\s]*\.enabled/i.test(command)) block('this switches a git hook off.');
const rest = command.replaceAll('git config core.hooksPath .githooks', '');
if (git && /core\.hooksPath/i.test(rest)) block('core.hooksPath may only be .githooks.');
