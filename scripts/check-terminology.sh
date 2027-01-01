#!/usr/bin/env bash
# Fail when user-facing UI strings or docs call the pairing SAS a "code".
# "QR code" is allowed; SAS is the 6-digit/6-word value shown on both devices.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

patterns='6[- ]digit code|six[- ]digit code|confirm code|check (this )?code|pairing code'

check_file() {
  local file="$1"
  grep -Eni "$patterns" "$file"
}

self_test() {
  local tmp bad sample failed=0
  tmp="$(mktemp -d)"
  for bad in '6-digit code' 'Confirm code' 'Check this code' 'pairing code'; do
    sample="$tmp/bad.txt"
    printf '%s\n' "$bad" >"$sample"
    if ! check_file "$sample" >/dev/null; then
      echo "terminology self-test failed: did not detect '$bad'" >&2
      failed=1
    fi
  done
  sample="$tmp/good.txt"
  printf 'Scan this QR code and confirm the SAS.\n' >"$sample"
  if check_file "$sample" >/dev/null; then
    echo "terminology self-test failed: flagged allowed 'QR code' text" >&2
    failed=1
  fi
  rm -rf "$tmp"
  if [[ $failed -ne 0 ]]; then
    return 1
  fi
  echo "terminology self-test passed"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
  exit 0
fi

self_test

files=()
while IFS= read -r -d '' file; do
  files+=("$file")
done < <(find crates/desktop/src android/app/src/main/java -type f \( -name '*.rs' -o -name '*.kt' \) -print0)
for file in README.md android/README.md; do
  [[ -f "$file" ]] && files+=("$file")
done
while IFS= read -r -d '' file; do
  files+=("$file")
done < <(find docs -type f -name '*.md' -print0)

if ((${#files[@]} == 0)); then
  echo "terminology check failed: no files matched" >&2
  exit 1
fi

status=0
matches="$(grep -EniH "$patterns" "${files[@]}")" || status=$?
if [[ $status -eq 0 ]]; then
  echo "Banned terminology found (use SAS, not code, for the 6-digit pairing value):" >&2
  echo "$matches" >&2
  exit 1
fi
if [[ $status -ne 1 ]]; then
  echo "terminology check failed while scanning files" >&2
  exit "$status"
fi
echo "terminology check passed (${#files[@]} files)"
