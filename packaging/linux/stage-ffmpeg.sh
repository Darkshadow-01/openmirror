#!/usr/bin/env bash
# Stage the host-built binary's FFmpeg shared libraries (and non-glibc
# transitive runtime deps) for the Flatpak /app/lib bundle.
# Usage: packaging/linux/stage-ffmpeg.sh [release-binary]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
binary="${1:-$root/target/release/openmirror-desktop}"
out="${FFMPEG_STAGE_DIR:-$root/crates/desktop/release-resources/linux/ffmpeg}"

[[ -f "$binary" ]] || {
  echo "stage-ffmpeg: missing release binary: $binary" >&2
  exit 1
}

rm -rf "$out"
mkdir -p "$out"

declare -A seen=()

# Core glibc/runtime libraries come from the Flatpak runtime, not the host.
skip_lib() {
  case "$(basename "$1")" in
    ld-linux*|linux-vdso*|libc.so.*|libm.so.*|libpthread.so.*|libdl.so.*|librt.so.*|libresolv.so.*|libutil.so.*|libgcc_s.so.*|libstdc++.so.*)
      return 0 ;;
    *) return 1 ;;
  esac
}

copy_dep() {
  local path="$1"
  local name
  name="$(basename "$path")"
  [[ -f "$path" ]] || return 0
  [[ -n "${seen[$name]:-}" ]] && return 0
  seen[$name]=1
  cp -L "$path" "$out/$name"
  enqueue_deps "$path"
}

enqueue_deps() {
  local src="$1" line dep
  while IFS= read -r line; do
    dep="$(awk '{print $3}' <<<"$line")"
    [[ -n "$dep" ]] || continue
    [[ "$dep" == /* ]] || continue
    skip_lib "$dep" && continue
    copy_dep "$dep"
  done < <(ldd "$src" 2>/dev/null | grep '=>' || true)
}

# Start from FFmpeg's own shared libraries linked into the binary.
while IFS= read -r line; do
  dep="$(awk '{print $3}' <<<"$line")"
  [[ "$dep" == /* ]] || continue
  case "$(basename "$dep")" in
    libavcodec.so.*|libavdevice.so.*|libavfilter.so.*|libavformat.so.*|libavutil.so.*|libswresample.so.*|libswscale.so.*)
      copy_dep "$dep" ;;
  esac
done < <(ldd "$binary")

[[ "${#seen[@]}" -gt 0 ]] || {
  echo "stage-ffmpeg: no FFmpeg shared libraries linked into $binary (built without --features ffmpeg?)" >&2
  exit 1
}

# The executable RUNPATH only resolves its own direct dependencies; give every
# staged library $ORIGIN so the transitive closure also resolves from the
# bundled directory instead of falling back to system FFmpeg libraries.
command -v patchelf >/dev/null || {
  echo "stage-ffmpeg: patchelf required to set bundled library RUNPATH" >&2
  exit 1
}
for lib in "$out"/*.so*; do
  [[ -f "$lib" ]] || continue
  patchelf --set-rpath '$ORIGIN' "$lib"
done
echo "staged ${#seen[@]} FFmpeg runtime libraries in $out"
