#!/usr/bin/env bash
# Write SHA-256 checksums for release artifacts.
# Usage: scripts/generate-checksums.sh <artifact-dir> [artifact-dir ...]
# Output: <dir>/SHA256SUMS, one "<sha>  <file>" line per artifact, paths
# relative to <dir> so the file is valid next to the uploaded assets.
set -euo pipefail

if command -v sha256sum >/dev/null 2>&1; then
  sha_cmd=(sha256sum)
elif command -v shasum >/dev/null 2>&1; then
  sha_cmd=(shasum -a 256)
else
  echo "need sha256sum or shasum" >&2
  exit 1
fi

if [[ $# -eq 0 ]]; then
  echo "usage: $0 <artifact-dir> [artifact-dir ...]" >&2
  exit 2
fi

for dir in "$@"; do
  [[ -d "$dir" ]] || {
    echo "not a directory: $dir" >&2
    exit 1
  }
  (
    cd "$dir"
    find . -maxdepth 1 -type f ! -name SHA256SUMS -print |
      sed 's|^\./||' | LC_ALL=C sort |
      while IFS= read -r file; do "${sha_cmd[@]}" "$file"; done
  ) >"$dir/SHA256SUMS"
  echo "wrote $dir/SHA256SUMS ($(wc -l <"$dir/SHA256SUMS") files)"
done
