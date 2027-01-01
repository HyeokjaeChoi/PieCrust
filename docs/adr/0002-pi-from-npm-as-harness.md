# The harness is the npm release of pi, used without a fork

The candidates for the harness were pi, opencode v2, goose and oi-kit (a Rust crate that extracts goose's loop). We install upstream pi (`@earendil-works/pi-coding-agent`) from npm, pinned to an exact version, and run it unchanged as `pi --mode rpc`. Once we decided to put the whole harness in a sandbox (ADR 0001), opencode's built-in permission model was no longer an advantage, every extension point we need was confirmed in pi's documentation, and its RPC uses only stdin/stdout, which crosses the sandbox boundary easily. We did not choose goose because changing a step of its loop needs a rebuild, nor oi-kit because it is alpha and we would have to build session storage and coding tools ourselves. If pi does not run inside the sandbox, we test goose the same way.

## Consequences

- When something cannot be done with the extension API, we move up in this order. A fork comes last.
  1. Build a thin Node host on the pi SDK (`createAgentSession()`). We can define the protocol to the UIs ourselves.
  2. In that host, put PieCrust's own loop on `pi-agent-core`. Sessions, compaction, retry and the environment that runs extensions have to be built again.
  3. Fork. Rebase patch commits onto upstream release tags and pin the fork by commit SHA.
- Pinning the npm version alone does not pin indirect dependencies, so the lockfile is committed.
- Only one Rust module knows pi RPC. Policy, approval records and UI state do not use pi types.
- pi's extension API and SDK break often, even in minor releases. The RPC types did not change from 1.0.0 through 1.11.0, but there is no compatibility promise. Version upgrades are checked through the PR that Renovate opens once a week and are not merged automatically. Dependabot handles security vulnerability alerts.
- RPC has no JSON Schema, so the Rust types are written by hand.

## Tests

- The installed pi is started with `--mode rpc` and what it says is read: `cp09_real_pi_says_something_we_do_not_understand`
- No test: the exact version pin, the lockfile, not forking, the upgrade order. These are matters of installation and Renovate settings, so there are no tests.
- No test: that only one Rust module knows pi RPC. `scripts/arch-check.mjs` checks dependencies between crates, but nothing checks whether pi's shapes are written out again by hand elsewhere.
