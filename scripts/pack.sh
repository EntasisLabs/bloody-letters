#!/usr/bin/env bash
# Package Hemoglyph into a SHA-256 verified capability tarball for `grapheme install`.
set -euo pipefail

ROOT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
VERSION=$(sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$ROOT_DIR/capability.json" | head -1)
OS=$(uname -s | tr '[:upper:]' '[:lower:]')
ARCH=$(uname -m)
case "$ARCH" in
  x86_64|amd64) ARCH="x86_64" ;;
  arm64|aarch64) ARCH="arm64" ;;
esac

BIN_NAME="hemoglyph-${OS}-${ARCH}"
if [ ! -x "$ROOT_DIR/bin/$BIN_NAME" ]; then
  echo "hemoglyph: expected built binary at bin/$BIN_NAME; run ./scripts/build.sh first" >&2
  exit 1
fi

DIST_DIR="$ROOT_DIR/dist"
STAGE_DIR=$(mktemp -d)
trap 'rm -rf "$STAGE_DIR"' EXIT

PKG_DIR="$STAGE_DIR/hemoglyph-${VERSION}"
mkdir -p "$PKG_DIR/bin" "$PKG_DIR/catalog" "$PKG_DIR/templates"

cp "$ROOT_DIR/capability.json" "$PKG_DIR/capability.json"
cp "$ROOT_DIR/README.md" "$PKG_DIR/README.md" 2>/dev/null || true
cp -R "$ROOT_DIR/catalog/." "$PKG_DIR/catalog/"
cp -R "$ROOT_DIR/templates/." "$PKG_DIR/templates/"
cp "$ROOT_DIR/bin/hemoglyph" "$PKG_DIR/bin/hemoglyph"
cp "$ROOT_DIR/bin/$BIN_NAME" "$PKG_DIR/bin/$BIN_NAME"
chmod +x "$PKG_DIR/bin/hemoglyph" "$PKG_DIR/bin/$BIN_NAME"

mkdir -p "$DIST_DIR"
ARCHIVE="hemoglyph-${VERSION}-${OS}-${ARCH}.tar.gz"
tar -czf "$DIST_DIR/$ARCHIVE" -C "$STAGE_DIR" "hemoglyph-${VERSION}"

(
  cd "$DIST_DIR"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$ARCHIVE" > SHA256SUMS
  else
    shasum -a 256 "$ARCHIVE" > SHA256SUMS
  fi
)

echo "[hemoglyph] packed $DIST_DIR/$ARCHIVE"
cat "$DIST_DIR/SHA256SUMS"
