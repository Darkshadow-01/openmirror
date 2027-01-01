# Coding standards (review rules)

Review-only judgement rules, not implementation instructions.

- **Spec beats existing tests.** `docs/protocol-v1.md` is authoritative over tests. A test asserting behavior that contradicts the protocol doc is a defect (for example, a test that lets delta frames bypass keyframe gating after Config/geometry change).
- **Persist before mutating memory.** For persistent Trust/state, the disk write (temp file, sync, atomic rename) must succeed or roll back before in-memory state mutates, and errors must propagate honestly to the caller/UI. A failed save leaves memory and disk on the old state.
- **One retry/backoff helper.** Every retry and link-setup path uses the shared bounded backoff/jitter helper (Rust `crates/desktop/src/backoff.rs`, Kotlin `ReconnectBackoff.kt`), not ad-hoc sleeps or separate schedules.
- **No silent no-ops.** A control documented as working must not be a no-op unless the spec explicitly allows it; otherwise treat it as a defect and report honestly in the UI/docs.
