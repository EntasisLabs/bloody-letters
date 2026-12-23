#!/usr/bin/env bash
# Run all Rust conformance tests, Blood headless tests, and clean-environment Grapheme install verification.
set -euo pipefail

ROOT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)

echo "=== 0. C11 ABI header layout check ==="
CC_BIN="${BLOOD_CC:-clang}"
"$CC_BIN" -std=c11 -Wall -Wextra -Werror -fsyntax-only "$ROOT_DIR/include/abi_check.c"
echo "ok: include/hemoglyph_abi.h C11 layout assertions"

echo "=== 1. Blood check & headless tests ==="
(
  cd "$ROOT_DIR/blood"
  blood check
  blood test
)

echo "=== 2. Rust conformance & grapheme-ui parity tests ==="
cargo test --manifest-path "$ROOT_DIR/Cargo.toml" -p hemoglyph-conformance --test conformance -- --test-threads=1

echo "=== 3. Clean-environment Grapheme capability installation & E2E verification ==="
if ! command -v grapheme >/dev/null 2>&1; then
  echo "SKIP: grapheme CLI not found on PATH" >&2
  exit 0
fi

"$ROOT_DIR/scripts/pack.sh"

TMP_ENV=$(mktemp -d)
trap 'rm -rf "$TMP_ENV"' EXIT

export GRAPHEME_HOME="$TMP_ENV/grapheme-home"
mkdir -p "$GRAPHEME_HOME" "$TMP_ENV/work"

ARCHIVE=$(awk '{print $2}' "$ROOT_DIR/dist/SHA256SUMS")
SHA256=$(awk '{print $1}' "$ROOT_DIR/dist/SHA256SUMS")

echo "[clean-env] installing $ARCHIVE into fresh GRAPHEME_HOME=$GRAPHEME_HOME..."
grapheme install "$ROOT_DIR/dist/$ARCHIVE" --sha256 "$SHA256"

echo "[clean-env] scaffolding starter app with 'grapheme hemoglyph init my-app'..."
(
  cd "$TMP_ENV/work"
  grapheme hemoglyph init my-app
  test -f my-app/grapheme.toml
  test -f my-app/app.gr

  echo "[clean-env] running 'grapheme hemoglyph my-app run --headless'..."
  OUT_INIT=$(grapheme hemoglyph my-app run --headless)
  echo "$OUT_INIT"
  echo "$OUT_INIT" | grep -q '"revision":0'

  echo "[clean-env] running inside project dir with action dispatch..."
  cd my-app
  OUT_ACT=$(grapheme hemoglyph run --headless --action 'CounterView/actions/increment#click@1' --action 'CounterView/actions/add_five#click@1')
  echo "$OUT_ACT"
  echo "$OUT_ACT" | grep -q '"revision":2'
  echo "$OUT_ACT" | grep -q '"count":6'

  echo "[clean-env] running 'grapheme hemoglyph build --emit-blood'..."
  grapheme hemoglyph build --emit-blood
  test -s dist/app.artifact.json
  test -s dist/hemoglyph.manifest.json
  test -s dist/generated_view.blood

  echo "[clean-env] verifying 'grapheme compile' auto-discovers Hemoglyph's element catalog..."
  grapheme compile app.gr --emit view-ir >/dev/null
)

echo "=== ALL HEMOGLYPH TESTS & CLEAN-ENVIRONMENT VERIFICATION PASSED ==="
