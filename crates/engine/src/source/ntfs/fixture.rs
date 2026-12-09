//! Hand-built NTFS structures for the tests: FILE records, boot sectors, whole
//! volume images and USN records, laid out byte by byte as on disk.

use super::FileReference;
use super::runs::{DataRun, encode_runs};

fn align8(n: usize) -> usize {
    n.next_multiple_of(8)
}

fn put_u16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A fixed FILETIME (early 2026) plus `n` seconds.
pub fn ft(n: u64) -> u64 {
    134_115_264_000_000_000 + n * 10_000_000
}

/// A FILE record under construction.
#[derive(Clone, Debug)]
pub struct Rec {
    pub size: usize,
    pub number: u32,
    pub sequence: u16,
    pub flags: u16,
    pub base: u64,
    pub links: u16,
    attrs: Vec<Vec<u8>>,
    next_id: u16,
    /// Value written as the update sequence number.
    pub usn: u16,
}

impl Rec {
    /// An in-use file record.
    pub fn new(number: u32, size: usize) -> Self {
        Self {
            size,
            number,
            sequence: 1,
            flags: 0x1,
            base: 0,
            links: 1,
            attrs: Vec::new(),
            next_id: 0,
            usn: 0x0102,
        }
    }

    pub fn seq(mut self, s: u16) -> Self {
        self.sequence = s;
        self
    }

    pub fn dir(mut self) -> Self {
        self.flags |= 0x2;
        self
    }

    pub fn unused(mut self) -> Self {
        self.flags &= !0x1;
        self
    }

    pub fn base(mut self, base: FileReference) -> Self {
        self.base = base.to_u64();
        self
    }

    fn resident(&mut self, ty: u32, name: &str, value: &[u8]) {
        let name = utf16le(name);
        let value_off = align8(0x18 + name.len());
        let len = align8(value_off + value.len());
        let mut a = vec![0u8; len];
        put_u32(&mut a, 0, ty);
        put_u32(&mut a, 4, len as u32);
        a[8] = 0;
        a[9] = (name.len() / 2) as u8;
        put_u16(&mut a, 0x0A, 0x18);
        put_u16(&mut a, 0x0E, self.next_id);
        put_u32(&mut a, 0x10, value.len() as u32);
        put_u16(&mut a, 0x14, value_off as u16);
        a[0x18..0x18 + name.len()].copy_from_slice(&name);
        a[value_off..value_off + value.len()].copy_from_slice(value);
        self.next_id += 1;
        self.attrs.push(a);
    }

    #[allow(clippy::too_many_arguments, reason = "mirrors the on-disk header")]
    fn non_resident(
        &mut self,
        ty: u32,
        name: &str,
        lowest: u64,
        highest: u64,
        size: u64,
        allocated: u64,
        runs: &[DataRun],
    ) {
        let name = utf16le(name);
        let runs = encode_runs(runs);
        let runs_off = align8(0x40 + name.len());
        let len = align8(runs_off + runs.len());
        let mut a = vec![0u8; len];
        put_u32(&mut a, 0, ty);
        put_u32(&mut a, 4, len as u32);
        a[8] = 1;
        a[9] = (name.len() / 2) as u8;
        put_u16(&mut a, 0x0A, 0x40);
        put_u16(&mut a, 0x0E, self.next_id);
        put_u64(&mut a, 0x10, lowest);
        put_u64(&mut a, 0x18, highest);
        put_u16(&mut a, 0x20, runs_off as u16);
        put_u64(&mut a, 0x28, allocated);
        put_u64(&mut a, 0x30, size);
        put_u64(&mut a, 0x38, size);
        a[0x40..0x40 + name.len()].copy_from_slice(&name);
        a[runs_off..runs_off + runs.len()].copy_from_slice(&runs);
        self.next_id += 1;
        self.attrs.push(a);
    }

    /// `$STANDARD_INFORMATION` with dates `ft(t)`, `ft(t + 1)`, `ft(t + 2)`
    /// for created, modified, accessed.
    pub fn si(mut self, t: u64, attributes: u32) -> Self {
        let mut v = vec![0u8; 0x48];
        put_u64(&mut v, 0, ft(t));
        put_u64(&mut v, 8, ft(t + 1));
        put_u64(&mut v, 0x10, ft(t + 1));
        put_u64(&mut v, 0x18, ft(t + 2));
        put_u32(&mut v, 0x20, attributes);
        self.resident(0x10, "", &v);
        self
    }

    /// `$FILE_NAME` in `parent` with namespace `ns` (0 POSIX, 1 Win32, 2 DOS,
    /// 3 both).
    pub fn name(mut self, parent: FileReference, ns: u8, name: &str) -> Self {
        let units = utf16le(name);
        let mut v = vec![0u8; 0x42 + units.len()];
        put_u64(&mut v, 0, parent.to_u64());
        put_u64(&mut v, 8, ft(100));
        put_u64(&mut v, 0x10, ft(100));
        let dir = if self.flags & 0x2 != 0 {
            0x1000_0000
        } else {
            0
        };
        put_u32(&mut v, 0x38, dir);
        v[0x40] = (units.len() / 2) as u8;
        v[0x41] = ns;
        v[0x42..].copy_from_slice(&units);
        self.resident(0x30, "", &v);
        self
    }

    /// Resident unnamed `$DATA` of `len` bytes.
    pub fn data(mut self, len: usize) -> Self {
        self.resident(0x80, "", &vec![b'x'; len]);
        self
    }

    /// Resident named `$DATA` (an alternate data stream).
    pub fn stream(mut self, name: &str, len: usize) -> Self {
        self.resident(0x80, name, &vec![b'y'; len]);
        self
    }

    /// Non-resident unnamed `$DATA` extent.
    pub fn data_runs(
        mut self,
        lowest: u64,
        highest: u64,
        size: u64,
        allocated: u64,
        runs: &[DataRun],
    ) -> Self {
        self.non_resident(0x80, "", lowest, highest, size, allocated, runs);
        self
    }

    /// Resident `$ATTRIBUTE_LIST` with entries (type, lowest VCN, record,
    /// name).
    pub fn attr_list(mut self, entries: &[(u32, u64, FileReference, &str)]) -> Self {
        self.resident(0x20, "", &attr_list_value(entries));
        self
    }

    /// Non-resident `$ATTRIBUTE_LIST` stored along `runs`.
    pub fn attr_list_runs(mut self, size: u64, runs: &[DataRun]) -> Self {
        let clusters: u64 = runs.iter().map(|r| r.clusters).sum();
        self.non_resident(0x20, "", 0, clusters - 1, size, size, runs);
        self
    }

    /// The record's bytes with the update sequence protection applied, as
    /// on disk.
    pub fn build(&self) -> Vec<u8> {
        let mut b = self.build_unprotected();
        protect(&mut b, self.usn);
        b
    }

    /// The record after fixups, as the parser sees it.
    pub fn build_unprotected(&self) -> Vec<u8> {
        let mut b = vec![0u8; self.size];
        let strides = self.size / 512;
        let usa_off = 0x30;
        let first = align8(usa_off + 2 * (strides + 1));
        b[..4].copy_from_slice(b"FILE");
        put_u16(&mut b, 4, usa_off as u16);
        put_u16(&mut b, 6, (strides + 1) as u16);
        put_u16(&mut b, 0x10, self.sequence);
        put_u16(&mut b, 0x12, self.links);
        put_u16(&mut b, 0x14, first as u16);
        put_u16(&mut b, 0x16, self.flags);
        put_u64(&mut b, 0x20, self.base);
        put_u16(&mut b, 0x28, self.next_id);
        put_u32(&mut b, 0x2C, self.number);
        let mut off = first;
        for a in &self.attrs {
            b[off..off + a.len()].copy_from_slice(a);
            off += a.len();
        }
        put_u32(&mut b, off, 0xFFFF_FFFF);
        off += 8;
        assert!(off <= self.size - 2, "record too full");
        put_u32(&mut b, 0x18, off as u32);
        put_u32(&mut b, 0x1C, self.size as u32);
        b
    }
}

/// Moves the last two bytes of each 512-byte stride into the update sequence
/// array and writes `usn` in their place.
pub fn protect(b: &mut [u8], usn: u16) {
    let usa_off = usize::from(u16::from_le_bytes([b[4], b[5]]));
    let strides = b.len() / 512;
    put_u16(b, usa_off, usn);
    for i in 0..strides {
        let pos = i * 512 + 510;
        let (keep0, keep1) = (b[pos], b[pos + 1]);
        b[usa_off + 2 + 2 * i] = keep0;
        b[usa_off + 3 + 2 * i] = keep1;
        put_u16(b, pos, usn);
    }
}

pub fn attr_list_value(entries: &[(u32, u64, FileReference, &str)]) -> Vec<u8> {
    let mut v = Vec::new();
    for (i, &(ty, lowest, record, name)) in entries.iter().enumerate() {
        let name = utf16le(name);
        let len = align8(0x1A + name.len());
        let mut e = vec![0u8; len];
        put_u32(&mut e, 0, ty);
        put_u16(&mut e, 4, len as u16);
        e[6] = (name.len() / 2) as u8;
        e[7] = 0x1A;
        put_u64(&mut e, 8, lowest);
        put_u64(&mut e, 0x10, record.to_u64());
        put_u16(&mut e, 0x18, i as u16);
        e[0x1A..0x1A + name.len()].copy_from_slice(&name);
        v.extend_from_slice(&e);
    }
    v
}

pub fn fref(record: u64, sequence: u16) -> FileReference {
    FileReference { record, sequence }
}

/// A boot sector.
pub fn boot_sector(cluster: u64, total_clusters: u64, mft_lcn: u64, record_size: u32) -> Vec<u8> {
    let mut b = vec![0u8; 512];
    b[0..3].copy_from_slice(&[0xEB, 0x52, 0x90]);
    b[3..11].copy_from_slice(b"NTFS    ");
    put_u16(&mut b, 0x0B, 512);
    b[0x0D] = (cluster / 512) as u8;
    put_u64(&mut b, 0x28, total_clusters * cluster / 512);
    put_u64(&mut b, 0x30, mft_lcn);
    put_u64(&mut b, 0x38, 2);
    b[0x40] = (-(record_size.trailing_zeros() as i8)) as u8;
    b[0x44] = (-12i8) as u8;
    put_u64(&mut b, 0x48, 0x1234_5678_9ABC_DEF0);
    b[510] = 0x55;
    b[511] = 0xAA;
    b
}

/// How `$MFT` is laid out in a test image.
#[derive(Clone, Debug)]
pub struct Layout {
    pub cluster: u64,
    pub record_size: usize,
    /// Where the MFT's clusters go, in VCN order: (LCN, clusters).
    pub runs: Vec<(u64, u64)>,
    /// Split `$DATA` of `$MFT` at this run index into an extension record
    /// (record 15) listed in a resident attribute list of record 0.
    pub split_at: Option<usize>,
    /// Clusters in the volume.
    pub total_clusters: u64,
}

/// Builds a volume image: boot sector, then the MFT along `layout.runs`.
/// `records` are (number, bytes) pairs given by the caller; record 0
/// (`$MFT`) and, with `split_at`, record 15 are written here. Missing records
/// stay zero (unused).
pub fn volume(layout: &Layout, records: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let cs = layout.cluster;
    let rs = layout.record_size;
    let mft_clusters: u64 = layout.runs.iter().map(|r| r.1).sum();
    let n_records = (mft_clusters * cs) as usize / rs;
    let runs: Vec<DataRun> = layout
        .runs
        .iter()
        .map(|&(lcn, clusters)| DataRun {
            lcn: Some(lcn),
            clusters,
        })
        .collect();
    let size = (n_records * rs) as u64;
    let alloc = mft_clusters * cs;

    let mut rec0 = Rec::new(0, rs).si(0, 0x6);
    let mut ext15 = None;
    match layout.split_at {
        None => {
            rec0 =
                rec0.name(fref(5, 5), 3, "$MFT")
                    .data_runs(0, mft_clusters - 1, size, alloc, &runs);
        }
        Some(k) => {
            let first: u64 = layout.runs[..k].iter().map(|r| r.1).sum();
            rec0 = rec0
                .attr_list(&[
                    (0x10, 0, fref(0, 1), ""),
                    (0x30, 0, fref(0, 1), ""),
                    (0x80, 0, fref(0, 1), ""),
                    (0x80, first, fref(15, 1), ""),
                ])
                .name(fref(5, 5), 3, "$MFT")
                .data_runs(0, first - 1, size, alloc, &runs[..k]);
            ext15 = Some(Rec::new(15, rs).base(fref(0, 1)).data_runs(
                first,
                mft_clusters - 1,
                size,
                alloc,
                &runs[k..],
            ));
        }
    }
    let mut mft = vec![0u8; n_records * rs];
    let mut put = |n: usize, bytes: &[u8]| {
        assert!(n < n_records, "record {n} past the MFT");
        mft[n * rs..(n + 1) * rs].copy_from_slice(bytes);
    };
    put(0, &rec0.build());
    if let Some(e) = ext15 {
        put(15, &e.build());
    }
    for (n, bytes) in records {
        put(*n as usize, bytes);
    }

    let mut image = vec![0u8; (layout.total_clusters * cs) as usize];
    image[..512].copy_from_slice(&boot_sector(
        cs,
        layout.total_clusters,
        layout.runs[0].0,
        rs as u32,
    ));
    let mut vbyte = 0usize;
    for &(lcn, clusters) in &layout.runs {
        let n = (clusters * cs) as usize;
        let at = (lcn * cs) as usize;
        image[at..at + n].copy_from_slice(&mft[vbyte..vbyte + n]);
        vbyte += n;
    }
    image
}

/// A USN_RECORD_V2.
pub fn usn_v2(
    file: u64,
    parent: u64,
    usn: i64,
    reason: u32,
    attributes: u32,
    name: &str,
) -> Vec<u8> {
    let name = utf16le(name);
    let len = align8(0x3C + name.len());
    let mut r = vec![0u8; len];
    put_u32(&mut r, 0, len as u32);
    put_u16(&mut r, 4, 2);
    put_u64(&mut r, 8, file);
    put_u64(&mut r, 0x10, parent);
    put_u64(&mut r, 0x18, usn as u64);
    put_u64(&mut r, 0x20, ft(7));
    put_u32(&mut r, 0x28, reason);
    put_u32(&mut r, 0x2C, 0);
    put_u32(&mut r, 0x30, 0x105);
    put_u32(&mut r, 0x34, attributes);
    put_u16(&mut r, 0x38, name.len() as u16);
    put_u16(&mut r, 0x3A, 0x3C);
    r[0x3C..0x3C + name.len()].copy_from_slice(&name);
    r
}

/// A USN_RECORD_V3.
pub fn usn_v3(file: u128, parent: u128, usn: i64, reason: u32, name: &str) -> Vec<u8> {
    let name = utf16le(name);
    let len = align8(0x4C + name.len());
    let mut r = vec![0u8; len];
    put_u32(&mut r, 0, len as u32);
    put_u16(&mut r, 4, 3);
    r[8..0x18].copy_from_slice(&file.to_le_bytes());
    r[0x18..0x28].copy_from_slice(&parent.to_le_bytes());
    put_u64(&mut r, 0x28, usn as u64);
    put_u64(&mut r, 0x30, ft(8));
    put_u32(&mut r, 0x38, reason);
    put_u32(&mut r, 0x3C, 2);
    put_u32(&mut r, 0x40, 0x200);
    put_u32(&mut r, 0x44, 0x20);
    put_u16(&mut r, 0x48, name.len() as u16);
    put_u16(&mut r, 0x4A, 0x4C);
    r[0x4C..0x4C + name.len()].copy_from_slice(&name);
    r
}

/// A USN_RECORD_V4 with the given extents.
pub fn usn_v4(file: u128, usn: i64, reason: u32, extents: &[(i64, i64)]) -> Vec<u8> {
    let len = 0x40 + 16 * extents.len();
    let mut r = vec![0u8; len];
    put_u32(&mut r, 0, len as u32);
    put_u16(&mut r, 4, 4);
    r[8..0x18].copy_from_slice(&file.to_le_bytes());
    r[0x18..0x28].copy_from_slice(&5u128.to_le_bytes());
    put_u64(&mut r, 0x28, usn as u64);
    put_u32(&mut r, 0x30, reason);
    put_u32(&mut r, 0x34, 0);
    put_u32(&mut r, 0x38, 0);
    put_u16(&mut r, 0x3C, extents.len() as u16);
    put_u16(&mut r, 0x3E, 16);
    for (i, &(o, l)) in extents.iter().enumerate() {
        put_u64(&mut r, 0x40 + 16 * i, o as u64);
        put_u64(&mut r, 0x48 + 16 * i, l as u64);
    }
    r
}
