//! Talks to the running service the way the app does: lists the volumes,
//! scans one and follows its journal, printing what arrives.
//!
//! ```text
//! cargo run --release -p gf-service --example service_probe -- C: [--follow=SECONDS] [--any-server]
//! ```
//!
//! The probe's own executable must be on the service's allowlist
//! (`GlassFinderService -allow <path to service_probe.exe>`, elevated).
//! `--any-server` accepts a server that is not the installed service
//! (`GlassFinderService -console`).

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    windows_main::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("service_probe runs on Windows only");
}

#[cfg(windows)]
mod windows_main {
    use gf_engine::source::ntfs::entries::RecordChange;
    use gf_service::client::{ServerCheck, ServiceClient};
    use std::process::ExitCode;
    use std::time::{Duration, Instant};

    pub fn run() -> ExitCode {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let letter = args
            .iter()
            .find(|a| !a.starts_with("--"))
            .and_then(|a| a.bytes().next())
            .unwrap_or(b'C')
            .to_ascii_uppercase();
        let follow = args
            .iter()
            .find_map(|a| a.strip_prefix("--follow="))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(30);
        let check = if args.iter().any(|a| a == "--any-server") {
            ServerCheck::AnyServer
        } else {
            ServerCheck::InstalledService
        };
        match probe(letter, follow, check) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("service_probe: {e}");
                ExitCode::FAILURE
            }
        }
    }

    fn probe(
        letter: u8,
        follow: u64,
        check: ServerCheck,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let t = Instant::now();
        let mut c = ServiceClient::connect(check)?;
        println!("connected to {} in {:?}", c.agent, t.elapsed());
        for v in c.volumes()? {
            println!(
                "  {}: {} serial {:016X}, {} MFT records, journal {:X} USN {}..{}",
                char::from(v.letter),
                v.file_system,
                v.serial,
                v.mft_records,
                v.journal_id,
                v.first_usn,
                v.next_usn
            );
        }
        let t = Instant::now();
        let (mut records, mut names, mut batches) = (0u64, 0u64, 0u64);
        let at = c.scan(letter, &mut |batch| {
            batches += 1;
            records += batch.len() as u64;
            names += batch.iter().map(|s| s.names.len() as u64).sum::<u64>();
        })?;
        println!(
            "scanned {}: {records} records, {names} names in {batches} batches, {:.2} s; journal {:X} at USN {}",
            char::from(letter),
            t.elapsed().as_secs_f64(),
            at.journal_id,
            at.next_usn
        );
        if follow == 0 {
            return Ok(());
        }
        println!(
            "following for {follow} s; change some files on {}: now",
            char::from(letter)
        );
        let end = Instant::now() + Duration::from_secs(follow);
        let c = ServiceClient::connect(check)?;
        let outcome = c.follow(letter, at.journal_id, at.next_usn, &mut |usn, changes| {
            for ch in &changes {
                match ch {
                    RecordChange::Upsert(s) => {
                        let names: Vec<String> = s
                            .names
                            .iter()
                            .map(|n| {
                                format!(
                                    "{}/{}",
                                    n.parent.record,
                                    n.name.as_name().to_string_lossy()
                                )
                            })
                            .collect();
                        println!(
                            "  upsert {} seq {} size {} {}",
                            s.record,
                            s.sequence,
                            s.meta.size,
                            names.join(" | ")
                        );
                    }
                    RecordChange::Remove(f) => println!("  remove {} seq {}", f.record, f.sequence),
                }
            }
            if changes.is_empty() {
                println!("  (quiet, USN {usn})");
            }
            Instant::now() < end
        })?;
        println!("follow ended: {outcome:?}");
        Ok(())
    }
}
