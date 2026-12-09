#!/bin/sh
# Download the latest Retention release and install or update it.
set -eu

repo="talha-ash/retention-app"
asset="retention-popup-x86_64.tar.zst"

if ! command -v curl >/dev/null 2>&1; then
  echo "curl is required" >&2
  exit 1
fi
if ! command -v zstd >/dev/null 2>&1; then
  echo "zstd is required" >&2
  exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

curl -fsSL "https://api.github.com/repos/${repo}/releases/latest" -o "$work/release.json"
tag=$(sed -n 's/^[[:space:]]*"tag_name":[[:space:]]*"\(v[^"]*\)".*/\1/p' "$work/release.json" | head -n 1)
if [ -z "$tag" ]; then
  echo "Could not find the latest Retention release." >&2
  exit 1
fi

base="https://github.com/${repo}/releases/download/${tag}"
curl -fsSL "${base}/${asset}" -o "$work/${asset}"
curl -fsSL "${base}/${asset}.sha256" -o "$work/${asset}.sha256"
(
  cd "$work"
  sha256sum -c "${asset}.sha256"
)
tar -I zstd -xf "$work/${asset}" -C "$work"
"$work/install"
