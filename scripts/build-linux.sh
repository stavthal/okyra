#!/usr/bin/env bash
# Builds static Linux release binaries (x86_64 and aarch64, musl) inside a
# rust:1-bookworm container and packs them into dist/. Needs docker.
# Usage: scripts/build-linux.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
image="${OKYRA_BUILD_IMAGE:-rust:1-bookworm}"
targets=(x86_64-unknown-linux-musl aarch64-unknown-linux-musl)

python3 -I "$root/scripts/third-party-notices.py"

# Named volumes keep the registry and build cache between runs, and keep the
# Linux target dir off the host file system, which is slow through docker.
docker run --rm \
  -v "$root:/src:ro" \
  -v okyra-cargo-registry:/usr/local/cargo/registry \
  -v okyra-linux-target:/target \
  -v "$root/dist:/out" \
  -e CARGO_TARGET_DIR=/target \
  -e CARGO_PROFILE_RELEASE_STRIP=true \
  -e CARGO_PROFILE_RELEASE_LTO=true \
  -e CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
  -w /src \
  "$image" bash -euo pipefail -c '
    # musl links fully static with the C compiler as linker; the cross arch
    # one comes from Debian.
    case "$(uname -m)" in
      aarch64) cross=x86_64; pkg=gcc-x86-64-linux-gnu ;;
      x86_64) cross=aarch64; pkg=gcc-aarch64-linux-gnu ;;
    esac
    apt-get update -qq && apt-get install -y -qq "$pkg" >/dev/null
    export CARGO_TARGET_$(echo "$cross" | tr a-z A-Z)_UNKNOWN_LINUX_MUSL_LINKER="$cross-linux-gnu-gcc"
    for t in '"${targets[*]}"'; do
      rustup target add "$t" >/dev/null
      cargo build --release --locked -p okyra --target "$t"
      cp "/target/$t/release/okyra" "/out/okyra-$t"
    done
    rustc --version
  '

for t in "${targets[@]}"; do
  "$root/scripts/package.sh" "$root/dist/okyra-$t" "$t"
  rm "$root/dist/okyra-$t"
done
