#!/usr/bin/env bash
# Fail when user-facing UI strings or docs call the pairing SAS a "code".
# "QR code" and codec/start-code terms are allowed; SAS is the 6-digit/6-word value shown on both devices.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

# Each pattern must be exercised by at least one entry in bad_samples (checked by --self-test).
patterns=(
  '\b(6|six)[- ](digit|word)[- ]codes?\b'
  '\b(pairing|sas|confirm|confirmation|verification|authentication|security)[- ]codes?\b'
  '\bcheck\s+(this\s+)?codes?\b'
  '\bcode(s)?\s+(mismatch|(do(es)?|did) not match|don.t match)\b'
  '\b(enter|type|input|compare)\s+(the\s+|this\s+|your\s+)?codes?\b'
  '\b(the|your)\s+code\b'
  '\bcode\s*[:=]\s*[0-9]'
  '["`]codes?["`]'
)
bad_samples=(
  '6-digit code'
  'six-digit code'
  'six-word code'
  'Confirm code'
  'SAS code'
  'Pairing code'
  'Check this code'
  'Check code'
  'code mismatch'
  'Codes do not match'
  'Enter code'
  'Enter the code shown on the Host.'
  'Your code is 123456'
  'Code: 123456'
  'code=123456'
  'Click "Code"'
)
good_samples=(
  'Scan this QR code and confirm the SAS.'
  'Point your camera at the QR code shown in the window.'
  'H.264 codec, decoder, start code, role code, direction code, keycode.'
)

IFS='|'
patterns_joined="${patterns[*]}"
unset IFS

check_file() {
  local file="$1"
  grep -Eni -e "$patterns_joined" "$file"
}

self_test() {
  local tmp bad good pattern bad_all failed=0
  tmp="$(mktemp -d)"
  bad_all="$(printf '%s\n' "${bad_samples[@]}")"
  for pattern in "${patterns[@]}"; do
    if ! grep -Eqi -e "$pattern" <<<"$bad_all"; then
      echo "terminology self-test failed: pattern has no matching bad sample: $pattern" >&2
      failed=1
    fi
  done
  for bad in "${bad_samples[@]}"; do
    printf '%s\n' "$bad" >"$tmp/bad.txt"
    if ! check_file "$tmp/bad.txt" >/dev/null; then
      echo "terminology self-test failed: did not detect '$bad'" >&2
      failed=1
    fi
  done
  for good in "${good_samples[@]}"; do
    printf '%s\n' "$good" >"$tmp/good.txt"
    if check_file "$tmp/good.txt" >/dev/null; then
      echo "terminology self-test failed: flagged allowed '$good'" >&2
      failed=1
    fi
  done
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
done < <(find crates/desktop/src crates/core/src android/app/src/main/java -type f \( -name '*.rs' -o -name '*.kt' \) -print0)
while IFS= read -r -d '' file; do
  files+=("$file")
done < <(find android/app/src/main/res -type f -name '*.xml' -print0)
for file in README.md android/README.md AGENTS.md CODING_STANDARDS.md GLOSSARY.md; do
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
matches="$(grep -EniH -e "$patterns_joined" "${files[@]}")" || status=$?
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
