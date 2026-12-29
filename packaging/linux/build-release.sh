#!/usr/bin/env bash
# Build a release-ready Linux desktop bundle with FFmpeg + bundled signed APK,
# then smoke-test the raw binary, .deb and AppImage outputs.
# Run on Linux with release deps installed (see .github/actions/linux-deps).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

apk="crates/desktop/release-resources/android/server-apk.apk"
[[ -s "$apk" ]] || {
  echo "missing staged signed APK: $apk (run scripts/stage-release-resources.sh <apk>)" >&2
  exit 1
}

# Resolve FFmpeg from the bundled resource directory so the .deb/AppImage are
# independent of the installed distro FFmpeg soname.
export RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=-Wl,-rpath,\$ORIGIN/../lib/OpenMirror/ffmpeg"
# Tauri's AppImage bundler runs linuxdeploy as an AppImage; extract-and-run
# avoids requiring FUSE/libfuse2 on CI runners and in rootless containers.
export APPIMAGE_EXTRACT_AND_RUN=1

# Build the FFmpeg-enabled binary first so its linked libraries can be staged.
(cd crates/desktop && npm ci && npm run tauri build -- \
  --features "gpu,ffmpeg" \
  --config tauri.release.conf.json \
  --no-bundle)
bash packaging/linux/stage-ffmpeg.sh target/release/openmirror-desktop

gen_config="$root/crates/desktop/release-resources/linux/tauri.release.gen.json"
node - "$root/crates/desktop/tauri.release.conf.json" "$gen_config" <<'JS'
const fs = require("node:fs");
const [basePath, outPath] = process.argv.slice(2);
const config = JSON.parse(fs.readFileSync(basePath, "utf8"));
config.bundle.resources["release-resources/linux/ffmpeg/*.so*"] = "ffmpeg";
fs.writeFileSync(outPath, JSON.stringify(config, null, 2));
JS

(cd crates/desktop && npm run tauri build -- \
  --features "gpu,ffmpeg" \
  --config tauri.release.conf.json \
  --config "$gen_config" \
  --bundles deb,appimage)

# Raw release binary + resources copied beside it by tauri-build.
./target/release/openmirror-desktop --release-smoke target/release

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# Packaged .deb: bundled FFmpeg libs via RUNPATH, bundled APK and real decode.
deb="$(find "$root/target/release/bundle/deb" -maxdepth 1 -name '*.deb' -print -quit)"
[[ -f "$deb" ]] || {
  echo "no .deb produced under target/release/bundle/deb" >&2
  exit 1
}
dpkg-deb -f "$deb" Depends | grep -q 'ffmpeg' || {
  echo "$deb does not depend on the ffmpeg runtime package" >&2
  exit 1
}
dpkg-deb -x "$deb" "$tmp/deb"
readelf -d "$tmp/deb/usr/bin/openmirror-desktop" | grep -F '$ORIGIN/../lib/OpenMirror/ffmpeg' >/dev/null || {
  echo "$deb binary lacks the bundled-FFmpeg RUNPATH" >&2
  exit 1
}
[[ -n "$(find "$tmp/deb/usr/lib/OpenMirror/ffmpeg" -maxdepth 1 -name 'libavcodec.so.*' -print -quit 2>/dev/null)" ]] || {
  echo "$deb does not bundle libavcodec" >&2
  exit 1
}
"$tmp/deb/usr/bin/openmirror-desktop" --release-smoke "$tmp/deb/usr/lib/OpenMirror"

# AppImage: linked FFmpeg libraries must be deployed inside the image and the
# extracted bundle must locate its bundled APK.
appimage="$(find "$root/target/release/bundle/appimage" -maxdepth 1 -name '*.AppImage' -print -quit)"
[[ -f "$appimage" ]] || {
  echo "no AppImage produced under target/release/bundle/appimage" >&2
  exit 1
}
mkdir -p "$tmp/appimage"
(cd "$tmp/appimage" && "$appimage" --appimage-extract >/dev/null)
appdir="$tmp/appimage/squashfs-root"
[[ -n "$(find "$appdir" -name 'libavcodec.so.*' -print -quit)" ]] || {
  echo "AppImage does not bundle libavcodec" >&2
  exit 1
}
[[ -f "$appdir/usr/lib/OpenMirror/android/server-apk.apk" ]] || {
  echo "AppImage does not bundle the signed APK resource" >&2
  exit 1
}
APPDIR="$appdir" \
  LD_LIBRARY_PATH="$appdir/usr/lib:$appdir/usr/lib/x86_64-linux-gnu:$appdir/usr/lib/aarch64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" \
  "$appdir/AppRun" --release-smoke "$appdir/usr/lib/OpenMirror"

# Keep release artifacts for upload.
mkdir -p dist
cp "$deb" "$appimage" dist/
echo "Linux release bundles + smoke passed"
