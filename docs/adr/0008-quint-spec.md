# The approval protocol is specified in Quint, checked with TLC, then replayed on Rust

The approval state machine is where, if it is wrong, untrusted code acts outside. The protocol is written in Quint, TLC checks every state within set bounds, and the execution sequences that the specification produces are replayed on the real Rust `step` to compare states and effects. In testing, all 7 bugs planted in the specification and all 5 planted in Rust were caught ([record](../evidence/m0-s6-quint.md)).

- **PR**: 2 requests, a waiting limit of 2, 2 UIs, 1 conflict. About 20,000 states, taking a few seconds. When the specification changes and once a week it is widened to 3 requests.
- **Replay**: named sequences and random sequences are committed to the repository. So `cargo test` and mutation testing need neither Quint nor Java. CI makes 1,000 more random sequences and replays them.

In M7 two more were added in the same way. The header of each specification states its rules and what is not in it.

- **[Cost limit](../../specs/spending.qnt)** (ADR 0015): money and the order of notices. 2 requests, 3 model names, 1 disk that cannot be written, 1 death, widened weekly to 3 requests. Execution sequences are replayed on the real `Spending` of `piecrust-proxy`. Called without a runtime, everything happens one after another on one thread.
- **[Undo](../../specs/undo.qnt)** (ADR 0013): the step that changes files, the order of noting the repository before it, and stopping in between. 2 files, 2 confirmations, 2 stops. In Rust it is not a pure `step` but an order of writes to disk, so it is **not replayed.** The specification looks only at the design, and the code is checked by the CP-21 tests that kill the process.

## Considered Options

- **Apalache**: Quint's default checker, but on this specification it timed out on most planted bugs.
- **quint-connect**: runs on Rust 1.100.1 but cannot replay named sequences and committed files. A test of about 140 lines replaces it.
- **TLA+ and Stateright**: the owner chose Quint.

## Consequences

- Complete checking applies only to the specification, and only within the set bounds. Rust is checked with replayed sequences, property tests and mutation tests.
- Quint downloads tools when run and does not check their digest. Our script pins them by SHA-256 and fetches them first.
- An agent other than the one whose context wrote the specification writes the state machine of `piecrust-policy`. The trial Rust code is not carried over.

## Tests

- The Rust `step` equals the specification on the committed sequences: `cp02_step_differs_from_the_specification_on_a_recorded_run`
- The Rust of the cost limit equals the specification on the committed sequences: `cp26_spending_differs_from_the_specification_on_a_recorded_run`
- No test: that the specification and the code of undo agree. There is no `step` to replay. The code is checked by the tests of [ADR 0013](0013-undo-opens-a-new-session.md).
- No test: TLC looking at every state, and the 1,000 random sequences. These are not `cpNN_` tests; CI's `spec` job and `model-deep.yml` do them with `scripts/spec-check.sh` and `scripts/spec-traces.mjs`.
- No test: that the agent who wrote the specification and the agent who wrote the code are different. It remains only as a record.
