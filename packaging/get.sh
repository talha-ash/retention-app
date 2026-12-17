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

step=0
total=5
advance() {
  step=$((step + 1))
  width=24
  filled=$((step * width / total))
  rest=$((width - filled))
  hashes=$(printf '%*s' "$filled" '' | tr ' ' '#')
  dashes=$(printf '%*s' "$rest" '' | tr ' ' '-')
  printf '[%s%s] %s\n' "$hashes" "$dashes" "$1"
}

advance "Finding the latest release"
curl -fsSL "https://api.github.com/repos/${repo}/releases/latest" -o "$work/release.json"
tag=$(sed -n 's/^[[:space:]]*"tag_name":[[:space:]]*"\(v[^"]*\)".*/\1/p' "$work/release.json" | head -n 1)
if [ -z "$tag" ]; then
  echo "Could not find the latest Retention release." >&2
  exit 1
fi

base="https://github.com/${repo}/releases/download/${tag}"
advance "Downloading ${tag}"
curl -fL --progress-bar "${base}/${asset}" -o "$work/${asset}"
echo
curl -fsSL "${base}/${asset}.sha256" -o "$work/${asset}.sha256"
advance "Checking the download"
(
  cd "$work"
  sha256sum -c "${asset}.sha256"
)
advance "Unpacking"
tar -I zstd -xf "$work/${asset}" -C "$work"
advance "Installing"
"$work/install"
