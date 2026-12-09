//! One client connection: the protocol, independent of where the volumes
//! come from ([`Host`]).

use crate::convert::{change_to_wire, to_wire};
use gf_engine::source::ntfs::entries::{RecordChange, RecordState};
use gf_protocol::{Message, PROTOCOL_VERSION, VolumeInfo};
use std::io::{self, Read, Write};

/// Records per [`Message::Records`] batch.
pub const BATCH: usize = 4096;

/// Where a scan started in the volume's journal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JournalPosition {
    /// The journal's id (0 when the volume has none).
    pub journal_id: u64,
    /// Its next USN when the scan started.
    pub next_usn: i64,
}

/// Why following a volume ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowEnd {
    /// The client went away (a send failed).
    Closed,
    /// The checkpoint is no longer in the journal.
    JournalGone,
}

/// The volumes a session serves.
pub trait Host: Sync {
    /// The volumes that can be read.
    fn volumes(&self) -> Vec<VolumeInfo>;

    /// Reads the whole MFT of a volume, handing every record state to
    /// `on_state` until it returns false. Returns where the journal stood
    /// before the scan.
    ///
    /// # Errors
    ///
    /// A text for the client.
    fn scan(
        &self,
        letter: u8,
        on_state: &mut dyn FnMut(RecordState) -> bool,
    ) -> Result<JournalPosition, String>;

    /// Follows a volume's journal from `from_usn` on, handing each batch of
    /// changes and the USN to continue from to `on_changes` (also with no
    /// changes now and then, so a closed client is noticed) until it returns
    /// false or the journal no longer holds the position.
    ///
    /// # Errors
    ///
    /// A text for the client.
    fn follow(
        &self,
        letter: u8,
        journal_id: u64,
        from_usn: i64,
        on_changes: &mut dyn FnMut(i64, &[RecordChange]) -> bool,
    ) -> Result<FollowEnd, String>;
}

/// Serves one client until it closes the connection or follows a volume to
/// its end.
///
/// # Errors
///
/// Read and write errors of the connection.
pub fn serve<S: Read + Write>(stream: &mut S, host: &dyn Host, agent: &str) -> io::Result<()> {
    match Message::receive(stream)? {
        Some(Message::Hello { version, .. }) if version == PROTOCOL_VERSION => Message::Welcome {
            version: PROTOCOL_VERSION,
            agent: agent.to_owned(),
        }
        .send(stream)?,
        Some(Message::Hello { version, .. }) => {
            return Message::Error(format!(
                "protocol version {version} is not supported (the service speaks {PROTOCOL_VERSION})"
            ))
            .send(stream);
        }
        Some(_) => return Message::Error("expected a hello".into()).send(stream),
        None => return Ok(()),
    }
    while let Some(m) = Message::receive(stream)? {
        match m {
            Message::ListVolumes => Message::Volumes(host.volumes()).send(stream)?,
            Message::Scan { letter } => scan(stream, host, letter)?,
            Message::Follow {
                letter,
                journal_id,
                from_usn,
            } => return follow(stream, host, letter, journal_id, from_usn),
            other => {
                Message::Error(format!("unexpected message {:?}", other.encode().0))
                    .send(stream)?;
            }
        }
    }
    Ok(())
}

fn scan<S: Write>(stream: &mut S, host: &dyn Host, letter: u8) -> io::Result<()> {
    let mut batch = Vec::with_capacity(BATCH);
    let mut failed = None;
    let result = host.scan(letter, &mut |s| {
        batch.push(to_wire(&s));
        if batch.len() < BATCH {
            return true;
        }
        let records = std::mem::replace(&mut batch, Vec::with_capacity(BATCH));
        match (Message::Records { letter, records }).send(stream) {
            Ok(()) => true,
            Err(e) => {
                failed = Some(e);
                false
            }
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    match result {
        Ok(at) => {
            if !batch.is_empty() {
                Message::Records {
                    letter,
                    records: batch,
                }
                .send(stream)?;
            }
            Message::ScanDone {
                letter,
                journal_id: at.journal_id,
                next_usn: at.next_usn,
            }
            .send(stream)
        }
        Err(e) => Message::Error(e).send(stream),
    }
}

fn follow<S: Write>(
    stream: &mut S,
    host: &dyn Host,
    letter: u8,
    journal_id: u64,
    from_usn: i64,
) -> io::Result<()> {
    let mut failed = None;
    let result = host.follow(letter, journal_id, from_usn, &mut |next_usn, changes| {
        let m = Message::Changes {
            letter,
            next_usn,
            changes: changes.iter().map(change_to_wire).collect(),
        };
        match m.send(stream) {
            Ok(()) => true,
            Err(e) => {
                failed = Some(e);
                false
            }
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    match result {
        Ok(FollowEnd::Closed) => Ok(()),
        Ok(FollowEnd::JournalGone) => Message::JournalGone { letter }.send(stream),
        Err(e) => Message::Error(e).send(stream),
    }
}
