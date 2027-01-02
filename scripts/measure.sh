#!/usr/bin/env bash
# The measurements of the plan, 7.4, on this computer and this commit, as Markdown: times and
# memory from the `budget_report_` tests of a release build, and the sizes of what is built.
# No limit is checked. Run it on a quiet computer. Usage: scripts/measure.sh
set -euo pipefail
cd "$(dirname "$0")/.."
. scripts/toolchain.sh
export CARGO_TARGET_DIR=target/measure

said=$(mktemp)
trap 'rm -f "$said"' EXIT
# As the release, but the proxy may have its made-up outside, which it refuses without this.
measured=(--config 'profile.measure.inherits="release"'
  --config 'profile.measure.package.piecrust-proxy.debug-assertions=true'
  --config 'profile.measure.package.piecrust-proxy.overflow-checks=false')
cargo build "${measured[@]}" --profile measure --locked -p piecrust-session --examples >&2
cargo nextest run "${measured[@]}" --cargo-profile measure --locked -p piecrust-session \
  -p piecrust-tui -p piecrust-gui -p piecrust-boundary -p piecrust-proxy -p piecrust-sandbox \
  -E 'test(budget_report_)' --no-capture 2>&1 | tee "$said" >&2
grep -q '^measure: ' "$said" || {
  echo "measure: no test said a number" >&2
  exit 1
}
cargo build --release --locked -p piecrust-tui -p piecrust-gui -p piecrust-session -p piecrust-sandbox >&2

echo "commit $(git rev-parse HEAD), $(uname -sm), $versions, load: $(uptime | sed 's/.*load averages*: //')"
echo
sed -n 's/^measure: /- /p' "$said"
for program in piecrust piecrust-gui piecrust-session piecrust-inside; do
  echo "- $program, release build: $(wc -c <"$CARGO_TARGET_DIR/release/$program" | tr -d ' ') bytes"
done
if [ "$(uname -s)" = Darwin ]; then
  scripts/bundle-macos.sh target/measure/bundle >&2
  app=target/measure/bundle/PieCrust.app
  echo "- PieCrust.app: $(du -sk "$app" | cut -f1) KiB"
  for program in "$app"/Contents/MacOS/*; do
    echo "- ${program#"$app/"}, stripped: $(wc -c <"$program" | tr -d ' ') bytes"
  done
fi
