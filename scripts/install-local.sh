#!/usr/bin/env bash
# Puts this checkout's okyra on this Mac: the release binary in ~/.local/bin
# and the extension in ~/.local/share/okyra/extension, which Brave loads
# unpacked. The old binary is kept as okyra-previous for a rollback. The
# running daemon is stopped only when no other agent works through it; else
# it keeps the old build until it next starts. A new daemon takes the open
# tabs back. The binary is replaced, never written over: macOS kills a
# signed binary changed in place (exit 137).
# Usage: scripts/install-local.sh
set -euo pipefail
cd "$(dirname "$0")/.."

share="$HOME/.local/share/okyra"
bin="$HOME/.local/bin/okyra"
cargo build --release --locked -p okyra
mkdir -p "$share" "$(dirname "$bin")"
if [[ -x "$bin" ]]; then cp -p "$bin" "$share/okyra-previous"; fi
if ! "$bin" stop 2>/dev/null; then
  echo "daemon kept running for other agents; it uses the new build after its next start"
fi
rm -f "$bin"
cp target/release/okyra "$bin"
codesign -s - -f "$bin"
rsync -a --delete --exclude test extension/ "$share/extension/"

# macOS: the helper app holds the Accessibility grant for desktop control.
# Its daemon is stopped so the next desktop call starts the new build.
if [[ "$(uname)" == "Darwin" ]]; then
  main_socket="${OKYRA_SOCKET:-${TMPDIR:-/tmp}/okyra.sock}"
  helper_socket="${main_socket%.sock}-helper.sock"
  OKYRA_SOCKET="$helper_socket" "$bin" stop --force >/dev/null 2>&1 || true
  # A helper macOS will not launch is not installed: desktop calls then
  # fall back to the main daemon. Gatekeeper holds a bundle built by an app
  # it does not count as a developer tool, so build from your own terminal.
  if scripts/build-helper.sh target/helper >/dev/null; then
    mkdir -p "$HOME/Applications"
    rm -rf "$HOME/Applications/Okyra Helper.app"
    cp -R "target/helper/Okyra Helper.app" "$HOME/Applications/"
    echo "installed $HOME/Applications/Okyra Helper.app; okyra doctor checks its grant"
  else
    echo "Okyra Helper.app did not launch here; run scripts/install-local.sh from your own terminal" >&2
  fi
fi
echo "installed $("$bin" --version) from $(git rev-parse --short HEAD)"
echo "reload the okyra card on brave://extensions if extension/ changed"
