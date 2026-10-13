# Contributing to OpenMirror

## Code of Conduct

All contributors must adhere to the [CODE_OF_CONDUCT.md](./CODE_OF_CONDUCT.md).

## Getting Started

1. Fork the repository
2. Create a feature branch from `master`
3. Make your changes
4. Run `cargo test -p openmirror-core` and `cargo clippy -p openmirror-core`
5. Submit a pull request

## Commit Convention

```
<type>(<scope>): <description>

feat(crypto): add X25519 key exchange
fix(transport): handle ADB disconnect race
docs(protocol): update frame spec
```

Types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`

## PR Requirements

- All CI checks pass (build, test, clippy, audit)
- Tests added for new protocol, crypto, or transport behavior
- No cloud dependency for USB/LAN features
- E2E encryption preserved in all session paths
