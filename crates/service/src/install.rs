//! `-install`, `-uninstall` and `-allow` (Windows, administrators only).
//!
//! The service runs as LocalSystem, so its executable must not be writable
//! by users: `-install` copies it to `%ProgramFiles%\Glass Finder` (where
//! only administrators can write) and registers that copy. The allowlist
//! holds SHA-256 hashes of the client executables; `-install` adds
//! `GlassFinder.exe` from the folder it is run from when there is one.

use crate::win::process::file_sha256;
use crate::win::registry::{allowed_clients, delete_key, hex, set_allowed_clients};
use crate::win::scm;
use std::io;
use std::path::{Path, PathBuf};

/// Where the service's executable is installed.
pub fn install_dir() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from)
        .join("Glass Finder")
}

fn explain(e: &io::Error, what: &str) -> String {
    if e.kind() == io::ErrorKind::PermissionDenied {
        format!("{what}: access denied. Run it in a terminal opened with \"Run as administrator\".")
    } else {
        format!("{what}: {e}")
    }
}

/// Adds the executables to the allowlist; returns the lines to print.
///
/// # Errors
///
/// A message for the user.
pub fn allow(clients: &[PathBuf]) -> Result<Vec<String>, String> {
    let mut list = allowed_clients().map_err(|e| explain(&e, "reading the allowlist"))?;
    let mut out = Vec::new();
    for path in clients {
        let hash = file_sha256(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if list.contains(&hash) {
            out.push(format!(
                "already allowed: {} ({})",
                path.display(),
                hex(&hash)
            ));
        } else {
            list.push(hash);
            out.push(format!("allowed: {} ({})", path.display(), hex(&hash)));
        }
    }
    set_allowed_clients(&list).map_err(|e| explain(&e, "writing the allowlist"))?;
    Ok(out)
}

/// Installs or updates the service and starts it.
///
/// # Errors
///
/// A message for the user.
pub fn install(clients: &[PathBuf]) -> Result<Vec<String>, String> {
    let me = std::env::current_exe().map_err(|e| format!("own path: {e}"))?;
    let dir = install_dir();
    let target = dir.join("GlassFinderService.exe");
    let mut clients = clients.to_vec();
    if clients.is_empty()
        && let Some(app) = me.parent().map(|d| d.join("GlassFinder.exe"))
        && app.is_file()
    {
        clients.push(app);
    }
    let mut out = allow(&clients)?;
    let copy = || -> io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        if !same_file(&me, &target) {
            std::fs::copy(&me, &target)?;
        }
        Ok(())
    };
    scm::install(&target, copy).map_err(|e| explain(&e, "installing the service"))?;
    out.push(format!(
        "installed and started {} as {}",
        target.display(),
        scm::SERVICE_NAME
    ));
    if clients.is_empty() {
        out.push(
            "no client allowed yet: run `GlassFinderService -allow <path to GlassFinder.exe>`"
                .into(),
        );
    }
    Ok(out)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Stops and removes the service, its installed executable and its
/// registry key.
///
/// # Errors
///
/// A message for the user.
pub fn uninstall() -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    match scm::uninstall() {
        Ok(true) => out.push(format!("removed the service {}", scm::SERVICE_NAME)),
        Ok(false) => out.push("the service was not installed".into()),
        Err(e) => return Err(explain(&e, "removing the service")),
    }
    delete_key().map_err(|e| explain(&e, "removing the allowlist"))?;
    let target = install_dir().join("GlassFinderService.exe");
    if target.exists() {
        // The process may take a moment to let go of its executable.
        let mut removed = false;
        for _ in 0..50 {
            if std::fs::remove_file(&target).is_ok() {
                removed = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if removed {
            let _ = std::fs::remove_dir(install_dir());
            out.push(format!("deleted {}", target.display()));
        } else {
            out.push(format!(
                "could not delete {} (still in use?)",
                target.display()
            ));
        }
    }
    Ok(out)
}
