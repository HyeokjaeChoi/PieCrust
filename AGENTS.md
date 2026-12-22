## Agent skills

### Issue tracker

Issues and specs live as GitHub issues in `HyeokjaeChoi/PieCrust` (via the `gh` CLI). See `docs/agents/issue-tracker.md`.

### Triage labels

The five default triage labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` at the repo root plus `docs/adr/`. See `docs/agents/domain.md`.

## Gates

`docs/master-plan.md` sections 5 to 7 hold the reasons. The short version:

- Run everything through `scripts/gate.sh`: `check` while working, `full` before a push. It pins the toolchain; a bare `cargo` may not.
- Fix what a gate reports. Do not bypass a hook, weaken a rule or lower a floor to get past it.
- A test name starts with `cpNN_` (critical path), `issue_N_` (a bug that was fixed) or `budget_` (a performance budget). A test that fits none of them is deleted. Required tests are listed in `docs/critical-paths.md`.
- To silence a lint, put `#[expect(lint, reason = "...")]` on the smallest item. `allow` is rejected.
- A new crate or dependency goes into the list in `scripts/arch-check.mjs`. `policy` stays pure: no files, network, processes, clock or environment.
- A PR body contains `Closes #N`.

### Gate files

**Agents do not merge a PR that changes any of these files.** The owner reads and merges it. If you are blocked on such a PR, stack the next one on its branch, with that branch as the base, and write the order in the body.

One git pathspec per line. CI reads this list and flags the PR.

```gate-files
.cargo/
.claude/
.config/
.gitattributes
.githooks/
.github/
AGENTS.md
Cargo.toml
biome.json
*clippy.toml
deny.toml
docs/critical-paths.md
osv-scanner.toml
*package.json
pnpm-workspace.yaml
rust-toolchain.toml
rustfmt.toml
scripts/
specs/
```
