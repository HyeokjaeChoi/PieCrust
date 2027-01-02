// Reads `cargo metadata --no-deps` on stdin and fails on any crate or dependency not listed here.
// Then reads the source of the apps and fails on an import that Feature-Sliced Design forbids.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

// deps: what the crate may use. dev: what only its tests may use.
const CRATES = {
  'piecrust-core': { deps: ['piecrust-policy', 'serde'], dev: ['proptest'] },
  'piecrust-pi': { deps: ['piecrust-core', 'serde', 'serde_json'], dev: ['proptest'] },
  'piecrust-protocol': { deps: ['piecrust-core', 'base64', 'serde', 'serde_json'], dev: ['proptest'] },
  'piecrust-client': { deps: ['piecrust-core', 'piecrust-protocol', 'rustix', 'serde_json', 'time', 'tokio'], dev: [] },
  'piecrust-testkit': {
    deps: [
      'piecrust-client',
      'piecrust-core',
      'piecrust-protocol',
      'serde_json',
      'rustls',
      'rcgen',
      'tokio',
      'pty-process',
      'rustix',
      'vt100',
    ],
    dev: ['piecrust-pi', 'piecrust-policy'],
  },
  'piecrust-policy': { deps: ['toml', 'unicode-normalization'], dev: ['proptest', 'serde_json'] },
  'piecrust-proxy': {
    deps: ['piecrust-policy', 'flate2', 'hyper', 'hyper-util', 'http-body-util', 'tokio', 'tokio-rustls', 'webpki-roots', 'secrecy'],
    dev: ['rcgen', 'proptest'],
  },
  'piecrust-sandbox': { deps: ['piecrust-policy', 'libc', 'rustix'], dev: [] },
  'piecrust-colour': { deps: ['rune-highlights'], dev: [] },
  'piecrust-gui': { deps: ['piecrust-client', 'piecrust-colour', 'piecrust-core', 'ring', 'rune', 'rune-font', 'rune-kit', 'rune-markdown', 'rune-notify', 'serde_json'], dev: ['piecrust-testkit'] },
  'piecrust-acp': { deps: ['piecrust-client', 'piecrust-core', 'serde_json'], dev: ['proptest'] },
  'piecrust-headless': { deps: ['piecrust-client', 'piecrust-core', 'serde_json', 'signal-hook'], dev: [] },
  'piecrust-tui': {
    deps: [
      'piecrust-acp',
      'piecrust-client',
      'piecrust-colour',
      'piecrust-core',
      'piecrust-headless',
      'ratatui',
      'crossterm',
      'serde_json',
      'unicode-segmentation',
      'signal-hook',
    ],
    dev: ['piecrust-testkit', 'proptest', 'vt100'],
  },
  'piecrust-boundary': {
    deps: [
      'piecrust-policy',
      'piecrust-proxy',
      'piecrust-sandbox',
      'piecrust-core',
      'piecrust-protocol',
      'secrecy',
      'serde',
      'serde_json',
      'tokio',
      'security-framework',
      'ring',
      'vt100',
    ],
    dev: ['piecrust-proxy', 'piecrust-testkit', 'proptest'],
  },
  'piecrust-session': {
    deps: ['piecrust-boundary', 'piecrust-core', 'piecrust-pi', 'piecrust-protocol', 'serde_json', 'tokio'],
    dev: ['piecrust-client', 'piecrust-proxy', 'piecrust-sandbox', 'piecrust-testkit', 'secrecy'],
  },
};
const CRATES_IO = 'registry+https://github.com/rust-lang/crates.io-index';
// rune has no release. All of it comes from one revision, and ci.yml checks how old that is.
const RUNE = /^git\+https:\/\/github\.com\/anomalyco\/rune\?rev=[0-9a-f]{40}$/;
const fromRune = new Set();
// A UI only draws. These decide, hold keys, start processes or speak to the harness.
const UIS = ['piecrust-acp', 'piecrust-gui', 'piecrust-headless', 'piecrust-tui'];
const TRUSTED = ['piecrust-boundary', 'piecrust-pi', 'piecrust-proxy', 'piecrust-sandbox', 'piecrust-session'];

const errors = [];
const { packages } = JSON.parse(readFileSync(0, 'utf8'));
const members = new Set(packages.map((p) => p.name));
for (const name of Object.keys(CRATES)) {
  if (!members.has(name)) errors.push(`${name}: listed here but not in the workspace`);
}
for (const { name, dependencies, features } of packages) {
  const allowed = CRATES[name];
  if (!allowed) {
    errors.push(`${name}: not listed in scripts/arch-check.mjs`);
    continue;
  }
  // A feature can turn on what a dependency line may not.
  for (const [feature, enables] of Object.entries(features ?? {})) {
    if (enables.some((e) => /(^|\/)fake-outside$/.test(e))) errors.push(`${name}: feature ${feature} turns on fake-outside, which is for tests`);
  }
  for (const d of dependencies) {
    const listed = d.kind === 'dev' ? [...allowed.deps, ...allowed.dev] : allowed.deps;
    if (!listed.includes(d.name)) errors.push(`${name} -> ${d.name} (${d.kind ?? 'normal'}): not allowed`);
    if (/^rune(-|$)/.test(d.name)) {
      if (!RUNE.test(d.source)) errors.push(`${name} -> ${d.name}: not from a full revision of rune`);
      fromRune.add(d.source);
    } else if (!members.has(d.name) && d.source !== CRATES_IO) errors.push(`${name} -> ${d.name}: not from crates.io`);
    // The feature lets a caller replace the network and the trusted roots of the proxy.
    if (d.kind !== 'dev' && d.features?.includes('fake-outside')) errors.push(`${name} -> ${d.name}: fake-outside is for tests`);
  }
}
if (fromRune.size > 1) errors.push(`more than one revision of rune: ${[...fromRune].join(', ')}`);

// What a UI links through another crate counts too.
const linked = (name, seen = new Set()) => {
  const crate = packages.find((p) => p.name === name);
  for (const d of crate?.dependencies ?? []) {
    if (d.kind === 'dev' || seen.has(d.name)) continue;
    linked(d.name, seen.add(d.name));
  }
  return seen;
};
for (const ui of UIS) {
  const all = linked(ui);
  for (const name of TRUSTED) if (all.has(name)) errors.push(`${ui} links ${name}`);
}

// A module may use the layers below its own. A slice is one page or one feature: it does not use
// another slice of its layer, and what is outside of it sees only what its mod.rs re-exports.
// ponytail: reads text, not Rust. It does not see a path that a macro builds, a #[path] module,
// or a slice reached through an alias of its layer (`use crate::pages as p`), so it forbids that.
const LAYERS = ['tests', 'app', 'pages', 'features', 'shared'];
const SLICED = ['pages', 'features'];
const root = process.argv[2] ?? '.';
const inSlice = (path) => SLICED.includes(path[0]) && path.length > 1;

// `a::{b, c::{d}}` as a::b and a::c::d. An alias stays on the last name.
function expand(tree) {
  const open = tree.indexOf('{');
  if (open < 0) return [tree];
  const parts = [''];
  let depth = 0;
  for (const c of tree.slice(open + 1, tree.lastIndexOf('}'))) {
    if (c === ',' && depth === 0) parts.push('');
    else parts[parts.length - 1] += c;
    depth += c === '{' ? 1 : c === '}' ? -1 : 0;
  }
  return parts.filter((p) => p.trim()).flatMap((p) => expand(tree.slice(0, open) + p.trim()));
}

// From the names as written to the names from the crate root.
function resolve(path, module) {
  const names = path.split('::').map((n) => n.trim());
  let at = names[0] === 'crate' ? [] : [...module];
  while (['crate', 'self', 'super'].includes(names[0])) if (names.shift() === 'super') at = at.slice(0, -1);
  return [...at, ...names];
}

function checkFile(file, module) {
  const source = readFileSync(file, 'utf8').replace(/\/\/.*$/gm, '').replace(/"(?:\\.|[^"\\])*"/gs, '""');
  const report = (text) => errors.push(`${file}: ${text}`);
  const layer = LAYERS.indexOf(module[0]);
  // lib.rs and main.rs only name the layers.
  if (module.length === 0) return;
  if (layer < 0) return report(`${module[0]} is not a layer`);
  if (inSlice(module) && module.length === 2) {
    for (const [, name] of source.matchAll(/\bpub(?:\([^)]*\))?\s+mod\s+(\w+)/g)) report(`opens its segment ${name}`);
  }
  // One module wraps the window toolkit, so that it can be replaced.
  if (module.slice(0, 2).join('/') !== 'shared/kit' && /\brune(?:_\w+)?\b/.test(source)) report('names rune outside of shared/kit');
  const rest = [];
  const uses = [];
  let last = 0;
  for (const m of source.matchAll(/\buse\s+([^;]+);/g)) {
    uses.push(...expand(m[1].replace(/\s+/g, ' ')));
    rest.push(source.slice(last, m.index));
    last = m.index + m[0].length;
  }
  rest.push(source.slice(last));
  const paths = [...uses, ...rest.join(' ').match(/\b(?:crate|super|self)(?:\s*::\s*\w+)+/g) ?? []];
  for (const written of paths) {
    if (!/^(crate|super|self)\b/.test(written)) continue;
    const [, plain, alias] = /^(.*?)(?:\s+as\s+(\w+))?$/.exec(written);
    const path = resolve(plain, module);
    const to = LAYERS.indexOf(path[0]);
    if (to < 0) continue;
    const sameSlice = path[0] === module[0] && path[1] === module[1];
    if (to < layer) report(`${module[0]} uses ${path.join('::')} of a layer above it`);
    else if (SLICED.includes(path[0]) && !sameSlice) {
      if (to === layer) report(`uses ${path.join('::')} of another slice`);
      else if (path.length > 3) report(`uses ${path.join('::')} from inside a slice`);
      else if (path.length < 3 && (alias || path.at(-1) === '*')) report(`hides which slice of ${path[0]} it uses`);
    }
  }
}

let checked = 0;
for (const app of readdirSync(join(root, 'apps'))) {
  const src = join(root, 'apps', app, 'src');
  for (const name of readdirSync(src, { recursive: true, encoding: 'utf8' })) {
    if (!name.endsWith('.rs')) continue;
    checked += 1;
    checkFile(join(src, name), name.replace(/\\/g, '/').replace(/(?:^|\/)(?:mod|lib|main)\.rs$|\.rs$/, '').split('/').filter(Boolean));
  }
}
if (checked === 0) errors.push('found no source of an app');

for (const e of errors) console.error(`arch-check: ${e}`);
process.exit(errors.length ? 1 : 0);
