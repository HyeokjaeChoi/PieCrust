# shellcheck shell=bash
# Sourced. Puts the toolchain pinned in rust-toolchain.toml first in PATH, or stops.
# `rustup run` is not enough: it leaves Homebrew's cargo, rustc and clippy in front.
pin=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
bin=$(rustup which --toolchain "$pin" rustc) || {
  echo "Rust $pin is not installed. Run: rustup toolchain install" >&2
  exit 1
}
# rustup answers with a Windows path in Git Bash.
if command -v cygpath >/dev/null; then bin=$(cygpath -u "$bin"); fi
PATH="$(dirname "$bin"):$PATH"
export PATH

versions="$(rustc -V) / $(cargo -V) / $(cargo clippy -V)"
case $versions in
  "rustc $pin "*" / cargo $pin "*" / clippy 0.${pin%.*} "*) ;;
  *)
    echo "expected Rust $pin, found: $versions" >&2
    exit 1
    ;;
esac
