#!/usr/bin/env bash
# Packs okyra as a Claude Desktop extension (dist/okyra-<version>.mcpb), the
# double click install that also makes okyra's tools reach Cowork.
# A .mcpb is a zip: manifest.json, icon.png and the binary under server/.
# The tool list in the manifest is read from the binary itself.
# Usage: scripts/build-mcpb.sh [path to a built okyra binary]
#   With no path it runs scripts/build-macos.sh first.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)"
binary="${1:-}"
if [[ -z "$binary" ]]; then
  "$root/scripts/build-macos.sh"
  binary="$root/target/aarch64-apple-darwin/release/okyra"
fi

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/server"
cp "$binary" "$stage/server/okyra"
cp "$root/brand/exports/avatar-400.png" "$stage/icon.png"
cp "$root/LICENSE" "$root/NOTICE" "$root/THIRD-PARTY-NOTICES" "$stage/"

# Ask the binary for its tools over MCP. A private socket keeps this from
# starting or touching a daemon someone already runs.
tools="$stage/tools.jsonl"
{
  printf '%s\n' \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"build-mcpb","version":"0"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
  sleep 2
} | OKYRA_SOCKET="$stage/okyra.sock" "$stage/server/okyra" mcp > "$tools"

python3 -I - "$root/mcpb/manifest.json" "$tools" "$version" "$stage/manifest.json" <<'PY'
import json, sys
template, tools_path, version, out = sys.argv[1:]
manifest = json.load(open(template))
manifest["version"] = version
for line in open(tools_path):
    reply = json.loads(line)
    if reply.get("id") == 2:
        manifest["tools"] = [
            {"name": t["name"], "description": t["description"].split(". ")[0].rstrip(".") + "."}
            for t in reply["result"]["tools"]
        ]
if not manifest["tools"]:
    sys.exit("build-mcpb: okyra mcp listed no tools")
json.dump(manifest, open(out, "w"), indent=2)
PY
rm "$tools"

out="$root/dist/okyra-$version.mcpb"
mkdir -p "$root/dist"
rm -f "$out"
(cd "$stage" && COPYFILE_DISABLE=1 zip -q -X -r "$out" manifest.json icon.png server LICENSE NOTICE THIRD-PARTY-NOTICES)
(cd "$root/dist" && shasum -a 256 "okyra-$version.mcpb" > "okyra-$version.mcpb.sha256")
echo "$out"
