// What the packages of pi bring along and a session never reads: examples, one of them a game
// that is built from code under the GPL, and pictures. None of it goes into the app.
// Text stays: pi's prompt names its own README.md and docs/ to the model.
// Usage: prune-pi.mjs <node_modules>
import { lstatSync, readdirSync, rmSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const unneededFolder = (name) => name === 'examples';
export const unneededFile = (name) => /\.(png|jpe?g|gif|svg|webp|bmp|ico)$/i.test(name);

export function prune(folder) {
  // A link is neither a folder nor a file here: what it leads to is pruned where it lies.
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const path = join(folder, entry.name);
    // A package may be called examples. Its folder is beside the other packages.
    const inStore = /[\\/]node_modules([\\/]@[^\\/]+)?$/.test(folder);
    if (entry.isDirectory()) {
      if (unneededFolder(entry.name) && !inStore) rmSync(path, { recursive: true });
      else prune(path);
    } else if (entry.isFile() && unneededFile(entry.name)) rmSync(path);
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (process.argv.length !== 3) {
    console.error('usage: prune-pi.mjs <node_modules>');
    process.exit(2);
  }
  const target = resolve(process.argv[2]);
  let info;
  try {
    info = lstatSync(target);
  } catch (error) {
    console.error(`prune-pi: cannot inspect ${target}: ${error.message}`);
    process.exit(1);
  }
  if (!info.isDirectory() || basename(target) !== 'node_modules') {
    console.error(`prune-pi: target must be an existing node_modules directory: ${target}`);
    process.exit(1);
  }
  prune(target);
}
