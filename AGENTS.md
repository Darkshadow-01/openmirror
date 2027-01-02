# OpenMirror agent guide

Pointers for work in this repository:

- **Domain vocabulary:** read `GLOSSARY.md` before naming code, UI, or docs (Host, Companion, Mirror Session, Link, SAS, Trust).
- **Cross-language protocol:** `docs/protocol-v1.md` is the authoritative contract. A protocol change updates Rust `crates/core`, Kotlin `android`, and the shared fixtures in `crates/core/tests/*.json` together.
- **v1 scope:** `docs/adr/0004-v1-scope-minimal-mirror.md` locks the v1 product surface; read it before adding features.
- **Android build and tests:** `android/README.md` covers prerequisites, the Gradle test command, and the Companion shell.
- **Checks:** run `scripts/check.sh` before committing; see `README.md` for what it covers.
- **Review standards:** `CODING_STANDARDS.md` holds review judgement rules for protocol authority, persistent state, shared backoff, and honest UI/no silent no-ops.
- **Device smoke:** manual checklists are in `README.md` and `android/README.md`; physical hardware cannot be verified in CI. `scripts/smoke-device.sh` reports device presence and points to the checklists.
