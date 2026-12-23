// Reads `cargo metadata --no-deps` on stdin and fails on any crate or dependency not listed here.
import { readFileSync } from 'node:fs';

// deps: what the crate may use. dev: what only its tests may use.
const CRATES = {
  'piecrust-core': { deps: ['piecrust-policy', 'serde'], dev: ['proptest'] },
  'piecrust-pi': { deps: ['piecrust-core', 'serde', 'serde_json'], dev: ['proptest'] },
  'piecrust-protocol': { deps: ['piecrust-core', 'serde', 'serde_json'], dev: ['proptest'] },
  'piecrust-client': { deps: ['piecrust-core', 'piecrust-protocol', 'serde_json', 'tokio'], dev: [] },
  'piecrust-testkit': { deps: ['serde_json', 'rustls', 'rcgen'], dev: ['piecrust-core', 'piecrust-pi', 'piecrust-policy'] },
  'piecrust-policy': { deps: ['toml', 'unicode-normalization'], dev: ['proptest', 'serde_json'] },
  'piecrust-proxy': {
    deps: ['piecrust-policy', 'flate2', 'hyper', 'hyper-util', 'http-body-util', 'tokio', 'tokio-rustls', 'webpki-roots', 'secrecy'],
    dev: ['rcgen', 'proptest'],
  },
  'piecrust-sandbox': { deps: ['piecrust-policy', 'libc'], dev: [] },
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
    ],
    dev: ['piecrust-proxy', 'piecrust-testkit'],
  },
  'piecrust-session': {
    deps: ['piecrust-boundary', 'piecrust-core', 'piecrust-pi', 'piecrust-protocol', 'serde_json', 'tokio'],
    dev: ['piecrust-client', 'piecrust-proxy', 'piecrust-sandbox', 'piecrust-testkit'],
  },
};
const CRATES_IO = 'registry+https://github.com/rust-lang/crates.io-index';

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
    if (!members.has(d.name) && d.source !== CRATES_IO) errors.push(`${name} -> ${d.name}: not from crates.io`);
    // The feature lets a caller replace the network and the trusted roots of the proxy.
    if (d.kind !== 'dev' && d.features?.includes('fake-outside')) errors.push(`${name} -> ${d.name}: fake-outside is for tests`);
  }
}
for (const e of errors) console.error(`arch-check: ${e}`);
process.exit(errors.length ? 1 : 0);
