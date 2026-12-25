#!/usr/bin/env bash
# Install a minimal shared FFmpeg prefix on macOS hosts without Homebrew
# bottles (x86_64 macOS 15 has no Intel bottles, so `brew install ffmpeg`
# builds its whole dependency tree from source). Exports FFMPEG_PREFIX to
# $GITHUB_ENV when running in GitHub Actions.
# Usage: packaging/macos/install-ffmpeg.sh [install-prefix]
set -euo pipefail

version="8.0.1"
prefix="${1:-$HOME/ffmpeg-macos}"

if [[ ! -f "$prefix/lib/libavcodec.dylib" ]]; then
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  curl -fsSL "https://ffmpeg.org/releases/ffmpeg-${version}.tar.xz" -o "$work/ffmpeg.tar.xz"
  tar -xJf "$work/ffmpeg.tar.xz" -C "$work"
  cd "$work/ffmpeg-${version}"
  # OpenMirror decodes H.264 (software + VideoToolbox) and encodes PNG
  # screenshots; leave out every other component to keep the build short.
  ./configure --prefix="$prefix" \
    --enable-shared --disable-static --disable-programs --disable-doc \
    --disable-network --disable-everything --disable-x86asm \
    --enable-decoder=h264 --enable-decoder=h264_videotoolbox \
    --enable-encoder=png --enable-videotoolbox
  make -j"$(sysctl -n hw.ncpu 2>/dev/null || echo 4)"
  make install
fi

[[ -f "$prefix/lib/libavcodec.dylib" && -d "$prefix/include/libavcodec" ]] || {
  echo "FFmpeg prefix incomplete: $prefix" >&2
  exit 1
}
if [[ -n "${GITHUB_ENV:-}" ]]; then
  echo "FFMPEG_PREFIX=$prefix" >> "$GITHUB_ENV"
fi
echo "installed minimal FFmpeg ${version} in $prefix"
