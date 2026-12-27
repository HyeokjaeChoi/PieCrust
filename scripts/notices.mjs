// Third-party notices of the app: the Rust crates that are linked into its programs, the npm
// packages that are copied into it, and the fonts and pictures that are in it.
//
//   cargo metadata ... | notices.mjs <root>              the notices, with the licence texts
//   cargo metadata ... | notices.mjs --inventory <root>  one line for each part, for the gate
//
// <root> holds packages/pi-extension and its node_modules: the checkout, or Resources/pi of the
// app. Nothing here writes a licence text: what a package lacks is named, and the owner decides.
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, realpathSync } from 'node:fs';
import { basename, dirname, isAbsolute, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import { unneededFolder } from './prune-pi.mjs';

// What the three programs of the app are built from.
const PROGRAMS = ['piecrust-gui', 'piecrust-session', 'piecrust-sandbox'];
const PI = '@earendil-works/pi-coding-agent';
const LICENCE = /^(licen[cs]e|copying|notice|unlicense|third[-_]party)([-._]|$)/i;
const SOURCE = /\.(rs|[cm]?[jt]s|py|c|h)$/;
const COMPILED = /\.(wasm|node|so|dylib|dll|exe)$/i;
const NO_TEXT = 'no text in the package';
const checkout = join(dirname(fileURLToPath(import.meta.url)), '..');

// What is in the app and is no package. A new file here needs a licence named for it.
const OURS = [
  [/^apps\/gui\/fonts\/Pretendard-.*\.otf$/, 'OFL-1.1'],
  [/^apps\/gui\/fonts\/MonoplexKR-.*\.ttf$/, 'OFL-1.1'],
  [/^apps\/gui\/fonts\/(LICENSE-.*|SOURCES)\.txt$/, 'text that goes with the fonts'],
  [/^apps\/gui\/LICENSE-Lucide\.txt$/, 'ISC, the lines of the icons'],
  [/^apps\/gui\/assets\/icon\.svg$/, 'MIT OR Apache-2.0, our own'],
];

const order = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const hash = (bytes) => createHash('sha256').update(bytes).digest('hex').slice(0, 12);
const textOf = (file) => readFileSync(file, 'utf8').replaceAll('\r\n', '\n').trim();

// Every file below a folder, without what a package brings for others and without other packages.
export function filesBelow(folder) {
  return readdirSync(folder, { withFileTypes: true })
    .sort((a, b) => order(a.name, b.name))
    .flatMap((entry) => {
      const path = join(folder, entry.name);
      if (entry.isDirectory()) return entry.name === 'node_modules' || unneededFolder(entry.name) ? [] : filesBelow(path);
      return entry.isFile() ? [path] : [];
    });
}

const isLicence = (file) => LICENCE.test(basename(file)) && !SOURCE.test(file);

// A crate of a git repository has its licence, and what it took from others, at the root of the
// repository. A crate may also hold code of others in a folder of its own.
export function crateFiles(p) {
  const folder = dirname(p.manifest_path);
  const files = filesBelow(folder).filter(isLicence);
  if (p.source.startsWith('git+')) {
    let root = folder;
    while (!existsSync(join(root, '.git')) && dirname(root) !== root) root = dirname(root);
    if (root !== folder && existsSync(join(root, '.git'))) {
      files.push(
        ...readdirSync(root, { withFileTypes: true })
          .sort((a, b) => order(a.name, b.name))
          .filter((entry) => entry.isFile() && isLicence(join(root, entry.name)))
          .map((entry) => join(root, entry.name)),
      );
    }
  }
  return files.sort(order);
}

function crates() {
  const { packages, resolve } = JSON.parse(readFileSync(0, 'utf8'));
  const byId = new Map(packages.map((p) => [p.id, p]));
  const nodes = new Map(resolve.nodes.map((n) => [n.id, n]));
  const linked = new Set();
  const visit = (id) => {
    if (linked.has(id)) return;
    linked.add(id);
    // Not what only builds or tests them.
    for (const dep of nodes.get(id).deps) if (dep.dep_kinds.some((k) => k.kind === null)) visit(dep.pkg);
  };
  for (const p of packages) if (PROGRAMS.includes(p.name)) visit(p.id);
  const found = [...linked].map((id) => byId.get(id)).filter((p) => p.source);
  if (!found.length) throw new Error('notices: found no crate');
  return found
    .sort((a, b) => order(`${a.name} ${a.version}`, `${b.name} ${b.version}`))
    .map((p) => ({ name: `${p.name} ${p.version}`, licence: p.license ?? 'see its text', texts: crateFiles(p).map(textOf) }));
}

// pi and everything that it needs, as node would find it inside `root`.
export function npm(root) {
  const boundary = realpathSync(root);
  const insideRoot = (dir) => {
    const rel = relative(boundary, dir);
    return rel === '' || (!rel.startsWith('..') && !isAbsolute(rel));
  };
  const found = new Map();
  const visit = (folder) => {
    const manifest = JSON.parse(readFileSync(join(folder, 'package.json'), 'utf8'));
    const id = `${manifest.name} ${manifest.version}`;
    if (found.has(id)) return;
    const files = filesBelow(folder);
    found.set(id, { name: id, pkg: manifest.name, folder, licence: manifest.license ?? 'no licence named', files });
    // A peer may be named in the meta data alone, and pnpm installs it all the same.
    const needs = { ...manifest.dependencies, ...manifest.optionalDependencies, ...manifest.peerDependencies, ...manifest.peerDependenciesMeta };
    for (const dep of Object.keys(needs).sort(order)) {
      for (let up = folder; insideRoot(up); up = dirname(up)) {
        const at = join(up, 'node_modules', dep);
        if (existsSync(join(at, 'package.json'))) {
          visit(realpathSync(at));
          break;
        }
        if (up === dirname(up)) break;
      }
    }
  };
  visit(realpathSync(join(boundary, 'packages/pi-extension/node_modules', PI)));
  return [...found.values()].sort((a, b) => order(a.name, b.name));
}

// Code that pi's bundle holds of packages that are not installed, so their licences do not travel.
function inlined(packages) {
  const installed = new Set(packages.map((p) => p.pkg));
  const found = new Map();
  const bundle = join(packages.find((p) => p.pkg === PI).folder, 'dist/bundle');
  const path = /node_modules\/(?:\.pnpm\/[\w@+.-]+\/node_modules\/)?((?:@[\w.-]+\/)?[\w-][\w.-]*)/g;
  for (const file of filesBelow(bundle).filter((f) => f.endsWith('.js'))) {
    const code = readFileSync(file, 'utf8');
    for (const [, name] of code.matchAll(path)) {
      if (installed.has(name) || name === 'package.json') continue;
      const version = code.match(new RegExp(`node_modules/\\.pnpm/${name.replace('/', '\\+').replaceAll('.', '\\.')}@(\\d[\\w.-]*)`));
      found.set(name, version?.[1] ?? found.get(name) ?? '');
    }
  }
  return [...found].sort(([a], [b]) => order(a, b)).map(([name, version]) => `${name} ${version}`.trim());
}

// What has no text to give. The bundle script prints this part of the notices at its end.
function open(packages, rust) {
  const none = [...rust, ...packages.map((p) => ({ ...p, texts: p.files.filter(isLicence) }))].filter((p) => !p.texts.length);
  const compiled = packages.flatMap((p) => p.files.filter((f) => COMPILED.test(f)).map((f) => `${p.name}: ${f.slice(p.folder.length + 1).replaceAll('\\', '/')}`));
  return [
    'Packages whose licence text is not in the package:',
    ...none.map((p) => `  ${p.name}  ${p.licence}`),
    "Code inside pi's bundle whose package is not installed, licence not known from what we ship:",
    ...inlined(packages).map((name) => `  ${name}`),
    'Compiled code. The notices of what was compiled into it are not known to be in its package:',
    ...compiled.map((line) => `  ${line}`),
  ];
}

function inventory(packages, rust) {
  const texts = (list) => (list.length ? [...new Set(list.map(hash))].sort().join(',') : NO_TEXT);
  const tracked = ['apps/gui/LICENSE-Lucide.txt', ...['apps/gui/fonts', 'apps/gui/assets'].flatMap((d) => readdirSync(join(checkout, d)).sort(order).map((n) => `${d}/${n}`))];
  const ours = tracked.sort(order).map((path) => {
    const licence = OURS.find(([name]) => name.test(path))?.[1];
    if (!licence) throw new Error(`notices: ${path}: name its licence in scripts/notices.mjs`);
    const bytes = readFileSync(join(checkout, path));
    // A text file may have other line ends in another checkout.
    return `file ${path} | ${licence} | ${hash(/\.(txt|svg)$/.test(path) ? textOf(join(checkout, path)) : bytes)}`;
  });
  return [
    '# Every part of others that is in PieCrust.app: what, licence, and its licence texts as hashes.',
    '# Written by `scripts/gate.sh notices`. The gate fails when this file is out of date.',
    ...rust.map((p) => `crate ${p.name} | ${p.licence} | ${texts(p.texts)}`),
    ...packages.map((p) => `npm ${p.name} | ${p.licence} | ${texts(p.files.filter(isLicence).map(textOf))}`),
    ...inlined(packages).map((name) => `inlined ${name} | not known | ${NO_TEXT}`),
    ...packages.flatMap((p) => p.files.filter((f) => COMPILED.test(f)).map((f) => `compiled ${p.name} ${f.slice(p.folder.length + 1).replaceAll('\\', '/')}`)),
    ...ours,
  ];
}

function notices(packages, rust) {
  const texts = new Map();
  for (const p of rust) for (const text of p.texts) texts.set(text, [...(texts.get(text) ?? []), p.name]);
  const line = '='.repeat(100);
  return [
    'PieCrust is MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE). Its fonts are under the SIL Open',
    'Font License 1.1 (LICENSE-Pretendard.txt, LICENSE-Monoplex.txt) and the lines of its icons are',
    'from Lucide (LICENSE-Lucide.txt). What follows is what others made and this app contains.',
    '',
    line,
    'What has no licence text here',
    line,
    ...open(packages, rust),
    '',
    line,
    'npm packages. Their files, with their licences, are in Resources/pi/node_modules/.pnpm.',
    line,
    ...packages.map((p) => `${p.name}  ${p.licence}`),
    '',
    line,
    'Rust crates linked into the programs',
    line,
    ...rust.map((p) => `${p.name}  ${p.licence}`),
    ...[...texts].flatMap(([text, names]) => ['', line, names.join(', '), line, text]),
  ];
}

function main(args) {
  const [mode, root, extra] = args[0]?.startsWith('--') ? args : ['', args[0], args[1]];
  const write = { '': notices, '--inventory': inventory }[mode];
  if (!write) throw new Error(`notices: unknown argument ${mode}`);
  if (!root || extra !== undefined) throw new Error('usage: notices.mjs [--inventory] <root>');
  const packages = npm(root);
  const out = write(packages, crates());
  process.stdout.write(`${out.join('\n')}\n`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
