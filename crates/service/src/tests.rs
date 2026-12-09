use crate::changes::changes_from_usn;
use crate::convert::{change_from_wire, change_to_wire, from_wire, to_wire};
use crate::session::{FollowEnd, Host, JournalPosition, serve};
use crate::{Command, parse_args};
use gf_engine::index::store::{Meta, NameBuf};
use gf_engine::source::ntfs::FileReference;
use gf_engine::source::ntfs::entries::{LinkName, RecordChange, RecordState};
use gf_engine::source::ntfs::usn::{FileId, Reason, UsnChange};
use gf_engine::source::ntfs::volume::ScanError;
use gf_protocol::{Change, Message, PROTOCOL_VERSION, VolumeInfo};
use std::collections::HashMap;
use std::io::{self, Cursor, Read, Write};

fn fref(record: u64, sequence: u16) -> FileReference {
    FileReference { record, sequence }
}

fn state(record: u64, sequence: u16, parent: u64, name: &str) -> RecordState {
    RecordState {
        record,
        sequence,
        folder: false,
        meta: Meta {
            size: record * 10,
            date_modified: 1,
            date_created: 2,
            date_accessed: 3,
            attributes: 0x20,
        },
        names: vec![LinkName {
            parent: fref(parent, 5),
            name: NameBuf::new(name).unwrap(),
        }],
    }
}

fn usn(record: u64, sequence: u16, reason: Reason) -> UsnChange {
    UsnChange {
        version: 2,
        file: FileId::from(fref(record, sequence)),
        parent: FileId::from(fref(5, 5)),
        usn: 0,
        timestamp: 0,
        reason,
        source_info: 0,
        security_id: 0,
        attributes: 0,
        name: Vec::new(),
    }
}

#[test]
fn arguments() {
    let a = |s: &[&str]| parse_args(&s.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    assert_eq!(a(&[]), Command::Usage);
    assert_eq!(a(&["-svc"]), Command::Service);
    assert_eq!(a(&["-svc", "x"]), Command::Usage);
    assert_eq!(a(&["-console"]), Command::Console);
    assert_eq!(a(&["-install"]), Command::Install(vec![]));
    assert_eq!(a(&["-install-service"]), Command::Install(vec![]));
    assert_eq!(
        a(&["-install", "-allow", "a.exe", "-allow", "b.exe"]),
        Command::Install(vec!["a.exe".into(), "b.exe".into()])
    );
    assert_eq!(a(&["-install", "a.exe"]), Command::Usage);
    assert_eq!(a(&["-install", "-allow"]), Command::Usage);
    assert_eq!(a(&["-uninstall"]), Command::Uninstall);
    assert_eq!(
        a(&["-allow", "a.exe", "b.exe"]),
        Command::Allow(vec!["a.exe".into(), "b.exe".into()])
    );
    assert_eq!(a(&["-allow"]), Command::Usage);
    assert_eq!(a(&["-frobnicate"]), Command::Usage);
}

#[test]
fn states_survive_the_wire() {
    let mut s = state(40, 3, 30, "a file.txt");
    s.names.push(LinkName {
        parent: fref(31, 2),
        name: NameBuf::new("link").unwrap(),
    });
    assert_eq!(from_wire(&to_wire(&s)), s);
    let changes = [
        RecordChange::Upsert(s.clone()),
        RecordChange::Remove(fref(41, 9)),
    ];
    for c in &changes {
        assert_eq!(&change_from_wire(&change_to_wire(c)), c);
    }
    // Names that are not WTF-8, or empty, are dropped.
    let mut w = to_wire(&s);
    w.names[0].name = vec![0xFF, 0x41];
    w.names[1].name = Vec::new();
    assert!(from_wire(&w).names.is_empty());
}

#[test]
fn journal_records_become_changes() {
    let mut now: HashMap<u64, RecordState> = HashMap::new();
    now.insert(40, state(40, 1, 5, "renamed.txt"));
    now.insert(41, state(41, 7, 5, "reused.txt"));
    now.insert(43, state(43, 1, 40, "new.txt"));
    let records = [
        usn(43, 1, Reason::FILE_CREATE),
        usn(40, 1, Reason::RENAME_OLD_NAME),
        usn(40, 1, Reason::RENAME_NEW_NAME | Reason::CLOSE),
        usn(41, 6, Reason::FILE_DELETE | Reason::CLOSE),
        usn(41, 7, Reason::FILE_CREATE),
        usn(42, 2, Reason::FILE_DELETE | Reason::CLOSE),
        // Not followed: security only; a system record.
        usn(44, 1, Reason::SECURITY_CHANGE),
        usn(9, 9, Reason::DATA_EXTEND),
        // Unreadable now.
        usn(45, 1, Reason::DATA_EXTEND),
    ];
    let mut asked = Vec::new();
    let t = changes_from_usn(&records, &mut |r| {
        asked.push(r);
        if r == 45 {
            return Err(ScanError::Io(io::ErrorKind::Other.into()));
        }
        Ok(now.get(&r).cloned())
    });
    assert_eq!(
        asked,
        [43, 40, 41, 42, 45],
        "each record once, in journal order"
    );
    assert_eq!(
        t.changes,
        [
            RecordChange::Upsert(now[&43].clone()),
            RecordChange::Upsert(now[&40].clone()),
            RecordChange::Remove(fref(41, 6)),
            RecordChange::Upsert(now[&41].clone()),
            RecordChange::Remove(fref(42, 2)),
        ]
    );
    assert_eq!(t.unreadable, 1);
}

/// One end of a connection: reads a fixed script, collects what is written.
struct Script {
    input: Cursor<Vec<u8>>,
    output: Vec<u8>,
    /// Writes fail after this many bytes (a client that went away).
    fail_after: usize,
}

impl Script {
    fn new(messages: &[Message]) -> Self {
        let mut input = Vec::new();
        for m in messages {
            m.send(&mut input).unwrap();
        }
        Self {
            input: Cursor::new(input),
            output: Vec::new(),
            fail_after: usize::MAX,
        }
    }

    fn replies(&self) -> Vec<Message> {
        let mut r = &self.output[..];
        let mut out = Vec::new();
        while let Some(m) = Message::receive(&mut r).unwrap() {
            out.push(m);
        }
        out
    }
}

impl Read for Script {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.input.read(buf)
    }
}

impl Write for Script {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.output.len() + buf.len() > self.fail_after {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.output.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct FakeHost {
    records: u64,
}

impl Host for FakeHost {
    fn volumes(&self) -> Vec<VolumeInfo> {
        vec![VolumeInfo {
            letter: b'C',
            file_system: "NTFS".into(),
            ..VolumeInfo::default()
        }]
    }

    fn scan(
        &self,
        letter: u8,
        on_state: &mut dyn FnMut(RecordState) -> bool,
    ) -> Result<JournalPosition, String> {
        if letter != b'C' {
            return Err("no such volume".into());
        }
        for r in 0..self.records {
            if !on_state(state(16 + r, 1, 5, &format!("f{r}"))) {
                return Err("cancelled".into());
            }
        }
        Ok(JournalPosition {
            journal_id: 7,
            next_usn: 1000,
        })
    }

    fn follow(
        &self,
        _letter: u8,
        journal_id: u64,
        from_usn: i64,
        on_changes: &mut dyn FnMut(i64, &[RecordChange]) -> bool,
    ) -> Result<FollowEnd, String> {
        if journal_id != 7 {
            return Ok(FollowEnd::JournalGone);
        }
        let mut at = from_usn;
        loop {
            at += 100;
            let changes = [RecordChange::Remove(fref(20, 1))];
            if !on_changes(at, &changes) {
                return Ok(FollowEnd::Closed);
            }
            if at > from_usn + 300 {
                return Err("journal read failed".into());
            }
        }
    }
}

fn hello() -> Message {
    Message::Hello {
        version: PROTOCOL_VERSION,
        agent: "test".into(),
    }
}

#[test]
fn a_session_lists_scans_and_ends() {
    let host = FakeHost { records: 5000 };
    let mut s = Script::new(&[
        hello(),
        Message::ListVolumes,
        Message::Scan { letter: b'C' },
        Message::Scan { letter: b'Q' },
        Message::JournalGone { letter: b'C' },
    ]);
    serve(&mut s, &host, "svc").unwrap();
    let replies = s.replies();
    assert_eq!(
        replies[0],
        Message::Welcome {
            version: PROTOCOL_VERSION,
            agent: "svc".into()
        }
    );
    assert!(matches!(&replies[1], Message::Volumes(v) if v.len() == 1));
    let batches: Vec<usize> = replies
        .iter()
        .filter_map(|m| match m {
            Message::Records { records, .. } => Some(records.len()),
            _ => None,
        })
        .collect();
    assert_eq!(batches, [4096, 904]);
    assert_eq!(
        replies[4],
        Message::ScanDone {
            letter: b'C',
            journal_id: 7,
            next_usn: 1000
        }
    );
    assert_eq!(replies[5], Message::Error("no such volume".into()));
    assert!(
        matches!(&replies[6], Message::Error(_)),
        "a service message from a client"
    );
    assert_eq!(replies.len(), 7);
}

#[test]
fn a_session_needs_the_right_hello() {
    let host = FakeHost { records: 0 };
    let mut s = Script::new(&[Message::Hello {
        version: PROTOCOL_VERSION + 1,
        agent: "future".into(),
    }]);
    serve(&mut s, &host, "svc").unwrap();
    assert!(matches!(&s.replies()[..], [Message::Error(e)] if e.contains("protocol version")));
    let mut s = Script::new(&[Message::ListVolumes]);
    serve(&mut s, &host, "svc").unwrap();
    assert!(matches!(&s.replies()[..], [Message::Error(_)]));
    let mut s = Script::new(&[]);
    serve(&mut s, &host, "svc").unwrap();
    assert!(s.replies().is_empty());
}

#[test]
fn following_sends_changes_until_the_end() {
    let host = FakeHost { records: 0 };
    let follow = |journal_id| Message::Follow {
        letter: b'C',
        journal_id,
        from_usn: 500,
    };
    let mut s = Script::new(&[hello(), follow(7), Message::ListVolumes]);
    serve(&mut s, &host, "svc").unwrap();
    let replies = s.replies();
    let usns: Vec<i64> = replies
        .iter()
        .filter_map(|m| match m {
            Message::Changes {
                next_usn, changes, ..
            } => {
                assert_eq!(changes, &[Change::Remove(fref(20, 1).to_u64())]);
                Some(*next_usn)
            }
            _ => None,
        })
        .collect();
    assert_eq!(usns, [600, 700, 800, 900]);
    // The session ends with the follow: the list request is not answered.
    assert_eq!(
        replies.last(),
        Some(&Message::Error("journal read failed".into()))
    );

    let mut s = Script::new(&[hello(), follow(8)]);
    serve(&mut s, &host, "svc").unwrap();
    assert_eq!(s.replies()[1], Message::JournalGone { letter: b'C' });

    // A client that goes away ends the session with the write error.
    let mut s = Script::new(&[hello(), follow(7)]);
    s.fail_after = 60;
    assert_eq!(
        serve(&mut s, &host, "svc").unwrap_err().kind(),
        io::ErrorKind::BrokenPipe
    );
}
