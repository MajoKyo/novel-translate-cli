#!/bin/sh
# Build and install the native executable from this checkout.
set -eu
SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_DIR=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
DEST_DIR=${NOVEL_TRANSLATE_INSTALL_DIR:-"$HOME/.local/bin"}

# Cargo installs under bin/. Stage the result before copying to the user-selected directory.
STAGING_DIR=$(mktemp -d)
trap 'rm -rf -- "$STAGING_DIR"' EXIT
cd "$REPO_DIR"
cargo install --locked --path apps/novel-translate --bin novel-translate-cli --root "$STAGING_DIR"

mkdir -p "$DEST_DIR"
install -m 755 "$STAGING_DIR/bin/novel-translate-cli" "$DEST_DIR/novel-translate-cli"
printf 'Installed %s\n' "$DEST_DIR/novel-translate-cli"
printf 'Run: "%s"\n' "$DEST_DIR/novel-translate-cli"
