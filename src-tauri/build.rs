//! Runs `tauri-build` for Windows targets: it checks `tauri.conf.json`,
//! prepares the permission files `generate_context!` reads, and embeds the
//! icon, version information and manifest into `GlassFinder.exe`. Other
//! targets build the platform-independent core only.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        tauri_build::build();
    }
}
