#!/bin/bash
# Point the retention-popup-bin AUR package at a published release archive.
# AUR_SSH_KEY is the private key registered on the AUR account. Without it,
# this exits 0 so a GitHub release still counts as success.
set -euo pipefail

pkgver=${1:?pkgver}
sha256=${2:?sha256}
pkgname=retention-popup-bin

if [[ ! "$pkgver" =~ ^[0-9]+(\.[0-9]+){1,3}$ ]]; then
  echo "pkgver must look like 0.1.0" >&2
  exit 1
fi
if [[ ! "$sha256" =~ ^[0-9a-f]{64}$ ]]; then
  echo "sha256 must be 64 hex characters" >&2
  exit 1
fi
if [[ -z "${AUR_SSH_KEY:-}" ]]; then
  echo "AUR_SSH_KEY is not set. The GitHub release is published. The AUR package was not updated."
  exit 0
fi

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

install -d -m 700 "$work/ssh"
printf '%s\n' "$AUR_SSH_KEY" > "$work/ssh/aur"
chmod 600 "$work/ssh/aur"
ssh-keyscan -T 20 aur.archlinux.org > "$work/ssh/known_hosts"
export GIT_SSH_COMMAND="ssh -i $work/ssh/aur -o IdentitiesOnly=yes -o UserKnownHostsFile=$work/ssh/known_hosts"

install -d "$work/pkg"
cp "$root/packaging/PKGBUILD" "$work/pkg/PKGBUILD"
cp "$root/packaging/retention-popup.install" "$work/pkg/retention-popup.install"
sed -i "s/^pkgver=.*/pkgver=${pkgver}/" "$work/pkg/PKGBUILD"
sed -i "s/^sha256sums=.*/sha256sums=('${sha256}')/" "$work/pkg/PKGBUILD"

docker run --rm -v "$work/pkg":/pkg -w /pkg archlinux:base \
  bash -euo pipefail -c 'makepkg --printsrcinfo' > "$work/pkg/.SRCINFO"

git -c init.defaultBranch=master clone "ssh://aur@aur.archlinux.org/${pkgname}.git" "$work/repo"
git -C "$work/repo" checkout -B master
cp "$work/pkg/PKGBUILD" "$work/pkg/.SRCINFO" "$work/pkg/retention-popup.install" "$work/repo/"
git -C "$work/repo" add PKGBUILD .SRCINFO retention-popup.install
if git -C "$work/repo" diff --cached --quiet; then
  echo "AUR already has ${pkgname} ${pkgver}"
  exit 0
fi

if git -C "$work/repo" rev-parse HEAD >/dev/null 2>&1; then
  message="Update to ${pkgver}"
else
  message="Initial upload of ${pkgver}"
fi
git -C "$work/repo" \
  -c "user.name=${AUR_GIT_NAME:-talha-ash}" \
  -c "user.email=${AUR_GIT_EMAIL:-talha-ash@users.noreply.github.com}" \
  commit -m "$message"
git -C "$work/repo" push -u origin master
echo "Pushed ${pkgname} ${pkgver} to the AUR"
