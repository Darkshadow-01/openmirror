#!/usr/bin/env bash
# Stage FFmpeg dylibs and their Homebrew runtime dependency closure as
# relocatable @rpath libraries for the macOS .app bundle.
# Usage: packaging/macos/stage-ffmpeg.sh [output-dir]
# Requires a macOS host with Homebrew FFmpeg (`brew install ffmpeg`) and
# `otool` / `install_name_tool` / `codesign` from Xcode Command Line Tools.
# Written for stock macOS Bash 3.2 (no associative arrays).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
out="${1:-$root/crates/desktop/release-resources/macos}"

[[ "$(uname -s)" == "Darwin" ]] || {
  echo "macOS required (dylib install-name rewriting)" >&2
  exit 1
}

prefix="${FFMPEG_PREFIX:-$(brew --prefix ffmpeg 2>/dev/null || true)}"
[[ -n "$prefix" && -d "$prefix/include" && -d "$prefix/lib" ]] || {
  echo "FFmpeg prefix not found (install with: brew install ffmpeg)" >&2
  exit 1
}

lib_dir="$out/lib"
rm -rf "$out"
mkdir -p "$lib_dir"
ln -sfn "$prefix/include" "$out/include"

seen_names=()
top_level=()
top_count=0

array_contains() {
  local needle="$1"
  shift
  local item
  for item in "$@"; do
    [[ "$item" == "$needle" ]] && return 0
  done
  return 1
}

# Print LC_RPATH entries of a Mach-O file.
rpaths_of() {
  otool -l "$1" | awk '
    $1 == "cmd" && $2 == "LC_RPATH" { in_rpath = 1; next }
    in_rpath && $1 == "path" { print $2; in_rpath = 0 }
  '
}

# Resolve a dependency install name relative to the referencing dylib.
resolve_dep() {
  local dep="$1"
  local src="$2"
  local base candidate rpath
  base="$(dirname "$src")"
  case "$dep" in
    @loader_path/*)
      printf '%s\n' "$base/${dep#@loader_path/}"
      ;;
    @executable_path/*)
      printf '%s\n' "$base/${dep#@executable_path/}"
      ;;
    @rpath/*)
      candidate="${dep#@rpath/}"
      if [[ -f "$prefix/lib/$candidate" ]]; then
        printf '%s\n' "$prefix/lib/$candidate"
        return 0
      fi
      if [[ -f "$base/$candidate" ]]; then
        printf '%s\n' "$base/$candidate"
        return 0
      fi
      while IFS= read -r rpath; do
        [[ -n "$rpath" ]] || continue
        case "$rpath" in
          @loader_path*) rpath="$base/${rpath#@loader_path/}" ;;
          @executable_path*) rpath="$base/${rpath#@executable_path/}" ;;
        esac
        if [[ -f "$rpath/$candidate" ]]; then
          printf '%s\n' "$rpath/$candidate"
          return 0
        fi
      done < <(rpaths_of "$src")
      echo "stage-ffmpeg: cannot resolve $dep from $src" >&2
      return 1
      ;;
    /*)
      printf '%s\n' "$dep"
      ;;
    *)
      printf '%s\n' "$base/$dep"
      ;;
  esac
}

# Keep the referenced basename so @rpath/<name> matches the symlink Homebrew
# dylibs use in their install names; copy the resolved file contents.
stage_lib() {
  local src="$1"
  local name dep dep_base resolved
  name="$(basename "$src")"
  if array_contains "$name" ${seen_names[@]+"${seen_names[@]}"}; then
    return 0
  fi
  [[ -f "$src" ]] || {
    echo "stage-ffmpeg: missing dylib dependency: $src" >&2
    exit 1
  }
  seen_names+=("$name")
  cp -L "$src" "$lib_dir/$name"
  chmod u+w "$lib_dir/$name"

  while IFS= read -r dep; do
    [[ -n "$dep" ]] || continue
    [[ "$dep" == /usr/lib/* || "$dep" == /System/Library/* ]] && continue
    dep_base="$(basename "$dep")"
    [[ "$dep_base" == "$name" ]] && continue
    resolved="$(resolve_dep "$dep" "$src")"
    dep_base="$(basename "$resolved")"
    [[ "$dep_base" == "$name" ]] && continue
    stage_lib "$resolved"
    if [[ "$dep" != "@rpath/$dep_base" ]]; then
      install_name_tool -change "$dep" "@rpath/$dep_base" "$lib_dir/$name"
    fi
  done < <(otool -L "$src" | tail -n +2 | awk '{print $1}')

  install_name_tool -id "@rpath/$name" "$lib_dir/$name"
  codesign --force --sign - "$lib_dir/$name" >/dev/null
}

# Stage the FFmpeg libraries the app links (with their dependency closure).
for name in avcodec avdevice avfilter avformat avutil swresample swscale; do
  for lib in "$prefix"/lib/lib"$name".*.dylib; do
    [[ -e "$lib" ]] || continue
    case "$(basename "$lib")" in
      *.dylib) ;;
      *) continue ;;
    esac
    # Skip the unversioned libfoo.dylib symlink; stage the versioned file.
    [[ "$(basename "$lib")" == "lib${name}.dylib" ]] && continue
    stage_lib "$lib"
    if ! array_contains "$name" ${top_level[@]+"${top_level[@]}"}; then
      top_level+=("$name")
      top_count=$((top_count + 1))
    fi
    break
  done
done

[[ "$top_count" -gt 0 ]] || {
  echo "no FFmpeg dylibs found under $prefix/lib" >&2
  exit 1
}

# Linker convenience names (-lavcodec -> libavcodec.dylib).
for name in ${top_level[@]+"${top_level[@]}"}; do
  versioned=""
  for candidate in "$lib_dir/lib${name}".*.dylib; do
    [[ -f "$candidate" ]] || continue
    [[ "$(basename "$candidate")" == "lib${name}.dylib" ]] && continue
    versioned="$candidate"
    break
  done
  [[ -n "$versioned" ]] || continue
  ln -sfn "$(basename "$versioned")" "$lib_dir/lib${name}.dylib"
done

# Verify the staged closure has no dangling or absolute third-party deps.
closure_ok=1
for staged in "$lib_dir"/*.dylib; do
  [[ -f "$staged" ]] || continue
  while IFS= read -r dep; do
    [[ -n "$dep" ]] || continue
    case "$dep" in
      /usr/lib/*|/System/Library/*) continue ;;
      @rpath/*)
        [[ -f "$lib_dir/${dep#@rpath/}" ]] || {
          echo "stage-ffmpeg: unresolved dependency $dep in $(basename "$staged")" >&2
          closure_ok=0
        }
        ;;
      *)
        echo "stage-ffmpeg: non-relocatable dependency $dep in $(basename "$staged")" >&2
        closure_ok=0
        ;;
    esac
  done < <(otool -L "$staged" | tail -n +2 | awk '{print $1}')
done
[[ "$closure_ok" -eq 1 ]] || exit 1

echo "staged ${#seen_names[@]} FFmpeg dylibs in $out"
