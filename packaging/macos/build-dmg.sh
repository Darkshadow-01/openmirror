#!/usr/bin/env bash
# Build a macOS .dmg and its SHA-256 checksum.
# Usage: packaging/macos/build-dmg.sh [target]
#   target: aarch64-apple-darwin | x86_64-apple-darwin (default: host arch)
#
# Requires macOS + Xcode Command Line Tools. Builds are unsigned here;
# signing/notarization needs the Developer ID secrets — see README.md.
set -euo pipefail

target="${1:-}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

[[ "$(uname -s)" == "Darwin" ]] || {
  echo "macOS required (dmg bundling needs hdiutil)" >&2
  exit 1
}

(cd crates/desktop && npm ci)

bundle_args=(--bundles dmg)
if [[ -n "$target" ]]; then
  bundle_args+=(--target "$target")
fi
(cd crates/desktop && npm run tauri build -- "${bundle_args[@]}")

if [[ -n "$target" ]]; then
  dmg_dir="target/${target}/release/bundle/dmg"
else
  dmg_dir="target/release/bundle/dmg"
fi
dmg="$(find "$dmg_dir" -maxdepth 1 -name '*.dmg' -print -quit 2>/dev/null || true)"
[[ -n "$dmg" ]] || {
  echo "no .dmg under $dmg_dir" >&2
  exit 1
}

mkdir -p dist
cp "$dmg" "dist/$(basename "$dmg")"
scripts/generate-checksums.sh dist
