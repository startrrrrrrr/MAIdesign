// Adapted for MAIdesign from SVoxel fafb0f5. See UPSTREAM.md.
// SPDX-License-Identifier: AGPL-3.0-or-later
/// Encode a slice of unsigned 32-bit palette indices as Minecraft Sponge `.schem` VarInt bytes.
pub fn encode_varints(values: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len());
    for &raw_v in values {
        let mut v = raw_v;
        while (v & !0x7F) != 0 {
            out.push(((v & 0x7F) | 0x80) as u8);
            v >>= 7;
        }
        out.push(v as u8);
    }
    out
}

pub fn decode_varints(data: &[u8], expected: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(expected.min(data.len()).min(4_000_000));
    let mut i = 0usize;
    while i < data.len() && out.len() < expected {
        let mut val: u32 = 0;
        let mut shift = 0u32;
        loop {
            if i >= data.len() {
                break;
            }
            let b = data[i];
            i += 1;
            val |= ((b & 0x7F) as u32) << shift;
            if (b & 0x80) == 0 {
                break;
            }
            shift += 7;
            if shift >= 32 {
                break;
            }
        }
        out.push(val);
    }
    out
}
