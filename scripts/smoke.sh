#!/usr/bin/env bash
# Smoke test of a built okyra binary against a real Chromium: version, then
# one plan over the engine fixtures (login, snapshot, each). Uses its own
# socket and stops the daemon it started.
# Usage: scripts/smoke.sh <okyra binary> [fixtures dir]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
okyra="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
fixtures="$(cd "${2:-$root/crates/okyra-engine/tests/fixtures}" && pwd)"
work="$(mktemp -d)"
export OKYRA_SOCKET="$work/okyra.sock"
trap '"$okyra" stop >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

"$okyra" version

cat > "$work/plan.json" <<JSON
{ "steps": [
  { "action": "goto", "url": "file://$fixtures/login.html" },
  { "action": "snapshot", "name": "snap" },
  { "action": "type", "target": "#user", "text": "ana@example.com" },
  { "action": "type", "target": "#pass", "text": "hunter2" },
  { "action": "click", "target": "button \"Log in\"" },
  { "action": "text", "target": "#hello", "name": "greeting" },
  { "action": "text", "target": ".balance", "name": "balance" },
  { "action": "goto", "url": "file://$fixtures/people.html" },
  { "action": "click", "target": "#search" },
  { "action": "each", "target": "#results", "name": "people",
    "steps": [{ "action": "text", "target": "#office", "name": "office" }] }
] }
JSON

out="$("$okyra" run "$work/plan.json")"
echo "$out"
for want in '"ok": *true' 'textbox \\"Email\\"' 'Welcome ana@example.com' '€1,240' '"office": *"Athens"' '"office": *"Madrid"'; do
  if ! grep -Eq "$want" <<<"$out"; then
    echo "smoke: missing $want" >&2
    exit 1
  fi
done
echo "smoke: ok"
