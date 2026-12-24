// Third-party notices of the app: the Rust crates that are linked into its programs, with their
// licence files, and the npm packages that are copied into it, whose files travel with them.
// Reads `cargo metadata` on stdin; the argument is the node_modules of the app.
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

// What the three programs of the app are built from.
const PROGRAMS = ['piecrust-gui', 'piecrust-session', 'piecrust-sandbox'];
const LICENCE = /^(licen[cs]e|copying|notice|unlicense)/i;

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

const licenceFiles = (folder) => readdirSync(folder, { withFileTypes: true }).filter((f) => f.isFile() && LICENCE.test(f.name)).map((f) => join(folder, f.name));

// A crate of a git repository has the licence at the root of the repository.
const filesOf = (p) => {
  let folder = dirname(p.manifest_path);
  for (let up = 0; up < 4; up += 1, folder = dirname(folder)) {
    const files = licenceFiles(folder);
    if (files.length || !p.source?.startsWith('git+')) return files;
  }
  return [];
};

const texts = new Map();
const crates = [...linked].map((id) => byId.get(id)).filter((p) => p.source);
crates.sort((a, b) => a.name.localeCompare(b.name));
for (const p of crates) {
  for (const file of filesOf(p)) {
    const text = readFileSync(file, 'utf8').trim();
    texts.set(text, [...(texts.get(text) ?? []), `${p.name} ${p.version}`]);
  }
}

const npm = [];
const store = join(process.argv[2], '.pnpm');
for (const entry of readdirSync(store)) {
  const modules = join(store, entry, 'node_modules');
  if (!existsSync(modules)) continue;
  for (const name of readdirSync(modules, { withFileTypes: true })) {
    // The package of this entry is a folder; what it depends on are links.
    if (!name.isDirectory()) continue;
    const scoped = name.name.startsWith('@');
    const folders = scoped ? readdirSync(join(modules, name.name), { withFileTypes: true }).filter((f) => f.isDirectory()).map((f) => join(modules, name.name, f.name)) : [join(modules, name.name)];
    for (const folder of folders) {
      const manifest = join(folder, 'package.json');
      if (!existsSync(manifest)) continue;
      const { name: pkg, version, license } = JSON.parse(readFileSync(manifest, 'utf8'));
      npm.push(`${pkg} ${version}  ${license ?? 'no licence named'}`);
    }
  }
}
if (!crates.length || !npm.length) throw new Error('notices: found no crate or no package');

const line = '='.repeat(100);
const out = [
  'PieCrust is MIT OR Apache-2.0 (LICENSE-MIT, LICENSE-APACHE). Its fonts are under the SIL Open',
  'Font License 1.1 (LICENSE-NanumSquareRound.txt, LICENSE-D2Coding.txt). What follows is what others',
  'made and this app contains.',
  '',
  line,
  'npm packages. Their files, with their licences, are in Resources/pi/node_modules/.pnpm.',
  line,
  ...npm.sort(),
  '',
  line,
  'Rust crates linked into the programs',
  line,
  ...crates.map((p) => `${p.name} ${p.version}  ${p.license ?? 'see its text below'}`),
  ...[...texts].flatMap(([text, names]) => ['', line, names.join(', '), line, text]),
];
process.stdout.write(`${out.join('\n')}\n`);
