# M3 approval protocol: specification, state machine, record

2026-12-23. **TLC checked 24 invariants and the progress property in every order within the set bounds. Replaying the runs the specification makes against the production `step` gives the same state and the same set of things to do at every step. All 61 faults planted on both sides are found.** The model check also runs on GitHub runners. On 2026-12-24 the rule for ending a running command was added (below).

There are three things this statement does not say.

- The replay compares the things to do as a set. For the order it looks only at `Show` being last; Rust tests look at the rest of the order.
- The replayed requests are one push, one command, one too large, and three hosts. Rust tests look at the variety of contents.
- The invariants and faults cover only what we thought of. The review found three faults that all of the first 17 pass (below).

The code is in `specs/`, `crates/policy/src/{approval,recovery}.rs` and `crates/boundary/src/journal.rs`. The rules are in Korean at the head of `specs/approval.qnt` and are **not yet approved by the owner.** What must be on the disk before what is done is written only once, at the head of `journal.rs`.

## Model checking

Quint 0.35.0, TLC (the one inside Apalache 0.62.4). This machine is an Apple M2 Pro with 12 cores and Java 26, and other work was running alongside. The runner is `ubuntu-26.04` with Java 21.

| Bounds (requests, queue limit, UIs, crashes) | Distinct states | TLC on this machine |
|---|---|---|
| 2, 2, 2, 1 (`approval_small`, PR) | 68,356 | 18 seconds |
| 3, 2, 2, 1 (`approval_large`, weekly) | 5,646,784 | 39 minutes 36 seconds |

- Both are results of exploring to the end. 0 states were left. Other work filled the machine while the large bounds ran.
- Since the review was applied it has run only on this machine. The specification before that had 49,308 and 3,506,920 states and took 19 seconds and 25 minutes 34 seconds on the runner. The runner times below are also from then.
- All 19 reachability checks were found. Quint exits with 0 even when it does not find them, so `spec-check.sh` compares the names one by one.
- `everyRequestEnds` (if the timer, disk and executor keep answering, every request ends) is looked at only in the small bounds. It was not run in the large bounds.
- There are more states than the 19,664 of S6 because failed writes, recovery, the count of actions with unknown results and the reason the previous question ended were added.

Time taken on the runner. A trigger was temporarily put on this branch for the runs and has now been removed.

| Job | Time | Run |
|---|---|---|
| All of `spec` (PR) | 2 min 41 s, 3 min 41 s | [51253822212](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51253822212), [51258505629](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51258505629) |
| Of which model checking | 1 min 28 s | |
| Of which making and replaying 1,000 random runs | 27 s | |
| `spec`, not affected | 8 s | [51259884523](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51259884523) |
| `model-deep`, large bounds | 26 min 34 s | [51253822406](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51253822406) |
| `model-deep`, 10,000 runs with a new seed and 20,000 property iterations | 4 min 23 s, 5 min 20 s | [51253822406](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51253822406), [51258505769](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51258505769) |
| `model-deep`, 40 planted faults | 7 min 41 s | [51258505769](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51258505769) |
| `mutation-critical`, all of `policy`, before splitting | 40 min 58 s | [51258505629](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51258505629) |

The first run of `model-deep` was red because it missed three planted faults (table below). The third run, after the fix, is green in the large bounds, the 40 faults and the new runs: [51259884529](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51259884529). The specification and code with the review applied have not yet been run with this workflow.

The order files made on macOS and on the Linux runner were equal to the byte. The current files were made only on macOS. Every PR makes them again and compares.

## Planted faults

`scripts/spec-bugs.mjs` plants faults one at a time into a copy. The 33 on the specification side must be caught twice: TLC finds the named invariant broken, and the 300 random runs made from that specification do not replay in Rust. The 28 on the Rust side must be caught by the committed order files alone. Each of the 24 invariants and the progress property has at least one fault that breaks it. What this shows is that each check can fail, not that the checks are enough.

Not all were caught from the start. What was fixed:

| Missed fault | Why | What was fixed |
|---|---|---|
| Accepts one more than the queue limit | The environment blocked saving the third request, so `queueIsBounded` could not break in the small bounds | When the queue is full the environment does not block. The number of states of the correct specification is unchanged |
| Expiry overturns an approval | It was in rule 3 and not in the invariants | `firstAnswerDecides` compares the answer for each reason of ending |
| An answer to a request not on screen takes effect (Rust) | The committed orders had no such answer | `queueShowsOneAtATimeTest` tries answering a hidden request |
| A restart reads an approved host or an aborted request as "unknown" (Rust) | The committed orders had no such crash | Ten random runs are chosen by looking also at what was left on disk at the crash |
| The denial of a hidden request takes effect; a new connection waits for an aborted host question; a restart reads an aborted request as "unknown" (Rust) | As the specification changed, the ten random runs changed too. What they had covered by chance dropped out | The three were put into named runs. They do not depend on the luck of the choice |

## What the review found

Another model reviewed `3a1dfb7`. There was no order that executes twice, executes without approval, or executes something other than what was saved. It found thirteen things at the edges, fixed as follows.

| | Found | Fixed |
|---|---|---|
| 1 | The requester can swap the question on screen | A question that has just appeared takes no approval for 1 second, a host command for 2 seconds (rule 2, `Action::hold`). If the previous question ended without an answer, the next question carries the reason |
| 2 | All invariants pass even if something reported as "not done" starts | `notRunIsTrue`, `recordsAreTrue`, `stoppedIsRecorded` and three faults that break them |
| 3 | A request has no size limit, and one fills the record | Over 64 KiB it is not saved. An intent is accepted only when room for the result remains. A full record still gives the list of "unknown" |
| 4 | The "unknown" mark is not bound to the answer, and disappears if the spelling is changed | An approval carries the count on screen. The count is written on every push and command question |
| 5 | The side that executes has no way to say "I do not know" | `None` of `ActionFinished` |
| 6 | Calling `step` while effects are being processed leaves an old question on screen | Such code does not compile |
| 7 | Five places in the interface where the caller can be wrong | `approve_host` takes `Approved<Host>`. `Past` has no `Clone`. `Journal::open` returns `Approvals`, and `record` and `repair` return the event to report. `AbortTooLate` means "already started", and the side that hears it ends the command |
| 8 | A complete last line written by another build is cut off | If the checksum matches it is not cut; opening is refused |
| 9 | A last line damaged later cannot be told from an interrupted write | Cannot be fixed. Written as such in the document |
| 10 | A file name without a directory does not open | It opens |
| 11 | A late recovery report hides a later failure, and approvals given while the record is broken vanish silently | Recoveries are numbered and only the last number counts. Such an approval is answered with `CannotApprove` |
| 12 | Locks, permissions and symlinks differ from the document | Symlinks are refused and the permission is set to 0600 at every open. That the lock is on the file, not on the name, is written in the document |
| 13 | Timers of finished requests, submission rate and recovery attempts grow without bound | Written in the table of `approval.rs` as duties of the caller |

## The rule for ending a running command (2026-12-24)

Rule 5 changed while host commands were being built. Before, an abort was only answered with "already started", and ending the command was outside the specification.

- When a running command is aborted or the requester leaves, `step` emits `EndCommand`. A command that ended is recorded and announced as `Cut` with the reason that came first. This does not apply to push.
- The environment's executor can answer `Cut`, with the reason it was told, only for a command it was told to end. The cases where it ends before the word arrives or answers that it does not know are all looked at too.
- Two invariants were added. `leavingEndsTheRequest` says that the request or command of the side that left does not continue; `resultsAreTrue` says that the result announced and written is exactly what the executor said. Abort is looked at by the existing `abortIsAnswered`.
- Three faults were added: the command runs even after leaving (specification and Rust), a command ended midway is written as failed (specification).
- The states grew from 56,156 to 68,356 in the small bounds and from 4,184,032 to 5,646,784 in the large bounds. The new part was not bounded separately.
- Of the 67 mutants of `approval.rs`, 47 were caught and 20 do not compile. None was missed.

## State machine and record

- Mutants of `policy`: in `approval` and `recovery`, 97 of 125 were caught and 28 do not compile. In the whole crate, 408 of 461 were caught and 53 do not compile. **None was missed.**
- For `journal`, mutation was not run on this machine. 21 hand-picked faults were planted. At first four were missed. Three (accepting an intent without looking at the room for the result, not giving the room back, not accepting a result if a write fails after it is full) are now caught after the tests were fixed. **One is not caught**: the permission at the moment a new file is made. It is set to 0600 right away, so only the moment in between differs, and no test looks at it.
- The session process was `kill -9`ed at six points. It executes 0 or 1 times, and if the intent is on disk with no result it is always "result unknown".
- After seven `kill -9`s during writing, all reported records are there and no IDs collide.
- A write was cut off halfway with a file size limit. It is reported as a failure, and nothing is appended until recovery.

## Splitting `mutation-critical`

When tests change, all of `policy` is run, and as one job it took 41 minutes, close to the 60 minute limit. Two things were changed.

- **Split into ten.** This is cargo-mutants' `--shard`. The number of parts comes from the number of matrix entries, so no part can be left out. The required check is still the single `ci-required`, which is red if any part fails, is cancelled or is skipped.
- **Each mutant stops at the first failure.** If one test fails, it is already caught. On the same 44 mutants all verdicts were the same and 299 seconds became 161 seconds.

| | mutant | caught | do not compile | missed | time | run |
|---|---|---|---|---|---|---|
| One job | 429 | 384 | 45 | 0 | 40 min 58 s | [51258505629](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51258505629) |
| Six parts | 72+72+72+71+71+71 = 429 | 384 | 45 | 0 | 3 min 18 s~5 min 17 s | [51267069855](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51267069855) |
| Ten parts | nine of 43 + 42 = 429 | 384 | 45 | 0 | 2 min 10 s~3 min 25 s | [51303698259](https://github.com/HyeokjaeChoi/PieCrust/actions/runs/51303698259) |

The reason for ten and not six is `policy::push`. Measured with the two branches merged on this machine, there are 856 mutants and each takes 2.2 times as long. We **expect** the longest part to be about 23 minutes with six and about 15 minutes with ten. It was not run merged on the runner.

In a copy with a function without tests added, the five parts that each got one of 5 mutants fail, and the parts that got none pass.

## Choices made where the plan and specification do not decide

Where it was ambiguous, the side that refuses was chosen.

| Case | Choice |
|---|---|
| Writing the intent fails | That request ends. The screen is separately told that it was not executed because it could not be recorded |
| Any write fails | No approval is taken until it can be written again, and a UI that tries to approve is answered so. The question stays, and denial and expiry work. The caller repeats recovery at growing intervals |
| Writing the result fails | It is "result unknown" at once, without waiting for a restart |
| Aborted or the requester leaves while the intent is being written | Announced as ended at once. If the intent gets written late, "not executed" is appended so that a restart does not read it as unknown |
| There are things with unknown results | The count is written on every push and command question. If it grows while a question is up, it is redrawn, and an approval sent before that does not count. A denial counts |
| A question redrawn because the count changed | Treated as a question that has just appeared. The time in which no approval is taken starts again |
| The previous question ended and the screen was empty for a moment | The following question also carries the reason the previous one ended. Otherwise the requester avoids the mark just by submitting after leaving |
| Size of one request | 64 KiB, counting the bytes of the fields plus one per field. A push is a few hundred bytes, and the Windows command line ends at 32,767 characters. Beyond that no question appears and the requester receives `TooLarge`. The user sees it in the agent's output |
| Abort of a finished request | Not answered. Remembering finished requests would let the code inside fill memory |
| IDs that do not collide across restarts | Process number and sequence number. The number continues from the record and is on disk before the first ID goes out |
| An unreadable last line | If the checksum is wrong it is thrown away. It is an interrupted write. If the checksum matches or it is in another place, the session is not opened |
| Result of a domain | Not written. The list is the state itself, so it finishes at once and disappears with the process. It does not become "unknown" |
| Queue limit, maximum size of the record | 16, 64 MiB. The plan has no numbers. It is full if room for one largest request does not remain. From then on both approval and reopening are refused |

## Quint's dependencies

`pnpm-workspace.yaml` changes two dependencies of Quint 0.35.0. There is no trust exception.

- **Remove `@octokit/request`.** If it stays, `trustPolicy` blocks the installation. The `require`s and `import`s in Quint's 174 distributed files are all string constants, and this package is not among them. It appears only once, in a comment. There is no `eval` or `new Function` either. It is not in the installed place, so calling it fails at once.
- **Raise `tar` to 8.1.9.** The 7.5.24 that Quint picked has 22 known vulnerabilities, so `deps` failed. Quint uses it only to unpack files it downloaded itself, and `spec-setup.sh` downloads that file first and checks its SHA-256.

## Not checked

- Orders outside the set bounds. Rust is covered only as far as the replayed orders and property tests.
- Power loss and failure of `sync_all` itself. `kill -9` does not clear the operating system's cache.
- **The rules of the screen.** The 1 and 2 seconds in which no approval is taken, discarding keys pressed meanwhile, and drawing the count and reason are the UI's job. Here there are only the values and fields. The PR that builds the UI tests them (CP-13).
- **The "unknown" count does not go down.** There is no way for the user to say they have checked, so once one appears it stays on every push and command question of that session. A warning that is always there stops being read. Whether to have a way to clear it is for the owner to decide.
- Whether the caller does the things to do in order, discards timers, bounds the submission rate and lengthens the recovery interval. The PR that makes the session must test this.
- If the record file is deleted or rolled back, or replaced with another file while the session runs, IDs come out again. The file must be where the sandbox cannot reach (CP-04).
- Two sessions of one workspace have two records. One's "unknown" does not appear on the other's questions.
