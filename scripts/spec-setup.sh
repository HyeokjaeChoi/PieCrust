#!/usr/bin/env bash
# Fetches what Quint would download by itself without checking a digest: its trace generator
# and Apalache, which contains TLC. Each file is pinned by SHA-256. Prints the directory to
# export as QUINT_HOME. Quint itself comes from pnpm-lock.yaml:
#   pnpm install --frozen-lockfile --filter @piecrust/specs
# Usage: spec-setup.sh [dir]
set -euo pipefail
cd "$(dirname "$0")/.."
home=${1:-$PWD/target/quint}
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) triple=x86_64-unknown-linux-gnu digest=774020b648a887f511d040fd564a8223c62a996b80f8dc50ea24d8630235be51 ;;
  Linux-aarch64) triple=aarch64-unknown-linux-gnu digest=bba4edec6fc51a0491cc54add445b7204819cbcb013bd32222f5e97c00f126ef ;;
  Darwin-arm64) triple=aarch64-apple-darwin digest=cc016a73031f8717f7c7b9f2a54eb21b15d58b2a1f1ee7f1750a225e00a76672 ;;
  *)
    echo "spec-setup: no pinned trace generator for $(uname -s)-$(uname -m)" >&2
    exit 1
    ;;
esac

fetch() { # url sha256 dir
  local archive
  archive=$(mktemp)
  curl -fsSL --retry 3 "$1" -o "$archive"
  echo "$2  $archive" | shasum -a 256 -c - >/dev/null
  mkdir -p "$3"
  tar -xzf "$archive" -C "$3"
  rm "$archive"
}

# Published 2026-11-22 and 2026-10-12. Quint 0.35.0 looks for exactly these two directories.
[ -x "$home/rust-evaluator-v0.8.0/quint_evaluator" ] || fetch \
  "https://github.com/quint-co/quint/releases/download/evaluator/v0.8.0/quint_evaluator-$triple.tar.gz" \
  "$digest" "$home/rust-evaluator-v0.8.0"
[ -d "$home/apalache-dist-0.62.4/apalache" ] || fetch \
  "https://github.com/apalache-mc/apalache/releases/download/v0.62.4/apalache.tgz" \
  8ac8488422c30d552735bae11b92a2d014d8e02e8608702acc08f9a2d8a9abb2 "$home/apalache-dist-0.62.4"
echo "$home"
