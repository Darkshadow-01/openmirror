//! Guards repo config/docs that are easy to drift out of sync.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn advisory_ignore_ids(text: &str) -> BTreeSet<String> {
    let mut in_advisories = false;
    let mut ids = BTreeSet::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("");
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_advisories = trimmed == "[advisories]";
            continue;
        }
        if !in_advisories {
            continue;
        }
        for quoted in trimmed.split('"').skip(1).step_by(2) {
            if quoted.starts_with("RUSTSEC-") {
                ids.insert(quoted.to_string());
            }
        }
    }
    ids
}

fn seed_keys(text: &str) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let mut in_insert = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.contains("INSERT") && line.contains("INTO app_settings") {
            in_insert = true;
            continue;
        }
        if !in_insert || line.starts_with("--") {
            continue;
        }
        if line.starts_with('(') {
            let key = line.split('\'').nth(1).expect("seed key");
            keys.insert(key.to_string());
        }
        if line.ends_with(';') {
            in_insert = false;
        }
    }
    keys
}

#[test]
fn audit_and_deny_advisory_ignores_match() {
    let root = repo_root();
    let audit = fs::read_to_string(root.join(".cargo/audit.toml")).expect("read audit.toml");
    let deny = fs::read_to_string(root.join("deny.toml")).expect("read deny.toml");

    let audit_ids = advisory_ignore_ids(&audit);
    let deny_ids = advisory_ignore_ids(&deny);

    assert!(!audit_ids.is_empty(), "expected advisory ignores");
    assert_eq!(
        audit_ids, deny_ids,
        "keep .cargo/audit.toml and deny.toml advisory ignore lists in sync"
    );
}

#[test]
fn backend_schema_app_settings_seed_matches_migration() {
    let root = repo_root();
    let migration = fs::read_to_string(root.join("crates/core/migrations/001_init.sql"))
        .expect("read migration");
    let schema = fs::read_to_string(root.join("docs/Backend_Schema")).expect("read schema doc");

    let actual = seed_keys(&migration);
    let documented = seed_keys(&schema);

    assert!(!actual.is_empty(), "expected app_settings seed rows");
    assert_eq!(
        documented, actual,
        "docs/Backend_Schema app_settings seed block is stale"
    );
}
