#!/usr/bin/env bash
# Copies this repo's committed HEAD into the public checkout of
# stavthal/okyra, without the paths in .publicignore, and commits it there.
# It never pushes: review the commit, then push it yourself.
# Usage: scripts/publish-public.sh "<commit message>" [public checkout]
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
msg="${1:?usage: scripts/publish-public.sh \"<commit message>\" [public checkout]}"
pub="${2:-$root/../okyra-public}"

if ! git -C "$pub" remote get-url origin 2>/dev/null | grep -q 'stavthal/okyra\(\.git\)\?$'; then
  echo "publish: $pub is not a checkout of stavthal/okyra" >&2
  exit 1
fi
if [ -n "$(git -C "$pub" status --porcelain)" ]; then
  echo "publish: $pub has uncommitted changes" >&2
  exit 1
fi
command -v gitleaks >/dev/null || { echo "publish: install gitleaks first" >&2; exit 1; }

tree="$(mktemp -d)"
trap 'rm -rf "$tree"' EXIT
git -C "$root" archive HEAD | tar -x -C "$tree"
while IFS= read -r path; do
  case "$path" in '' | '#'*) continue ;; esac
  rm -rf "${tree:?}/$path"
done <"$root/.publicignore"

rsync -a --delete --exclude .git "$tree/" "$pub/"
# Run inside the checkout so .gitleaksignore paths match.
(cd "$pub" && gitleaks dir . --redact --no-banner)

git -C "$pub" add -A
if git -C "$pub" diff --cached --quiet; then
  echo "publish: public tree already matches HEAD, nothing to commit"
  exit 0
fi
git -C "$pub" commit -q -m "$msg"
git -C "$pub" show --stat --format='%h %s' HEAD
echo "publish: review it, then: git -C $pub push origin main"
