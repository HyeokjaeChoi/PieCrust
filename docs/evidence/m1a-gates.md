# What the M1a gates block

Measured on 2026-12-23. For each gate, a draft PR that breaks one thing was opened and `ci-required` was looked at. The PRs were closed without merging and the `probe/m1a-*` branches were deleted.

Because `policy` was still empty, a **fake `policy`** with one function and ten tests was put into the base branch. Only the rows below that say "real `policy`" were checked with the code after the merge; the rest prove how the gates run.

## CI

| What was put in | Expected | `ci-required` | Where it was blocked and the message | Run |
|---|---|---|---|---|
| Nothing (base) | green | green | | [51123794185](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51123794185) |
| `std::fs` in `policy` | red | red | `rust` on three OSes: `use of a disallowed method` | [51124334440](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124334440) |
| An external crate not allowed in `policy` | red | red | `rust` on three OSes: `arch-check: piecrust-policy -> itoa` | [51124334598](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124334598) |
| A test that breaks the naming rule | red | red | `rust` on three OSes: `test names must start with` | [51124350292](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124350292) |
| Deleting a required test (real `policy`) | red | red | `rust` on three OSes: `required test is missing` | [51130593244](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51130593244) |
| A missed mutant (real `policy`) | red | red | Only `mutation-critical`. The rest green | [51130573446](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51130573446) |
| The PR that merged the real `policy` | green | green | All passed. `mutation-critical` 122 seconds; the slowest `rust` was Windows at 85 seconds | [51130525621](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51130525621) |
| Deleting a required test (fake `policy`) | red | red | `rust` on three OSes: `required test is missing` | [51124363451](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124363451) |
| One line of `unsafe` | red | red | `rust` on three OSes: `usage of an unsafe block` | [51124379029](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124379029) |
| A missed mutant (fake `policy`) | red | red | Only `mutation-critical`: `3 missed` | [51124393835](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124393835) |
| Code left alone, only the tests weakened | red | red | Only `mutation-critical`: `2 missed` | [51125621994](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51125621994) |
| `#[allow]` | red | red | `repo-rules`, `rust` | [51125661352](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51125661352) |
| A banned mock crate | red | red | `deps`: `explicitly banned`, `rust`: `arch-check` | [51125634561](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51125634561) |
| A crate with a known vulnerability | red | red | `deps`: `RUSTSEC-2021-0003`, `rust`: `arch-check` | [51126163696](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51126163696) |
| No issue number in the body | red | red | `repo-rules` | [51124513151](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124513151) |
| The change-detection job fails | red | red | `rust` and `deps` were skipped but not counted as passed | [51124525742](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124525742) |
| Only documents changed | green | green | `rust` and `deps` were skipped | [51124480679](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124480679) |
| A gate file changed and also removed from the list | green and a warning | green and a warning | `Gate files changed` | [51124495970](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124495970) |

Two things were blocked that were not broken on purpose. actionlint caught a race of `grep -q` ([51122790240](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51122790240)), and zizmor caught an action pinned to a tag object that is not a commit ([51123283521](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51123283521)). Both were fixed.

The first "only the tests weakened" PR ([51124410681](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51124410681)) is not evidence. The remaining tests caught all the mutants, and `rust` was red because of formatting. The one in the table is the PR made again.

## Local

- In a clone made for the trial, `pre-commit` blocked a commit with broken formatting, and `pre-push` blocked a push that put `std::fs` in. No branch was created on the remote.
- The 71 tests of `.claude/hooks/` and `scripts/` passed on three OSes. Every forbidding rule has an example that breaks it.
- Even with Homebrew's cargo 1.100.0 earlier in `PATH`, `gate.sh` used 1.100.1 for rustc, cargo and clippy. The same in Git Bash on Windows.

## Time taken

| What | Time |
|---|---|
| `gate.sh full`, fake `policy`, Apple silicon Mac, first run and next run | 9.2 seconds, 4.9 seconds |
| `gate.sh check` and `gate.sh fast`, same conditions | 0.8 seconds, 0.3 seconds |
| `gate.sh full`, the real `policy` then in progress (81 tests), first run and next run | 15.2 seconds, 8.2 seconds |
| `gate.sh full` in CI: Linux, macOS, Windows | 4 seconds, 13 seconds, 32 seconds |
| The whole CI, base PR, no cache | 100 seconds |
| Full mutation of `policy` (126, 0 missed), same Mac | 92 seconds |

The numbers for the real `policy` are from a practice run on a copy before the commit. It passed only after `toml` and `unicode-normalization` were added to the allow list of `arch-check.mjs`.

## Not yet proven

- The ruleset. It has not been applied, so for now even a red PR can be merged.
- `advisories`. The scheduled and manual runs work only after it is in `main`. The step that creates an issue has not been run either.
- Renovate. The configuration check passed, but the app is not installed.
- The hooks inside a real Claude Code session. They were tested by feeding input to the scripts directly.
