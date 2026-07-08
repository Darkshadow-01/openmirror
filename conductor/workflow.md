# Workflow: OpenMirror

---

## 1. Development Principles

- **One task, one PR.** Keep changes focused and reviewable.
- **Test-driven development.** Write tests before implementation when practical.
- **Commit early, commit often.** Small, atomic commits with clear messages.
- **Code review required.** No merging without approval.
- **Documentation updated.** Keep docs in sync with code changes.

---

## 2. Branch Strategy

```
main (production)
├── develop (integration)
│   ├── feature/xxx
│   ├── bugfix/xxx
│   └── refactor/xxx
├── release/x.x.x
└── hotfix/xxx
```

### Branch Naming
- `feature/short-description` — New features
- `bugfix/issue-number-description` — Bug fixes
- `refactor/component-name` — Refactoring
- `docs/topic` — Documentation updates

---

## 3. Commit Conventions

### Format
```
<type>(<scope>): <description>

[optional body]

[optional footer]
```

### Types
- `feat`: New feature
- `fix`: Bug fix
- `refactor`: Code change that neither fixes a bug nor adds a feature
- `docs`: Documentation changes
- `test`: Adding or correcting tests
- `chore`: Build process or auxiliary tool changes
- `perf`: Performance improvements
- `style`: Code style changes (formatting, no logic change)

### Examples
```
feat(crypto): add X25519 key exchange
fix(transport): handle USB disconnect gracefully
docs(protocol): update frame format specification
test(core): add property tests for AEAD encryption
```

---

## 4. Pull Request Process

### Checklist
- [ ] Tests pass (`cargo test`, `npm test`)
- [ ] Linting passes (`cargo clippy`, `eslint`)
- [ ] Formatting passes (`cargo fmt`, `prettier`)
- [ ] Documentation updated
- [ ] No breaking changes (or documented in PR)
- [ ] Security review (if touching crypto/auth)

### PR Template
```markdown
## Description
Brief description of changes.

## Type of Change
- [ ] Bug fix
- [ ] New feature
- [ ] Refactoring
- [ ] Documentation
- [ ] Other

## Testing
Describe tests added/modified.

## Checklist
- [ ] Tests pass
- [ ] Linting passes
- [ ] Documentation updated
```

---

## 5. Code Review Guidelines

### For Reviewers
- Focus on correctness, security, and maintainability
- Check for edge cases and error handling
- Verify tests cover the changes
- Look for performance implications

### For Authors
- Respond to all comments
- Don't take feedback personally
- Explain your reasoning when disagreeing

---

## 6. Testing Requirements

### Unit Tests
- Minimum 80% code coverage for new code
- All public functions tested
- Edge cases covered
- Error paths tested

### Integration Tests
- Critical paths tested end-to-end
- API contracts verified
- External dependencies mocked

### Security Tests
- Crypto operations tested for correctness
- Input validation tested
- Authentication/authorization tested

---

## 7. Release Process

### Version Numbering
Follow Semantic Versioning:
- **MAJOR:** Breaking changes
- **MINOR:** New features (backward compatible)
- **PATCH:** Bug fixes (backward compatible)

### Release Checklist
- [ ] All tests pass
- [ ] Changelog updated
- [ ] Version bumped
- [ ] Tag created
- [ ] Release notes written
- [ ] Binaries built and signed

### Release Commands
```bash
# Update version
cargo workspace version --bump minor

# Tag release
git tag -a v0.2.0 -m "Release v0.2.0"

# Push tags
git push origin main --tags
```

---

## 8. CI/CD Pipeline

### On Every PR
```yaml
- cargo fmt --check
- cargo clippy --workspace -- -D warnings
- cargo test --workspace
- cargo audit
- Build desktop app (matrix: ubuntu, windows, macos)
```

### On Merge to Main
```yaml
- All PR checks
- Build and sign release binaries
- Upload to GitHub Releases
- Trigger Docker image build for relay server
```

---

## 9. Security Protocols

### Code Changes
- No plaintext transport mode ever
- No custom crypto algorithms
- No private keys in SQLite
- No telemetry without explicit opt-in
- No logging of secrets or session keys

### Dependencies
- Run `cargo audit` on every PR
- Update vulnerable dependencies immediately
- Pin dependency versions in Cargo.lock

### Secrets Management
- Use OS keychain for sensitive data
- Never commit secrets to repository
- Use environment variables for CI/CD secrets

---

## 10. Documentation Standards

### Code Documentation
- All public APIs documented
- Examples provided for complex functions
- Security implications noted

### Architecture Documentation
- Keep architecture diagrams updated
- Document design decisions
- Record trade-offs and rationale

### User Documentation
- Quick start guide updated with each release
- API reference auto-generated
- Troubleshooting section maintained

---

## 11. Performance Benchmarks

### Latency Targets
| Stage | USB Target | WiFi Target |
|-------|------------|-------------|
| Capture → Encode | 5ms | 5ms |
| Encode → Transport write | 2ms | 2ms |
| Transport (USB) | 1ms | — |
| Transport (QUIC WiFi) | — | 20-40ms |
| Decrypt + decode | 4ms | 4ms |
| GPU upload + render | 3ms | 3ms |
| **Total P50** | **≤ 15ms** | **≤ 55ms** |

### Benchmarking
- Run benchmarks on every PR
- Compare against baseline
- Investigate regressions immediately

---

## 12. Communication

### Issue Templates
- Bug report template
- Feature request template
- Security vulnerability template

### Channels
- GitHub Issues: Bug reports, feature requests
- Discord: Community discussion
- Security: Private disclosure via SECURITY.md
