//! Zero-copy binary `.ffidx` snapshot persistence using `memmap2` and
//! parallel `BLAKE3` integrity verification.

use crate::ext_interner::ExtInterner;
use crate::soa::{ByteSpan, FileIndex, HotEntry, IndexBacking, MappedBacking};
use ff_core::{FfError, FfResult, VolumeCursor, VolumeInfo};
use memmap2::Mmap;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

const MAGIC: &[u8; 8] = b"FFIDX001";
const FORMAT_VERSION: u32 = 1;
const HEADER_SIZE: usize = 72;

#[derive(Serialize, Deserialize)]
struct SnapshotMeta {
    volumes: Vec<VolumeInfo>,
    cursors: Vec<VolumeCursor>,
    extensions: Vec<String>,
}

struct HashingWriter<W: Write> {
    inner: W,
    hasher: blake3::Hasher,
}

impl<W: Write> Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[inline]
const fn align_up_8(v: usize) -> usize {
    (v + 7) & !7
}

impl FileIndex {
    /// Saves the index atomically to `path` with an embedded `BLAKE3` digest.
    pub fn save_snapshot(&self, path: &Path) -> FfResult<()> {
        if !cfg!(target_endian = "little") {
            return Err(FfError::Platform(
                "binary snapshots require a little-endian host".into(),
            ));
        }

        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let entries = self.entries();
        let name_pool = self.name_pool();
        let name_fold_pool = self.name_fold_pool();
        let sizes = self.sizes();
        let mtimes = self.mtimes();

        if name_pool.len() != name_fold_pool.len()
            || entries.len() != sizes.len()
            || entries.len() != mtimes.len()
        {
            return Err(FfError::IndexCorrupted(
                "inconsistent SoA array lengths while saving snapshot".into(),
            ));
        }

        let meta = SnapshotMeta {
            volumes: self.volumes.clone(),
            cursors: self.cursors.clone(),
            extensions: self.ext_interner.export_ordered(),
        };
        let meta_bytes = serde_json::to_vec(&meta).map_err(|e| {
            FfError::Platform(format!("failed to serialize snapshot metadata: {e}"))
        })?;

        let tmp_path = path.with_extension("ffidx.tmp");
        {
            let file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&tmp_path)?;

            let mut buf_writer = BufWriter::with_capacity(256 * 1024, file);
            // Reserve 72-byte header; finalized after hashing payload.
            buf_writer.write_all(&[0u8; HEADER_SIZE])?;

            let mut hw = HashingWriter {
                inner: buf_writer,
                hasher: blake3::Hasher::new(),
            };

            // 1. Entries (16 bytes each)
            for e in entries {
                hw.write_all(&e.name_offset.to_le_bytes())?;
                hw.write_all(&e.parent_id.to_le_bytes())?;
                hw.write_all(&e.name_len.to_le_bytes())?;
                hw.write_all(&e.ext_id.to_le_bytes())?;
                hw.write_all(&e.flags.to_le_bytes())?;
                hw.write_all(&e.volume_id.to_le_bytes())?;
            }

            // 2. Name pool + 8-byte alignment padding
            hw.write_all(name_pool)?;
            write_padding(&mut hw, name_pool.len())?;

            // 3. Name fold pool + 8-byte alignment padding
            hw.write_all(name_fold_pool)?;
            write_padding(&mut hw, name_fold_pool.len())?;

            // 4. Cold sizes
            for &sz in sizes {
                hw.write_all(&sz.to_le_bytes())?;
            }

            // 5. Cold mtimes
            for &mt in mtimes {
                hw.write_all(&mt.to_le_bytes())?;
            }

            // 6. JSON metadata blob
            hw.write_all(&meta_bytes)?;
            hw.flush()?;

            let checksum = hw.hasher.finalize();
            let mut file = hw
                .inner
                .into_inner()
                .map_err(|e| FfError::Io(e.into_error()))?;
            file.seek(SeekFrom::Start(0))?;

            let mut header = [0u8; HEADER_SIZE];
            header[0..8].copy_from_slice(MAGIC);
            header[8..12].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
            header[12..16].copy_from_slice(&0u32.to_le_bytes());
            header[16..24].copy_from_slice(&(entries.len() as u64).to_le_bytes());
            header[24..32].copy_from_slice(&(name_pool.len() as u64).to_le_bytes());
            header[32..40].copy_from_slice(&(meta_bytes.len() as u64).to_le_bytes());
            header[40..72].copy_from_slice(checksum.as_bytes());
            file.write_all(&header)?;
            file.sync_all()?;
        }

        if let Err(err) = fs::rename(&tmp_path, path) {
            if path.exists() {
                fs::remove_file(path)?;
                fs::rename(&tmp_path, path)?;
            } else {
                return Err(FfError::Io(err));
            }
        }

        Ok(())
    }

    /// Maps an `.ffidx` snapshot into memory zero-copy and optionally verifies `BLAKE3`.
    pub fn load_mmap(path: &Path, verify_checksum: bool) -> FfResult<Self> {
        if !cfg!(target_endian = "little") {
            return Err(FfError::Platform(
                "mmap snapshots require a little-endian host".into(),
            ));
        }

        let file = File::open(path)?;
        let mmap = unsafe { Mmap::map(&file)? };

        if mmap.len() < HEADER_SIZE {
            return Err(FfError::IndexCorrupted(
                "snapshot file smaller than header".into(),
            ));
        }
        if &mmap[0..8] != MAGIC {
            return Err(FfError::IndexCorrupted("invalid snapshot magic".into()));
        }

        let version = read_u32(&mmap, 8)?;
        if version != FORMAT_VERSION {
            return Err(FfError::IndexCorrupted(format!(
                "unsupported snapshot version {version}"
            )));
        }

        let entry_count_u64 = read_u64(&mmap, 16)?;
        let name_pool_len_u64 = read_u64(&mmap, 24)?;
        let meta_blob_len_u64 = read_u64(&mmap, 32)?;
        let expected_hash = &mmap[40..72];

        let entry_count = usize::try_from(entry_count_u64)
            .map_err(|_| FfError::IndexCorrupted("entry_count overflow".into()))?;
        let name_pool_len = usize::try_from(name_pool_len_u64)
            .map_err(|_| FfError::IndexCorrupted("name_pool_len overflow".into()))?;
        let meta_blob_len = usize::try_from(meta_blob_len_u64)
            .map_err(|_| FfError::IndexCorrupted("meta_blob_len overflow".into()))?;

        let entries_len = entry_count
            .checked_mul(std::mem::size_of::<HotEntry>())
            .ok_or_else(|| FfError::IndexCorrupted("entries byte size overflow".into()))?;
        let entries_off = HEADER_SIZE;

        let name_pool_off = entries_off
            .checked_add(entries_len)
            .ok_or_else(|| FfError::IndexCorrupted("offset overflow".into()))?;
        let name_pool_padded = align_up_8(name_pool_len);

        let name_fold_pool_off = name_pool_off
            .checked_add(name_pool_padded)
            .ok_or_else(|| FfError::IndexCorrupted("offset overflow".into()))?;

        let sizes_off = name_fold_pool_off
            .checked_add(name_pool_padded)
            .ok_or_else(|| FfError::IndexCorrupted("offset overflow".into()))?;
        let sizes_len = entry_count
            .checked_mul(std::mem::size_of::<u64>())
            .ok_or_else(|| FfError::IndexCorrupted("sizes byte size overflow".into()))?;

        let mtimes_off = sizes_off
            .checked_add(sizes_len)
            .ok_or_else(|| FfError::IndexCorrupted("offset overflow".into()))?;
        let mtimes_len = entry_count
            .checked_mul(std::mem::size_of::<i64>())
            .ok_or_else(|| FfError::IndexCorrupted("mtimes byte size overflow".into()))?;

        let meta_off = mtimes_off
            .checked_add(mtimes_len)
            .ok_or_else(|| FfError::IndexCorrupted("offset overflow".into()))?;
        let total_expected = meta_off
            .checked_add(meta_blob_len)
            .ok_or_else(|| FfError::IndexCorrupted("offset overflow".into()))?;

        if mmap.len() < total_expected {
            return Err(FfError::IndexCorrupted(format!(
                "truncated snapshot: expected at least {total_expected} bytes, got {}",
                mmap.len()
            )));
        }

        // Verify pointer alignment for zero-copy typed slices before ever casting.
        let base_ptr = mmap.as_ptr() as usize;
        if !(base_ptr + entries_off).is_multiple_of(std::mem::align_of::<HotEntry>())
            || !(base_ptr + sizes_off).is_multiple_of(std::mem::align_of::<u64>())
            || !(base_ptr + mtimes_off).is_multiple_of(std::mem::align_of::<i64>())
        {
            return Err(FfError::IndexCorrupted(
                "unaligned mapped snapshot sections".into(),
            ));
        }

        if verify_checksum {
            let mut hasher = blake3::Hasher::new();
            hasher.update_rayon(&mmap[HEADER_SIZE..]);
            let actual = hasher.finalize();
            if actual.as_bytes() != expected_hash {
                return Err(FfError::IndexCorrupted(
                    "BLAKE3 checksum mismatch — snapshot file is corrupted or tampered".into(),
                ));
            }
        }

        let meta: SnapshotMeta = serde_json::from_slice(&mmap[meta_off..meta_off + meta_blob_len])
            .map_err(|e| FfError::IndexCorrupted(format!("invalid metadata JSON: {e}")))?;

        let ext_interner = ExtInterner::from_ordered(meta.extensions);

        Ok(Self {
            volumes: meta.volumes,
            cursors: meta.cursors,
            backing: IndexBacking::Mapped(MappedBacking {
                mmap,
                entry_count,
                entries_span: ByteSpan {
                    offset: entries_off,
                    len: entries_len,
                },
                name_pool_span: ByteSpan {
                    offset: name_pool_off,
                    len: name_pool_len,
                },
                name_fold_pool_span: ByteSpan {
                    offset: name_fold_pool_off,
                    len: name_pool_len,
                },
                sizes_span: ByteSpan {
                    offset: sizes_off,
                    len: sizes_len,
                },
                mtimes_span: ByteSpan {
                    offset: mtimes_off,
                    len: mtimes_len,
                },
            }),
            ext_interner,
        })
    }
}

fn write_padding<W: Write>(w: &mut W, len: usize) -> std::io::Result<()> {
    let rem = len % 8;
    if rem != 0 {
        let pad = [0u8; 8];
        w.write_all(&pad[..8 - rem])?;
    }
    Ok(())
}

fn read_u32(buf: &[u8], off: usize) -> FfResult<u32> {
    let bytes: [u8; 4] = buf
        .get(off..off + 4)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| FfError::IndexCorrupted("header truncated".into()))?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64(buf: &[u8], off: usize) -> FfResult<u64> {
    let bytes: [u8; 8] = buf
        .get(off..off + 8)
        .and_then(|s| s.try_into().ok())
        .ok_or_else(|| FfError::IndexCorrupted("header truncated".into()))?;
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IndexBuilder;
    use ff_core::{EntryFlags, ScannedRecord};

    fn unique_tmp_file(tag: &str) -> std::path::PathBuf {
        let pid = std::process::id();
        std::env::temp_dir().join(format!("ff_snap_{tag}_{pid}.ffidx"))
    }

    #[test]
    fn saves_and_loads_zero_copy_mmap_with_blake3_verification() {
        let mut builder = IndexBuilder::new();
        let vol = builder.add_volume(
            VolumeInfo {
                id: 0,
                root_path: "C:\\".into(),
                label: "Win".into(),
                fs_type: "NTFS".into(),
                is_ntfs: true,
            },
            5,
        );
        builder.push_record(ScannedRecord {
            volume_id: vol,
            native_id: 10,
            native_parent_id: 5,
            name: "Proyectos",
            flags: EntryFlags::NONE.with(EntryFlags::IS_DIR),
            size: 0,
            mtime_secs: 1_770_000_000,
        });
        builder.push_record(ScannedRecord {
            volume_id: vol,
            native_id: 11,
            native_parent_id: 10,
            name: "FastFinder.rs",
            flags: EntryFlags::NONE,
            size: 4096,
            mtime_secs: 1_770_000_123,
        });

        let mut index = builder.finish();
        index.set_cursors(vec![VolumeCursor {
            volume_id: 0,
            usn_journal_id: 0xDEAD_BEEF,
            next_usn: 98_765,
            fs_event_id: 0,
        }]);

        let snap_path = unique_tmp_file("roundtrip");
        index.save_snapshot(&snap_path).expect("save snapshot");

        let mapped = FileIndex::load_mmap(&snap_path, true).expect("load mmap");
        assert!(mapped.is_mmap());
        assert_eq!(mapped.len(), index.len());
        assert_eq!(mapped.size(2), 4096);
        assert_eq!(mapped.mtime(2), 1_770_000_123);
        assert_eq!(mapped.cursors()[0].next_usn, 98_765);

        let mut path = String::new();
        mapped.resolve_path(2, &mut path);
        assert_eq!(path, "C:\\Proyectos\\FastFinder.rs");

        drop(mapped);

        // Corrupt 1 byte in payload and verify BLAKE3 catches it.
        let mut bytes = fs::read(&snap_path).expect("read snapshot bytes");
        let last = bytes.len() - 5;
        bytes[last] ^= 0xFF;
        fs::write(&snap_path, &bytes).expect("write corrupted bytes");

        let err = FileIndex::load_mmap(&snap_path, true).expect_err("must reject corruption");
        assert!(matches!(err, FfError::IndexCorrupted(_)));

        let _ = fs::remove_file(&snap_path);
    }
}
