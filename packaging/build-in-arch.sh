#!/bin/bash
# Build the release archive inside an Arch container. The binary dlopens the
# system Wayland client and Vulkan loader, and Omarchy updates glibc before
# AUR packages, so the build host is current Arch.
set -euo pipefail

pacman -Syu --noconfirm --needed base-devel rust wayland libxkbcommon pkgconf zstd

export CARGO_TARGET_DIR=/tmp/retention-target
export CARGO_TERM_COLOR=always
cargo build --locked --release
strip --strip-unneeded "$CARGO_TARGET_DIR/release/retention-popup"

stage=$(mktemp -d)
install -Dm755 "$CARGO_TARGET_DIR/release/retention-popup" "$stage/retention-popup"
install -Dm644 packaging/retention-controls.desktop "$stage/retention-controls.desktop"
install -Dm644 packaging/retention-popup.svg "$stage/retention-popup.svg"
install -Dm644 packaging/retention-popup.service "$stage/retention-popup.service"
install -Dm755 packaging/install "$stage/install"

tar -I zstd -cf retention-popup-x86_64.tar.zst -C "$stage" \
  retention-popup \
  retention-controls.desktop \
  retention-popup.svg \
  retention-popup.service \
  install
sha256sum retention-popup-x86_64.tar.zst > retention-popup-x86_64.tar.zst.sha256
rm -rf "$stage"
