// Windows: tauri-winres embeds the Common-Controls v6 app manifest as a
// compiled resource attached to `[[bin]]` targets only. The `cargo test`
// harness for this lib is a separate exe with NO manifest, so it binds the
// comctl32 v5 System32 stub, which lacks `TaskDialogIndirect` (imported
// transitively via tao/muda), and the loader kills the process at startup with
// STATUS_ENTRYPOINT_NOT_FOUND (0xc0000139) before a single test runs
// (tauri-apps/tauri#13419, #13948; rust-embed-resource#69).
//
// Fix (verified upstream pattern, tauri-apps/tauri#4830): have tauri skip its
// resource manifest and embed the identical one through the linker instead, so
// bins AND test harnesses carry it. `windows-app-manifest.xml` is a 1:1 copy
// of tauri-build's default manifest; keep it that way.
//
// `CARGO_CFG_TARGET_OS` (not `cfg!(windows)`) because build scripts compile
// for the host, and this must key off the TARGET being built.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        tauri_build::try_build(
            tauri_build::Attributes::new()
                .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest()),
        )?;
        // Absolute path: the linker's working directory is not the package
        // root. `cargo::rustc-link-arg` reaches binaries, tests (including the
        // lib unit-test harness), examples and benches alike.
        let manifest =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("windows-app-manifest.xml");
        println!("cargo::rerun-if-changed={}", manifest.display());
        println!("cargo::rustc-link-arg=/MANIFEST:EMBED");
        println!(
            "cargo::rustc-link-arg=/MANIFESTINPUT:{}",
            manifest.display()
        );
    } else {
        tauri_build::build();
    }
    Ok(())
}
