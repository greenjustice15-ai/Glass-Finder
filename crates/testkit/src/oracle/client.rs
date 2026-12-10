//! The IPC pipe client (Windows only): connects to a running Everything
//! instance and runs searches ([`super::ipc`] has the wire format).
//!
//! Everything 1.5 serves `\\.\PIPE\Everything IPC Session <n> (<instance>)`
//! (ES tries that name, then the one without the session). The client lists
//! `\\.\pipe\` and takes the pipe whose name starts with `Everything IPC`
//! and ends with the instance in parentheses, so it needs no Win32 calls of
//! its own: the pipe is opened like a file.

use super::ipc::{self, ReplyReader, Results, Search};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::time::{Duration, Instant};

/// A connection to one Everything instance.
pub struct Client {
    pipe: File,
}

/// The pipe names of a named instance's IPC server that exist now.
///
/// # Errors
///
/// When `\\.\pipe\` cannot be listed.
pub fn pipe_names(instance: &str) -> io::Result<Vec<String>> {
    let suffix = format!("({instance})");
    let mut names: Vec<String> = std::fs::read_dir(r"\\.\pipe\")?
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("Everything IPC") && n.ends_with(&suffix))
        .collect();
    names.sort();
    Ok(names)
}

impl Client {
    /// Connects to the instance, waiting up to `timeout` for its pipe.
    ///
    /// # Errors
    ///
    /// No pipe within the timeout, or the pipe cannot be opened.
    pub fn connect(instance: &str, timeout: Duration) -> io::Result<Self> {
        let start = Instant::now();
        loop {
            let mut last = io::Error::new(io::ErrorKind::NotFound, "no Everything IPC pipe");
            for name in pipe_names(instance)? {
                match OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(format!(r"\\.\pipe\{name}"))
                {
                    Ok(pipe) => return Ok(Self { pipe }),
                    Err(e) => last = e,
                }
            }
            if start.elapsed() > timeout {
                return Err(last);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Sends a command and returns the whole reply payload.
    ///
    /// # Errors
    ///
    /// Pipe and protocol errors.
    pub fn command(&mut self, code: u32, payload: &[u8]) -> io::Result<Vec<u8>> {
        ipc::write_message(&mut self.pipe, code, payload)?;
        let mut out = Vec::new();
        ReplyReader::new(&mut self.pipe).read_to_end(&mut out)?;
        Ok(out)
    }

    /// Everything's version (`major.minor.revision.build`).
    ///
    /// # Errors
    ///
    /// Pipe and protocol errors.
    pub fn version(&mut self) -> io::Result<String> {
        let mut parts = Vec::new();
        for code in ipc::COMMAND_GET_MAJOR_VERSION..ipc::COMMAND_GET_MAJOR_VERSION + 4 {
            let r = self.command(code, &[])?;
            let mut b = [0u8; 4];
            let n = r.len().min(4);
            b[..n].copy_from_slice(&r[..n]);
            parts.push(u32::from_le_bytes(b).to_string());
        }
        Ok(parts.join("."))
    }

    /// True once the instance has loaded its database (indexes built).
    ///
    /// # Errors
    ///
    /// Pipe and protocol errors.
    pub fn is_db_loaded(&mut self) -> io::Result<bool> {
        let r = self.command(ipc::COMMAND_IS_DB_LOADED, &[])?;
        Ok(r.iter().any(|&b| b != 0))
    }

    /// Runs a search and reads every result.
    ///
    /// # Errors
    ///
    /// Pipe and protocol errors.
    pub fn search(&mut self, search: &Search) -> io::Result<Results> {
        ipc::write_message(&mut self.pipe, ipc::COMMAND_SEARCH, &search.payload())?;
        let mut reply = ReplyReader::new(&mut self.pipe);
        let results = ipc::read_results(&mut reply)?;
        reply.finish()?;
        Ok(results)
    }
}
