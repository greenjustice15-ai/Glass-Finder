//! `GlassFinder.exe`'s command-line switches.
//!
//! - `--startup`: start in the tray without showing the window (the "start
//!   with Windows" entry the installer writes).
//! - `--benchmark=<file>`: the built-in measurement run (PROGRESS.md, Phase 2).
//!   The window waits for the index, types a fixed list of searches into its
//!   own search box letter by letter, scrolls its own results list, writes
//!   the timings and memory to `<file>` as JSON and exits. It never sends
//!   keystrokes to other programs. `--linger=<seconds>` keeps it open that
//!   long after writing the report (for screenshots). The window stays on top
//!   and does not take the keyboard focus.

use std::path::PathBuf;

/// The `--startup` switch.
pub const STARTUP_SWITCH: &str = "--startup";

/// A benchmark run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Benchmark {
    /// Where the JSON report goes.
    pub out: PathBuf,
    /// Seconds to stay open after the report is written.
    pub linger_secs: u64,
}

/// What the command line asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// Start in the tray.
    pub start_hidden: bool,
    /// Run the benchmark.
    pub benchmark: Option<Benchmark>,
}

impl Launch {
    /// Reads the switches; unknown arguments are ignored.
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Self {
        let mut launch = Self::default();
        let mut out = None;
        let mut linger_secs = 0;
        for a in args {
            if a == STARTUP_SWITCH {
                launch.start_hidden = true;
            } else if let Some(path) = a.strip_prefix("--benchmark=") {
                if !path.is_empty() {
                    out = Some(PathBuf::from(path));
                }
            } else if let Some(s) = a.strip_prefix("--linger=") {
                linger_secs = s.parse().unwrap_or(0);
            }
        }
        launch.benchmark = out.map(|out| Benchmark { out, linger_secs });
        if launch.benchmark.is_some() {
            launch.start_hidden = false;
        }
        launch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Launch {
        Launch::parse(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn no_switches() {
        assert_eq!(parse(&["GlassFinder.exe"]), Launch::default());
    }

    #[test]
    fn startup_hides() {
        assert!(parse(&["x", "--startup"]).start_hidden);
    }

    #[test]
    fn benchmark_with_linger() {
        let l = parse(&["x", "--benchmark=C:\\b.json", "--linger=12", "--other"]);
        assert_eq!(
            l.benchmark,
            Some(Benchmark {
                out: PathBuf::from("C:\\b.json"),
                linger_secs: 12
            })
        );
        assert!(!l.start_hidden);
        assert_eq!(parse(&["x", "--benchmark="]).benchmark, None);
        assert_eq!(
            parse(&["x", "--benchmark=b.json", "--linger=no"])
                .benchmark
                .unwrap()
                .linger_secs,
            0
        );
    }
}
