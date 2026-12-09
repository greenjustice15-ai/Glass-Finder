//! Data runs ("mapping pairs"): where a non-resident attribute's clusters lie
//! on the volume.
//!
//! Each run starts with a header byte: the low nibble is the size in bytes of
//! the run length, the high nibble the size of the run offset. The length is
//! unsigned, the offset is signed and relative to the previous run's first
//! cluster. An offset size of 0 means a sparse run (no clusters on disk). A
//! zero header byte ends the list.

use super::ParseError;

/// One run: `clusters` consecutive virtual clusters stored from `lcn` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataRun {
    /// First logical cluster on the volume; `None` for a sparse run.
    pub lcn: Option<u64>,
    /// Number of clusters, at least 1.
    pub clusters: u64,
}

/// Decodes a run list. The list ends at a zero byte or at the end of `bytes`.
///
/// # Errors
///
/// [`ParseError::Corrupt`] for a field size over 8 bytes, a zero length, or
/// a run that would start before cluster 0 or past 2^63.
pub fn decode_runs(bytes: &[u8]) -> Result<Vec<DataRun>, ParseError> {
    let bad = ParseError::Corrupt("data runs");
    let mut runs = Vec::new();
    let mut lcn: i64 = 0;
    let mut i = 0;
    while let Some(&header) = bytes.get(i) {
        if header == 0 {
            break;
        }
        let len_size = usize::from(header & 0x0F);
        let off_size = usize::from(header >> 4);
        if len_size == 0 || len_size > 8 || off_size > 8 {
            return Err(bad);
        }
        let field = |at: usize, size: usize| bytes.get(at..at + size).ok_or(bad);
        let len_bytes = field(i + 1, len_size)?;
        let clusters = le_unsigned(len_bytes);
        if clusters == 0 || clusters > i64::MAX as u64 {
            return Err(bad);
        }
        let off_bytes = field(i + 1 + len_size, off_size)?;
        let run_lcn = if off_size == 0 {
            None
        } else {
            lcn = lcn.checked_add(le_signed(off_bytes)).ok_or(bad)?;
            if lcn < 0
                || (lcn as u64)
                    .checked_add(clusters)
                    .is_none_or(|e| e > i64::MAX as u64)
            {
                return Err(bad);
            }
            Some(lcn as u64)
        };
        runs.push(DataRun {
            lcn: run_lcn,
            clusters,
        });
        i += 1 + len_size + off_size;
    }
    Ok(runs)
}

/// Total clusters of a run list (saturating).
pub fn total_clusters(runs: &[DataRun]) -> u64 {
    runs.iter().fold(0u64, |a, r| a.saturating_add(r.clusters))
}

/// Encodes a run list (the inverse of [`decode_runs`], with the closing zero
/// byte), using the fewest bytes per field. Used to build test volumes.
pub fn encode_runs(runs: &[DataRun]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut prev: i64 = 0;
    for r in runs {
        let len = min_unsigned(r.clusters);
        let off = r.lcn.map(|l| {
            let d = l as i64 - prev;
            prev = l as i64;
            min_signed(d)
        });
        let off = off.unwrap_or_default();
        out.push((len.len() as u8) | ((off.len() as u8) << 4));
        out.extend_from_slice(&len);
        out.extend_from_slice(&off);
    }
    out.push(0);
    out
}

fn le_unsigned(b: &[u8]) -> u64 {
    b.iter().rev().fold(0u64, |a, &x| (a << 8) | u64::from(x))
}

fn le_signed(b: &[u8]) -> i64 {
    let v = le_unsigned(b);
    let bits = b.len() * 8;
    if bits == 0 || bits == 64 {
        return v as i64;
    }
    // Sign-extend from the top bit of the field.
    let shift = 64 - bits;
    ((v << shift) as i64) >> shift
}

fn min_unsigned(v: u64) -> Vec<u8> {
    let mut b = v.to_le_bytes().to_vec();
    while b.len() > 1 && b[b.len() - 1] == 0 {
        b.pop();
    }
    b
}

fn min_signed(v: i64) -> Vec<u8> {
    let mut b = v.to_le_bytes().to_vec();
    while b.len() > 1 {
        let last = b[b.len() - 1];
        let next_sign = b[b.len() - 2] & 0x80;
        if (last == 0 && next_sign == 0) || (last == 0xFF && next_sign != 0) {
            b.pop();
        } else {
            break;
        }
    }
    b
}
