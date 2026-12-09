//! The pipe server: accepts clients, checks who they are, serves each on a
//! thread of its own (Windows).

use crate::session::serve;
use crate::win::pipe::{PipeServer, client_pid, connect};
use crate::win::process::{file_sha256, image_path};
use crate::win::registry::{allowed_clients, hex};
use crate::win::volume::NtfsHost;
use gf_protocol::{Message, SERVICE_PIPE};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static STOP: AtomicBool = AtomicBool::new(false);
static LOG_FILE: Mutex<Option<File>> = Mutex::new(None);

/// The program name and version the service sends in its welcome.
pub fn agent() -> String {
    format!("GlassFinderService {}", env!("CARGO_PKG_VERSION"))
}

/// Writes a line to the log: `%ProgramData%\Glass Finder\service.log` when
/// running as a service, standard error otherwise.
pub fn log(line: &str) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut file = LOG_FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match file.as_mut() {
        Some(f) => {
            let _ = writeln!(f, "{secs} {line}");
        }
        None => eprintln!("{line}"),
    }
}

fn open_log() {
    let Some(dir) = std::env::var_os("ProgramData").map(|d| PathBuf::from(d).join("Glass Finder"))
    else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("service.log");
    // Keep one older log of up to 1 MiB.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::rename(&path, dir.join("service.old.log"));
    }
    if let Ok(f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        *LOG_FILE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(f);
    }
}

/// Asks the accept loop to end (it is woken by a connection of its own).
pub fn request_stop() {
    STOP.store(true, Ordering::SeqCst);
    let _ = connect(SERVICE_PIPE);
}

/// The body of the service: serves until stopped; returns the exit code.
pub fn run_as_service() -> u32 {
    open_log();
    log(&format!("{} started", agent()));
    match accept_loop() {
        Ok(()) => {
            log("stopped");
            0
        }
        Err(e) => {
            log(&format!("stopped: {e}"));
            1
        }
    }
}

/// Serves in the foreground (for debugging; needs administrator rights).
///
/// # Errors
///
/// When the pipe cannot be created.
pub fn run_in_console() -> std::io::Result<()> {
    log(&format!("{} serving {SERVICE_PIPE}; Ctrl+C ends", agent()));
    accept_loop()
}

fn accept_loop() -> std::io::Result<()> {
    let mut server = PipeServer::new(SERVICE_PIPE)?;
    let mut failures = 0;
    while !STOP.load(Ordering::SeqCst) {
        match server.accept() {
            Ok(pipe) => {
                failures = 0;
                if STOP.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::spawn(move || handle(pipe));
            }
            // The first instance failing means the name is taken.
            Err(e) if server.is_first() => return Err(e),
            Err(e) => {
                failures += 1;
                log(&format!("accept failed: {e}"));
                if failures > 20 {
                    return Err(e);
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    }
    Ok(())
}

fn handle(mut pipe: File) {
    if let Err(why) = authenticate(&pipe) {
        log(&format!("refused a client: {why}"));
        let _ = Message::Error(format!("access denied: {why}")).send(&mut pipe);
        let _ = pipe.sync_all();
        return;
    }
    if let Err(e) = serve(&mut pipe, &NtfsHost, &agent()) {
        // Clients that go away end here; nothing to report.
        if e.kind() != std::io::ErrorKind::BrokenPipe {
            log(&format!("session ended: {e}"));
        }
    }
    // Let the client read what is still in the pipe before it closes.
    let _ = pipe.sync_all();
}

/// The client's executable must hash to a value on the allowlist.
fn authenticate(pipe: &File) -> Result<(), String> {
    let pid = client_pid(pipe).map_err(|e| format!("client process id: {e}"))?;
    let path = image_path(pid).map_err(|e| format!("client {pid}: {e}"))?;
    let hash = file_sha256(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let allowed = allowed_clients().map_err(|e| format!("allowlist: {e}"))?;
    if allowed.contains(&hash) {
        Ok(())
    } else {
        Err(format!(
            "{} (SHA-256 {}) is not an allowed client",
            path.display(),
            hex(&hash)
        ))
    }
}
