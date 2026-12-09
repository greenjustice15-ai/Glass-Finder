//! `GlassFinderService.exe`: the small privileged service that reads NTFS
//! metadata (`docs/ARCHITECTURE.md`, section 4).
//!
//! It runs as LocalSystem, enumerates volumes, reads the MFT sequentially,
//! follows each volume's USN journal and re-reads changed MFT records, and
//! streams compact metadata batches to `GlassFinder.exe` over
//! `\\.\pipe\GlassFinder Service`. Both ends of the pipe authenticate each
//! other's process. It holds no index, and it never reads file contents,
//! writes to a volume, runs commands or accepts paths to open.
//!
//! - [`session`]: the protocol of one connection over any [`session::Host`]
//!   (platform-independent, tested everywhere).
//! - [`changes`]: from USN journal records to index changes.
//! - [`convert`]: record states to wire records and back.
//! - Windows only: `server` (accept loop, client check, log), `install`
//!   (`-install`, `-uninstall`, `-allow`), [`client`] (the app's end) and
//!   the Win32 calls in `win`.
//!
//! This library holds the service; the `GlassFinderService` binary is a thin
//! entry point.

pub mod changes;
pub mod convert;
pub mod session;

#[cfg(windows)]
pub mod client;
#[cfg(windows)]
mod install;
#[cfg(windows)]
mod server;
#[cfg(windows)]
#[allow(unsafe_code, reason = "Win32 FFI")]
mod win;

#[cfg(test)]
mod tests;

use std::process::ExitCode;

/// What the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `-svc`: started by the service control manager.
    Service,
    /// `-console`: serve in the foreground (debugging).
    Console,
    /// `-install [-allow <exe>]...`.
    Install(Vec<std::path::PathBuf>),
    /// `-uninstall`.
    Uninstall,
    /// `-allow <exe>...`.
    Allow(Vec<std::path::PathBuf>),
    /// Anything else, or nothing.
    Usage,
}

/// Parses the arguments (without the program name).
pub fn parse_args(args: &[String]) -> Command {
    let paths = |rest: &[String]| -> Option<Vec<std::path::PathBuf>> {
        let mut out = Vec::new();
        let mut it = rest.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "-allow" | "--allow" => out.push(it.next()?.into()),
                _ => return None,
            }
        }
        Some(out)
    };
    let Some((first, rest)) = args.split_first() else {
        return Command::Usage;
    };
    match first.trim_start_matches('-') {
        "svc" if rest.is_empty() => Command::Service,
        "console" if rest.is_empty() => Command::Console,
        "uninstall" | "uninstall-service" if rest.is_empty() => Command::Uninstall,
        "install" | "install-service" => paths(rest).map_or(Command::Usage, Command::Install),
        "allow" if !rest.is_empty() => {
            let mut all = vec![first.clone()];
            all.extend_from_slice(rest);
            // `-allow a -allow b` and `-allow a b` both work.
            let list: Vec<std::path::PathBuf> = all
                .iter()
                .filter(|a| a.trim_start_matches('-') != "allow")
                .map(Into::into)
                .collect();
            if list.is_empty() {
                Command::Usage
            } else {
                Command::Allow(list)
            }
        }
        _ => Command::Usage,
    }
}

/// Printed for [`Command::Usage`].
pub const USAGE: &str = "usage: GlassFinderService -install [-allow <GlassFinder.exe>]...
       GlassFinderService -uninstall
       GlassFinderService -allow <GlassFinder.exe>...
       GlassFinderService -console    (serve in this terminal, for debugging)
The first three need a terminal opened with \"Run as administrator\".";

/// Runs `GlassFinderService.exe`. Started by a double-click in Explorer, it
/// explains itself in a message box instead of a console window that closes
/// at once.
pub fn run() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = parse_args(&args);
    if command == Command::Usage
        && gf_winapp::explain_if_started_from_explorer(DOUBLE_CLICK_MESSAGE)
    {
        return ExitCode::SUCCESS;
    }
    run_command(command)
}

#[cfg(windows)]
fn run_command(command: Command) -> ExitCode {
    let report = |r: Result<Vec<String>, String>| match r {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("GlassFinderService: {e}");
            ExitCode::FAILURE
        }
    };
    match command {
        Command::Service => match win::scm::dispatch() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!(
                    "GlassFinderService -svc: {e} (only the service control manager starts it this way)"
                );
                ExitCode::FAILURE
            }
        },
        Command::Console => match server::run_in_console() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("GlassFinderService: {e}");
                ExitCode::FAILURE
            }
        },
        Command::Install(clients) => report(install::install(&clients)),
        Command::Uninstall => report(install::uninstall()),
        Command::Allow(clients) => report(install::allow(&clients)),
        Command::Usage => {
            eprintln!("GlassFinderService {}\n{USAGE}", env!("CARGO_PKG_VERSION"));
            ExitCode::from(2)
        }
    }
}

#[cfg(not(windows))]
fn run_command(command: Command) -> ExitCode {
    if command == Command::Usage {
        eprintln!("GlassFinderService {}\n{USAGE}", env!("CARGO_PKG_VERSION"));
        return ExitCode::from(2);
    }
    eprintln!("GlassFinderService runs on Windows only");
    ExitCode::FAILURE
}

/// Shown when `GlassFinderService.exe` is double-clicked.
const DOUBLE_CLICK_MESSAGE: &str = "GlassFinderService.exe is Glass Finder's background \
service. It has no window: it reads the file system so searches stay up to date.\n\n\
To install it, run `GlassFinderService -install` in a terminal opened with \
\"Run as administrator\"; `GlassFinderService -uninstall` removes it again.";
