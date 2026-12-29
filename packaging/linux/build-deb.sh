#!/usr/bin/env bash
# Build the Debian/Ubuntu .deb from an already-built release binary.
# Usage: packaging/linux/build-deb.sh [version]
# Run from the repo root after:
#   cargo build --release --locked -p openmirror-desktop --features "gpu,ffmpeg"
#   scripts/stage-release-resources.sh <signed-release-apk>
set -euo pipefail

VERSION="${1:-0.2.0}"
ARCH="amd64"
PKG_NAME="openmirror"
APP_ID="dev.openmirror.desktop"
BUILD_DIR="target/release"
DEB_DIR="target/deb/${PKG_NAME}_${VERSION}_${ARCH}"
STAGED_APK="crates/desktop/release-resources/android/server-apk.apk"
FFMPEG_STAGE="crates/desktop/release-resources/linux/ffmpeg"

[[ -f "${BUILD_DIR}/openmirror-desktop" ]] || {
  echo "missing ${BUILD_DIR}/openmirror-desktop — build it first: cargo build --release --locked -p openmirror-desktop --features \"gpu,ffmpeg\"" >&2
  exit 1
}
[[ -s "${STAGED_APK}" ]] || {
  echo "missing staged signed APK: ${STAGED_APK} — run scripts/stage-release-resources.sh <signed-release-apk>" >&2
  exit 1
}
command -v patchelf >/dev/null 2>&1 || {
  echo "patchelf is required to set the bundled-FFmpeg RUNPATH (apt install patchelf)" >&2
  exit 1
}

bash packaging/linux/stage-ffmpeg.sh "${BUILD_DIR}/openmirror-desktop"

echo "Building .deb package v${VERSION}..."

rm -rf target/deb
install -d "${DEB_DIR}/DEBIAN" \
  "${DEB_DIR}/usr/bin" \
  "${DEB_DIR}/usr/share/applications" \
  "${DEB_DIR}/usr/share/icons/hicolor/256x256/apps" \
  "${DEB_DIR}/usr/share/doc/${PKG_NAME}" \
  "${DEB_DIR}/usr/lib/udev/rules.d" \
  "${DEB_DIR}/usr/lib/OpenMirror/android" \
  "${DEB_DIR}/usr/lib/OpenMirror/ffmpeg"

install -m755 "${BUILD_DIR}/openmirror-desktop" "${DEB_DIR}/usr/bin/openmirror-desktop"
patchelf --set-rpath '$ORIGIN/../lib/OpenMirror/ffmpeg' "${DEB_DIR}/usr/bin/openmirror-desktop"
install -m644 "${FFMPEG_STAGE}"/*.so* "${DEB_DIR}/usr/lib/OpenMirror/ffmpeg/"
install -m644 "${STAGED_APK}" "${DEB_DIR}/usr/lib/OpenMirror/android/server-apk.apk"
# Seat-scoped udev rule (uaccess) — bundled so USB ADB needs no root.
install -m644 packaging/linux/udev/51-openmirror-android.rules \
  "${DEB_DIR}/usr/lib/udev/rules.d/51-openmirror-android.rules"
install -m644 packaging/linux/openmirror.desktop \
  "${DEB_DIR}/usr/share/applications/${APP_ID}.desktop"
install -m644 packaging/linux/icons/openmirror.png \
  "${DEB_DIR}/usr/share/icons/hicolor/256x256/apps/${APP_ID}.png"

cat > "${DEB_DIR}/DEBIAN/control" << EOF
Package: ${PKG_NAME}
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH}
Depends: libgtk-3-0 | libgtk-3-0t64, libwebkit2gtk-4.1-0, libayatana-appindicator3-1, libsecret-1-0, libdbus-1-3, libasound2 | libasound2t64, adb, ffmpeg
Recommends: android-tools-adb
Maintainer: OpenMirror Contributors <dev@openmirror.dev>
Homepage: https://github.com/Darkshadow-01/openmirror
Description: Open-source, E2E encrypted screen mirroring
 OpenMirror provides real-time screen mirroring and control
 for Android devices over USB with end-to-end encryption.
EOF

cat > "${DEB_DIR}/usr/share/doc/${PKG_NAME}/changelog" << EOF
openmirror (${VERSION}) unstable; urgency=low

  * USB mirroring with E2E encryption
  * Touch, keyboard, and scroll control

 -- OpenMirror Contributors <dev@openmirror.dev>  $(date -R)
EOF
gzip -9 -n "${DEB_DIR}/usr/share/doc/${PKG_NAME}/changelog"

dpkg-deb --root-owner-group --build "${DEB_DIR}" "target/${PKG_NAME}_${VERSION}_${ARCH}.deb"

echo "Package built: target/${PKG_NAME}_${VERSION}_${ARCH}.deb"
