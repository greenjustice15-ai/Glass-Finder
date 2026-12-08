//! `GlassFinder.exe`: see the `glass_finder` library.

// A GUI program: no console window (debug builds keep it for log output).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    glass_finder::run();
    #[cfg(not(windows))]
    {
        eprintln!("Glass Finder's desktop app runs on Windows only.");
        std::process::exit(1);
    }
}
