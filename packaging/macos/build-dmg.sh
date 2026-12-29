#!/usr/bin/env bash
# Build a release-ready macOS .dmg with dynamically bundled FFmpeg and the
# signed release APK, then smoke-test the packaged .app binary.
# Usage: packaging/macos/build-dmg.sh [target]
#   target: aarch64-apple-darwin | x86_64-apple-darwin (default: host arch)
#
# Requires macOS + Xcode Command Line Tools + FFmpeg (Homebrew, or install-ffmpeg.sh
# with FFMPEG_PREFIX exported).
set -euo pipefail

target="${1:-}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

[[ "$(uname -s)" == "Darwin" ]] || {
  echo "macOS required (dmg bundling needs hdiutil)" >&2
  exit 1
}

apk="crates/desktop/release-resources/android/server-apk.apk"
[[ -s "$apk" ]] || {
  echo "missing staged signed APK: $apk (run scripts/stage-release-resources.sh <apk>)" >&2
  exit 1
}

ffmpeg_stage="crates/desktop/release-resources/macos"
bash packaging/macos/stage-ffmpeg.sh "$root/$ffmpeg_stage"

# Merge the staged dylib list into the release config. Resources stay relative
# to crates/desktop (the Tauri project dir); frameworks use absolute paths.
gen_config="$root/$ffmpeg_stage/tauri.release.gen.json"
node - "$root/crates/desktop/tauri.release.conf.json" "$root/$ffmpeg_stage/lib" "$gen_config" <<'JS'
const fs = require("node:fs");
const path = require("node:path");
const [basePath, libDir, outPath] = process.argv.slice(2);
const config = JSON.parse(fs.readFileSync(basePath, "utf8"));
const frameworks = fs
  .readdirSync(libDir)
  .filter((name) => name.endsWith(".dylib") && fs.lstatSync(path.join(libDir, name)).isFile())
  .sort()
  .map((name) => path.join(libDir, name));
config.bundle ??= {};
config.bundle.macOS ??= {};
config.bundle.macOS.frameworks = frameworks;
fs.writeFileSync(outPath, JSON.stringify(config, null, 2));
JS

(cd crates/desktop && npm ci)

build_args=(--features "gpu,ffmpeg" --config tauri.release.conf.json --config "$gen_config" --bundles dmg)
if [[ -n "$target" ]]; then
  build_args+=(--target "$target")
fi
(cd crates/desktop && FFMPEG_DIR="$root/$ffmpeg_stage" npm run tauri build -- "${build_args[@]}")

if [[ -n "$target" ]]; then
  bundle_dir="target/${target}/release/bundle"
else
  bundle_dir="target/release/bundle"
fi

dmg="$(find "$bundle_dir/dmg" -maxdepth 1 -name '*.dmg' -print -quit 2>/dev/null || true)"
[[ -n "$dmg" ]] || {
  echo "no .dmg under $bundle_dir/dmg" >&2
  exit 1
}

# Tauri removes bundle/macos/*.app after building the DMG, so verify the app
# from the mounted DMG — the layout users actually install.
mnt="$(mktemp -d)"
cleanup() {
  hdiutil detach "$mnt" >/dev/null 2>&1 || true
  rm -rf "$mnt"
}
trap cleanup EXIT
hdiutil attach "$dmg" -nobrowse -readonly -mountpoint "$mnt" -quiet
app="$mnt/OpenMirror.app"
[[ -d "$app/Contents/Frameworks" ]] || {
  echo "FFmpeg staging: missing $app/Contents/Frameworks" >&2
  exit 1
}
[[ -n "$(find "$app/Contents/Frameworks" -maxdepth 1 -name 'libavcodec.*.dylib' -print -quit)" ]] || {
  echo "FFmpeg staging: libavcodec dylib missing from $app/Contents/Frameworks" >&2
  exit 1
}
"$app/Contents/MacOS/openmirror-desktop" --release-smoke "$app/Contents/Resources"

mkdir -p dist
cp "$dmg" "dist/$(basename "$dmg")"
echo "macOS release dmg + smoke passed: dist/$(basename "$dmg")"
