#!/usr/bin/env bash
# Builds the macOS arm64 release binary on this Mac and packs it into dist/.
# Usage: scripts/build-macos.sh
#   OKYRA_SIGN_IDENTITY="Developer ID Application: <name> (<team>)" signs the
#   binary with the hardened runtime, so macOS can tell it is from STH Labs.
#   OKYRA_NOTARY_PROFILE=<profile> also sends it to Apple for notarization;
#   make the profile once with `xcrun notarytool store-credentials <profile>`.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
target=aarch64-apple-darwin
binary="$root/target/$target/release/okyra"

python3 -I "$root/scripts/third-party-notices.py"
CARGO_PROFILE_RELEASE_STRIP=true \
CARGO_PROFILE_RELEASE_LTO=true \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
  cargo build --manifest-path "$root/Cargo.toml" --release --locked -p okyra --target "$target"

if [[ -n "${OKYRA_SIGN_IDENTITY:-}" ]]; then
  codesign --force --options runtime --timestamp --identifier net.sthlabs.okyra \
    --sign "$OKYRA_SIGN_IDENTITY" "$binary"
  codesign --verify --strict "$binary"
fi
if [[ -n "${OKYRA_NOTARY_PROFILE:-}" ]]; then
  [[ -n "${OKYRA_SIGN_IDENTITY:-}" ]] || { echo "build-macos: notarizing needs OKYRA_SIGN_IDENTITY" >&2; exit 1; }
  upload="$(mktemp -d)/okyra.zip"
  ditto -c -k "$binary" "$upload"
  xcrun notarytool submit "$upload" --keychain-profile "$OKYRA_NOTARY_PROFILE" --wait
fi

"$root/scripts/package.sh" "$binary" "$target"
