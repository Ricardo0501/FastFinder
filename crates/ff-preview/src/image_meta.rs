//! Bounded image preview (base64 data URI) and pure-Rust PNG/JPEG/GIF header dimensions.

use crate::PreviewPayload;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ff_core::FfResult;
use std::fs::File;
use std::io::Read;
use std::path::Path;

const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

pub fn is_supported_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif"
    )
}

pub fn preview_image(path: &Path, ext: &str, byte_size: u64) -> FfResult<PreviewPayload> {
    if byte_size > MAX_IMAGE_BYTES {
        return Ok(PreviewPayload::Unsupported {
            reason: format!(
                "Imagen de {:.1} MB excede el límite de vista previa rápida (8 MB)",
                byte_size as f64 / (1024.0 * 1024.0)
            ),
            byte_size,
        });
    }

    let mut file = File::open(path)?;
    let mut bytes = Vec::with_capacity(byte_size as usize);
    file.read_to_end(&mut bytes)?;

    let mime = match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    };

    let (width, height) = match ext {
        "png" => parse_png_dimensions(&bytes).unzip(),
        "gif" => parse_gif_dimensions(&bytes).unzip(),
        "jpg" | "jpeg" => parse_jpeg_dimensions(&bytes).unzip(),
        _ => (None, None),
    };

    let encoded = STANDARD.encode(&bytes);
    let data_uri = format!("data:{mime};base64,{encoded}");

    Ok(PreviewPayload::Image {
        mime: mime.to_string(),
        data_uri,
        width,
        height,
        byte_size,
    })
}

fn parse_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

fn parse_gif_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 10 || (&bytes[0..6] != b"GIF87a" && &bytes[0..6] != b"GIF89a") {
        return None;
    }
    let w = u16::from_le_bytes(bytes[6..8].try_into().ok()?) as u32;
    let h = u16::from_le_bytes(bytes[8..10].try_into().ok()?) as u32;
    Some((w, h))
}

fn parse_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        if matches!(marker, 0xC0..=0xC3) && seg_len >= 7 {
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            return Some((w, h));
        }
        i += seg_len;
    }
    None
}
