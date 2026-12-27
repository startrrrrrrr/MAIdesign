//! Only pinned Immersive Furniture models can be instantiated. Proxy cells, visual
//! overhang and soft floor coverings have separate semantics.
use crate::{
    B, P, Res, Shell,
    digest::sha256_bytes_hex,
    inside,
    io_guard::read_file_bounded,
    layout::{Cells, turn},
    nbt::{NbtCur, NbtVal as V, decompress_nbt_auto},
    schem::{Grid, air},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::LazyLock};

pub const DIR: [&str; 4] = ["north", "east", "south", "west"];
pub const MAIN: &str = "immersive_furniture:furniture_entity[";
pub const PROXY: &str = "immersive_furniture:furniture_proxy[";
#[derive(Deserialize)]
pub struct Asset {
    pub name: String,
    pub content: i32,
    pub size: P,
    pub bounds: B,
    pub light: i32,
    pub key: String,
    pub sha256: String,
    pub layer: String,
    pub lift: i32,
    pub origin: String,
}
static CATALOG: LazyLock<BTreeMap<String, Asset>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("collection.json")).expect("bundled model index")
});

pub fn get(key: &str) -> Res<&'static Asset> {
    CATALOG
        .get(key)
        .ok_or_else(|| format!("unknown Immersive Furniture model {key}"))
}
pub fn catalog() -> Value {
    json!(CATALOG.iter().map(|(key,a)|json!({"key":key,"name":a.name,"size":a.size,"bounds":a.bounds,"layer":a.layer,"origin":a.origin})).collect::<Vec<_>>())
}
pub fn preflight() -> Res<()> {
    for a in CATALOG.values() {
        a.fields()?;
    }
    Ok(())
}
pub fn rot([x, y, z]: P, dir: usize) -> P {
    let (u, v) = turn(x, z, dir);
    [u, y, v]
}
pub fn plus(p: P, d: P) -> P {
    [p[0] + d[0], p[1] + d[1], p[2] + d[2]]
}

impl Asset {
    pub fn fields(&self) -> Res<BTreeMap<String, V>> {
        let dir = std::env::var_os("MAIDESIGN_FURNITURE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("immersive_furniture/cache"));
        let path = dir.join(format!("{}.nbt", self.key));
        let data = read_file_bounded(
            &path,
            2 << 20,
            &format!("{} at {}", self.name, path.display()),
        )?;
        if sha256_bytes_hex(&data) != self.sha256 {
            return Err(format!("changed furniture model {}", self.name));
        }
        let raw = decompress_nbt_auto(&data)?;
        let f = NbtCur::new(&raw).parse_root()?;
        if f.get("Name").and_then(V::as_str) != Some(self.name.as_str())
            || f.get("ContentID").and_then(V::as_i32) != Some(self.content)
            || f.get("LightLevel").and_then(V::as_i32) != Some(self.light)
            || ["SizeX", "SizeY", "SizeZ"]
                .iter()
                .enumerate()
                .any(|(i, k)| f.get(*k).and_then(V::as_i32) != Some(self.size[i]))
            || f.get("Elements")
                .and_then(V::as_list)
                .is_none_or(|v| v.is_empty() || v.len() > 4096)
        {
            return Err(format!("invalid model metadata {}", self.name));
        }
        Ok(f)
    }
    pub fn stamp(&self, key: &str) -> Value {
        json!({"key":key,"name":self.name,"sha256":self.sha256,"content_id":self.content,"size":self.size,"origin":self.origin,"sub_offset":[8,self.lift,8]})
    }
    pub fn volume(&self, p: P, n: usize) -> Cells {
        let [a, b, c, u, v, w] = self.bounds;
        let mut found = Cells::new();
        for x in a..=u {
            for y in b..=v {
                for z in c..=w {
                    found.insert(plus(p, rot([x, y, z], n)));
                }
            }
        }
        found
    }
    pub fn blocks(&self, p: P, n: usize) -> Vec<(P, String)> {
        let mut ops = vec![];
        let d = DIR[n];
        for x in 0..self.size[0] {
            for y in 0..self.size[1] {
                for z in 0..self.size[2] {
                    let at = plus(p, rot([x, y, z], n));
                    let block = if [x, y, z] == [0, 0, 0] {
                        format!("{MAIN}facing={d},light={}]", self.light)
                    } else {
                        format!("{PROXY}facing={d},offset_x={x},offset_y={y},offset_z={z}]")
                    };
                    ops.push((at, block));
                }
            }
        }
        ops
    }
}
pub fn model(op: &Value) -> Res<(&'static Asset, usize)> {
    let m = &op["metadata"];
    let key = m["model"]["key"].as_str().ok_or("missing furniture key")?;
    let asset = get(key)?;
    let angle = m["rotation_degrees"].as_u64().ok_or("missing rotation")?;
    if angle > 270 || angle % 90 != 0 || asset.stamp(key) != m["model"] || m["layer"] != asset.layer
    {
        return Err(format!("invalid model pose or reference for {key}"));
    }
    Ok((asset, angle as usize / 90))
}
pub fn embed(g: &mut Grid, p: P, op: &Value) -> Res<()> {
    let (a, n) = model(op)?;
    let fields = crate::aesthetic::recolor(a.fields()?, &op["metadata"]["palette"])?;
    let data = BTreeMap::from([
        ("Furniture".into(), V::Compound(fields)),
        ("SubOffsetX".into(), V::Int(8)),
        ("SubOffsetY".into(), V::Int(a.lift)),
        ("SubOffsetZ".into(), V::Int(8)),
    ]);
    g.entity(p, "immersive_furniture:furniture", data)?;
    for v in a.volume(p, n) {
        if !inside(g.b, v) || !air(g.get(v)) || !g.mask.insert(v) {
            return Err(format!("overlapping furniture volume {v:?}"));
        }
        if a.layer == "rug" {
            g.soft.insert(v);
        }
    }
    Ok(())
}

/// Reconstruct every proxy from the master. An unrelated voxel cannot borrow a
/// proxy, a wall mount, or the tabletop of a different group.
pub fn validate(s: &Shell, patch: &Value) -> Res<()> {
    let mut expected = BTreeMap::new();
    let mut provided = BTreeMap::new();
    let mut volume = Cells::new();
    let mut other = Cells::new();
    let mut tables = BTreeMap::new();
    let mut props = vec![];
    for op in patch["operations"].as_array().ok_or("missing operations")? {
        let p: P = serde_json::from_value(op["position"].clone()).map_err(|e| e.to_string())?;
        let block = op["block"].as_str().ok_or("missing block")?;
        if !block.starts_with("immersive_furniture:") {
            other.insert(p);
            continue;
        }
        let m = &op["metadata"];
        let key = m["model"]["key"]
            .as_str()
            .ok_or("missing furniture model")?;
        let (a, n) = model(op)?;
        let master: P =
            serde_json::from_value(m["master"].clone()).map_err(|_| "missing master position")?;
        let group = m["zone"].as_str().ok_or("missing zone")?;
        let owner = json!([group, m["room"], master, key, n, m["role"]]);
        if provided
            .insert(p, (block.to_owned(), owner.clone()))
            .is_some()
        {
            return Err("duplicate furniture block".into());
        }
        if !block.starts_with(MAIN) {
            continue;
        }
        if p != master || !inside(s.grid.b, p) {
            return Err("bad master position".into());
        }
        let face = rot([0, 0, 1], n);
        for (at, b) in a.blocks(p, n) {
            if expected.insert(at, (b, owner.clone())).is_some() {
                return Err("overlapping proxies".into());
            }
        }
        for at in a.volume(p, n) {
            if !volume.insert(at)
                || !s.writable(at)
                || !s.clearance(at)
                || (a.layer != "rug" && crate::style::reserve_windows(s, at))
            {
                return Err(format!(
                    "{} conflicts with shell or opening at {at:?}",
                    a.name
                ));
            }
            if at[1] == p[1] {
                match a.layer.as_str() {
                    "ceiling" if !crate::aesthetic::ceiling(&s.grid, at) => {
                        return Err(format!("unsupported hanging foliage {at:?}"));
                    }
                    "tabletop" => props.push((plus(at, [0, -1, 0]), group)),
                    "wall" if !crate::style::wall(&s.grid, plus(at, face)) => {
                        return Err(format!("{} missing wall support", a.name));
                    }
                    "floor" | "rug" if !crate::schem::solid(s.grid.get(plus(at, [0, -1, 0]))) => {
                        return Err(format!("{} has no floor", a.name));
                    }
                    _ => {}
                }
                if tabletop(key) {
                    tables.insert(at, group);
                }
            }
        }
    }
    if provided != expected || !other.is_disjoint(&volume) {
        return Err("missing, changed or conflicting furniture master/proxy".into());
    }
    for (p, g) in props {
        if tables.get(&p) != Some(&g) {
            return Err(format!("unbacked tabletop detail at {p:?}"));
        }
    }
    Ok(())
}
pub fn tabletop(key: &str) -> bool {
    matches!(key, "table" | "sideboard" | "endtable" | "island")
}
