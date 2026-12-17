//! Pure-Rust cross-platform parsers and deduplication helpers for Linux
//! (`getdents64`, `inotify`, `/proc/mounts`) and macOS (`getattrlistbulk`, APFS
//! firmlinks). Compiled and tested unconditionally on Windows, macOS, and Linux.

use ff_core::VolumeInfo;
use parking_lot::Mutex;
use rustc_hash::FxHashSet;

pub const DT_UNKNOWN: u8 = 0;
pub const DT_DIR: u8 = 4;
pub const DT_REG: u8 = 8;
pub const DT_LNK: u8 = 10;

pub const VREG: u32 = 1;
pub const VDIR: u32 = 2;
pub const VLNK: u32 = 5;

pub const ATTR_CMN_NAME: u32 = 0x0000_0001;
pub const ATTR_CMN_OBJTYPE: u32 = 0x0000_0008;
pub const ATTR_CMN_MODTIME: u32 = 0x0000_0400;
pub const ATTR_CMN_FILEID: u32 = 0x0200_0000;
pub const ATTR_CMN_RETURNED_ATTRS: u32 = 0x8000_0000;
pub const ATTR_FILE_TOTALSIZE: u32 = 0x0000_0002;

/// Thread-safe `(st_dev, st_ino)` deduplication guard preventing infinite loops
/// or duplicate indexing on bind-mounts, APFS firmlinks, and hardlinked dirs.
#[derive(Default)]
pub struct InodeGuard {
    visited: Mutex<FxHashSet<(u64, u64)>>,
}

impl InodeGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks `(dev, ino)` as visited; returns `false` if already seen.
    #[inline]
    pub fn visit(&self, dev: u64, ino: u64) -> bool {
        self.visited.lock().insert((dev, ino))
    }
}

/// Returns `true` if a Linux path belongs to virtual/pseudo-filesystems that
/// should never be crawled by default.
pub fn is_linux_excluded_path(path: &str) -> bool {
    matches!(path, "/proc" | "/sys" | "/dev" | "/run")
        || path.starts_with("/proc/")
        || path.starts_with("/sys/")
        || path.starts_with("/dev/")
        || path.starts_with("/run/")
}

/// Returns `true` if a `/proc/mounts` filesystem type is virtual or pseudo.
pub fn is_linux_virtual_fstype(fs_type: &str) -> bool {
    matches!(
        fs_type,
        "proc"
            | "sysfs"
            | "devtmpfs"
            | "devpts"
            | "tmpfs"
            | "cgroup"
            | "cgroup2"
            | "pstore"
            | "securityfs"
            | "debugfs"
            | "tracefs"
            | "autofs"
            | "mqueue"
            | "hugetlbfs"
            | "fusectl"
            | "configfs"
            | "bpf"
            | "overlay"
            | "squashfs"
            | "efivarfs"
            | "binfmt_misc"
            | "nsfs"
            | "ramfs"
            | "rpc_pipefs"
    )
}

/// Parses `/proc/mounts` text into deduplicated real storage `VolumeInfo` entries.
pub fn parse_proc_mounts(contents: &str) -> Vec<VolumeInfo> {
    let mut volumes = Vec::new();
    let mut seen_roots = FxHashSet::default();

    for line in contents.lines() {
        let mut parts = line.split_whitespace();
        let Some(_device) = parts.next() else {
            continue;
        };
        let Some(raw_mount) = parts.next() else {
            continue;
        };
        let Some(fs_type) = parts.next() else {
            continue;
        };

        if is_linux_virtual_fstype(fs_type) {
            continue;
        }
        let mount_point = raw_mount.replace("\\040", " ");
        if is_linux_excluded_path(&mount_point) {
            continue;
        }
        if !seen_roots.insert(mount_point.clone()) {
            continue;
        }

        let label = if mount_point == "/" {
            "Root".to_string()
        } else {
            mount_point
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("Volume")
                .to_string()
        };

        volumes.push(VolumeInfo {
            id: volumes.len() as u16,
            root_path: mount_point,
            label,
            fs_type: fs_type.to_string(),
            is_ntfs: fs_type.eq_ignore_ascii_case("ntfs")
                || fs_type.eq_ignore_ascii_case("ntfs3")
                || fs_type.eq_ignore_ascii_case("fuseblk"),
        });
    }

    volumes
}

/// Returns `true` if a macOS path is a virtual APFS firmlink/system volume that
/// duplicates `/` or contains kernel pseudo-files.
pub fn is_macos_excluded_path(path: &str) -> bool {
    matches!(
        path,
        "/System/Volumes/Data"
            | "/System/Volumes/VM"
            | "/System/Volumes/Preboot"
            | "/System/Volumes/Update"
            | "/dev"
            | "/.Spotlight-V100"
            | "/.fseventsd"
    ) || path.starts_with("/System/Volumes/Data/")
        || path.starts_with("/System/Volumes/VM/")
        || path.starts_with("/System/Volumes/Preboot/")
        || path.starts_with("/System/Volumes/Update/")
        || path.starts_with("/dev/")
}

/// Parsed entry from Linux `SYS_getdents64`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxDirentEntry {
    pub ino: u64,
    pub d_type: u8,
    pub name: String,
}

/// Parses raw bytes returned by Linux `getdents64`, skipping `.` and `..`.
pub fn parse_linux_dirent64_buffer(buf: &[u8]) -> Vec<LinuxDirentEntry> {
    let mut out = Vec::new();
    let mut offset = 0usize;

    while offset + 19 <= buf.len() {
        let Some(ino) = read_u64_le(buf, offset) else {
            break;
        };
        let Some(reclen) = read_u16_le(buf, offset + 16) else {
            break;
        };
        let reclen = reclen as usize;
        if reclen < 19 || offset + reclen > buf.len() {
            break;
        }
        let d_type = buf[offset + 18];
        let name_slice = &buf[offset + 19..offset + reclen];
        let nul_pos = name_slice
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(name_slice.len());
        let name = String::from_utf8_lossy(&name_slice[..nul_pos]).into_owned();
        if !name.is_empty() && name != "." && name != ".." {
            out.push(LinuxDirentEntry { ino, d_type, name });
        }
        offset += reclen;
    }

    out
}

/// Parsed event record from Linux `inotify` read buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InotifyEventRecord {
    pub wd: i32,
    pub mask: u32,
    pub cookie: u32,
    pub name: String,
}

/// Parses raw `struct inotify_event` records from a `read()` buffer.
pub fn parse_inotify_buffer(buf: &[u8]) -> Vec<InotifyEventRecord> {
    let mut out = Vec::new();
    let mut offset = 0usize;

    while offset + 16 <= buf.len() {
        let Some(wd) = read_i32_le(buf, offset) else {
            break;
        };
        let Some(mask) = read_u32_le(buf, offset + 4) else {
            break;
        };
        let Some(cookie) = read_u32_le(buf, offset + 8) else {
            break;
        };
        let Some(len) = read_u32_le(buf, offset + 12) else {
            break;
        };
        let len = len as usize;
        let name_end = offset + 16 + len;
        if name_end > buf.len() {
            break;
        }
        let name = if len > 0 {
            let slice = &buf[offset + 16..name_end];
            let nul_pos = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            String::from_utf8_lossy(&slice[..nul_pos]).into_owned()
        } else {
            String::new()
        };
        out.push(InotifyEventRecord {
            wd,
            mask,
            cookie,
            name,
        });
        offset = name_end;
    }

    out
}

/// Parsed entry from macOS `getattrlistbulk`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacosBulkEntry {
    pub name: String,
    pub obj_type: u32,
    pub file_id: u64,
    pub mtime_secs: i64,
    pub size: u64,
}

/// Parses `entry_count` attribute-packed entries returned by macOS `getattrlistbulk`
/// with `ATTR_CMN_RETURNED_ATTRS` enabled.
pub fn parse_macos_attrbulk_buffer(buf: &[u8], entry_count: usize) -> Vec<MacosBulkEntry> {
    let mut out = Vec::with_capacity(entry_count);
    let mut offset = 0usize;

    for _ in 0..entry_count {
        if offset + 24 > buf.len() {
            break;
        }
        let Some(entry_len) = read_u32_le(buf, offset) else {
            break;
        };
        let entry_len = entry_len as usize;
        if entry_len < 24 || offset + entry_len > buf.len() {
            break;
        }

        let common_ret = read_u32_le(buf, offset + 4).unwrap_or(0);
        let file_ret = read_u32_le(buf, offset + 16).unwrap_or(0);
        let mut cursor = offset + 24;
        let entry_end = offset + entry_len;

        let mut name = String::new();
        let mut obj_type = 0u32;
        let mut mtime_secs = 0i64;
        let mut file_id = 0u64;
        let mut size = 0u64;

        if (common_ret & ATTR_CMN_NAME) != 0 && cursor + 8 <= entry_end {
            let rel_off = read_i32_le(buf, cursor).unwrap_or(0);
            let data_len = read_u32_le(buf, cursor + 4).unwrap_or(0) as usize;
            if rel_off >= 0 {
                let start = cursor.saturating_add(rel_off as usize);
                let end = start.saturating_add(data_len);
                if end <= entry_end {
                    let slice = &buf[start..end];
                    let nul = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
                    name = String::from_utf8_lossy(&slice[..nul]).into_owned();
                }
            }
            cursor += 8;
        }

        if (common_ret & ATTR_CMN_OBJTYPE) != 0 && cursor + 4 <= entry_end {
            obj_type = read_u32_le(buf, cursor).unwrap_or(0);
            cursor += 4;
        }

        if (common_ret & ATTR_CMN_MODTIME) != 0 && cursor + 16 <= entry_end {
            mtime_secs = read_i64_le(buf, cursor).unwrap_or(0);
            cursor += 16;
        }

        if (common_ret & ATTR_CMN_FILEID) != 0 && cursor + 8 <= entry_end {
            file_id = read_u64_le(buf, cursor).unwrap_or(0);
            cursor += 8;
        }

        if (file_ret & ATTR_FILE_TOTALSIZE) != 0 && cursor + 8 <= entry_end {
            size = read_u64_le(buf, cursor).unwrap_or(0);
        }

        if !name.is_empty() && name != "." && name != ".." {
            out.push(MacosBulkEntry {
                name,
                obj_type,
                file_id,
                mtime_secs,
                size,
            });
        }

        offset += entry_len;
    }

    out
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let s: [u8; 2] = buf.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(s))
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let s: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(s))
}

#[inline]
fn read_i32_le(buf: &[u8], off: usize) -> Option<i32> {
    let s: [u8; 4] = buf.get(off..off + 4)?.try_into().ok()?;
    Some(i32::from_le_bytes(s))
}

#[inline]
fn read_u64_le(buf: &[u8], off: usize) -> Option<u64> {
    let s: [u8; 8] = buf.get(off..off + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(s))
}

#[inline]
fn read_i64_le(buf: &[u8], off: usize) -> Option<i64> {
    let s: [u8; 8] = buf.get(off..off + 8)?.try_into().ok()?;
    Some(i64::from_le_bytes(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_linux_virtual_mounts_and_paths() {
        let sample = "\
proc /proc proc rw,nosuid,nodev,noexec 0 0
sysfs /sys sysfs rw,nosuid,nodev,noexec 0 0
/dev/nvme0n1p2 / ext4 rw,relatime 0 0
/dev/sda1 /mnt/My\\040Drive ntfs3 rw,relatime 0 0
tmpfs /run tmpfs rw,nosuid 0 0
";
        let vols = parse_proc_mounts(sample);
        assert_eq!(vols.len(), 2);
        assert_eq!(vols[0].root_path, "/");
        assert_eq!(vols[0].fs_type, "ext4");
        assert_eq!(vols[1].root_path, "/mnt/My Drive");
        assert!(vols[1].is_ntfs);
        assert!(is_linux_excluded_path("/proc/123"));
        assert!(!is_linux_excluded_path("/home/user"));
    }

    #[test]
    fn inode_guard_and_macos_exclusions_work() {
        let guard = InodeGuard::new();
        assert!(guard.visit(1, 42));
        assert!(!guard.visit(1, 42));
        assert!(guard.visit(2, 42));

        assert!(is_macos_excluded_path("/System/Volumes/Data"));
        assert!(is_macos_excluded_path("/System/Volumes/Data/Users"));
        assert!(!is_macos_excluded_path("/Users/ricardo"));
    }

    #[test]
    fn parses_linux_dirent64_and_inotify_buffers() {
        // Build synthetic linux_dirent64 for "." (skipped) and "main.rs"
        let mut dbuf = Vec::new();
        for (ino, d_type, name) in [(1u64, DT_DIR, "."), (99u64, DT_REG, "main.rs")] {
            let unaligned = 19 + name.len() + 1;
            let reclen = (unaligned + 7) & !7;
            let mut rec = vec![0u8; reclen];
            rec[0..8].copy_from_slice(&ino.to_le_bytes());
            rec[16..18].copy_from_slice(&(reclen as u16).to_le_bytes());
            rec[18] = d_type;
            rec[19..19 + name.len()].copy_from_slice(name.as_bytes());
            dbuf.extend_from_slice(&rec);
        }
        let dirents = parse_linux_dirent64_buffer(&dbuf);
        assert_eq!(dirents.len(), 1);
        assert_eq!(dirents[0].ino, 99);
        assert_eq!(dirents[0].d_type, DT_REG);
        assert_eq!(dirents[0].name, "main.rs");

        // Build synthetic inotify_event
        let mut ibuf = vec![0u8; 16 + 16];
        ibuf[0..4].copy_from_slice(&7i32.to_le_bytes());
        ibuf[4..8].copy_from_slice(&0x0000_0100u32.to_le_bytes()); // IN_CREATE
        ibuf[8..12].copy_from_slice(&55u32.to_le_bytes());
        ibuf[12..16].copy_from_slice(&16u32.to_le_bytes());
        ibuf[16..24].copy_from_slice(b"test.txt");
        let events = parse_inotify_buffer(&ibuf);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].wd, 7);
        assert_eq!(events[0].cookie, 55);
        assert_eq!(events[0].name, "test.txt");
    }

    #[test]
    fn parses_macos_getattrlistbulk_buffer() {
        // entry_len = 24 (header+ret) + 8 (name ref) + 4 (objtype) + 16 (mtime) + 8 (fileid) + 8 (size) + 12 (name) = 80
        let mut buf = vec![0u8; 80];
        buf[0..4].copy_from_slice(&80u32.to_le_bytes());
        let common_ret = ATTR_CMN_RETURNED_ATTRS
            | ATTR_CMN_NAME
            | ATTR_CMN_OBJTYPE
            | ATTR_CMN_MODTIME
            | ATTR_CMN_FILEID;
        buf[4..8].copy_from_slice(&common_ret.to_le_bytes());
        buf[16..20].copy_from_slice(&ATTR_FILE_TOTALSIZE.to_le_bytes());

        // ATTR_CMN_NAME at cursor 24: offset to 68 is (68 - 24 = 44), len = 8 ("app.rs\0\0")
        buf[24..28].copy_from_slice(&44i32.to_le_bytes());
        buf[28..32].copy_from_slice(&8u32.to_le_bytes());
        // ATTR_CMN_OBJTYPE at 32
        buf[32..36].copy_from_slice(&VREG.to_le_bytes());
        // ATTR_CMN_MODTIME at 36..52
        buf[36..44].copy_from_slice(&1_770_000_000i64.to_le_bytes());
        // ATTR_CMN_FILEID at 52..60
        buf[52..60].copy_from_slice(&12345u64.to_le_bytes());
        // ATTR_FILE_TOTALSIZE at 60..68
        buf[60..68].copy_from_slice(&4096u64.to_le_bytes());
        // Name bytes at 68..75
        buf[68..74].copy_from_slice(b"app.rs");

        let parsed = parse_macos_attrbulk_buffer(&buf, 1);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "app.rs");
        assert_eq!(parsed[0].obj_type, VREG);
        assert_eq!(parsed[0].file_id, 12345);
        assert_eq!(parsed[0].mtime_secs, 1_770_000_000);
        assert_eq!(parsed[0].size, 4096);
    }
}
