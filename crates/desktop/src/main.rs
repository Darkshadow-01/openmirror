#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;

fn fail(message: &str) -> ! {
    // Ignore write failures: a missing console/redirected handle must not
    // change the smoke exit code into a panic.
    let _ = writeln!(std::io::stderr(), "{message}");
    std::process::exit(1);
}

fn main() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--release-smoke") {
        let Some(resource_dir) = args.next() else {
            fail("usage: openmirror-desktop --release-smoke <resource-dir>");
        };
        match openmirror_desktop::run_release_smoke(std::path::PathBuf::from(resource_dir)) {
            Ok(report) => {
                let _ = writeln!(std::io::stdout(), "{report}");
            }
            Err(error) => fail(&format!("release smoke failed: {error}")),
        }
        return;
    }
    openmirror_desktop::run();
}
