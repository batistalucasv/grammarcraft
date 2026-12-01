#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DIST_DIR="${SCRIPT_DIR}/dist"

TARGET_DIR="$(
  cargo metadata --format-version=1 --no-deps --manifest-path "${SCRIPT_DIR}/wasm/Cargo.toml" \
    | tr ',' '\n' \
    | grep '"target_directory"' \
    | head -n1 \
    | cut -d'"' -f4
)"

cargo build \
  --manifest-path "${SCRIPT_DIR}/wasm/Cargo.toml" \
  --target wasm32-unknown-unknown \
  --release

mkdir -p "${DIST_DIR}"
cp "${SCRIPT_DIR}/manifest.json" \
   "${SCRIPT_DIR}/background.js" \
   "${SCRIPT_DIR}/content.js" \
   "${SCRIPT_DIR}/content.css" \
   "${SCRIPT_DIR}/popup.html" \
   "${SCRIPT_DIR}/popup.js" \
   "${DIST_DIR}/"
cp "${TARGET_DIR}/wasm32-unknown-unknown/release/grammarcraft_wasm.wasm" \
   "${DIST_DIR}/grammarcraft_wasm.wasm"

if command -v node >/dev/null 2>&1; then
  node "${SCRIPT_DIR}/smoke-test.mjs"
fi

echo "Built unpacked extension at ${DIST_DIR}"
