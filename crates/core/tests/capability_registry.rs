//! Pins the single machine-readable capability registry
//! (`protocol/v0/capabilities.json`) to the Rust, Kotlin, and Swift constants
//! generated from it, and to the compiled Rust/discovery constants.
//!
//! Regenerate after editing the registry:
//! `cargo test -p openmirror-core --test capability_registry --features test-utils generate_capability_constants`

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Capability {
    name: String,
    #[serde(rename = "const")]
    const_name: String,
    bit: u32,
    mask: u32,
    txt: String,
}

#[derive(Serialize, Deserialize)]
struct Registry {
    schema: u32,
    protocol_version: u16,
    min_supported_protocol_version: u16,
    capabilities: Vec<Capability>,
    known_capabilities_mask: u32,
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn load_registry() -> Registry {
    let path = repo_root().join("protocol/v0/capabilities.json");
    let text = std::fs::read_to_string(&path).expect("read capabilities.json");
    let registry: Registry = serde_json::from_str(&text).expect("parse capabilities.json");
    assert_eq!(registry.schema, 1, "unsupported registry schema");
    for cap in &registry.capabilities {
        assert_eq!(
            cap.mask,
            1u32 << cap.bit,
            "{} mask must equal 1 << bit",
            cap.const_name
        );
    }
    registry
}

fn render_rust(r: &Registry) -> String {
    let mut out = String::from(
        "// @generated from protocol/v0/capabilities.json — do not edit.\n\
         // Regenerate with: cargo test -p openmirror-core --test capability_registry \\\n\
         //   --features test-utils generate_capability_constants\n\n",
    );
    out.push_str(&format!(
        "pub const PROTOCOL_VERSION: u16 = {};\n",
        r.protocol_version
    ));
    out.push_str(&format!(
        "pub const MIN_SUPPORTED_PROTOCOL_VERSION: u16 = {};\n",
        r.min_supported_protocol_version
    ));
    for cap in &r.capabilities {
        out.push_str(&format!(
            "pub const {}: u32 = 1 << {};\n",
            cap.const_name, cap.bit
        ));
    }
    let mut known = r
        .capabilities
        .iter()
        .map(|c| c.const_name.as_str())
        .collect::<Vec<_>>()
        .into_iter();
    let first = known.next().expect("at least one capability");
    out.push_str(&format!("pub const KNOWN_CAPABILITIES: u32 = {first}"));
    for name in known {
        out.push_str(&format!("\n    | {name}"));
    }
    out.push_str(";\n");
    out
}

fn render_kotlin(r: &Registry) -> String {
    let mut out = String::from(
        "// @generated from protocol/v0/capabilities.json — do not edit.\n\
         // Regenerate with: cargo test -p openmirror-core --test capability_registry \\\n\
         //   --features test-utils generate_capability_constants\n\n\
         package com.openmirror.server\n\n",
    );
    out.push_str(&format!(
        "internal const val PROTOCOL_VERSION: Int = {}\n",
        r.protocol_version
    ));
    out.push_str(&format!(
        "internal const val MIN_SUPPORTED_PROTOCOL_VERSION: Int = {}\n",
        r.min_supported_protocol_version
    ));
    for cap in &r.capabilities {
        out.push_str(&format!(
            "internal const val {}: Int = 1 shl {}\n",
            cap.const_name, cap.bit
        ));
    }
    let known = r
        .capabilities
        .iter()
        .map(|c| c.const_name.as_str())
        .collect::<Vec<_>>()
        .join(" or ");
    out.push_str(&format!(
        "internal const val KNOWN_CAPABILITIES: Int = {known}\n"
    ));
    out
}

fn render_swift(r: &Registry) -> String {
    let mut out = String::from(
        "// @generated from protocol/v0/capabilities.json — do not edit.\n\
         // Regenerate with: cargo test -p openmirror-core --test capability_registry \\\n\
         //   --features test-utils generate_capability_constants\n\n\
         import Foundation\n\n\
         enum WireCapabilities {\n",
    );
    out.push_str(&format!(
        "    static let PROTOCOL_VERSION: UInt16 = {}\n",
        r.protocol_version
    ));
    out.push_str(&format!(
        "    static let MIN_SUPPORTED_PROTOCOL_VERSION: UInt16 = {}\n",
        r.min_supported_protocol_version
    ));
    for cap in &r.capabilities {
        out.push_str(&format!(
            "    static let {}: UInt32 = 1 << {}\n",
            cap.const_name, cap.bit
        ));
    }
    let known = r
        .capabilities
        .iter()
        .map(|c| c.const_name.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    out.push_str(&format!(
        "    static let KNOWN_CAPABILITIES: UInt32 = {known}\n}}\n"
    ));
    out
}

fn targets(root: &Path) -> Vec<(PathBuf, String)> {
    let r = load_registry();
    vec![
        (
            root.join("crates/core/src/protocol/capabilities_generated.rs"),
            render_rust(&r),
        ),
        (
            root.join("android-server/server-apk/src/main/java/com/openmirror/server/CapabilitiesGenerated.kt"),
            render_kotlin(&r),
        ),
        (
            root.join("ios-app/OpenMirrorApp/Protocol/CapabilitiesGenerated.swift"),
            render_swift(&r),
        ),
        (
            root.join("android-server/server-apk/src/test/resources/capabilities.json"),
            std::fs::read_to_string(root.join("protocol/v0/capabilities.json")).unwrap(),
        ),
    ]
}

#[test]
#[cfg(feature = "test-utils")]
fn generate_capability_constants() {
    for (path, content) in targets(&repo_root()) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, content).unwrap();
        eprintln!("Wrote {}", path.display());
    }
}

#[test]
fn generated_constants_match_registry() {
    for (path, expected) in targets(&repo_root()) {
        let actual = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        assert_eq!(
            actual,
            expected,
            "{} is stale — regenerate from protocol/v0/capabilities.json with \
             `cargo test -p openmirror-core --test capability_registry --features test-utils generate_capability_constants`",
            path.display()
        );
    }
}

#[test]
fn registry_matches_compiled_constants() {
    use openmirror_core::discovery::CAPABILITY_TXT_NAMES;
    use openmirror_core::protocol::continuity::*;

    let r = load_registry();
    assert_eq!(PROTOCOL_VERSION, r.protocol_version);
    assert_eq!(
        MIN_SUPPORTED_PROTOCOL_VERSION,
        r.min_supported_protocol_version
    );

    let compiled = [
        ("CAPABILITY_VIDEO", CAPABILITY_VIDEO),
        ("CAPABILITY_AUDIO", CAPABILITY_AUDIO),
        ("CAPABILITY_CONTROL", CAPABILITY_CONTROL),
        ("CAPABILITY_CLIPBOARD", CAPABILITY_CLIPBOARD),
        ("CAPABILITY_NOTIFICATIONS", CAPABILITY_NOTIFICATIONS),
        ("CAPABILITY_FILE_TRANSFER", CAPABILITY_FILE_TRANSFER),
    ];
    assert_eq!(compiled.len(), r.capabilities.len());
    for cap in &r.capabilities {
        let (_, actual) = compiled
            .iter()
            .find(|(name, _)| *name == cap.const_name)
            .unwrap_or_else(|| panic!("{} missing from Rust constants", cap.const_name));
        assert_eq!(*actual, cap.mask, "{} mask drift", cap.const_name);
    }
    assert_eq!(KNOWN_CAPABILITIES, r.known_capabilities_mask);

    let txt: Vec<(&str, u32)> = r
        .capabilities
        .iter()
        .map(|c| (c.txt.as_str(), c.mask))
        .collect();
    assert_eq!(
        CAPABILITY_TXT_NAMES.to_vec(),
        txt,
        "discovery TXT names must follow the capability registry"
    );
}
