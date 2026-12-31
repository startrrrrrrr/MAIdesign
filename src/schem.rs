//! Lossless Sponge v3 edits in SVoxel's Y-Z-X order. Existing custom tags survive.
use crate::{
    B, P, Res,
    codecs::*,
    nbt::{NbtBuf, NbtCur, NbtVal as V, decompress_nbt_auto},
};
use flate2::{Compression, write::GzEncoder};
use std::collections::BTreeMap;
use std::io::Write;
type Map = BTreeMap<String, V>;

#[derive(Clone, Debug)]
pub struct Grid {
    pub b: B,
    pub offset: P,
    pub mask: crate::geometry::Scene,
    pub aperture_masks: BTreeMap<B, bool>,
    pub wb: Option<std::sync::Arc<crate::pair::Mask>>,
    root: Map,
    palette: Vec<String>,
    ids: Vec<u32>,
}
pub fn air(s: &str) -> bool {
    matches!(
        s,
        "minecraft:air" | "minecraft:void_air" | "minecraft:cave_air"
    )
}
pub fn solid(s: &str) -> bool {
    s != "outside"
        && !matches!(
            s.split('[').next(),
            Some("immersive_furniture:furniture_entity" | "immersive_furniture:furniture_proxy")
        )
        && !air(s)
        && ![
            "_leaves",
            "ladder",
            "_wall[",
            "_carpet",
            "grass_block",
            "fern",
            "azalea",
            "sugar_cane",
            "vine",
            "lily_pad",
            "_flower",
            "_sapling",
            "_rail",
            "grass[",
            "glass_pane",
            "_door",
            "_trapdoor",
            "carpet",
            "lantern[",
            ":light[",
            ":water",
            ":lava",
            "torch",
            "chain",
            "_fence",
            "_stairs",
        ]
        .iter()
        .any(|key| s.contains(key))
}
fn inner_mut<'a>(map: &'a mut Map, key: &str) -> Res<&'a mut Map> {
    match map.get_mut(key) {
        Some(V::Compound(m)) => Ok(m),
        _ => Err(format!("missing NBT compound {key}")),
    }
}
impl Grid {
    pub fn empty(b: B) -> Self {
        let [x, y, z, a, h, c] = b;
        let blocks = V::Compound(Map::from([("BlockEntities".into(), V::List(10, vec![]))]));
        let body = Map::from([
            ("Width".into(), V::Short((a - x + 1) as i16)),
            ("Height".into(), V::Short((h - y + 1) as i16)),
            ("Length".into(), V::Short((c - z + 1) as i16)),
            ("Version".into(), V::Int(3)),
            ("DataVersion".into(), V::Int(3955)),
            ("Offset".into(), V::IntArray(vec![x, y, z])),
            ("Blocks".into(), blocks),
            ("Entities".into(), V::List(10, vec![])),
        ]);
        Self {
            b,
            mask: Default::default(),
            aperture_masks: Default::default(),
            wb: None,
            offset: [x, y, z],
            root: Map::from([("Schematic".into(), V::Compound(body))]),
            palette: vec!["minecraft:air".into()],
            ids: vec![0; ((a - x + 1) * (h - y + 1) * (c - z + 1)) as usize],
        }
    }
    pub fn load(raw: &[u8]) -> Res<Self> {
        Self::decode(raw, false)
    }
    pub fn wireframe(raw: &[u8]) -> Res<Self> {
        Self::decode(raw, true)
    }
    fn decode(raw: &[u8], wire: bool) -> Res<Self> {
        let buf = decompress_nbt_auto(raw)?;
        let mut root = NbtCur::new(&buf).parse_root()?;
        // Curve exporters may name the NBT root itself instead of nesting it.
        if wire && !root.contains_key("Schematic") && buf.starts_with(b"\x0a\x00\x09Schematic") {
            root = Map::from([("Schematic".into(), V::Compound(root))]);
        }
        let body = root
            .get("Schematic")
            .and_then(V::as_compound)
            .ok_or("expected SVoxel Sponge v3 root")?;
        let int = |k: &str| {
            body.get(k)
                .and_then(V::as_i32)
                .ok_or_else(|| format!("bad {k}"))
        };
        if int("Version")? != 3 {
            return Err("expected Sponge v3".into());
        }
        if wire && int("DataVersion")? != 3955 {
            return Err("expected SVoxel 1.0.0 wireframe DataVersion 3955".into());
        }
        let (w, h, d) = (int("Width")?, int("Height")?, int("Length")?);
        if [w, h, d].iter().any(|&v| !(1..=32767).contains(&v)) {
            return Err("invalid grid dimensions".into());
        }
        if i64::from(w) * i64::from(h) * i64::from(d) > 16_000_000 {
            if wire {
                return Err("wireframe exceeds the 16,000,000-cell solid assembly limit".into());
            }
            return Err("invalid or oversized volume".into());
        }
        let vol = (w * h * d) as usize;
        let o = body
            .get("Offset")
            .and_then(V::as_int_array)
            .ok_or("missing Offset")?;
        if o.len() != 3 || o.iter().any(|x| x.unsigned_abs() > 30_000_000) {
            return Err("invalid Offset".into());
        }
        let [x, y, z] = [o[0], o[1], o[2]];
        let b = [x, y, z, x + w - 1, y + h - 1, z + d - 1];
        let blocks = body
            .get("Blocks")
            .and_then(V::as_compound)
            .ok_or("missing Blocks")?;
        if wire {
            for (node, key) in [(blocks, "BlockEntities"), (body, "Entities")] {
                if let Some(v) = node.get(key)
                    && v.as_list().is_none_or(|list| !list.is_empty())
                {
                    return Err("wireframe must not contain entities".into());
                }
            }
        }
        let pal = blocks
            .get("Palette")
            .and_then(V::as_compound)
            .ok_or("missing Palette")?;
        let mut palette = vec![String::new(); pal.len()];
        for (spec, n) in pal {
            let id = n.as_i32().ok_or("bad palette index")? as usize;
            if id >= pal.len() || spec.is_empty() || !palette[id].is_empty() {
                return Err("duplicate or invalid palette".into());
            }
            palette[id] = spec.clone();
        }
        let bytes = blocks
            .get("Data")
            .and_then(V::as_byte_array)
            .ok_or("missing Data")?;
        let ids = decode_varints(bytes, vol);
        if ids.len() != vol
            || ids.iter().any(|&i| i as usize >= palette.len())
            || encode_varints(&ids) != bytes
        {
            return Err("palette / varint error".into());
        }
        Ok(Self {
            b,
            mask: Default::default(),
            aperture_masks: Default::default(),
            wb: None,
            offset: [x, y, z],
            root,
            palette,
            ids,
        })
    }
    // SVoxel imports schematics at (0,0,0). The NBT Offset remains in the output.
    pub fn align(&mut self, expected: B) -> Res<()> {
        if self.b != expected {
            let [x, y, z, a, h, c] = self.b;
            if [0, 0, 0, a - x, h - y, c - z] != expected {
                return Err("unsupported frame or dimensions".into());
            }
            self.b = expected;
        }
        if self.occupied() != expected {
            return Err("occupied bounds mismatch".into());
        }
        Ok(())
    }
    /// The finished schematic is decoded afresh, independent of the patch metadata.
    pub fn furniture_entities(&self) -> Res<BTreeMap<P, &Map>> {
        let Some(list) = self
            .root
            .get("Schematic")
            .and_then(V::as_compound)
            .and_then(|v| v.get("Blocks"))
            .and_then(V::as_compound)
            .and_then(|v| v.get("BlockEntities"))
        else {
            return Ok(BTreeMap::new());
        };
        let list = list.as_list().ok_or("invalid block entities")?;
        let mut found = BTreeMap::new();
        for row in list {
            let item = row.as_compound().ok_or("malformed block entity")?;
            if item.get("Id").and_then(V::as_str) != Some("immersive_furniture:furniture") {
                continue;
            }
            let [x, y, z] = item
                .get("Pos")
                .and_then(V::as_int_array)
                .ok_or("missing furniture position")?
            else {
                return Err("invalid furniture position".into());
            };
            if [*x, *y, *z]
                .iter()
                .enumerate()
                .any(|(i, &a)| a < 0 || a > self.b[i + 3] - self.b[i])
            {
                return Err("block entity outside schematic".into());
            }
            let p = [x + self.b[0], y + self.b[1], z + self.b[2]];
            let data = item
                .get("Data")
                .and_then(V::as_compound)
                .ok_or("missing Furniture data")?;
            if found.insert(p, data).is_some() {
                return Err(format!("duplicate furniture entity {p:?}"));
            }
        }
        Ok(found)
    }
    pub fn entity(&mut self, p: P, id: &str, data: Map) -> Res<()> {
        let at = (0..3).map(|i| p[i] - self.b[i]).collect::<Vec<_>>();
        let blocks = inner_mut(inner_mut(&mut self.root, "Schematic")?, "Blocks")?;
        let entities = blocks
            .entry("BlockEntities".into())
            .or_insert_with(|| V::List(10, vec![]));
        let V::List(tag, entries) = entities else {
            return Err("invalid BlockEntities".into());
        };
        if entries.is_empty() {
            *tag = 10
        }
        if *tag != 10
            || entries.iter().any(|e| {
                e.as_compound()
                    .and_then(|o| o.get("Pos"))
                    .and_then(V::as_int_array)
                    == Some(at.as_slice())
            })
        {
            return Err(format!("invalid or occupied block entity at {p:?}"));
        }
        entries.push(V::Compound(Map::from([
            ("Id".into(), V::String(id.into())),
            ("Pos".into(), V::IntArray(at)),
            ("Data".into(), V::Compound(data)),
        ])));
        Ok(())
    }
    pub fn binding(&self) -> Res<(&str, Option<&str>, i32)> {
        let body = self.root["Schematic"].as_compound().ok_or("Schematic")?;
        let meta = body
            .get("Metadata")
            .and_then(V::as_compound)
            .ok_or("missing Schematic.Metadata")?;
        let id = meta
            .get("svoxel:pair_id")
            .and_then(V::as_str)
            .ok_or("missing svoxel:pair_id")?;
        let binding = meta
            .get("svoxel:regions_sha256")
            .map(|t| t.as_str().ok_or("invalid svoxel:regions_sha256"))
            .transpose()?;
        if self.palette.first().map(String::as_str) != Some("minecraft:air")
            || self.ids.iter().all(|&i| i == 0)
            || self
                .palette
                .iter()
                .any(|s| !s.contains(':') || s.chars().any(char::is_whitespace))
        {
            return Err("WB empty model or invalid block palette".into());
        }
        for (node, k) in [
            (body, "Entities"),
            (
                body["Blocks"].as_compound().ok_or("Blocks")?,
                "BlockEntities",
            ),
        ] {
            if node
                .get(k)
                .is_some_and(|v| v.as_list().is_none_or(|l| !l.is_empty()))
            {
                return Err(format!("unexpected WB {k}"));
            }
        }
        Ok((
            id,
            binding,
            body.get("DataVersion")
                .and_then(V::as_i32)
                .ok_or("DataVersion")?,
        ))
    }
    pub fn encode(&self) -> Res<Vec<u8>> {
        let mut doc = self.root.clone();
        if self.wb.is_some() {
            let body = inner_mut(&mut doc, "Schematic")?;
            if let Some(V::Compound(meta)) = body.get_mut("Metadata") {
                meta.remove("svoxel:pair_id");
                meta.remove("svoxel:regions_sha256");
            }
        }
        let data = inner_mut(inner_mut(&mut doc, "Schematic")?, "Blocks")?;
        data.insert(
            "Palette".into(),
            V::Compound(
                self.palette
                    .iter()
                    .enumerate()
                    .map(|(i, k)| (k.clone(), V::Int(i as i32)))
                    .collect(),
            ),
        );
        data.insert("Data".into(), V::ByteArray(encode_varints(&self.ids)));
        let mut out = NbtBuf::new();
        out.write_raw_nbt_entry("", &V::Compound(doc));
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(out.bytes()?).map_err(|e| e.to_string())?;
        gz.finish().map_err(|e| e.to_string())
    }
    fn idx(&self, [x, y, z]: P) -> Option<usize> {
        let [a, b, c, u, _, w] = self.b;
        crate::inside(self.b, [x, y, z])
            .then(|| (((y - b) * (w - c + 1) + (z - c)) * (u - a + 1) + x - a) as usize)
    }
    pub fn get(&self, p: P) -> &str {
        self.idx(p)
            .map_or("outside", |i| self.palette[self.ids[i] as usize].as_str())
    }
    pub fn put(&mut self, p: P, s: &str) -> Res<()> {
        let i = self.idx(p).ok_or_else(|| format!("out of bounds {p:?}"))?;
        if !self.aperture_masks.is_empty() && self.get(p).contains("glass") != s.contains("glass") {
            self.aperture_masks.clear();
        }
        let id = self.palette.iter().position(|k| k == s).unwrap_or_else(|| {
            self.palette.push(s.to_string());
            self.palette.len() - 1
        });
        self.ids[i] = id as u32;
        Ok(())
    }
    pub fn coords(&self) -> impl Iterator<Item = P> + use<> {
        let [x, y, z, a, b, c] = self.b;
        (y..=b).flat_map(move |j| (z..=c).flat_map(move |k| (x..=a).map(move |i| [i, j, k])))
    }
    pub fn occupied(&self) -> B {
        let mut b = [i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN];
        for p in self.coords().filter(|&p| !air(self.get(p))) {
            for i in 0..3 {
                b[i] = b[i].min(p[i]);
                b[i + 3] = b[i + 3].max(p[i]);
            }
        }
        b
    }
}
