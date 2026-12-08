//! Build-script helpers for Glass Finder's Windows executables.
//!
//! [`windows_resources`] gives an executable the Glass Finder icon
//! (`assets/icon/glassfinder.ico`), version information (shown in Explorer's
//! Properties > Details) and an application manifest (modern common controls,
//! per-monitor DPI awareness, Windows 10 and 11). Call it from a binary
//! crate's `build.rs`; it does nothing when the target is not Windows, so the
//! workspace still builds everywhere.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// What one executable says about itself.
#[derive(Clone, Copy, Debug)]
pub struct Executable<'a> {
    /// File name, for example `gf.exe`.
    pub file_name: &'a str,
    /// One line shown as the file description, for example in Task Manager.
    pub description: &'a str,
}

/// The icon file shared by every executable.
pub fn icon_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icon/glassfinder.ico")
}

/// Compiles and links the resources for `exe`. Call from `build.rs`.
///
/// # Panics
///
/// When the target is Windows and the resource compiler fails or cannot be
/// found (it comes with the Windows SDK, part of the C++ build tools): a build
/// script reports errors by panicking.
pub fn windows_resources(exe: &Executable<'_>) {
    let icon = icon_path();
    println!("cargo:rerun-if-changed={}", icon.display());
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo sets CARGO_PKG_VERSION");
    let manifest = out.join("app.manifest");
    std::fs::write(&manifest, MANIFEST).expect("write the manifest");
    let rc = out.join("resources.rc");
    std::fs::write(&rc, resource_script(exe, &version, &icon, &manifest))
        .expect("write the resource script");
    embed_resource::compile(&rc, embed_resource::NONE)
        .manifest_required()
        .expect("compile the Windows resources");
}

/// The `.rc` text: icon 1, version information and the manifest.
fn resource_script(exe: &Executable<'_>, version: &str, icon: &Path, manifest: &Path) -> String {
    let numbers = version_numbers(version);
    let comma = numbers.map(|n| n.to_string()).join(",");
    let internal = exe.file_name.trim_end_matches(".exe");
    let mut s = String::new();
    let _ = writeln!(s, "1 ICON \"{}\"", rc_path(icon));
    let _ = writeln!(s, "1 24 \"{}\"", rc_path(manifest));
    let _ = writeln!(s, "1 VERSIONINFO");
    let _ = writeln!(s, "FILEVERSION {comma}");
    let _ = writeln!(s, "PRODUCTVERSION {comma}");
    let _ = writeln!(s, "FILEOS 0x40004");
    let _ = writeln!(s, "FILETYPE 0x1");
    let _ = writeln!(s, "BEGIN");
    let _ = writeln!(s, "  BLOCK \"StringFileInfo\"");
    let _ = writeln!(s, "  BEGIN");
    let _ = writeln!(s, "    BLOCK \"040904B0\"");
    let _ = writeln!(s, "    BEGIN");
    for (key, value) in [
        ("CompanyName", "Glass Finder"),
        ("FileDescription", exe.description),
        ("FileVersion", version),
        ("InternalName", internal),
        ("OriginalFilename", exe.file_name),
        ("ProductName", "Glass Finder"),
        ("ProductVersion", version),
    ] {
        let _ = writeln!(s, "      VALUE \"{key}\", \"{}\"", rc_string(value));
    }
    let _ = writeln!(s, "    END");
    let _ = writeln!(s, "  END");
    let _ = writeln!(s, "  BLOCK \"VarFileInfo\"");
    let _ = writeln!(s, "  BEGIN");
    let _ = writeln!(s, "    VALUE \"Translation\", 0x409, 1200");
    let _ = writeln!(s, "  END");
    let _ = writeln!(s, "END");
    s
}

/// `1.2.3-beta` → `[1, 2, 3, 0]`; parts that are not numbers count as 0.
fn version_numbers(version: &str) -> [u16; 4] {
    let core = version.split(['-', '+']).next().unwrap_or("");
    let mut n = [0u16; 4];
    for (slot, part) in n.iter_mut().zip(core.split('.')) {
        *slot = part.parse().unwrap_or(0);
    }
    n
}

/// A path for an `.rc` string: forward slashes need no escaping there.
fn rc_path(p: &Path) -> String {
    rc_string(&p.display().to_string().replace('\\', "/"))
}

/// Escapes `"` for an `.rc` string (as `""`).
fn rc_string(s: &str) -> String {
    s.replace('"', "\"\"")
}

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="GlassFinder" version="1.0.0.0"/>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
</assembly>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_numbers_ignore_suffixes() {
        assert_eq!(version_numbers("0.1.0"), [0, 1, 0, 0]);
        assert_eq!(version_numbers("1.2.3-beta.4"), [1, 2, 3, 0]);
        assert_eq!(version_numbers("x"), [0, 0, 0, 0]);
    }

    #[test]
    fn resource_script_has_icon_version_and_manifest() {
        let exe = Executable {
            file_name: "gf.exe",
            description: "Say \"hi\"",
        };
        let s = resource_script(
            &exe,
            "0.1.0",
            Path::new(r"C:\a\icon.ico"),
            Path::new(r"C:\b\app.manifest"),
        );
        assert!(s.starts_with("1 ICON \"C:/a/icon.ico\"\n1 24 \"C:/b/app.manifest\"\n"));
        assert!(s.contains("FILEVERSION 0,1,0,0"));
        assert!(s.contains("VALUE \"InternalName\", \"gf\""));
        assert!(s.contains("VALUE \"FileDescription\", \"Say \"\"hi\"\"\""));
    }

    #[test]
    fn the_icon_exists() {
        assert!(icon_path().is_file(), "{}", icon_path().display());
    }
}
