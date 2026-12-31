// Adapted for MAIdesign from SVoxel fafb0f5. See UPSTREAM.md.
// SPDX-License-Identifier: AGPL-3.0-or-later
#![allow(dead_code)]
use std::collections::BTreeMap as HashMap;

// ============================================================================
// Pure-Rust Lightweight Big-Endian NBT Reader
// (Supports Anvil .mca, Litematica .litematic, Sponge .schem v2/v3,
//  Legacy MCEdit .schematic, and Vanilla Structure .nbt)
// ============================================================================
#[derive(Debug, Clone, PartialEq)]
pub(super) enum NbtVal {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    List(u8, Vec<NbtVal>),
    Compound(HashMap<String, NbtVal>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl NbtVal {
    pub(super) fn as_compound(&self) -> Option<&HashMap<String, NbtVal>> {
        match self {
            NbtVal::Compound(m) => Some(m),
            _ => None,
        }
    }
    pub(super) fn as_list(&self) -> Option<&Vec<NbtVal>> {
        match self {
            NbtVal::List(_, v) => Some(v),
            _ => None,
        }
    }
    pub(super) fn as_str(&self) -> Option<&str> {
        match self {
            NbtVal::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
    pub(super) fn as_i32(&self) -> Option<i32> {
        match self {
            NbtVal::Byte(v) => Some(*v as i32),
            NbtVal::Short(v) => Some(*v as i32),
            NbtVal::Int(v) => Some(*v),
            NbtVal::Long(v) => Some(*v as i32),
            _ => None,
        }
    }
    pub(super) fn as_f32(&self) -> Option<f32> {
        match self {
            NbtVal::Float(v) => Some(*v),
            NbtVal::Double(v) => Some(*v as f32),
            NbtVal::Int(v) => Some(*v as f32),
            NbtVal::Short(v) => Some(*v as f32),
            NbtVal::Byte(v) => Some(*v as f32),
            _ => None,
        }
    }
    pub(super) fn as_f64(&self) -> Option<f64> {
        match self {
            NbtVal::Double(v) => Some(*v),
            NbtVal::Float(v) => Some(*v as f64),
            NbtVal::Int(v) => Some(*v as f64),
            NbtVal::Long(v) => Some(*v as f64),
            _ => None,
        }
    }
    pub(super) fn as_byte_array(&self) -> Option<&[u8]> {
        match self {
            NbtVal::ByteArray(b) => Some(b.as_slice()),
            _ => None,
        }
    }
    pub(super) fn as_int_array(&self) -> Option<&[i32]> {
        match self {
            NbtVal::IntArray(v) => Some(v.as_slice()),
            _ => None,
        }
    }
    pub(super) fn as_long_array(&self) -> Option<&[i64]> {
        match self {
            NbtVal::LongArray(v) => Some(v.as_slice()),
            _ => None,
        }
    }
}

use crate::io_guard::{
    MAX_NBT_ARRAY_LEN, MAX_NBT_COMPOUND_KEYS, MAX_NBT_DEPTH, MAX_NBT_LIST_LEN,
    MAX_NBT_TOTAL_ALLOC_BYTES, MAX_NBT_TOTAL_NODES,
};

// Java Edition NBT uses DataInput.readUTF. Retain compatibility with tools
// writing ordinary UTF-8, but never replace a malformed sequence with U+FFFD.
fn decode_nbt_string(mut bytes: &[u8]) -> Result<String, String> {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Ok(s.to_owned());
    }
    let mut out = String::with_capacity(bytes.len());
    while !bytes.is_empty() {
        match std::str::from_utf8(bytes) {
            Ok(s) => {
                out.push_str(s);
                break;
            }
            Err(e) => {
                let (valid, tail) = bytes.split_at(e.valid_up_to());
                out.push_str(std::str::from_utf8(valid).map_err(|_| "invalid NBT prefix")?);
                match tail {
                    [0xc0, 0x80, rest @ ..] => {
                        out.push('\0');
                        bytes = rest;
                    }
                    [
                        0xed,
                        a @ 0xa0..=0xaf,
                        b @ 0x80..=0xbf,
                        0xed,
                        c @ 0xb0..=0xbf,
                        d @ 0x80..=0xbf,
                        rest @ ..,
                    ] => {
                        let hi = (u32::from(*a & 15) << 6) | u32::from(*b & 63);
                        let lo = (u32::from(*c & 15) << 6) | u32::from(*d & 63);
                        out.push(
                            char::from_u32(0x10000 + (hi << 10) + lo)
                                .ok_or("invalid NBT surrogate pair")?,
                        );
                        bytes = rest;
                    }
                    _ => return Err("Unsupported string encoding, refusing lossy roundtrip".into()),
                }
            }
        }
    }
    Ok(out)
}

pub(super) struct NbtCur<'a> {
    data: &'a [u8],
    pos: usize,
    nodes: usize,
    alloc_bytes: usize,
}

impl<'a> NbtCur<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            nodes: 0,
            alloc_bytes: 0,
        }
    }
    pub(super) fn charge(&mut self, nodes: usize, bytes: usize) -> Result<(), String> {
        self.nodes = self
            .nodes
            .checked_add(nodes)
            .ok_or_else(|| "NBT node count overflow".to_string())?;
        if self.nodes > MAX_NBT_TOTAL_NODES {
            return Err(format!(
                "NBT exceeded maximum total node budget ({})",
                MAX_NBT_TOTAL_NODES
            ));
        }
        self.alloc_bytes = self
            .alloc_bytes
            .checked_add(bytes)
            .ok_or_else(|| "NBT allocation budget overflow".to_string())?;
        if self.alloc_bytes > MAX_NBT_TOTAL_ALLOC_BYTES {
            return Err(format!(
                "NBT exceeded maximum memory allocation budget ({} MiB)",
                MAX_NBT_TOTAL_ALLOC_BYTES / (1024 * 1024)
            ));
        }
        Ok(())
    }
    pub(super) fn non_neg_len(&mut self, max_len: usize, kind: &str) -> Result<usize, String> {
        let raw = self.i32()?;
        if raw < 0 {
            return Err(format!("Negative NBT {} length: {}", kind, raw));
        }
        let n = raw as usize;
        if n > max_len {
            return Err(format!(
                "NBT {} length {} exceeds limit ({})",
                kind, n, max_len
            ));
        }
        Ok(n)
    }
    pub(super) fn advance(&mut self, n: usize) -> Result<(), String> {
        let next = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "NBT offset overflow".to_string())?;
        if next > self.data.len() {
            return Err("NBT EOF".to_string());
        }
        self.pos = next;
        Ok(())
    }
    pub(super) fn u8(&mut self) -> Result<u8, String> {
        if self.pos >= self.data.len() {
            return Err("NBT EOF".to_string());
        }
        let v = self.data[self.pos];
        self.pos += 1;
        Ok(v)
    }
    pub(super) fn i16(&mut self) -> Result<i16, String> {
        if self.pos + 2 > self.data.len() {
            return Err("NBT EOF i16".to_string());
        }
        let v = i16::from_be_bytes([self.data[self.pos], self.data[self.pos + 1]]);
        self.pos += 2;
        Ok(v)
    }
    pub(super) fn u16(&mut self) -> Result<u16, String> {
        Ok(self.i16()? as u16)
    }
    pub(super) fn i32(&mut self) -> Result<i32, String> {
        if self.pos + 4 > self.data.len() {
            return Err("NBT EOF i32".to_string());
        }
        let v = i32::from_be_bytes([
            self.data[self.pos],
            self.data[self.pos + 1],
            self.data[self.pos + 2],
            self.data[self.pos + 3],
        ]);
        self.pos += 4;
        Ok(v)
    }
    pub(super) fn i64(&mut self) -> Result<i64, String> {
        if self.pos + 8 > self.data.len() {
            return Err("NBT EOF i64".to_string());
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.data[self.pos..self.pos + 8]);
        self.pos += 8;
        Ok(i64::from_be_bytes(b))
    }
    pub(super) fn str_raw(&mut self) -> Result<String, String> {
        let len = self.u16()? as usize;
        if self
            .pos
            .checked_add(len)
            .is_none_or(|end| end > self.data.len())
        {
            return Err("NBT EOF string".to_string());
        }
        self.charge(1, len.saturating_add(24))?;
        let s = decode_nbt_string(&self.data[self.pos..self.pos + len])?;
        self.pos += len;
        Ok(s)
    }
    pub(super) fn read_payload(&mut self, tag: u8, depth: u32) -> Result<NbtVal, String> {
        if depth > MAX_NBT_DEPTH {
            return Err("NBT nesting depth exceeded".to_string());
        }
        self.charge(1, std::mem::size_of::<NbtVal>())?;
        match tag {
            1 => Ok(NbtVal::Byte(self.u8()? as i8)),
            2 => Ok(NbtVal::Short(self.i16()?)),
            3 => Ok(NbtVal::Int(self.i32()?)),
            4 => Ok(NbtVal::Long(self.i64()?)),
            5 => Ok(NbtVal::Float(f32::from_bits(self.i32()? as u32))),
            6 => Ok(NbtVal::Double(f64::from_bits(self.i64()? as u64))),
            7 => {
                let n = self.non_neg_len(MAX_NBT_ARRAY_LEN, "ByteArray")?;
                if self
                    .pos
                    .checked_add(n)
                    .is_none_or(|end| end > self.data.len())
                {
                    return Err("NBT EOF bytearray".to_string());
                }
                self.charge(0, n)?;
                let v = self.data[self.pos..self.pos + n].to_vec();
                self.pos += n;
                Ok(NbtVal::ByteArray(v))
            }
            8 => Ok(NbtVal::String(self.str_raw()?)),
            9 => {
                let et = self.u8()?;
                let n = self.non_neg_len(MAX_NBT_LIST_LEN, "List")?;
                if et == 0 && n > 0 {
                    return Err("Invalid NBT TAG_End list with non-zero length".to_string());
                }
                let mut out = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    out.push(self.read_payload(et, depth + 1)?);
                }
                Ok(NbtVal::List(et, out))
            }
            10 => {
                let mut map = HashMap::new();
                loop {
                    let ct = self.u8()?;
                    if ct == 0 {
                        break;
                    }
                    if map.len() >= MAX_NBT_COMPOUND_KEYS {
                        return Err(format!(
                            "NBT Compound exceeded key limit ({})",
                            MAX_NBT_COMPOUND_KEYS
                        ));
                    }
                    let name = self.str_raw()?;
                    let val = self.read_payload(ct, depth + 1)?;
                    if map.insert(name, val).is_some() {
                        return Err("Duplicate NBT key".into());
                    }
                }
                Ok(NbtVal::Compound(map))
            }
            11 => {
                let n = self.non_neg_len(MAX_NBT_ARRAY_LEN / 4, "IntArray")?;
                let bytes = n
                    .checked_mul(4)
                    .ok_or_else(|| "NBT IntArray overflow".to_string())?;
                if self
                    .pos
                    .checked_add(bytes)
                    .is_none_or(|end| end > self.data.len())
                {
                    return Err("NBT EOF IntArray".to_string());
                }
                self.charge(0, bytes)?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.i32()?);
                }
                Ok(NbtVal::IntArray(v))
            }
            12 => {
                let n = self.non_neg_len(MAX_NBT_ARRAY_LEN / 8, "LongArray")?;
                let bytes = n
                    .checked_mul(8)
                    .ok_or_else(|| "NBT LongArray overflow".to_string())?;
                if self
                    .pos
                    .checked_add(bytes)
                    .is_none_or(|end| end > self.data.len())
                {
                    return Err("NBT EOF LongArray".to_string());
                }
                self.charge(0, bytes)?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.i64()?);
                }
                Ok(NbtVal::LongArray(v))
            }
            _ => Err(format!("Unknown NBT tag {}", tag)),
        }
    }
    pub(super) fn parse_root(&mut self) -> Result<HashMap<String, NbtVal>, String> {
        let root_tag = self.u8()?;
        if root_tag != 10 {
            return Err(format!("Expected root NBT compound (10), got {}", root_tag));
        }
        let _root_name = self.str_raw()?;
        match self.read_payload(10, 0)? {
            NbtVal::Compound(m) if self.pos == self.data.len() => Ok(m),
            _ => Err("Root is not compound".to_string()),
        }
    }
}

pub(super) fn decompress_nbt_auto(raw: &[u8]) -> Result<Vec<u8>, String> {
    if raw.len() >= 2 && raw[0] == 0x1F && raw[1] == 0x8B {
        crate::io_guard::read_gzip_bounded(
            raw,
            crate::io_guard::MAX_DECOMPRESSED_NBT_BYTES,
            "NBT gzip stream",
        )
    } else if raw.len() >= 2 && raw[0] == 0x78 && matches!(raw[1], 0x01 | 0x5E | 0x9C | 0xDA) {
        crate::io_guard::read_zlib_bounded(
            raw,
            crate::io_guard::MAX_DECOMPRESSED_NBT_BYTES,
            "NBT zlib stream",
        )
    } else if (raw.len() as u64) > crate::io_guard::MAX_DECOMPRESSED_NBT_BYTES {
        Err(format!(
            "Uncompressed NBT payload exceeded maximum allowed size ({} MiB limit)",
            crate::io_guard::MAX_DECOMPRESSED_NBT_BYTES / (1024 * 1024)
        ))
    } else {
        Ok(raw.to_vec())
    }
}

pub(super) struct NbtBuf(Vec<u8>, bool);

impl NbtBuf {
    pub(super) fn new() -> Self {
        Self(Vec::with_capacity(4096), false)
    }
    pub(super) fn bytes(&self) -> Result<&[u8], String> {
        if self.1 {
            Err("NBT string exceeds 65535 encoded bytes".into())
        } else {
            Ok(&self.0)
        }
    }
    pub(super) fn write_str_raw(&mut self, s: &str) {
        let start = self.0.len();
        self.0.extend_from_slice(&[0, 0]);
        if s.as_bytes().iter().all(|&v| v != 0 && v < 0xf0) {
            self.0.extend_from_slice(s.as_bytes());
        } else {
            for u in s.encode_utf16() {
                match u {
                    1..=0x7f => self.0.push(u as u8),
                    0..=0x7ff => self
                        .0
                        .extend_from_slice(&[0xc0 | (u >> 6) as u8, 0x80 | (u & 63) as u8]),
                    _ => self.0.extend_from_slice(&[
                        0xe0 | (u >> 12) as u8,
                        0x80 | ((u >> 6) & 63) as u8,
                        0x80 | (u & 63) as u8,
                    ]),
                }
            }
        }
        if let Ok(n) = u16::try_from(self.0.len() - start - 2) {
            self.0[start..start + 2].copy_from_slice(&n.to_be_bytes());
        } else {
            self.1 = true;
        }
    }
    pub(super) fn tag_hdr(&mut self, tag: u8, name: &str) {
        self.0.push(tag);
        self.write_str_raw(name);
    }
    pub(super) fn byte(&mut self, name: &str, v: i8) {
        self.tag_hdr(1, name);
        self.0.push(v as u8);
    }
    pub(super) fn short(&mut self, name: &str, v: i16) {
        self.tag_hdr(2, name);
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    pub(super) fn int(&mut self, name: &str, v: i32) {
        self.tag_hdr(3, name);
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    pub(super) fn long(&mut self, name: &str, v: i64) {
        self.tag_hdr(4, name);
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    pub(super) fn float(&mut self, name: &str, v: f32) {
        self.tag_hdr(5, name);
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    pub(super) fn double(&mut self, name: &str, v: f64) {
        self.tag_hdr(6, name);
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    pub(super) fn write_raw_nbt_payload(&mut self, v: &NbtVal) {
        match v {
            NbtVal::Byte(x) => self.0.push(*x as u8),
            NbtVal::Short(x) => self.0.extend_from_slice(&x.to_be_bytes()),
            NbtVal::Int(x) => self.0.extend_from_slice(&x.to_be_bytes()),
            NbtVal::Long(x) => self.0.extend_from_slice(&x.to_be_bytes()),
            NbtVal::Float(x) => self.0.extend_from_slice(&x.to_be_bytes()),
            NbtVal::Double(x) => self.0.extend_from_slice(&x.to_be_bytes()),
            NbtVal::ByteArray(vals) => {
                self.0.extend_from_slice(&(vals.len() as i32).to_be_bytes());
                self.0.extend_from_slice(vals);
            }
            NbtVal::String(s) => self.write_str_raw(s),
            NbtVal::List(elem_tag, items) => {
                let eff_tag = if items.is_empty() {
                    *elem_tag
                } else {
                    raw_nbt_tag_id(&items[0])
                };
                self.0.push(eff_tag);
                self.0
                    .extend_from_slice(&(items.len() as i32).to_be_bytes());
                for it in items {
                    self.write_raw_nbt_payload(it);
                }
            }
            NbtVal::Compound(map) => {
                for (k, val) in map {
                    self.write_raw_nbt_entry(k, val);
                }
                self.end_compound();
            }
            NbtVal::IntArray(vals) => {
                self.0.extend_from_slice(&(vals.len() as i32).to_be_bytes());
                for &x in vals {
                    self.0.extend_from_slice(&x.to_be_bytes());
                }
            }
            NbtVal::LongArray(vals) => {
                self.0.extend_from_slice(&(vals.len() as i32).to_be_bytes());
                for &x in vals {
                    self.0.extend_from_slice(&x.to_be_bytes());
                }
            }
        }
    }
    pub(super) fn write_raw_nbt_entry(&mut self, name: &str, v: &NbtVal) {
        match v {
            NbtVal::Byte(x) => self.byte(name, *x),
            NbtVal::Short(x) => self.short(name, *x),
            NbtVal::Int(x) => self.int(name, *x),
            NbtVal::Long(x) => self.long(name, *x),
            NbtVal::Float(x) => self.float(name, *x),
            NbtVal::Double(x) => self.double(name, *x),
            NbtVal::ByteArray(vals) => self.byte_array(name, vals),
            NbtVal::String(s) => self.string(name, s),
            NbtVal::List(elem_tag, items) => {
                let eff_tag = if items.is_empty() {
                    *elem_tag
                } else {
                    raw_nbt_tag_id(&items[0])
                };
                self.start_list(name, eff_tag, items.len() as i32);
                for it in items {
                    self.write_raw_nbt_payload(it);
                }
            }
            NbtVal::Compound(map) => {
                self.start_compound(name);
                for (k, val) in map {
                    self.write_raw_nbt_entry(k, val);
                }
                self.end_compound();
            }
            NbtVal::IntArray(vals) => self.int_array(name, vals),
            NbtVal::LongArray(vals) => self.long_array(name, vals),
        }
    }
    pub(super) fn write_f32_raw(&mut self, v: f32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    pub(super) fn write_f64_raw(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    pub(super) fn byte_array(&mut self, name: &str, vals: &[u8]) {
        self.tag_hdr(7, name);
        self.0.extend_from_slice(&(vals.len() as i32).to_be_bytes());
        self.0.extend_from_slice(vals);
    }
    pub(super) fn string(&mut self, name: &str, v: &str) {
        self.tag_hdr(8, name);
        self.write_str_raw(v);
    }
    pub(super) fn int_array(&mut self, name: &str, vals: &[i32]) {
        self.tag_hdr(11, name);
        self.0.extend_from_slice(&(vals.len() as i32).to_be_bytes());
        for &v in vals {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
    }
    pub(super) fn long_array(&mut self, name: &str, vals: &[i64]) {
        self.tag_hdr(12, name);
        self.0.extend_from_slice(&(vals.len() as i32).to_be_bytes());
        for &v in vals {
            self.0.extend_from_slice(&v.to_be_bytes());
        }
    }
    pub(super) fn start_compound(&mut self, name: &str) {
        self.tag_hdr(10, name);
    }
    pub(super) fn end_compound(&mut self) {
        self.0.push(0);
    }
    pub(super) fn start_list(&mut self, name: &str, elem_tag: u8, len: i32) {
        self.tag_hdr(9, name);
        self.0.push(elem_tag);
        self.0.extend_from_slice(&len.to_be_bytes());
    }
}

pub(super) fn raw_nbt_tag_id(v: &NbtVal) -> u8 {
    match v {
        NbtVal::Byte(_) => 1,
        NbtVal::Short(_) => 2,
        NbtVal::Int(_) => 3,
        NbtVal::Long(_) => 4,
        NbtVal::Float(_) => 5,
        NbtVal::Double(_) => 6,
        NbtVal::ByteArray(_) => 7,
        NbtVal::String(_) => 8,
        NbtVal::List(_, _) => 9,
        NbtVal::Compound(_) => 10,
        NbtVal::IntArray(_) => 11,
        NbtVal::LongArray(_) => 12,
    }
}

#[cfg(test)]
mod modified_utf_tests {
    use super::*;
    #[test]
    fn java_emoji_and_nul_are_lossless() {
        let bytes = [0, 8, 0xed, 0xa0, 0xbc, 0xed, 0xbd, 0x97, 0xc0, 0x80];
        let title = "🍗\0";
        assert_eq!(NbtCur::new(&bytes).str_raw().unwrap(), title);
        assert_eq!(decode_nbt_string(title.as_bytes()).unwrap(), title);
        let mut out = NbtBuf::new();
        out.write_str_raw(title);
        assert_eq!(out.bytes().unwrap(), bytes);
        let mut out = NbtBuf::new();
        out.write_str_raw("台灯 🍗🎻");
        assert_eq!(
            NbtCur::new(out.bytes().unwrap()).str_raw().unwrap(),
            "台灯 🍗🎻"
        );
    }
    #[test]
    fn reject_malformed_surrogates_and_length_overflow() {
        for b in [
            &[0xed, 0xa0, 0x80][..],
            &[0xed, 0xb0, 0x80],
            &[0xc0, 0x81],
            &[0xed, 0xa0, 0x80, 0xed, 0xa0, 0x80],
        ] {
            assert!(decode_nbt_string(b).is_err());
        }
        let mut out = NbtBuf::new();
        out.write_str_raw(&"🍗".repeat(10923));
        assert!(out.bytes().is_err());
    }
}
