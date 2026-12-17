#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# Usage: build.sh [firefox|chromium]   (default: firefox -> dist/, chromium -> dist-chromium/)
TARGET="${1:-firefox}"
case "${TARGET}" in
  firefox)
    DIST_DIR="${SCRIPT_DIR}/dist"
    MANIFEST_SRC="${SCRIPT_DIR}/manifest.json"
    ;;
  chromium)
    DIST_DIR="${SCRIPT_DIR}/dist-chromium"
    MANIFEST_SRC="${SCRIPT_DIR}/manifest.chromium-mv3.json"
    ;;
  *)
    echo "usage: $0 [firefox|chromium]" >&2
    exit 2
    ;;
esac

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

rm -rf "${DIST_DIR}"
mkdir -p "${DIST_DIR}/lib"
cp "${MANIFEST_SRC}" "${DIST_DIR}/manifest.json"
cp "${SCRIPT_DIR}/lib/"*.js "${DIST_DIR}/lib/"
cp "${SCRIPT_DIR}/background.js" \
   "${SCRIPT_DIR}/content.js" \
   "${SCRIPT_DIR}/content.css" \
   "${SCRIPT_DIR}/popup.html" \
   "${SCRIPT_DIR}/popup.js" \
   "${DIST_DIR}/"
cp "${TARGET_DIR}/wasm32-unknown-unknown/release/grammarcraft_wasm.wasm" \
   "${DIST_DIR}/grammarcraft_wasm.wasm"

if [ "${TARGET}" = "firefox" ] && command -v node >/dev/null 2>&1; then
  node "${SCRIPT_DIR}/smoke-test.mjs"
fi

echo "Built unpacked extension at ${DIST_DIR}"
