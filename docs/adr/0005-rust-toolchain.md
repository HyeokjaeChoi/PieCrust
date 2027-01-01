# The whole workspace uses Rust 1.100.1

rune pinned 1.99.1, but we use 1.100.1. In CI on macOS, Linux and Windows, the window, the headless tests, clippy and the release build passed on both versions ([record](../evidence/m0-s2-rune-toolchain.md)). On 1.100.1, Cargo's `global-min-publish-age`, which holds back freshly published crates, works; 1.99.1 has a problem where it miscompiles safe code at `opt-level = 1` on aarch64.

## Consequences

- This differs from the version upstream tests. Each time rune is upgraded, check again on the three operating systems.
- Neither `rust-toolchain.toml` nor `rustup run` guarantees the pin when Homebrew's Rust comes first in `PATH`. Scripts put the `bin` of the pinned toolchain at the very front of `PATH` and check the version.

## Tests

- No test: that Rust 1.100.1 is used. There is no `cpNN_` test. `scripts/toolchain.sh` only checks that it runs the version in `rust-toolchain.toml`, not whether that value is 1.100.1.
