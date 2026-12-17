//! Length-prefixed JSON IPC protocol shared between `ServiceHost` and `ServiceClient`.

use ff_core::{FfError, FfResult};
use ff_search::{SearchOptions, SearchResponse};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ServiceRequest {
    Ping,
    Status,
    Search {
        query: String,
        opts: SearchOptions,
        generation: u64,
    },
    Shutdown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub total_entries: usize,
    pub overlay_entries: usize,
    pub tombstones: usize,
    pub delta_count: u64,
    pub memory_bytes: usize,
    pub is_mmap: bool,
    pub backend: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ServiceResponse {
    Pong,
    Status(ServiceStatus),
    Search(SearchResponse),
    Ack,
    Error(String),
}

/// Writes a `u32` little-endian length-prefixed JSON frame.
pub fn write_frame<T: Serialize, W: Write>(writer: &mut W, msg: &T) -> FfResult<()> {
    let payload =
        serde_json::to_vec(msg).map_err(|e| FfError::Platform(format!("IPC encode error: {e}")))?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(FfError::Platform("IPC payload exceeds 16 MB limit".into()));
    }
    let len_bytes = (payload.len() as u32).to_le_bytes();
    writer.write_all(&len_bytes)?;
    writer.write_all(&payload)?;
    writer.flush()?;
    Ok(())
}

/// Reads a `u32` little-endian length-prefixed JSON frame.
pub fn read_frame<T: for<'de> Deserialize<'de>, R: Read>(reader: &mut R) -> FfResult<T> {
    let mut len_bytes = [0u8; 4];
    reader.read_exact(&mut len_bytes)?;
    let len = u32::from_le_bytes(len_bytes) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(FfError::Platform(format!(
            "IPC incoming frame too large: {len} bytes"
        )));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    serde_json::from_slice(&buf).map_err(|e| FfError::Platform(format!("IPC decode error: {e}")))
}
