//! Bounded, pure-Rust Quick Preview engine for text/code, images, `.zip`
//! archives, folders, PDFs, and binary hex dumps.

pub mod archive;
pub mod duplicates;
pub mod folder;
pub mod image_meta;
pub mod text;

pub use duplicates::{find_duplicates, DuplicateGroup, DuplicateReport};

use ff_core::{FfError, FfResult};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Single entry listed inside a compressed archive preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveEntry {
    pub name: String,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub is_dir: bool,
}

/// Immediate child summary shown inside a folder preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderChild {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Tagged preview payload sent to UI clients.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PreviewPayload {
    Text {
        language: String,
        content: String,
        total_lines: usize,
        truncated: bool,
        byte_size: u64,
    },
    Image {
        mime: String,
        data_uri: String,
        width: Option<u32>,
        height: Option<u32>,
        byte_size: u64,
    },
    Archive {
        format: String,
        total_entries: usize,
        total_uncompressed: u64,
        entries: Vec<ArchiveEntry>,
        truncated: bool,
    },
    Folder {
        direct_files: usize,
        direct_dirs: usize,
        immediate_bytes: u64,
        truncated: bool,
        top_children: Vec<FolderChild>,
    },
    Pdf {
        version: String,
        byte_size: u64,
    },
    Binary {
        byte_size: u64,
        hex_preview: String,
    },
    Unsupported {
        reason: String,
        byte_size: u64,
    },
}

/// Generates a bounded, non-blocking-friendly preview for `path`.
pub fn generate_preview(path: &Path) -> FfResult<PreviewPayload> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() {
        return folder::preview_folder(path);
    }

    let byte_size = meta.len();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if image_meta::is_supported_image_ext(&ext) {
        return image_meta::preview_image(path, &ext, byte_size);
    }

    if ext == "zip" {
        return archive::preview_zip(path);
    }

    if ext == "pdf" {
        return preview_pdf(path, byte_size);
    }

    if text::is_likely_binary_ext(&ext) {
        return text::preview_binary_hex(path, byte_size);
    }

    text::preview_text_or_binary(path, &ext, byte_size)
}

fn preview_pdf(path: &Path, byte_size: u64) -> FfResult<PreviewPayload> {
    let mut file = File::open(path)?;
    let mut header = [0u8; 32];
    let n = file.read(&mut header)?;
    let s = String::from_utf8_lossy(&header[..n]);
    let version = s
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("%PDF-"))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| FfError::IndexCorrupted("archivo PDF sin cabecera %PDF válida".into()));

    match version {
        Ok(ver) => Ok(PreviewPayload::Pdf {
            version: ver,
            byte_size,
        }),
        Err(_) => Ok(PreviewPayload::Unsupported {
            reason: "Vista previa completa de PDF llegará en una versión posterior".into(),
            byte_size,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn generates_text_image_zip_folder_and_binary_previews() {
        let root = std::env::temp_dir().join(format!("ff_preview_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create temp preview dir");

        // 1. Rust text file
        let rs_file = root.join("hello.rs");
        std::fs::write(&rs_file, "fn main() {\n    println!(\"hola\");\n}\n")
            .expect("write hello.rs");
        let p_rs = generate_preview(&rs_file).expect("preview rs");
        assert!(matches!(
            p_rs,
            PreviewPayload::Text { ref language, total_lines: 3, truncated: false, .. } if language == "rust"
        ));

        // 2. Binary with NUL byte disguised as .txt
        let bin_file = root.join("blob.txt");
        std::fs::write(&bin_file, b"\x7fELF\x00\x01\x02hello").expect("write binary");
        let p_bin = generate_preview(&bin_file).expect("preview bin");
        assert!(matches!(p_bin, PreviewPayload::Binary { .. }));

        // 3. Minimal valid PNG header (32x16)
        let png_file = root.join("mini.png");
        let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&32u32.to_be_bytes());
        png.extend_from_slice(&16u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        std::fs::write(&png_file, &png).expect("write mini.png");
        let p_img = generate_preview(&png_file).expect("preview png");
        assert!(matches!(
            p_img,
            PreviewPayload::Image {
                width: Some(32),
                height: Some(16),
                ..
            }
        ));

        // 4. Real ZIP archive
        let zip_file = root.join("bundle.zip");
        {
            let f = File::create(&zip_file).expect("create zip");
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("docs/readme.md", opts)
                .expect("start zip entry");
            zw.write_all(b"# FastFinder").expect("write zip entry");
            zw.finish().expect("finish zip");
        }
        let p_zip = generate_preview(&zip_file).expect("preview zip");
        assert!(matches!(
            p_zip,
            PreviewPayload::Archive {
                total_entries: 1,
                ..
            }
        ));

        // 5. Folder summary
        let p_dir = generate_preview(&root).expect("preview folder");
        assert!(matches!(
            p_dir,
            PreviewPayload::Folder {
                direct_files: 4,
                ..
            }
        ));

        let _ = std::fs::remove_dir_all(&root);
    }
}
