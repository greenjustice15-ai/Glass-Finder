use super::*;
use proptest::prelude::*;

fn record(n: u64) -> Record {
    Record {
        record: n,
        sequence: (n % 7) as u16,
        folder: n.is_multiple_of(3),
        size: n * 1000,
        modified: n + 1,
        created: n + 2,
        accessed: n + 3,
        attributes: 0x20,
        names: (0..(n % 3))
            .map(|i| RecordName {
                parent: 5 | (u64::from(i as u16) << 48),
                name: format!("file {n}.{i}").into_bytes(),
            })
            .collect(),
    }
}

fn every_message() -> Vec<Message> {
    vec![
        Message::Hello {
            version: PROTOCOL_VERSION,
            agent: "GlassFinder 0.1".into(),
        },
        Message::ListVolumes,
        Message::Scan { letter: b'C' },
        Message::Follow {
            letter: b'D',
            journal_id: 77,
            from_usn: -1,
        },
        Message::Welcome {
            version: PROTOCOL_VERSION,
            agent: "service".into(),
        },
        Message::Volumes(vec![
            VolumeInfo {
                letter: b'C',
                serial: 1,
                file_system: "NTFS".into(),
                journal_id: 2,
                first_usn: 3,
                next_usn: 4,
                mft_records: 5,
            },
            VolumeInfo::default(),
        ]),
        Message::Records {
            letter: b'C',
            records: (0..20).map(record).collect(),
        },
        Message::Records {
            letter: b'C',
            records: Vec::new(),
        },
        Message::ScanDone {
            letter: b'C',
            journal_id: 9,
            next_usn: 1 << 40,
        },
        Message::Changes {
            letter: b'C',
            next_usn: 12345,
            changes: vec![
                Change::Remove(42 | (3 << 48)),
                Change::Upsert(record(7)),
                Change::Upsert(record(8)),
                Change::Remove(43),
                Change::Upsert(record(9)),
            ],
        },
        Message::JournalGone { letter: b'E' },
        Message::Error("no such volume".into()),
    ]
}

#[test]
fn messages_round_trip_through_frames() {
    let mut wire = Vec::new();
    for m in every_message() {
        m.send(&mut wire).unwrap();
    }
    let mut r = &wire[..];
    for m in every_message() {
        assert_eq!(Message::receive(&mut r).unwrap(), Some(m));
    }
    assert_eq!(Message::receive(&mut r).unwrap(), None);
}

#[test]
fn bad_frames_are_errors() {
    assert_eq!(
        Message::decode(200, &[]),
        Err(ProtocolError::UnknownKind(200))
    );
    // Trailing bytes.
    assert!(Message::decode(kind::SCAN, &[b'C', 0]).is_err());
    assert!(Message::decode(kind::SCAN, &[]).is_err());
    // Zero length, too long, cut short.
    assert!(read_frame(&mut &[0u8, 0, 0, 0][..]).is_err());
    assert!(read_frame(&mut &((MAX_FRAME as u32 + 1).to_le_bytes())[..]).is_err());
    assert!(read_frame(&mut &[5u8, 0, 0, 0, 1, 2][..]).is_err());
    assert!(read_frame(&mut &[5u8, 0][..]).is_err());
    // A record batch whose name lengths do not add up.
    let mut b = encode_records(&[record(5)]);
    b.push(0);
    assert!(decode_records(&b).is_err());
    b.truncate(b.len() - 2);
    assert!(decode_records(&b).is_err());
    // Huge counts do not allocate.
    assert!(decode_records(&u32::MAX.to_le_bytes()).is_err());
}

proptest! {
    #[test]
    fn random_payloads_never_panic(kind in any::<u8>(), bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let _ = Message::decode(kind, &bytes);
        let _ = decode_records(&bytes);
        let _ = read_frame(&mut &bytes[..]);
    }

    #[test]
    fn corrupted_messages_never_panic(i in 0usize..12, pos in any::<usize>(), byte in any::<u8>(), cut in any::<usize>()) {
        let (k, mut p) = every_message()[i].encode();
        if !p.is_empty() {
            let at = pos % p.len();
            p[at] = byte;
            p.truncate(cut % (p.len() + 1));
        }
        let _ = Message::decode(k, &p);
    }
}
