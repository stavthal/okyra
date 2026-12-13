#!/usr/bin/env bash
# The local gate before a push to main: format, lint, tests. The same checks
# as the linux workflow, on this Mac. A test that skips for lack of Chromium
# counts as a failure, so a green run means every test ran.
# Usage: scripts/check.sh
set -euo pipefail
cd "$(dirname "$0")/.."

cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
cargo test --locked -- --nocapture >"$log" 2>&1 || { tail -40 "$log"; exit 1; }
if grep -q "skipped: no Chromium" "$log"; then
  echo "check: a test skipped for lack of Chromium; set OKYRA_CHROME" >&2
  exit 1
fi
grep "^test result:" "$log" | awk '{p+=$4; f+=$6} END {print "check: " p " passed, " f " failed"}'
