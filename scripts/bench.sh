#!/usr/bin/env bash
# Run Hemoglyph startup latency, memory footprint, and event-to-render latency benchmarks.
set -euo pipefail

ROOT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)

cargo test --manifest-path "$ROOT_DIR/Cargo.toml" -p hemoglyph-conformance --test benchmarks --release -- --ignored --nocapture

if [ -x "$ROOT_DIR/bin/hemoglyph" ] && [ -x /usr/bin/time ]; then
  echo "=== Native Blood Binary Peak RSS (examples/counter.gr --headless) ==="
  if [ "$(uname -s)" = "Darwin" ]; then
    /usr/bin/time -l "$ROOT_DIR/bin/hemoglyph" run "$ROOT_DIR/examples/counter.gr" --headless >/dev/null 2>&1 \
      | grep -E "real|maximum resident set size|peak memory footprint" || true
  else
    /usr/bin/time -f "blood_binary_max_rss_kb: %M KiB\nblood_binary_wall_sec: %e s" \
      "$ROOT_DIR/bin/hemoglyph" run "$ROOT_DIR/examples/counter.gr" --headless >/dev/null
  fi
fi
