#!/usr/bin/env bash
# Inject a real release version + MSI SHA-256 into the winget manifest.
# Usage: scripts/update-winget-manifest.sh <version> <path-to.msi> [manifest]
#
# Run after the tagged release publishes the MSI, then commit the updated
# manifest (and submit it to winget-pkgs). The checked-in manifest carries a
# PENDING placeholder SHA until this runs — it is not publishable as-is.
set -euo pipefail

version="${1:?usage: $0 <version> <path-to.msi> [manifest]}"
msi="${2:?usage: $0 <version> <path-to.msi> [manifest]}"
manifest="${3:-packaging/windows/dev.openmirror.OpenMirror.yaml}"

[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-.+][0-9A-Za-z.]+)?$ ]] || {
  echo "bad version: $version" >&2
  exit 1
}
[[ -f "$msi" ]] || {
  echo "MSI not found: $msi" >&2
  exit 1
}
[[ -f "$manifest" ]] || {
  echo "manifest not found: $manifest" >&2
  exit 1
}

if command -v sha256sum >/dev/null 2>&1; then
  sha="$(sha256sum "$msi" | cut -d' ' -f1)"
else
  sha="$(shasum -a 256 "$msi" | cut -d' ' -f1)"
fi
url="https://github.com/Darkshadow-01/openmirror/releases/download/v${version}/$(basename "$msi")"

python3 - "$manifest" "$version" "$url" "$sha" <<'PY'
import re
import sys

path, version, url, sha = sys.argv[1:]
text = open(path).read()


def sub(pattern, value, text):
    updated, count = re.subn(pattern, lambda _: value, text, count=1, flags=re.M)
    if count != 1:
        sys.exit(f"{path}: pattern not found once: {pattern}")
    return updated


text = sub(r"^PackageVersion: .*$", f"PackageVersion: {version}", text)
text = sub(r"^\s*InstallerUrl: .*$", f"    InstallerUrl: {url}", text)
text = sub(r"^\s*InstallerSha256: .*$", f'    InstallerSha256: "{sha}"', text)
text = re.sub(r"^\s*# PENDING[^\n]*\n", "", text, flags=re.M)
open(path, "w").write(text)
PY

echo "updated $manifest: version $version, sha256 $sha"
