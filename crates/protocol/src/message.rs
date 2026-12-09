//! Messages on the service pipe.
//!
//! A session: the client sends [`Message::Hello`], the service answers
//! [`Message::Welcome`] (or [`Message::Error`] and closes). Then the client
//! asks for [`Message::ListVolumes`], [`Message::Scan`] of a volume (answered
//! by [`Message::Records`] batches and one [`Message::ScanDone`]) and
//! [`Message::Follow`] (answered by [`Message::Changes`] whenever the USN
//! journal has news, until the pipe closes, or [`Message::JournalGone`] when
//! the checkpoint is no longer in the journal and the volume must be scanned
//! again).

use crate::records::{decode_records, encode_records};
use crate::{ProtocolError, Reader, Record, Writer, read_frame, write_frame};
use std::io::{self, Read, Write};

/// Frame kinds.
pub mod kind {
    /// [`Message::Hello`](super::Message::Hello).
    pub const HELLO: u8 = 1;
    /// [`Message::ListVolumes`](super::Message::ListVolumes).
    pub const LIST_VOLUMES: u8 = 2;
    /// [`Message::Scan`](super::Message::Scan).
    pub const SCAN: u8 = 3;
    /// [`Message::Follow`](super::Message::Follow).
    pub const FOLLOW: u8 = 4;
    /// [`Message::Welcome`](super::Message::Welcome).
    pub const WELCOME: u8 = 64;
    /// [`Message::Volumes`](super::Message::Volumes).
    pub const VOLUMES: u8 = 65;
    /// [`Message::Records`](super::Message::Records).
    pub const RECORDS: u8 = 66;
    /// [`Message::ScanDone`](super::Message::ScanDone).
    pub const SCAN_DONE: u8 = 67;
    /// [`Message::Changes`](super::Message::Changes).
    pub const CHANGES: u8 = 68;
    /// [`Message::JournalGone`](super::Message::JournalGone).
    pub const JOURNAL_GONE: u8 = 69;
    /// [`Message::Error`](super::Message::Error).
    pub const ERROR: u8 = 127;
}

/// One volume the service can read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VolumeInfo {
    /// Drive letter, `b'C'`.
    pub letter: u8,
    /// Volume serial number.
    pub serial: u64,
    /// File system name, `NTFS`.
    pub file_system: String,
    /// USN journal id (0 when the volume has no journal).
    pub journal_id: u64,
    /// First USN still in the journal.
    pub first_usn: i64,
    /// The next USN the journal will write.
    pub next_usn: i64,
    /// MFT records (in use or not).
    pub mft_records: u64,
}

/// One change in [`Message::Changes`], in journal order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The record exists; this is its state now.
    Upsert(Record),
    /// The record (packed file reference) was deleted.
    Remove(u64),
}

/// A message on the service pipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// Client: protocol version and who is asking.
    Hello {
        /// [`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION).
        version: u32,
        /// Program name and version.
        agent: String,
    },
    /// Client: which volumes can be read?
    ListVolumes,
    /// Client: read the whole MFT of a volume.
    Scan {
        /// Drive letter.
        letter: u8,
    },
    /// Client: send the volume's changes from `from_usn` on.
    Follow {
        /// Drive letter.
        letter: u8,
        /// The journal the checkpoint belongs to.
        journal_id: u64,
        /// First USN wanted (the checkpoint).
        from_usn: i64,
    },
    /// Service: accepted, with its protocol version.
    Welcome {
        /// [`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION).
        version: u32,
        /// Program name and version.
        agent: String,
    },
    /// Service: the readable volumes.
    Volumes(Vec<VolumeInfo>),
    /// Service: a batch of a scan.
    Records {
        /// Drive letter.
        letter: u8,
        /// The records.
        records: Vec<Record>,
    },
    /// Service: the scan is complete. Following from `next_usn` on gives
    /// every change made since the scan started.
    ScanDone {
        /// Drive letter.
        letter: u8,
        /// The USN journal id when the scan started.
        journal_id: u64,
        /// The journal's next USN when the scan started.
        next_usn: i64,
    },
    /// Service: changes from the journal.
    Changes {
        /// Drive letter.
        letter: u8,
        /// The USN to follow from next time (the new checkpoint).
        next_usn: i64,
        /// The changes, in journal order.
        changes: Vec<Change>,
    },
    /// Service: the checkpoint is gone (journal deleted, recreated or wrapped
    /// past it); scan the volume again.
    JournalGone {
        /// Drive letter.
        letter: u8,
    },
    /// Service: the request failed.
    Error(String),
}

impl Message {
    /// The frame kind and payload.
    pub fn encode(&self) -> (u8, Vec<u8>) {
        let mut w = Writer::default();
        let k = match self {
            Self::Hello { version, agent } => {
                w.u32(*version);
                w.str(agent);
                kind::HELLO
            }
            Self::ListVolumes => kind::LIST_VOLUMES,
            Self::Scan { letter } => {
                w.u8(*letter);
                kind::SCAN
            }
            Self::Follow {
                letter,
                journal_id,
                from_usn,
            } => {
                w.u8(*letter);
                w.u64(*journal_id);
                w.i64(*from_usn);
                kind::FOLLOW
            }
            Self::Welcome { version, agent } => {
                w.u32(*version);
                w.str(agent);
                kind::WELCOME
            }
            Self::Volumes(list) => {
                w.u32(list.len() as u32);
                for v in list {
                    w.u8(v.letter);
                    w.u64(v.serial);
                    w.str(&v.file_system);
                    w.u64(v.journal_id);
                    w.i64(v.first_usn);
                    w.i64(v.next_usn);
                    w.u64(v.mft_records);
                }
                kind::VOLUMES
            }
            Self::Records { letter, records } => {
                w.u8(*letter);
                w.0.extend_from_slice(&encode_records(records));
                kind::RECORDS
            }
            Self::ScanDone {
                letter,
                journal_id,
                next_usn,
            } => {
                w.u8(*letter);
                w.u64(*journal_id);
                w.i64(*next_usn);
                kind::SCAN_DONE
            }
            Self::Changes {
                letter,
                next_usn,
                changes,
            } => {
                w.u8(*letter);
                w.i64(*next_usn);
                w.u32(changes.len() as u32);
                let mut upserts = Vec::new();
                let mut removes = Vec::new();
                for c in changes {
                    match c {
                        Change::Upsert(r) => {
                            w.u8(0);
                            upserts.push(r.clone());
                        }
                        Change::Remove(f) => {
                            w.u8(1);
                            removes.push(*f);
                        }
                    }
                }
                for f in removes {
                    w.u64(f);
                }
                w.0.extend_from_slice(&encode_records(&upserts));
                kind::CHANGES
            }
            Self::JournalGone { letter } => {
                w.u8(*letter);
                kind::JOURNAL_GONE
            }
            Self::Error(text) => {
                w.str(text);
                kind::ERROR
            }
        };
        (k, w.0)
    }

    /// Decodes a frame.
    ///
    /// # Errors
    ///
    /// [`ProtocolError`] for an unknown kind or a payload that does not fit.
    pub fn decode(kind: u8, payload: &[u8]) -> Result<Self, ProtocolError> {
        let mut r = Reader::new(payload, "message");
        let m = match kind {
            kind::HELLO => Self::Hello {
                version: r.u32()?,
                agent: r.str()?,
            },
            kind::LIST_VOLUMES => Self::ListVolumes,
            kind::SCAN => Self::Scan { letter: r.u8()? },
            kind::FOLLOW => Self::Follow {
                letter: r.u8()?,
                journal_id: r.u64()?,
                from_usn: r.i64()?,
            },
            kind::WELCOME => Self::Welcome {
                version: r.u32()?,
                agent: r.str()?,
            },
            kind::VOLUMES => {
                let n = r.u32()? as usize;
                // Each volume takes at least 45 bytes.
                if n.checked_mul(45).is_none_or(|b| b > r.remaining()) {
                    return Err(ProtocolError::Malformed("volume list"));
                }
                let mut list = Vec::with_capacity(n);
                for _ in 0..n {
                    list.push(VolumeInfo {
                        letter: r.u8()?,
                        serial: r.u64()?,
                        file_system: r.str()?,
                        journal_id: r.u64()?,
                        first_usn: r.i64()?,
                        next_usn: r.i64()?,
                        mft_records: r.u64()?,
                    });
                }
                Self::Volumes(list)
            }
            kind::RECORDS => Self::Records {
                letter: r.u8()?,
                records: decode_records(r.rest())?,
            },
            kind::SCAN_DONE => Self::ScanDone {
                letter: r.u8()?,
                journal_id: r.u64()?,
                next_usn: r.i64()?,
            },
            kind::CHANGES => {
                let letter = r.u8()?;
                let next_usn = r.i64()?;
                let n = r.u32()? as usize;
                let tags = r.take(n)?;
                if tags.iter().any(|&t| t > 1) {
                    return Err(ProtocolError::Malformed("change list"));
                }
                let mut removes = Vec::new();
                for _ in tags.iter().filter(|&&t| t == 1) {
                    removes.push(r.u64()?);
                }
                let upserts = decode_records(r.rest())?;
                if upserts.len() + removes.len() != n {
                    return Err(ProtocolError::Malformed("change list"));
                }
                let (mut u, mut d) = (upserts.into_iter(), removes.into_iter());
                let changes = tags
                    .iter()
                    .filter_map(|&t| {
                        if t == 0 {
                            u.next().map(Change::Upsert)
                        } else {
                            d.next().map(Change::Remove)
                        }
                    })
                    .collect();
                Self::Changes {
                    letter,
                    next_usn,
                    changes,
                }
            }
            kind::JOURNAL_GONE => Self::JournalGone { letter: r.u8()? },
            kind::ERROR => Self::Error(r.str()?),
            other => return Err(ProtocolError::UnknownKind(other)),
        };
        r.end()?;
        Ok(m)
    }

    /// Writes the message as one frame.
    ///
    /// # Errors
    ///
    /// Any write error.
    pub fn send(&self, w: &mut impl Write) -> io::Result<()> {
        let (k, payload) = self.encode();
        write_frame(w, k, &payload)
    }

    /// Reads one message; `Ok(None)` when the other end closed the stream.
    ///
    /// # Errors
    ///
    /// Read errors, and `InvalidData` for a frame that does not decode.
    pub fn receive(r: &mut impl Read) -> io::Result<Option<Self>> {
        let Some((k, payload)) = read_frame(r)? else {
            return Ok(None);
        };
        Self::decode(k, &payload)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }
}
