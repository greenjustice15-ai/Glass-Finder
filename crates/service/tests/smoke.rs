//! Smoke test: the `GlassFinderService` binary builds, starts and explains
//! its command line.

use std::process::Command;

#[test]
fn binary_without_arguments_prints_usage() {
    let output = Command::new(env!("CARGO_BIN_EXE_GlassFinderService"))
        .output()
        .expect("GlassFinderService should start");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "stderr: {stderr}");
    assert!(stderr.contains("-install"), "unexpected stderr: {stderr}");
}

#[test]
fn svc_outside_the_service_manager_fails() {
    let output = Command::new(env!("CARGO_BIN_EXE_GlassFinderService"))
        .arg("-svc")
        .output()
        .expect("GlassFinderService should start");
    assert!(!output.status.success());
}
