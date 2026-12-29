#!/usr/bin/env bash
# Publish an existing draft release only after the fail-closed release gate passes.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tag="${1:?usage: scripts/publish-release.sh <draft-tag>}"

bash "$root/scripts/release-gate.sh"

if [[ "$(gh release view "$tag" --json isDraft --jq .isDraft 2>/dev/null)" != "true" ]]; then
  echo "release $tag is not an existing draft" >&2
  exit 1
fi

gh release edit "$tag" --draft=false
echo "published $tag"
