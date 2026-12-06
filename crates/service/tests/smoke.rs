//! Smoke test: the `GlassFinderService` binary builds, starts and exits.

use std::process::Command;

#[test]
fn binary_starts_and_reports_the_stub() {
    let output = Command::new(env!("CARGO_BIN_EXE_GlassFinderService"))
        .output()
        .expect("GlassFinderService should start");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "the stub must exit with a failure code"
    );
    assert!(
        stderr.contains("not implemented yet"),
        "unexpected stderr: {stderr}"
    );
}
