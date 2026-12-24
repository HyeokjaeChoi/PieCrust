#!/usr/bin/env bash
# The one entry point for the gates. Usage: gate.sh fast | check | full | rules | format <file>
set -euo pipefail
# git exports these to its hooks, and they would point other git commands at the wrong tree.
unset GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR=target/gate

# The window toolkit takes minutes to build. Windows runs the Linux build in WSL2, so it never
# builds the GUI there, and `check` does so only for a change that reaches it.
what=(--workspace)
without_gui=()
leave_gui_out() {
  what+=(--exclude piecrust-gui)
  without_gui=(without-gui)
}

rules() { scripts/check-repo-rules.sh; }

fmt() { cargo fmt --all --check; }

arch() { cargo metadata --format-version 1 --no-deps | node scripts/arch-check.mjs; }

clippy() {
  # Clippy does not notice a clippy.toml that was added, and repeats the old result.
  local configs stamp=$CARGO_TARGET_DIR/clippy-configs
  configs=$(git ls-files -co --exclude-standard '*clippy.toml' | xargs cksum)
  if [ "$configs" != "$(cat "$stamp" 2>/dev/null)" ]; then
    cargo clean --quiet --workspace
    mkdir -p "$CARGO_TARGET_DIR"
    echo "$configs" >"$stamp"
  fi
  CARGO_BUILD_WARNINGS=deny cargo clippy "${what[@]}" --all-targets --locked --keep-going
}

# The helper for voice input, warnings as errors. It builds where there is a Swift compiler.
voice() { [ "$(uname -s)" != Darwin ] || scripts/build-voice.sh target/gate/voice; }

test_names() {
  cargo nextest list "${what[@]}" --locked --message-format oneline |
    scripts/check-repo-rules.sh tests ${without_gui[@]+"${without_gui[@]}"}
}

case "$(uname -s)" in
  Darwin | Linux) on_windows=false ;;
  *)
    on_windows=true
    leave_gui_out
    ;;
esac

case "${1:-}" in
  rules) rules ;;
  fast)
    rules
    . scripts/toolchain.sh
    fmt
    ;;
  check)
    case "$(scripts/changed.sh)" in
      gui) ;;
      code) $on_windows || leave_gui_out ;;
      *)
        echo "gate: no code changed, nothing checked"
        exit 0
        ;;
    esac
    rules
    . scripts/toolchain.sh
    fmt
    arch
    clippy
    voice
    test_names
    cargo nextest run -p piecrust-policy -p piecrust-core -p piecrust-pi -p piecrust-protocol --locked
    ;;
  full)
    rules
    if [ "$(scripts/changed.sh)" = docs ]; then
      echo "gate: only documents changed, ran the repo rules only"
      exit 0
    fi
    . scripts/toolchain.sh
    echo "gate: $versions"
    fmt
    arch
    node --test scripts/*.test.mjs .claude/hooks/*.test.mjs packages/pi-extension/test/*.test.ts
    clippy
    voice
    test_names
    cargo nextest run "${what[@]}" --locked
    cargo test --doc "${what[@]}" --locked
    ;;
  format)
    case "$2" in
      *.rs)
        . scripts/toolchain.sh
        rustfmt "$2"
        ;;
    esac
    ;;
  *)
    echo "usage: gate.sh fast | check | full | rules | format <file>" >&2
    exit 2
    ;;
esac
