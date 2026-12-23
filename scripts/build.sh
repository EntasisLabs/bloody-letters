#!/usr/bin/env bash
# Build the Hemoglyph Rust C ABI staticlib and the native Blood capability binary.
set -euo pipefail

ROOT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
OS=$(uname -s | tr '[:upper:]' '[:lower:]')
ARCH=$(uname -m)
case "$ARCH" in
  x86_64|amd64) ARCH="x86_64" ;;
  arm64|aarch64) ARCH="arm64" ;;
esac

echo "[hemoglyph] building Rust C ABI bridge (release)..."
cargo build --manifest-path "$ROOT_DIR/Cargo.toml" --release -p hemoglyph-bridge

mkdir -p "$ROOT_DIR/blood/packages/hemoglyph_ffi/native"
cp "$ROOT_DIR/target/release/libhemoglyph_bridge.a" "$ROOT_DIR/blood/packages/hemoglyph_ffi/native/libhemoglyph_bridge.a"
cp "$ROOT_DIR/include/hemoglyph_abi.h" "$ROOT_DIR/blood/packages/hemoglyph_ffi/native/hemoglyph_abi.h"

OUT_BIN="$ROOT_DIR/bin/hemoglyph-${OS}-${ARCH}"
echo "[hemoglyph] building Blood native binary -> ${OUT_BIN}..."
(
  cd "$ROOT_DIR/blood"
  blood pkg lock
  blood check
  blood build hemoglyph_app.main -o "$OUT_BIN"
)
chmod +x "$ROOT_DIR/bin/hemoglyph" "$OUT_BIN"
echo "[hemoglyph] built successfully: $(ls -lh "$OUT_BIN" | awk '{print $5, $9}')"
