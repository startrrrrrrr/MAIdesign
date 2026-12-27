// Adapted for MAIdesign from SVoxel fafb0f5. See UPSTREAM.md.
// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::digest::sha256_bytes_hex;
use serde_json::Value;
pub const STRUCTURE_SCHEMA: &str = "svoxel.structure_manifest.v1";

fn canonical_without_hash(manifest: &Value) -> Vec<u8> {
    let mut copy = manifest.clone();
    copy["base_hash"] = Value::String(format!("sha256:{}", "0".repeat(64)));
    serde_json::to_vec(&copy).unwrap_or_default()
}

pub fn calculate_base_hash(schem_bytes: &[u8], manifest_without_hash: &Value) -> String {
    let mut input = Vec::with_capacity(schem_bytes.len() + 1 + 4096);
    input.extend_from_slice(schem_bytes);
    input.push(b'\n');
    input.extend_from_slice(&canonical_without_hash(manifest_without_hash));
    format!("sha256:{}", sha256_bytes_hex(&input))
}
