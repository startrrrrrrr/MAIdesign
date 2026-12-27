// Adapted for MAIdesign from SVoxel fafb0f5. See UPSTREAM.md.
// SPDX-License-Identifier: AGPL-3.0-or-later
use flate2::read::{GzDecoder, ZlibDecoder};
use std::fs;
use std::io::Read;
use std::path::Path;
/// Shared NBT structural limits enforced identically by `import_world::NbtCur` and `fuzz/src/lib.rs`.
pub const MAX_NBT_DEPTH: u32 = 64;
pub const MAX_NBT_LIST_LEN: usize = 512_000;
pub const MAX_NBT_COMPOUND_KEYS: usize = 131_072;
pub const MAX_NBT_ARRAY_LEN: usize = 64 * 1024 * 1024;
pub const MAX_NBT_TOTAL_NODES: usize = 4_000_000;
pub const MAX_NBT_TOTAL_ALLOC_BYTES: usize = 256 * 1024 * 1024;

/// Max decompressed NBT payload for imported schematics (`.schem` / `.litematic` / `.schematic` / `.nbt`).
pub const MAX_DECOMPRESSED_NBT_BYTES: u64 = 128 * 1024 * 1024;
/// Read a local file with BOTH pre-open metadata size check AND bounded streaming read.
pub fn read_file_bounded(path: &Path, max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| format!("{} metadata failed: {}", label, e))?;
    if meta.len() > max_bytes {
        return Err(format!(
            "{} size ({} bytes) exceeds maximum allowed size ({} MiB limit)",
            label,
            meta.len(),
            max_bytes / (1024 * 1024)
        ));
    }
    let f = fs::File::open(path).map_err(|e| format!("{} open failed: {}", label, e))?;
    read_bounded(f, max_bytes, label)
}

/// Read at most `max_bytes` from `reader`; returns `Err` immediately if the stream produces more.
pub fn read_bounded<R: Read>(reader: R, max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    let cap = max_bytes.saturating_add(1);
    let mut out = Vec::new();
    reader
        .take(cap)
        .read_to_end(&mut out)
        .map_err(|e| format!("{} read/decompress failed: {}", label, e))?;
    if (out.len() as u64) > max_bytes {
        return Err(format!(
            "{} exceeded maximum allowed size ({} MiB limit); rejected to prevent decompression bomb/OOM",
            label,
            max_bytes / (1024 * 1024)
        ));
    }
    Ok(out)
}

/// Bounded gzip decompression (protects against gzip bombs such as 1 GiB zero-byte streams).
pub fn read_gzip_bounded(raw: &[u8], max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    read_bounded(GzDecoder::new(raw), max_bytes, label)
}

/// Bounded zlib decompression.
pub fn read_zlib_bounded(raw: &[u8], max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    read_bounded(ZlibDecoder::new(raw), max_bytes, label)
}
