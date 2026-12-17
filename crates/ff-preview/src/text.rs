//! Bounded text/code preview and binary hex-dump fallback.

use crate::PreviewPayload;
use ff_core::FfResult;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MAX_TEXT_BYTES: usize = 64 * 1024;
const MAX_HEX_BYTES: usize = 256;

/// Maps common file extensions to concise syntax language labels.
pub fn detect_language(ext: &str) -> &'static str {
    match ext {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" => "python",
        "go" => "go",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" => "cpp",
        "java" => "java",
        "cs" => "csharp",
        "json" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" => "markdown",
        "html" | "htm" => "html",
        "css" | "scss" => "css",
        "sql" => "sql",
        "sh" | "bash" | "zsh" | "ps1" => "shell",
        "xml" | "svg" => "xml",
        "csv" | "tsv" => "csv",
        _ => "text",
    }
}

/// Fast-path extension check for well-known binary formats.
pub fn is_likely_binary_ext(ext: &str) -> bool {
    matches!(
        ext,
        "exe"
            | "dll"
            | "so"
            | "dylib"
            | "pdb"
            | "lib"
            | "obj"
            | "o"
            | "a"
            | "bin"
            | "dat"
            | "iso"
            | "7z"
            | "rar"
            | "tar"
            | "gz"
            | "xz"
            | "zst"
            | "mp4"
            | "mkv"
            | "avi"
            | "mov"
            | "mp3"
            | "flac"
            | "wav"
            | "ogg"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "sqlite"
            | "db"
            | "ffidx"
    )
}

/// Reads up to `64 KB` of `path`, falling back to `PreviewPayload::Binary` if NUL bytes appear.
pub fn preview_text_or_binary(path: &Path, ext: &str, byte_size: u64) -> FfResult<PreviewPayload> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; MAX_TEXT_BYTES + 1];
    let mut total_read = 0usize;

    while total_read < buf.len() {
        let n = file.read(&mut buf[total_read..])?;
        if n == 0 {
            break;
        }
        total_read += n;
    }

    let truncated = total_read > MAX_TEXT_BYTES || byte_size > MAX_TEXT_BYTES as u64;
    let slice = &buf[..total_read.min(MAX_TEXT_BYTES)];

    let sniff = &slice[..slice.len().min(4096)];
    if sniff.contains(&0) {
        return Ok(PreviewPayload::Binary {
            byte_size,
            hex_preview: format_hex_dump(&slice[..slice.len().min(MAX_HEX_BYTES)]),
        });
    }

    let content = String::from_utf8_lossy(slice).into_owned();
    let total_lines = content.lines().count();

    Ok(PreviewPayload::Text {
        language: detect_language(ext).to_string(),
        content,
        total_lines,
        truncated,
        byte_size,
    })
}

/// Reads the first `256` bytes of a binary file and formats an offset + hex + ASCII dump.
pub fn preview_binary_hex(path: &Path, byte_size: u64) -> FfResult<PreviewPayload> {
    let mut file = File::open(path)?;
    let mut buf = [0u8; MAX_HEX_BYTES];
    let mut total_read = 0usize;
    while total_read < buf.len() {
        let n = file.read(&mut buf[total_read..])?;
        if n == 0 {
            break;
        }
        total_read += n;
    }
    Ok(PreviewPayload::Binary {
        byte_size,
        hex_preview: format_hex_dump(&buf[..total_read]),
    })
}

fn format_hex_dump(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "(archivo vacío)".to_string();
    }
    let mut out = String::with_capacity(bytes.len() * 4);
    for (row_idx, chunk) in bytes.chunks(16).enumerate() {
        let _ = write!(out, "{:04x}: ", row_idx * 16);
        for i in 0..16 {
            if let Some(&b) = chunk.get(i) {
                let _ = write!(out, "{b:02x} ");
            } else {
                out.push_str("   ");
            }
        }
        out.push_str(" |");
        for &b in chunk {
            let ch = if (0x20..=0x7e).contains(&b) {
                b as char
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push('\n');
    }
    out
}
