# Contributing to OpenMirror

## Code of Conduct

All contributors must adhere to the [CODE_OF_CONDUCT.md](./CODE_OF_CONDUCT.md).

## Getting Started

1. Fork the repository
2. Create a feature branch from `master`
3. Make your changes
4. Run `./scripts/check.sh` (or the targets relevant to your change)
5. Submit a pull request

## Local Checks

`./scripts/check.sh` mirrors the CI jobs. Run all targets with `./scripts/check.sh all`, or pick targets:

| Target | What it runs |
|--------|--------------|
| `fmt` | `cargo fmt --check` |
| `clippy` | `cargo clippy --workspace --all-targets -- -D warnings` |
| `test` | `cargo test --workspace` |
| `ffmpeg` | `cargo test -p openmirror-desktop --features ffmpeg` (compiles + runs ffmpeg-gated tests) |
| `frontend` | desktop `npm run build` and Playwright |
| `android` | `./gradlew :server-apk:assembleDebug :server-apk:testDebugUnitTest` |
| `audit` | `cargo audit` |
| `deny` | `cargo deny check` |

Prerequisites (Linux packages, ffmpeg dev libraries, JDK 17, Android SDK) are listed in [README.md](./README.md#requirements).

In a git worktree, run `./scripts/setup-worktree.sh` once to provide the gitignored `crates/desktop/dist` directory and get a hint for reusing the main build cache.

## Commit Convention

```
<type>(<scope>): <description>

feat(crypto): add X25519 key exchange
fix(transport): handle ADB disconnect race
docs(protocol): update frame spec
```

Types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `ci`, `build`, `perf`

## Integration Merges

Merge topic branches into the integration branch with `git merge --no-ff <branch>` so each ticket keeps a merge commit.

## PR Requirements

- All CI checks pass (build, test, clippy, audit)
- Tests added for new protocol, crypto, or transport behavior
- No cloud dependency for USB/LAN features
- E2E encryption preserved in all session paths
