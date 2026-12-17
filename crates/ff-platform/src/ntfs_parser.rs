//! Safe, pure-Rust parsers for NTFS `FSCTL_ENUM_USN_DATA` and
//! `FSCTL_READ_USN_JOURNAL` buffers (`USN_RECORD_V2` and `USN_RECORD_V3`).
//! Lives outside `#[cfg(target_os = "windows")]` so binary parsing can be
//! verified via unit tests on Windows, macOS, and Linux.

use ff_core::{EntryFlags, ScanSink, ScannedRecord, VolumeId};

const FILE_ATTR_READONLY: u32 = 0x0000_0001;
const FILE_ATTR_HIDDEN: u32 = 0x0000_0002;
const FILE_ATTR_SYSTEM: u32 = 0x0000_0004;
const FILE_ATTR_DIRECTORY: u32 = 0x0000_0010;
const FILE_ATTR_REPARSE_POINT: u32 = 0x0000_0400;

pub const USN_REASON_DATA_OVERWRITE: u32 = 0x0000_0001;
pub const USN_REASON_DATA_EXTEND: u32 = 0x0000_0002;
pub const USN_REASON_FILE_CREATE: u32 = 0x0000_0100;
pub const USN_REASON_FILE_DELETE: u32 = 0x0000_0200;
pub const USN_REASON_RENAME_OLD_NAME: u32 = 0x0000_1000;
pub const USN_REASON_RENAME_NEW_NAME: u32 = 0x0000_2000;
pub const USN_REASON_CLOSE: u32 = 0x8000_0000;

/// Masks NTFS 64-bit File Reference Numbers to the 48-bit MFT entry index.
#[inline]
pub const fn mask_frn_48(raw_frn: u64) -> u64 {
    raw_frn & 0x0000_FFFF_FFFF_FFFF
}

/// Statistics returned from parsing a single `FSCTL_ENUM_USN_DATA` buffer.
#[derive(Clone, Copy, Debug, Default)]
pub struct UsnBufferResult {
    pub next_start_frn: u64,
    pub records_parsed: u64,
    pub dirs_parsed: u64,
}

/// Single parsed USN journal delta record (`V2` or `V3`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsnJournalRecord {
    pub frn: u64,
    pub parent_frn: u64,
    pub usn: i64,
    pub reason: u32,
    pub flags: EntryFlags,
    pub name: String,
}

/// Parses an aligned `FSCTL_ENUM_USN_DATA` response slice (`buf[..bytes_returned]`)
/// supporting both `USN_RECORD_V2` and `USN_RECORD_V3`.
pub fn parse_usn_enum_buffer(
    buf: &[u8],
    volume_id: VolumeId,
    sink: &mut dyn ScanSink,
    name_scratch: &mut String,
) -> Option<UsnBufferResult> {
    if buf.len() <= 8 {
        return None;
    }

    let next_start_frn = read_u64_le(buf, 0)?;
    let mut offset = 8usize;
    let mut records_parsed = 0u64;
    let mut dirs_parsed = 0u64;

    while offset + 8 <= buf.len() {
        let record_len = read_u32_le(buf, offset)? as usize;
        if record_len < 60 || offset + record_len > buf.len() {
            break;
        }

        let major_ver = read_u16_le(buf, offset + 4)?;
        let Some((frn, parent_frn, _usn, _reason, attrs, name_len_bytes, name_off)) =
            parse_record_fields(buf, offset, record_len, major_ver)
        else {
            offset += record_len;
            continue;
        };

        let name_start = offset + name_off;
        let name_end = name_start.saturating_add(name_len_bytes);
        if name_end <= offset + record_len && name_len_bytes >= 2 {
            decode_utf16le_into(&buf[name_start..name_end], name_scratch);
            if !name_scratch.is_empty() {
                let flags = attrs_to_flags(attrs);
                if flags.is_dir() {
                    dirs_parsed += 1;
                }
                sink.on_record(ScannedRecord {
                    volume_id,
                    native_id: mask_frn_48(frn),
                    native_parent_id: mask_frn_48(parent_frn),
                    name: name_scratch.as_str(),
                    flags,
                    size: 0,
                    mtime_secs: 0,
                });
                records_parsed += 1;
            }
        }

        offset += record_len;
    }

    Some(UsnBufferResult {
        next_start_frn,
        records_parsed,
        dirs_parsed,
    })
}

/// Parses an aligned `FSCTL_READ_USN_JOURNAL` response slice (`buf[..bytes_returned]`),
/// returning `(next_usn, records)`.
pub fn parse_usn_journal_buffer(buf: &[u8]) -> Option<(i64, Vec<UsnJournalRecord>)> {
    if buf.len() < 8 {
        return None;
    }
    let next_usn = read_u64_le(buf, 0)? as i64;
    let mut offset = 8usize;
    let mut records = Vec::new();
    let mut scratch = String::with_capacity(128);

    while offset + 8 <= buf.len() {
        let record_len = read_u32_le(buf, offset)? as usize;
        if record_len < 60 || offset + record_len > buf.len() {
            break;
        }
        let major_ver = read_u16_le(buf, offset + 4)?;
        let Some((frn, parent_frn, usn, reason, attrs, name_len_bytes, name_off)) =
            parse_record_fields(buf, offset, record_len, major_ver)
        else {
            offset += record_len;
            continue;
        };

        let name_start = offset + name_off;
        let name_end = name_start.saturating_add(name_len_bytes);
        if name_end <= offset + record_len && name_len_bytes >= 2 {
            decode_utf16le_into(&buf[name_start..name_end], &mut scratch);
            if !scratch.is_empty() {
                records.push(UsnJournalRecord {
                    frn: mask_frn_48(frn),
                    parent_frn: mask_frn_48(parent_frn),
                    usn,
                    reason,
                    flags: attrs_to_flags(attrs),
                    name: scratch.clone(),
                });
            }
        }

        offset += record_len;
    }

    Some((next_usn, records))
}

#[allow(clippy::type_complexity)]
fn parse_record_fields(
    buf: &[u8],
    offset: usize,
    record_len: usize,
    major_ver: u16,
) -> Option<(u64, u64, i64, u32, u32, usize, usize)> {
    match major_ver {
        2 => {
            let frn = read_u64_le(buf, offset + 8)?;
            let parent_frn = read_u64_le(buf, offset + 16)?;
            let usn = read_u64_le(buf, offset + 24)? as i64;
            let reason = read_u32_le(buf, offset + 40)?;
            let attrs = read_u32_le(buf, offset + 52)?;
            let name_len = read_u16_le(buf, offset + 56)? as usize;
            let name_off = read_u16_le(buf, offset + 58)? as usize;
            Some((frn, parent_frn, usn, reason, attrs, name_len, name_off))
        }
        3 => {
            if record_len < 76 {
                return None;
            }
            let frn = read_u64_le(buf, offset + 8)?;
            let parent_frn = read_u64_le(buf, offset + 24)?;
            let usn = read_u64_le(buf, offset + 40)? as i64;
            let reason = read_u32_le(buf, offset + 56)?;
            let attrs = read_u32_le(buf, offset + 68)?;
            let name_len = read_u16_le(buf, offset + 72)? as usize;
            let name_off = read_u16_le(buf, offset + 74)? as usize;
            Some((frn, parent_frn, usn, reason, attrs, name_len, name_off))
        }
        _ => None,
    }
}

#[inline]
fn attrs_to_flags(attrs: u32) -> EntryFlags {
    let mut flags = EntryFlags::NONE;
    if (attrs & FILE_ATTR_DIRECTORY) != 0 {
        flags = flags.with(EntryFlags::IS_DIR);
    }
    if (attrs & FILE_ATTR_HIDDEN) != 0 {
        flags = flags.with(EntryFlags::IS_HIDDEN);
    }
    if (attrs & FILE_ATTR_SYSTEM) != 0 {
        flags = flags.with(EntryFlags::IS_SYSTEM);
    }
    if (attrs & FILE_ATTR_REPARSE_POINT) != 0 {
        flags = flags.with(EntryFlags::IS_SYMLINK);
    }
    if (attrs & FILE_ATTR_READONLY) != 0 {
        flags = flags.with(EntryFlags::IS_READONLY);
    }
    flags
}

fn decode_utf16le_into(bytes: &[u8], out: &mut String) {
    out.clear();
    let (chunks, _) = bytes.as_chunks::<2>();
    let iter = chunks.iter().map(|&pair| u16::from_le_bytes(pair));
    for ch in char::decode_utf16(iter) {
        out.push(ch.unwrap_or('\u{FFFD}'));
    }
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let slice: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(slice))
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let slice: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

#[inline]
fn read_u64_le(buf: &[u8], off: usize) -> Option<u64> {
    let slice: [u8; 8] = buf.get(off..off + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(slice))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::VolumeInfo;

    struct VecSink(Vec<(u64, u64, String, bool)>);
    impl ScanSink for VecSink {
        fn begin_volume(&mut self, _info: VolumeInfo, _root_native_id: u64) -> VolumeId {
            0
        }
        fn on_record(&mut self, r: ScannedRecord<'_>) {
            self.0.push((
                r.native_id,
                r.native_parent_id,
                r.name.to_string(),
                r.flags.is_dir(),
            ));
        }
    }

    fn build_usn_v2_record(
        frn: u64,
        parent_frn: u64,
        usn: i64,
        reason: u32,
        attrs: u32,
        name: &str,
    ) -> Vec<u8> {
        let utf16: Vec<u16> = name.encode_utf16().collect();
        let name_bytes_len = utf16.len() * 2;
        let unaligned_len = 60 + name_bytes_len;
        let record_len = (unaligned_len + 7) & !7;
        let mut rec = vec![0u8; record_len];
        rec[0..4].copy_from_slice(&(record_len as u32).to_le_bytes());
        rec[4..6].copy_from_slice(&2u16.to_le_bytes());
        rec[8..16].copy_from_slice(&frn.to_le_bytes());
        rec[16..24].copy_from_slice(&parent_frn.to_le_bytes());
        rec[24..32].copy_from_slice(&usn.to_le_bytes());
        rec[40..44].copy_from_slice(&reason.to_le_bytes());
        rec[52..56].copy_from_slice(&attrs.to_le_bytes());
        rec[56..58].copy_from_slice(&(name_bytes_len as u16).to_le_bytes());
        rec[58..60].copy_from_slice(&60u16.to_le_bytes());
        for (i, unit) in utf16.iter().enumerate() {
            rec[60 + i * 2..60 + i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
        rec
    }

    fn build_usn_v3_record(
        frn: u64,
        parent_frn: u64,
        usn: i64,
        reason: u32,
        attrs: u32,
        name: &str,
    ) -> Vec<u8> {
        let utf16: Vec<u16> = name.encode_utf16().collect();
        let name_bytes_len = utf16.len() * 2;
        let unaligned_len = 76 + name_bytes_len;
        let record_len = (unaligned_len + 7) & !7;
        let mut rec = vec![0u8; record_len];
        rec[0..4].copy_from_slice(&(record_len as u32).to_le_bytes());
        rec[4..6].copy_from_slice(&3u16.to_le_bytes());
        rec[8..16].copy_from_slice(&frn.to_le_bytes());
        rec[24..32].copy_from_slice(&parent_frn.to_le_bytes());
        rec[40..48].copy_from_slice(&usn.to_le_bytes());
        rec[56..60].copy_from_slice(&reason.to_le_bytes());
        rec[68..72].copy_from_slice(&attrs.to_le_bytes());
        rec[72..74].copy_from_slice(&(name_bytes_len as u16).to_le_bytes());
        rec[74..76].copy_from_slice(&76u16.to_le_bytes());
        for (i, unit) in utf16.iter().enumerate() {
            rec[76 + i * 2..76 + i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
        rec
    }

    #[test]
    fn parses_synthetic_v2_and_v3_usn_enum_and_journal_buffers() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&999u64.to_le_bytes());
        buf.extend_from_slice(&build_usn_v2_record(
            0x0001_0000_0000_002A,
            0x0001_0000_0000_0005,
            10_000,
            USN_REASON_FILE_CREATE,
            FILE_ATTR_DIRECTORY,
            "Proyectos",
        ));
        buf.extend_from_slice(&build_usn_v3_record(
            0x0002_0000_0000_0064,
            0x0001_0000_0000_002A,
            10_512,
            USN_REASON_RENAME_NEW_NAME | USN_REASON_CLOSE,
            0,
            "Diseño_Ñoño.rs",
        ));

        let mut sink = VecSink(Vec::new());
        let mut scratch = String::new();
        let res = parse_usn_enum_buffer(&buf, 0, &mut sink, &mut scratch)
            .expect("enum buffer parses cleanly");

        assert_eq!(res.next_start_frn, 999);
        assert_eq!(res.records_parsed, 2);
        assert_eq!(res.dirs_parsed, 1);
        assert_eq!(sink.0[0], (42, 5, "Proyectos".into(), true));
        assert_eq!(sink.0[1], (100, 42, "Diseño_Ñoño.rs".into(), false));

        let (next_usn, jrecs) =
            parse_usn_journal_buffer(&buf).expect("journal buffer parses cleanly");
        assert_eq!(next_usn, 999);
        assert_eq!(jrecs.len(), 2);
        assert_eq!(jrecs[0].usn, 10_000);
        assert_eq!(jrecs[0].reason, USN_REASON_FILE_CREATE);
        assert_eq!(jrecs[1].usn, 10_512);
        assert_eq!(
            jrecs[1].reason,
            USN_REASON_RENAME_NEW_NAME | USN_REASON_CLOSE
        );
    }
}
