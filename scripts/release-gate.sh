#!/usr/bin/env bash
# Fail-closed release gate. Parses docs/RELEASE_GATE.md and exits non-zero
# unless every gate row is GREEN or an explicit EXCEPTION with owner/reason.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

check_gate() {
  python3 - "$1" <<'PY'
import re
import sys

path = sys.argv[1]
rows = []
with open(path, encoding="utf-8") as handle:
    for line in handle:
        match = re.match(
            r"^\|\s*(G\d+)\s*\|\s*([^|]+?)\s*\|\s*([^|]+?)\s*\|\s*([^|]*?)\s*\|",
            line,
        )
        if match:
            rows.append(match.groups())

if len(rows) < 8:
    print(f"release gate FAIL: expected at least 8 gate rows, found {len(rows)}", file=sys.stderr)
    sys.exit(1)

ids = [row[0] for row in rows]
if len(set(ids)) != len(ids):
    print("release gate FAIL: duplicate gate row ids", file=sys.stderr)
    sys.exit(1)

bad = []
for row_id, item, status, _evidence in rows:
    status = status.strip()
    if status == "GREEN":
        continue
    if status.startswith("EXCEPTION:"):
        reason = status[len("EXCEPTION:") :].strip()
        if re.match(r"^\S+\s+[-—–]\s+\S+", reason):
            continue
        bad.append((row_id, item, "EXCEPTION missing <approver> — <reason>"))
        continue
    bad.append((row_id, item, status))

for row_id, item, status in bad:
    print(f"release gate BLOCKED: {row_id} {item.strip()}: {status}")
if bad:
    print(f"release gate FAIL: {len(bad)}/{len(rows)} items not green or explicitly excepted")
    sys.exit(1)
print(f"release gate PASS: {len(rows)}/{len(rows)} items green or explicitly excepted")
PY
}

self_test() {
  tmp="$(mktemp)"
  trap 'rm -f "$tmp"' RETURN
  python3 - "$tmp" <<'PY'
import sys

rows = "\n".join(
    f"| G{i} | item {i} | GREEN | evidence |" for i in range(1, 9)
)
with open(sys.argv[1], "w", encoding="utf-8") as handle:
    handle.write("# test\n\n| ID | Item | Status | Evidence |\n|---|---|---|---|\n" + rows + "\n")
PY
  check_gate "$tmp" >/dev/null || {
    echo "self-test failed: all-green gate rejected" >&2
    exit 1
  }
  python3 - "$tmp" <<'PY'
import sys

text = open(sys.argv[1], encoding="utf-8").read().replace("GREEN", "PENDING", 1)
open(sys.argv[1], "w", encoding="utf-8").write(text)
PY
  if check_gate "$tmp" >/dev/null 2>&1; then
    echo "self-test failed: pending gate accepted" >&2
    exit 1
  fi
  python3 - "$tmp" <<'PY'
import sys

text = open(sys.argv[1], encoding="utf-8").read().replace("PENDING", "EXCEPTION: maintainer — approved", 1)
open(sys.argv[1], "w", encoding="utf-8").write(text)
PY
  check_gate "$tmp" >/dev/null || {
    echo "self-test failed: explicit exception rejected" >&2
    exit 1
  }
  echo "release-gate self-test passed"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
  exit 0
fi

gate="${1:-$root/docs/RELEASE_GATE.md}"
check_gate "$gate"
