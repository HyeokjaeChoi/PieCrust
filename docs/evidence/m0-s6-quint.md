# M0 S6: Quint spec of the approval protocol, replayed on the Rust `step`

2026-12-23. **Result: pass.** TLC checks the whole spec in seconds, traces of the spec replay on a pure Rust `step` built with `1.100.1`, and every seeded bug is caught on both sides. Three changes to the plan follow: no quint-connect, a smaller bound for pull requests, and pinned downloads.

Measured on an Apple M2 Pro (12 cores, macOS 27.2.1, OpenJDK 26, Node 24.22.1). **Not run on a GitHub runner or on Linux** (nothing was pushed), so CI times below are estimates.

Code: directory `spike/s6` on the branch `spike/s6-quint`. An earlier, simpler model is not kept; numbers marked "v1" come from it.

## Recommended setup

| Question | Answer |
|---|---|
| Checker | TLC through `quint verify --backend tlc`. Not Apalache |
| Bounds on a pull request | **2 stored requests, queue limit 2, 2 UIs, 1 crash** (`approval_small`) |
| Bounds nightly and when `specs/**` changes | 3 stored requests, the rest the same (`approval_large`) |
| Replay | Our own test on ITF trace files, 143 lines. Not quint-connect |
| Traces in the repository | The 10 named runs and 10 random ones, 572 KB, made by a script from a fixed seed |
| Traces made in CI | Pull request: 1,000 from a fixed seed. Nightly: a new seed, printed in the log |
| Developer machine | `cargo test` needs neither Quint, Java nor Node |

Why 2 requests are enough for a pull request: a refused submission is not stored, so with limit 2 the third submission already meets a full queue while two requests wait. The plan's 3 requests add a refill of the queue. All seven seeded bugs show up with 2.

## What is modelled

`spec/approval.qnt` follows sections 2.5, 2.7 and 4.2 of the plan as they read today: three kinds of action; a question per host that outlives its connection and stays valid for the session; push and host command end when the requester leaves; IDs with a fresh value per process; one question on screen, oldest first; no UI means wait until the normal expiry; policy hosts that are never asked about.

The state machine is two pure functions (`onEvent`, `recover`) with the same names as the Rust. Everything else is the environment: any answer at any time (late, repeated, from a detached UI, from before a restart), late timers, and a crash that loses any subset of the writes under way. The invariants read a separate record (`watch`) that only the environment writes, so a wrong state machine cannot hide behind its own state.

12 invariants cover plan items 1 to 9. Item 5 ("harness input alone never approves") holds by construction, as the plan says. Item 9 is also checked as real progress with fairness (`everyRequestSettles`).

## Model checking

| Bounds (requests, limit, UIs, crashes) | Distinct states | Depth | TLC, 12 workers | TLC, 4 workers |
|---|---|---|---|---|
| 2, 1, 2, 1 | 19,412 | 15 | 3.2 s | |
| **2, 2, 2, 1** | **19,664** | 15 | **3.4 s** | **4.2 s** |
| 2, 2, 2, 2 | 37,532 | 17 | 4.0 s | |
| 3, 2, 2, 0 | 291,428 | 18 | 34 s | |
| 3, 2, 1, 1 | 406,624 | 20 | 34 s | |
| 3, 2, 2, 1 | 813,248 | 20 | 87 to 91 s | 199 s |

- These are complete searches: 0 states left on the queue.
- Whole pull-request check with all 9 reachability searches: 14 s on 12 workers, 13 s on 4.
- `everyRequestSettles` holds with 2 requests (3.8 s) and with 3 (193 s). It fails when the timer is removed. `model_check.sh` does not run it; add it to the nightly job.
- Keeping the last input and effects as spec variables, which the replay needs, turns 19,664 states into 369,375 and 3.4 s into 31 s. So one constant (`FOR_REPLAY`) switches them off for the model checker.

**TLC against Apalache**

| | TLC | Apalache 0.62.4 |
|---|---|---|
| Coverage | Every reachable state within the bounds | Only up to a number of steps |
| Correct spec (v1, `--max-steps 8`) | 1.25 million states in 47 s | Stopped after 25 minutes, still between steps 4 and 5 |
| Seeded bugs in v1, `--max-steps 7`, 100 s each | 5 of 5, about 2 s each with start-up | 1 of 5; the other four timed out |
| Seeded bugs in the current spec, `--max-steps 5`, 420 s each | 7 of 7 | 1 of 3 tried; the other two timed out |
| Needs | Java and the Apalache distribution (190 MB unpacked), which contains TLC | The same |
| Writes the counterexample as a trace file | No, only as text | Yes |

I did not rewrite the spec to suit Apalache; maps with changing keys, folds and power sets are known to be costly for it (inference).

**Seeded bugs in the spec** (`check_seeded_spec_bugs.sh`), one at a time, each found with 2 requests:

| Bug | Steps to the counterexample | Named run that also fails |
|---|---|---|
| A request that ended still starts when its intent comes back from disk | 5 | `abortWinsTest` |
| An unfinished request is asked again after a crash | 4 | `unknownAfterCrashTest` |
| IDs are a plain counter without the per-process value | 5 | `oldAnswerAfterRestartTest` |
| An answer goes to whatever is on screen, not to the ID it names | 4 | `oldAnswerAfterRestartTest` |
| No timer is started | 1 | `expiresWithoutUiTest`, `queueShowsOneAtATimeTest` |
| The requester left after the approval, and the push goes out anyway | 5 | **none** |
| An allowed host survives a crash | 4 | **none** |

The last two rows are why the named runs do not replace the model checker.

**Reachability.** Nine `observation` definitions are searched for by TLC, and the plan's eight runs are Quint tests with names. I added two runs: a host approval outlives its connection, and the queue shows one question at a time.

## Replay on Rust

`rust/src/approval.rs` is a pure `step(&mut Approvals, Event) -> Vec<Effect>` plus `recover`. States are enums, with no booleans or `Option`s standing in for them. The types read themselves from a trace with serde, only under `cfg(test)`, so a name that drifts from the spec fails the test. After every step the test compares the **whole state and the effects**, and also rejects a repeated effect or a question shown before the old one is taken down, because the spec's effects are a set.

**quint-connect 0.1.2 works, but does not fit.** On v1 it replayed 1,000 random traces with `1.100.1` and caught four of four seeded bugs. I dropped it because:

- it cannot replay named runs: `quint test` in 0.35.0 writes no `mbt::actionTaken`, and it fails with "Missing `mbt::actionTaken` variable in the trace". The plan wants those runs replayed always;
- it cannot read trace files, so `cargo test` fails without `quint` on `PATH`;
- its default seed is random, and it reads `QUINT_SEED` when the test is **compiled**.

Our spec records the event itself, so the experimental `--mbt` flag is not needed either.

**Seeded bugs in Rust** (`seed_rust_bugs.py`): five of five caught by the checked-in traces. They are the abort race, asking again after a crash, starting before the intent is durable, starting twice in one step, and answering by position.

**Coverage.** An "arm" is the kind of action, phase before, event, phase after and effects, without IDs. The total comes from a search over the real Rust `step`: 320 arms and 183,416 exact (state, event) pairs with 2 requests.

| Traces | Arms of 320 | Distinct (state, event) pairs | Viable mutants caught (cargo-mutants 27.1.0) |
|---|---|---|---|
| 10 named runs, 72 KB | 30 | 34 | 22 of 28 |
| **10 named and 10 random, 572 KB** | **180** | 397 | **26 of 26** |
| 49 random, 2.2 MB | 319 | 1,633 | all that touch behaviour |
| 1,000 random, made in 9 to 11 s | 319 | 24,173 | not run |

The first row had two unused accessors that no test could reach; they are now deleted, hence 28 and 26. Pairs are counted over traces with up to 6 requests and 2 crashes; 4,753 of the 24,173 are among the 183,416. **So replay samples the state space; it never exhausts it.** The replay test takes 0.14 s in a debug build.

**How to choose traces**

- Weight the actions. With an even choice only 1% of random runs completed a request (v1); with weights 7%, and 1,000 traces reached every arm instead of 88% (v1).
- **Keep seeds far apart.** Sample `i` uses seed + `i`: seeds 1 and 2 shared 198 of 200 traces, and ten neighbouring seeds of 1,000 gave 1,257 different traces instead of 10,000. A CI run number used directly as the seed would repeat itself. Multiply it by a million.
- Same seed, same traces, also with another thread count (the file order can change, so the script uses one thread). Rerunning the script reproduced the checked-in files byte for byte.
- 10,000 traces of 40 steps in one call run Node out of memory. Use several calls.

## CI

| Step | Time here, cold | Needs |
|---|---|---|
| Install Quint, trace generator and Apalache, with digests | 8 to 13 s | Node, network, 192 MB |
| `cargo test` with checked-in traces, first build | 8 to 10 s | Rust only |
| Checked-in traces are current (rebuild and compare) | 38 s | Quint, Rust, Python |
| 1,000 traces: make and replay | 17 s | Quint, Rust |
| Model check, `approval_small` | 14 s | Quint, Java 21 or later |
| Model check, `approval_large` | 91 s (199 s with 4 workers) | the same |

Estimate for a 4-core runner: 3 to 4 minutes for the pull-request job without a cache, 5 to 8 minutes for the large check (inference).

```yaml
spec:
  runs-on: ubuntu-26.04
  steps:
    - uses: actions/checkout@<sha>
    - uses: actions/setup-java@<sha>          # Java 21 or later
      with: { distribution: temurin, java-version: 21 }
    - uses: actions/cache@<sha>
      with: { path: .quint, key: "quint-0.35.0-${{ runner.os }}-${{ runner.arch }}" }
    - run: |
        echo "QUINT_HOME=$PWD/.quint" >> "$GITHUB_ENV"
        echo "$PWD/spec/node_modules/.bin" >> "$GITHUB_PATH"
    - run: ./setup_quint.sh "$QUINT_HOME"
    - run: ./model_check.sh approval_small
    - run: ./update_checked_in_traces.sh && git diff --exit-code rust/traces
    - run: ./gen_traces.sh "$RUNNER_TEMP/t" 1000000 1000 && cd rust && TRACE_DIR="$RUNNER_TEMP/t" cargo test --release replay
```

This job is a draft and has not run. `mutation-critical` does **not** need Quint: the checked-in traces are enough.

**Pinning what Quint downloads** (open in plan 4.2). `quint` fetches a trace generator and Apalache from GitHub on first use, and its code checks no digest for either (read in 0.35.0: `apalache.js` passes none, `binaryManager.js` has none). `setup_quint.sh` fetches the same files with a fixed SHA-256 into `QUINT_HOME`, and Quint then uses them. The digests were read from GitHub's release API today, so they pin the files but do not prove who built them.

| Tool | Version | Published |
|---|---|---|
| `@informalsystems/quint` | 0.35.0 | 2026-11-27 |
| Quint trace generator | v0.8.0 | 2026-11-22 |
| Apalache, with TLC | 0.62.4 | 2026-10-12 |
| quint-connect (tried, not used) | 0.1.2 | 2026-05-25 |
| cargo-mutants | 27.1.0 | 2026-06-02 |

`itf` 0.4 and serde are the only test dependencies, resolved with `registry.global-min-publish-age = "7 days"`, which works.

## Traps

1. `quint verify --search-observations` **exits with 0 when something is unreachable.** `model_check.sh` compares the names and fails (tested).
2. `rustup run 1.100.1 cargo` compiled with Homebrew's `rustc 1.100.0`, as S2 found. Most runs here did that at first. Repeated with the real 1.100.1: the tests, clippy, seeded Rust bugs, mutants, trace generation and quint-connect all gave the same results. `env.sh` sets `PATH` correctly.
3. `quint compile` cuts its output at 64 KiB when piped (fixed after 0.35.0). Redirect to a file. Only `tlc.sh` needs this.
4. When the bounds come from an instance, TLC reports a violation without the invariant's name. `check_seeded_spec_bugs.sh` runs them one by one to find it.
5. `action` and `run` are reserved, so the spec says `act` and `life`. A spec constant called `ACTIONS` broke the TLA+ translation in v1.

## Limits

- Exhaustive only within the bounds, and only for the spec. The Rust is checked on the traces, plus mutation and unit tests.
- Traces cannot send a report nobody asked for, such as a second "finished". One unit test covers those arms.
- Not modelled: a failed journal write, "refuse and stop the session", time itself, pruning of old requests, and killing a running command on abort. **The failed write needs a decision before the code is written:** the plan does not say what the UI shows then.
- `recover` relies on the shell for a fresh process value. The model assumes it.
- The model answers "too late" to an abort once an action runs; what happens to the process is outside it.

**Choices I made where the plan is silent; please confirm:** the timer starts at submission, so a queued question can expire before anyone sees it; aborting also ends a host question; an expired host may be asked again; a crash between a host approval's intent and result shows "unknown" although the grant is gone anyway.

**Independence.** One agent wrote both the spec and the Rust here. Plan 4.2 wants different contexts. Keep the spec, replay test, scripts and traces, and treat `approval.rs` as an example, or accept the exception knowingly.

## Rerun

```sh
cd spike/s6
. ./env.sh                              # Quint, QUINT_HOME, real 1.100.1
(cd rust && cargo test)                 # needs no Quint
./model_check.sh                        # or: ./model_check.sh approval_large
quint test spec/approval_replay.qnt --main approval_replay
quint verify --backend tlc spec/approval_check.qnt --main approval_small --temporal everyRequestSettles --no-invariant
./check_seeded_spec_bugs.sh             # 13 minutes: every invariant, one at a time
python3 seed_rust_bugs.py rust out/rbugs
./gen_traces.sh out/fresh 5000000 1000 && ./cov.sh "$PWD/out/fresh"
./update_checked_in_traces.sh           # rewrites rust/traces
./mutants.sh "$PWD/rust/traces"
./bound.sh b_3_2                        # any module of spec/bounds.qnt
```

On a new machine, run `./setup_quint.sh <dir>` first and set `QUINT_HOME` to that directory.
