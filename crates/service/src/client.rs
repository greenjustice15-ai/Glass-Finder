//! The client end, for `GlassFinder.exe` (Windows).
//!
//! [`ServiceClient::connect`] makes sure the process on the other end of the
//! pipe is the installed service: its process id must be the one the service
//! control manager reports for `GlassFinderService`. A process that took the
//! pipe name first (pipe squatting) has another id and is refused before
//! anything is sent.

use crate::convert::{change_from_wire, from_wire};
use crate::session::JournalPosition;
use crate::win::pipe::{connect, server_pid};
use crate::win::scm::service_pid;
use gf_engine::source::ntfs::entries::{RecordChange, RecordState};
use gf_protocol::{Message, PROTOCOL_VERSION, SERVICE_PIPE, VolumeInfo};
use std::fmt;
use std::fs::File;
use std::io;

/// Which server to accept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerCheck {
    /// Only the installed, running service.
    InstalledService,
    /// Any process serving the pipe (`GlassFinderService -console` while
    /// debugging). Never use it in the app.
    AnyServer,
}

/// Why talking to the service failed.
#[derive(Debug)]
pub enum ClientError {
    /// The service is not installed or not running.
    NotRunning,
    /// Another process serves the pipe.
    NotTheService(String),
    /// The service refused (for example: this program is not on its
    /// allowlist).
    Refused(String),
    /// Reading or writing the pipe failed.
    Io(io::Error),
    /// The service answered something unexpected.
    Protocol(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRunning => f.write_str("the Glass Finder service is not running"),
            Self::NotTheService(why) => write!(f, "the pipe is not served by the service: {why}"),
            Self::Refused(why) => write!(f, "the service refused: {why}"),
            Self::Io(e) => write!(f, "service pipe: {e}"),
            Self::Protocol(why) => write!(f, "service protocol: {why}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<io::Error> for ClientError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// How following a volume ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowOutcome {
    /// The callback asked to stop.
    Stopped,
    /// The journal no longer holds the position: scan again.
    JournalGone,
    /// The service closed the connection (it stopped).
    Closed,
}

/// A connection to the service.
#[derive(Debug)]
pub struct ServiceClient {
    pipe: File,
    /// The service's program name and version.
    pub agent: String,
}

impl ServiceClient {
    /// Connects, checks the server and says hello.
    ///
    /// # Errors
    ///
    /// [`ClientError::NotRunning`] when nobody serves the pipe or the service
    /// is not running; the other variants as documented there.
    pub fn connect(check: ServerCheck) -> Result<Self, ClientError> {
        if check == ServerCheck::InstalledService && service_pid()?.is_none() {
            return Err(ClientError::NotRunning);
        }
        let mut pipe = match connect(SERVICE_PIPE) {
            Ok(p) => p,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(ClientError::NotRunning),
            Err(e) => return Err(e.into()),
        };
        if check == ServerCheck::InstalledService {
            let server = server_pid(&pipe)?;
            match service_pid()? {
                Some(pid) if pid == server => {}
                Some(pid) => {
                    return Err(ClientError::NotTheService(format!(
                        "process {server} serves the pipe, the service is process {pid}"
                    )));
                }
                None => return Err(ClientError::NotRunning),
            }
        }
        Message::Hello {
            version: PROTOCOL_VERSION,
            agent: format!("GlassFinder {}", env!("CARGO_PKG_VERSION")),
        }
        .send(&mut pipe)?;
        match Message::receive(&mut pipe)? {
            Some(Message::Welcome { version, agent }) if version == PROTOCOL_VERSION => {
                Ok(Self { pipe, agent })
            }
            Some(Message::Welcome { version, .. }) => Err(ClientError::Protocol(format!(
                "the service speaks protocol {version}, this program {PROTOCOL_VERSION}"
            ))),
            Some(Message::Error(why)) => Err(ClientError::Refused(why)),
            Some(other) => Err(unexpected(&other)),
            None => Err(ClientError::Refused("closed the connection".into())),
        }
    }

    fn receive(&mut self) -> Result<Message, ClientError> {
        match Message::receive(&mut self.pipe)? {
            Some(Message::Error(why)) => Err(ClientError::Refused(why)),
            Some(m) => Ok(m),
            None => Err(ClientError::Io(io::ErrorKind::UnexpectedEof.into())),
        }
    }

    /// The volumes the service can read.
    ///
    /// # Errors
    ///
    /// As for [`ServiceClient::connect`].
    pub fn volumes(&mut self) -> Result<Vec<VolumeInfo>, ClientError> {
        Message::ListVolumes.send(&mut self.pipe)?;
        match self.receive()? {
            Message::Volumes(v) => Ok(v),
            other => Err(unexpected(&other)),
        }
    }

    /// Reads a volume's MFT, handing each batch of record states to
    /// `on_batch`. Returns where the journal stood when the scan began.
    ///
    /// # Errors
    ///
    /// As for [`ServiceClient::connect`].
    pub fn scan(
        &mut self,
        letter: u8,
        on_batch: &mut dyn FnMut(Vec<RecordState>),
    ) -> Result<JournalPosition, ClientError> {
        Message::Scan { letter }.send(&mut self.pipe)?;
        loop {
            match self.receive()? {
                Message::Records { records, .. } => {
                    on_batch(records.iter().map(from_wire).collect());
                }
                Message::ScanDone {
                    journal_id,
                    next_usn,
                    ..
                } => {
                    return Ok(JournalPosition {
                        journal_id,
                        next_usn,
                    });
                }
                other => return Err(unexpected(&other)),
            }
        }
    }

    /// Follows a volume's journal from `from_usn`, handing every batch of
    /// changes and the new checkpoint to `on_changes` until it returns false
    /// (checked at least every 10 s, when the service sends an empty batch).
    /// The connection is used up.
    ///
    /// # Errors
    ///
    /// As for [`ServiceClient::connect`].
    pub fn follow(
        mut self,
        letter: u8,
        journal_id: u64,
        from_usn: i64,
        on_changes: &mut dyn FnMut(i64, Vec<RecordChange>) -> bool,
    ) -> Result<FollowOutcome, ClientError> {
        Message::Follow {
            letter,
            journal_id,
            from_usn,
        }
        .send(&mut self.pipe)?;
        loop {
            let m = match Message::receive(&mut self.pipe) {
                Ok(Some(m)) => m,
                Ok(None) => return Ok(FollowOutcome::Closed),
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
                    return Ok(FollowOutcome::Closed);
                }
                Err(e) => return Err(e.into()),
            };
            match m {
                Message::Changes {
                    next_usn, changes, ..
                } => {
                    if !on_changes(next_usn, changes.iter().map(change_from_wire).collect()) {
                        return Ok(FollowOutcome::Stopped);
                    }
                }
                Message::JournalGone { .. } => return Ok(FollowOutcome::JournalGone),
                Message::Error(why) => return Err(ClientError::Refused(why)),
                other => return Err(unexpected(&other)),
            }
        }
    }
}

fn unexpected(m: &Message) -> ClientError {
    ClientError::Protocol(format!("unexpected message of kind {}", m.encode().0))
}
