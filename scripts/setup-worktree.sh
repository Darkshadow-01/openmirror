#!/usr/bin/env bash
# Prepare a git worktree for Rust/Tauri builds.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

main="$(git worktree list --porcelain | sed -n 's/^worktree //p' | head -n 1)"

if [[ ! -d crates/desktop/dist ]]; then
  if [[ "$main" != "$root" && -d "$main/crates/desktop/dist" ]]; then
    ln -s "$main/crates/desktop/dist" crates/desktop/dist
    echo "Linked crates/desktop/dist from $main (rebuild in this worktree if frontend changes)."
  else
    (cd crates/desktop && npm ci && npm run build)
  fi
fi

if [[ -z "${CARGO_TARGET_DIR:-}" && "$main" != "$root" && -d "$main/target" ]]; then
  echo "Hint: reuse the main build cache: export CARGO_TARGET_DIR=$main/target"
fi
