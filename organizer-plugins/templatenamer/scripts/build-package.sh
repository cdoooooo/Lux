#!/usr/bin/env bash
# Build the templatenamer release binary and package a Hexgate plugin zip archive.
# Usage (on Linux x86_64):
#   bash organizer-plugins/templatenamer/scripts/build-package.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATE_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
BIN_NAME="hexgate-organizer-templatenamer"
VERSION="$(sed -n 's/^version = "\(.*\)"$/\1/p' "${CRATE_DIR}/Cargo.toml" | head -1)"
VERSION="${VERSION:-1.0.0}"

cd "${CRATE_DIR}"
if [ -f Cargo.lock ]; then
  cargo build --release --locked --bin "${BIN_NAME}"
else
  cargo build --release --bin "${BIN_NAME}"
fi

DIST_DIR="${CRATE_DIR}/dist"
STAGE_DIR="${CRATE_DIR}/target/pkg-stage"
mkdir -p "${DIST_DIR}" "${STAGE_DIR}"
cp "${CRATE_DIR}/target/release/${BIN_NAME}" "${STAGE_DIR}/${BIN_NAME}"
chmod 755 "${STAGE_DIR}/${BIN_NAME}"
cat > "${STAGE_DIR}/manifest.json" <<EOF
{
  "version": "${VERSION}",
  "runtime": {
    "entrypoint": "${BIN_NAME}"
  }
}
EOF

PKG_PATH="${DIST_DIR}/templatenamer-${VERSION}-linux-x86_64.zip"
rm -f "${PKG_PATH}"
(cd "${STAGE_DIR}" && zip -q -9 "${PKG_PATH}" "${BIN_NAME}" "manifest.json")
echo "Packaged: ${PKG_PATH}"
sha256sum "${PKG_PATH}"
