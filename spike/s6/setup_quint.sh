#!/bin/bash
# Installs the pinned Quint, its trace generator and Apalache (which contains TLC) into $1.
# Quint would download the last two by itself, but without checking a digest.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
home=$1
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64)  triple=x86_64-unknown-linux-gnu;  digest=774020b648a887f511d040fd564a8223c62a996b80f8dc50ea24d8630235be51 ;;
  Linux-aarch64) triple=aarch64-unknown-linux-gnu; digest=bba4edec6fc51a0491cc54add445b7204819cbcb013bd32222f5e97c00f126ef ;;
  Darwin-arm64)  triple=aarch64-apple-darwin;      digest=cc016a73031f8717f7c7b9f2a54eb21b15d58b2a1f1ee7f1750a225e00a76672 ;;
  *) echo "unsupported platform" >&2; exit 1 ;;
esac
fetch() { # url digest dir
  mkdir -p "$3"
  curl -fsSL "$1" -o "$3/download.tgz"
  echo "$2  $3/download.tgz" | shasum -a 256 -c - >/dev/null
  tar -xzf "$3/download.tgz" -C "$3"
  rm "$3/download.tgz"
}
releases=https://github.com
[ -x "$home/rust-evaluator-v0.8.0/quint_evaluator" ] || fetch \
  "$releases/quint-co/quint/releases/download/evaluator/v0.8.0/quint_evaluator-$triple.tar.gz" \
  "$digest" "$home/rust-evaluator-v0.8.0"
[ -d "$home/apalache-dist-0.62.4/apalache" ] || fetch \
  "$releases/apalache-mc/apalache/releases/download/v0.62.4/apalache.tgz" \
  8ac8488422c30d552735bae11b92a2d014d8e02e8608702acc08f9a2d8a9abb2 "$home/apalache-dist-0.62.4"
npm ci --prefix "$here/spec" --ignore-scripts --no-audit --no-fund
