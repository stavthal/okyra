#!/usr/bin/env bash
# Builds Okyra Helper.app around the release okyra binary and signs it, so
# macOS keeps its Accessibility grant across rebuilds: TCC ties the grant
# to the bundle id plus the signing certificate, not to the file's hash.
#
# Signing identity: OKYRA_SIGN_IDENTITY, else "Okyra Local Signing" from
# scripts/make-signing-cert.sh (owner decision 2026-11-20: self signed
# until B8), else ad hoc. Ad hoc works, but the grant then drops on every
# rebuild and the script says so. An Apple issued certificate is not used:
# Gatekeeper then wants notarization and holds the app at launch.
# Usage: scripts/build-helper.sh [out_dir]   (default target/helper)
set -euo pipefail
cd "$(dirname "$0")/.."

out="${1:-target/helper}"
app="$out/Okyra Helper.app"
cargo build --release --locked -p okyra
version="$(target/release/okyra --version | awk '{print $2}')"

# A fresh copy for each signing attempt: macOS refuses to re-sign a file
# it has already killed once.
assemble() {
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS"
  cp target/release/okyra "$app/Contents/MacOS/okyra-helper"
  cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>net.sthlabs.okyra.helper</string>
  <key>CFBundleName</key><string>Okyra Helper</string>
  <key>CFBundleDisplayName</key><string>Okyra Helper</string>
  <key>CFBundleExecutable</key><string>okyra-helper</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><true/>
  <key>NSAccessibilityUsageDescription</key>
  <string>okyra reads and presses controls in the apps your agents work in.</string>
</dict>
</plist>
PLIST
}

# macOS may kill or hold a signed binary at launch, so each signature is
# tried by running it, with a 10 second limit.
runs() {
  "$app/Contents/MacOS/okyra-helper" --version >/dev/null 2>&1 &
  local pid=$! i
  for i in $(seq 100); do
    kill -0 "$pid" 2>/dev/null || { wait "$pid"; return; }
    sleep 0.1
  done
  kill -9 "$pid" 2>/dev/null
  return 1
}

candidates=()
if [[ -n "${OKYRA_SIGN_IDENTITY:-}" ]]; then
  candidates=("$OKYRA_SIGN_IDENTITY")
else
  if security find-certificate -c "Okyra Local Signing" >/dev/null 2>&1; then
    candidates=("Okyra Local Signing")
  fi
fi

for identity in "${candidates[@]+"${candidates[@]}"}"; do
  assemble
  codesign --force --sign "$identity" --identifier net.sthlabs.okyra.helper "$app" 2>/dev/null || continue
  if runs; then
    echo "signed $app with $(codesign -dv "$app" 2>&1 | grep -m1 '^Authority=' | cut -d= -f2)"
    exit 0
  fi
done

assemble
codesign --force --sign - --identifier net.sthlabs.okyra.helper "$app"
if ! runs; then
  echo "macOS did not let $app run (spctl: $(spctl --assess --type execute "$app" 2>&1 | tail -1))" >&2
  exit 1
fi
echo "signed $app ad hoc: the Accessibility grant drops on every rebuild" >&2
