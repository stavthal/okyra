#!/usr/bin/env bash
# Packs one release binary into dist/okyra-<version>-<target>.tar.gz with
# LICENSE, NOTICE, README.md, SKILL.md (the agent skill) and THIRD-PARTY-NOTICES,
# and records its sha256.
# Usage: scripts/package.sh <path to okyra binary> <target triple>
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
binary="$1"
target="$2"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
name="okyra-$version-$target"

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/$name"
cp "$binary" "$stage/$name/okyra"
cp "$root/LICENSE" "$root/NOTICE" "$root/README.md" "$root/skills/okyra/SKILL.md" "$root/THIRD-PARTY-NOTICES" \
  "$stage/$name/"

mkdir -p "$root/dist"
# Root owner and no extended attributes, so the tarball does not carry the
# build user or macOS metadata. bsdtar (macOS) and GNU tar spell it apart.
if tar --version | grep -q bsdtar; then
  owner=(--uid 0 --gid 0 --uname root --gname root --no-mac-metadata)
else
  owner=(--owner 0 --group 0)
fi
COPYFILE_DISABLE=1 tar -C "$stage" -czf "$root/dist/$name.tar.gz" --no-xattrs "${owner[@]}" "$name"
(cd "$root/dist" && shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256")
echo "dist/$name.tar.gz $(wc -c < "$root/dist/$name.tar.gz" | tr -d ' ') bytes"
