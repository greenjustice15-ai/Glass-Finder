//! Gives `GlassFinderService.exe` the Glass Finder icon, version information
//! and manifest.

fn main() {
    gf_build::windows_resources(&gf_build::Executable {
        file_name: "GlassFinderService.exe",
        description: "Glass Finder service",
    });
}
