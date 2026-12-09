//! The NTFS boot sector (the first sector of the volume).

use super::{ParseError, u8_at, u16_at, u64_at};

/// Bytes read from the start of a volume to get the boot sector: a multiple of
/// every sector size in use (512 and 4096), so a raw volume handle accepts it.
pub const BOOT_READ_BYTES: usize = 4096;

/// What the boot sector says about the volume's layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootSector {
    /// Bytes per sector (512 or 4096 in practice).
    pub bytes_per_sector: u32,
    /// Bytes per cluster.
    pub cluster_size: u64,
    /// Sectors in the volume.
    pub total_sectors: u64,
    /// First cluster of `$MFT`.
    pub mft_lcn: u64,
    /// First cluster of `$MFTMirr`.
    pub mft_mirror_lcn: u64,
    /// Bytes per MFT FILE record (1024, or 4096 on 4K-sector disks).
    pub record_size: u32,
    /// Bytes per directory index record.
    pub index_record_size: u32,
    /// Volume serial number (the low 32 bits are what `dir` shows).
    pub serial: u64,
}

impl BootSector {
    /// Parses the boot sector at the start of `b` (at least 512 bytes).
    ///
    /// # Errors
    ///
    /// [`ParseError::NotNtfs`] when the OEM id is not `NTFS    `, otherwise
    /// [`ParseError::Corrupt`] for a field out of range.
    pub fn parse(b: &[u8]) -> Result<Self, ParseError> {
        if b.len() < 512 {
            return Err(ParseError::Corrupt("boot sector length"));
        }
        if &b[3..11] != b"NTFS    " {
            return Err(ParseError::NotNtfs);
        }
        if b[510..512] != [0x55, 0xAA] {
            return Err(ParseError::Corrupt("boot sector signature"));
        }
        let bad = ParseError::Corrupt;
        let bytes_per_sector = u32::from(u16_at(b, 0x0B).ok_or(bad("bytes per sector"))?);
        if !bytes_per_sector.is_power_of_two() || !(256..=4096).contains(&bytes_per_sector) {
            return Err(bad("bytes per sector"));
        }
        let spc = u8_at(b, 0x0D).ok_or(bad("sectors per cluster"))?;
        // Values above 0x80 are a negative shift: 2^(256 - v) sectors (large
        // clusters on newer Windows versions).
        let sectors_per_cluster: u64 = match spc {
            0 => return Err(bad("sectors per cluster")),
            1..=0x80 if spc.is_power_of_two() => u64::from(spc),
            0x81.. if 256 - u32::from(spc) <= 12 => 1 << (256 - u32::from(spc)),
            _ => return Err(bad("sectors per cluster")),
        };
        let cluster_size = u64::from(bytes_per_sector) * sectors_per_cluster;
        if cluster_size > 1 << 21 {
            return Err(bad("cluster size"));
        }
        let record_size =
            record_size(u8_at(b, 0x40), cluster_size).ok_or(bad("FILE record size"))?;
        let index_record_size =
            record_size_any(u8_at(b, 0x44), cluster_size).ok_or(bad("index record size"))?;
        let total_sectors = u64_at(b, 0x28).ok_or(bad("total sectors"))?;
        let mft_lcn = u64_at(b, 0x30).ok_or(bad("MFT position"))?;
        let mft_mirror_lcn = u64_at(b, 0x38).ok_or(bad("MFT mirror position"))?;
        let serial = u64_at(b, 0x48).ok_or(bad("serial number"))?;
        let volume_bytes = total_sectors
            .checked_mul(u64::from(bytes_per_sector))
            .ok_or(bad("total sectors"))?;
        let mft_start = mft_lcn
            .checked_mul(cluster_size)
            .ok_or(bad("MFT position"))?;
        if mft_lcn == 0 || mft_start >= volume_bytes {
            return Err(bad("MFT position"));
        }
        Ok(Self {
            bytes_per_sector,
            cluster_size,
            total_sectors,
            mft_lcn,
            mft_mirror_lcn,
            record_size,
            index_record_size,
            serial,
        })
    }

    /// Size of the volume in bytes.
    pub fn volume_bytes(&self) -> u64 {
        self.total_sectors * u64::from(self.bytes_per_sector)
    }
}

/// A FILE record size: a power of two from 512 bytes (one fixup stride) to
/// 64 KiB.
fn record_size(v: Option<u8>, cluster_size: u64) -> Option<u32> {
    record_size_any(v, cluster_size).filter(|&s| s >= 512)
}

/// The boot sector's size byte: positive is a cluster count, negative
/// (two's complement) is a shift.
fn record_size_any(v: Option<u8>, cluster_size: u64) -> Option<u32> {
    let v = v? as i8;
    let size: u64 = if v > 0 {
        u64::from(v.unsigned_abs()).checked_mul(cluster_size)?
    } else {
        let shift = u32::from(v.unsigned_abs());
        if !(8..=16).contains(&shift) {
            return None;
        }
        1 << shift
    };
    (size.is_power_of_two() && (256..=1 << 16).contains(&size)).then_some(size as u32)
}
