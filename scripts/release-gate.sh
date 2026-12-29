#!/usr/bin/env bash
# Fail-closed release gate. Requires the exact G1..G11 rows in docs/RELEASE_GATE.md
# to be GREEN or an explicit EXCEPTION: <approver> — <reason>.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

check_gate() {
  python3 - "$1" <<'PY'
import re
import sys

path = sys.argv[1]
expected = {f"G{i}" for i in range(1, 12)}
lines = open(path, encoding="utf-8").read().splitlines()

start = next((i for i, line in enumerate(lines) if re.match(r"^##\s+Gate\s*$", line.strip())), None)
if start is None:
    print("release gate FAIL: missing '## Gate' section", file=sys.stderr)
    sys.exit(1)
section = []
for line in lines[start + 1 :]:
    if re.match(r"^##\s+", line.strip()):
        break
    section.append(line)

rows = {}
malformed = []
for line in section:
    text = line.strip()
    if not text.startswith("|"):
        continue
    if re.match(r"^\|\s*ID\s*\|", text) or re.match(r"^\|[\s:|-]+\|$", text):
        continue
    match = re.match(r"^\|\s*(G\d+)\s*\|\s*([^|]+?)\s*\|\s*([^|]+?)\s*\|\s*([^|]*?)\s*\|$", text)
    if not match:
        malformed.append(text)
        continue
    row_id, item, status, _evidence = match.groups()
    if row_id in rows:
        print(f"release gate FAIL: duplicate gate row {row_id}", file=sys.stderr)
        sys.exit(1)
    rows[row_id] = (item, status)

if malformed:
    print(f"release gate FAIL: malformed gate row(s): {malformed}", file=sys.stderr)
    sys.exit(1)
if set(rows) != expected:
    missing = sorted(expected - set(rows), key=lambda x: int(x[1:]))
    extra = sorted(set(rows) - expected, key=lambda x: int(x[1:]))
    print(f"release gate FAIL: expected G1..G11, missing={missing} extra={extra}", file=sys.stderr)
    sys.exit(1)

bad = []
for row_id in sorted(rows, key=lambda x: int(x[1:])):
    item, status = rows[row_id]
    status = status.strip()
    if status == "GREEN":
        continue
    if status.startswith("EXCEPTION:"):
        match = re.match(r"^EXCEPTION:\s+(.+?)\s+—\s+(\S.*)$", status)
        if match and len(match.group(1).strip()) >= 2 and len(match.group(2).strip()) >= 8:
            continue
        bad.append((row_id, item, "EXCEPTION must be '<approver> — <reason>' with a real reason"))
        continue
    bad.append((row_id, item, status))

for row_id, item, status in bad:
    print(f"release gate BLOCKED: {row_id} {item.strip()}: {status}")
if bad:
    print(f"release gate FAIL: {len(bad)}/{len(expected)} items not green or explicitly excepted")
    sys.exit(1)
print(f"release gate PASS: {len(expected)}/{len(expected)} items green or explicitly excepted")
PY
}

self_test() {
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' RETURN
  python3 - "$tmp" <<'PY'
import os
import sys

root = sys.argv[1]

def gate(statuses, extra=""):
    rows = "\n".join(
        f"| {row_id} | item {row_id[1:]} | {status} | evidence |"
        for row_id, status in statuses
    )
    return "# test\n\n## Gate\n\n| ID | Item | Status | Evidence |\n|---|---|---|---|\n" + rows + "\n" + extra

def write(name, text):
    path = os.path.join(root, name)
    open(path, "w", encoding="utf-8").write(text)
    return path

all_green = [(f"G{i}", "GREEN") for i in range(1, 12)]
write("green.md", gate(all_green))
write("pending.md", gate([("G1", "PENDING")] + all_green[1:]))
write("exception.md", gate([("G1", "EXCEPTION: release-team — approved by two maintainers")] + all_green[1:]))
write("bad-exception.md", gate([("G1", "EXCEPTION: a - b")] + all_green[1:]))
write("missing-approver.md", gate([("G1", "EXCEPTION: — approved by two maintainers")] + all_green[1:]))
write("missing-reason.md", gate([("G1", "EXCEPTION: release-team — ")] + all_green[1:]))
write("short-reason.md", gate([("G1", "EXCEPTION: release-team — ok")] + all_green[1:]))
write("deleted.md", gate(all_green[:-1]))
write("extra.md", gate(all_green + [("G11", "GREEN")]))
write("malformed.md", gate(all_green[:10]) + "| G11 | item 11 | GREEN |\n")
write("no-section.md", "# test\n\nNo gate table here.\n")
PY
  check_gate "$tmp/green.md" >/dev/null || { echo "self-test failed: all-green gate rejected" >&2; exit 1; }
  if check_gate "$tmp/pending.md" >/dev/null 2>&1; then echo "self-test failed: pending gate accepted" >&2; exit 1; fi
  check_gate "$tmp/exception.md" >/dev/null || { echo "self-test failed: explicit exception rejected" >&2; exit 1; }
  for name in bad-exception missing-approver missing-reason short-reason no-section; do
    if check_gate "$tmp/$name.md" >/dev/null 2>&1; then
      echo "self-test failed: $name accepted" >&2
      exit 1
    fi
  done
  if check_gate "$tmp/deleted.md" >/dev/null 2>&1; then echo "self-test failed: deleted row accepted" >&2; exit 1; fi
  if check_gate "$tmp/extra.md" >/dev/null 2>&1; then echo "self-test failed: extra row accepted" >&2; exit 1; fi
  if check_gate "$tmp/malformed.md" >/dev/null 2>&1; then echo "self-test failed: malformed row accepted" >&2; exit 1; fi
  echo "release-gate self-test passed"
}

if [[ "${1:-}" == "--self-test" ]]; then
  self_test
  exit 0
fi

gate="${1:-$root/docs/RELEASE_GATE.md}"
check_gate "$gate"
