//! The service as the app's [`VolumeSource`] (Windows): each call opens a
//! connection to `GlassFinderService`, which checks this executable against
//! its allowlist, and checks in turn that it talks to the installed service.

use crate::core::{FollowEnd, JournalStart, SourceVolume, VolumeSource};
use gf_engine::source::ntfs::entries::{RecordChange, RecordState};
use gf_service::client::{ClientError, FollowOutcome, ServerCheck, ServiceClient};

/// Reads volumes through `GlassFinderService`.
#[derive(Debug, Default)]
pub struct ServiceSource;

fn connect() -> Result<ServiceClient, String> {
    ServiceClient::connect(ServerCheck::InstalledService).map_err(|e| e.to_string())
}

impl VolumeSource for ServiceSource {
    fn volumes(&self) -> Vec<SourceVolume> {
        match ServiceClient::connect(ServerCheck::InstalledService) {
            Ok(mut c) => match c.volumes() {
                Ok(v) => v
                    .iter()
                    .map(|v| SourceVolume {
                        letter: v.letter,
                        journal_id: v.journal_id,
                        first_usn: v.first_usn,
                        next_usn: v.next_usn,
                    })
                    .collect(),
                Err(e) => {
                    eprintln!("Glass Finder: asking the service for volumes: {e}");
                    Vec::new()
                }
            },
            // Not installed: crawl, as before the service existed.
            Err(ClientError::NotRunning) => Vec::new(),
            Err(e) => {
                eprintln!("Glass Finder: not using the service: {e}");
                Vec::new()
            }
        }
    }

    fn scan(
        &self,
        letter: u8,
        on_batch: &mut dyn FnMut(Vec<RecordState>),
    ) -> Result<JournalStart, String> {
        let at = connect()?
            .scan(letter, on_batch)
            .map_err(|e| e.to_string())?;
        Ok(JournalStart {
            journal_id: at.journal_id,
            next_usn: at.next_usn,
        })
    }

    fn follow(
        &self,
        letter: u8,
        start: JournalStart,
        on_changes: &mut dyn FnMut(i64, Vec<RecordChange>) -> bool,
    ) -> Result<FollowEnd, String> {
        let end = connect()?
            .follow(letter, start.journal_id, start.next_usn, on_changes)
            .map_err(|e| e.to_string())?;
        Ok(match end {
            FollowOutcome::Stopped => FollowEnd::Stopped,
            FollowOutcome::JournalGone => FollowEnd::JournalGone,
            FollowOutcome::Closed => FollowEnd::Closed,
        })
    }
}
