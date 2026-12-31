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
    pub height_px: i32,
    #[serde(default)]
    pub surface_px2: u32,
    pub bounds: B,
    pub light: i32,
    pub key: String,
    pub sha256: String,
    pub layer: String,
    pub lift: i32,
    pub origin: String,
    #[serde(default)]
    pub table_on_rug: bool,
}
static CATALOG: LazyLock<BTreeMap<String, Asset>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("collection.json")).expect("bundled model index")
});

pub fn get(key: &str) -> Res<&'static Asset> {
    if let Some(m) = crate::library::model(key) {
        return Ok(&m.asset);
    }
    bundled(key)
}
pub fn bundled(key: &str) -> Res<&'static Asset> {
    CATALOG
        .get(key)
        .ok_or_else(|| format!("unknown Immersive Furniture model {key}"))
}
pub fn catalog() -> Value {
    json!(CATALOG.iter().chain(crate::library::entries().map(|(k,m)|(k,&m.asset))).map(|(key,a)|json!({"key":key,"usage":crate::scenes::tags(key),"name":crate::library::label(key,&a.name),"size":a.size,"height_px":a.height_px,"surface_px2":a.surface_px2,"bounds":a.bounds,"layer":a.layer,"table_on_rug":a.table_on_rug,"origin":a.origin})).collect::<Vec<_>>())
}
pub fn preflight() -> Res<()> {
    crate::scenes::registry(CATALOG.keys())?;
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
        let path = if self.origin == "immersive-library" {
            crate::library::blob(&self.sha256)?
        } else {
            dir.join(format!("{}.nbt", self.key))
        };
        let data = read_file_bounded(
            &path,
            2 << 20,
            &format!("{} at {}", self.name, path.display()),
        )?;
        if sha256_bytes_hex(&data) != self.sha256 {
            return Err(format!("changed furniture model {}", self.name));
        }
        let raw = decompress_nbt_auto(&data)?;
        let mut f = NbtCur::new(&raw).parse_root()?;
        if self.origin == "immersive-library" {
            crate::library::normalize_header(&mut f);
        }
        if f.get("Name").and_then(V::as_str) != Some(self.name.as_str())
            || f.get("ContentID").and_then(V::as_i32) != Some(self.content)
            || f.get("LightLevel").and_then(V::as_i32) != Some(self.light)
            || ["SizeX", "SizeY", "SizeZ"]
                .iter()
                .enumerate()
                .any(|(i, k)| f.get(*k).and_then(V::as_i32) != Some(self.size[i]))
        {
            return Err(format!("invalid model metadata {}", self.name));
        }
        Ok(f)
    }
    pub fn stamp(&self, key: &str) -> Value {
        json!({"key":key,"library":crate::library::model(key).map(|m|&m.render["pin"]),"name":self.name,"sha256":self.sha256,"content_id":self.content,"size":self.size,"height_px":self.height_px,"surface_px2":self.surface_px2,"origin":self.origin,"sub_offset":[8,self.lift,8]})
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
    // A table and the continuous rug underneath share one native entity.
    // Map the occupied voxel back to the local model before testing the legs.
    pub fn soft(&self, origin: P, n: usize, cell: P) -> bool {
        if self.layer == "rug" {
            return true;
        }
        if !self.table_on_rug {
            return false;
        }
        let [x, _, z] = rot(crate::layout::delta(cell, origin), (4 - n) % 4);
        let mid = self.size[0] / 2;
        z != 1 || x < mid - 1 || x > mid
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
pub(crate) fn write_entity(g: &mut Grid, p: P, lift: i32, fields: BTreeMap<String, V>) -> Res<()> {
    let data = BTreeMap::from([
        ("Furniture".into(), V::Compound(fields)),
        ("SubOffsetX".into(), V::Int(8)),
        ("SubOffsetY".into(), V::Int(lift)),
        ("SubOffsetZ".into(), V::Int(8)),
    ]);
    g.entity(p, "immersive_furniture:furniture", data)
}
pub fn embed(g: &mut Grid, p: P, op: &Value) -> Res<()> {
    let (a, _) = model(op)?;
    let fields = crate::aesthetic::recolor(a.fields()?, &op["metadata"]["palette"])?;
    write_entity(g, p, a.lift, fields)?;
    let item = crate::geometry::actual(op)?.ok_or("missing furniture master")?;
    let shape = crate::geometry::Shape::new(item)?;
    for v in item.cells() {
        if !inside(g.b, v) || !air(g.get(v)) || g.mask.contains(&v) {
            return Err(format!("overlapping furniture volume {v:?}"));
        }
    }
    g.mask.add(shape)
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
            // A single-cell master has no proxy to expose a substituted block.
            if op["metadata"].get("model").is_some() {
                return Err(format!(
                    "foreign block replacing furniture master/proxy at {p:?}"
                ));
            }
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
        let kind = crate::scenes::family(key);
        if matches!(kind, "door" | "curtain") && opening(s, p, n, kind).is_none() {
            return Err(format!("{} detached from its opening at {p:?}", a.name));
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
                || (!a.soft(p, n, at) && crate::style::beside_door(s, at))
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
                    "tabletop" => props.push((plus(at, [0, -1, 0]), group, key)),
                    "wall" if !crate::style::wall(&s.grid, plus(at, face)) => {
                        return Err(format!("{} missing wall support", a.name));
                    }
                    "floor" | "rug" if !crate::schem::solid(s.grid.get(plus(at, [0, -1, 0]))) => {
                        return Err(format!("{} has no floor", a.name));
                    }
                    _ => {}
                }
                if tabletop(key) {
                    tables.insert(at, (group, key));
                }
            }
        }
    }
    if provided != expected || !other.is_disjoint(&volume) {
        return Err("missing, changed or conflicting furniture master/proxy".into());
    }
    for (p, g, key) in props {
        if !tables
            .get(&p)
            .is_some_and(|&(zone, base)| zone == g && crate::scenes::supports(key, base))
        {
            return Err(format!("unbacked tabletop detail at {p:?}"));
        }
    }
    Ok(())
}
// A side panel must be mounted next to a real opening. Search from
// the jamb out to the first legal solid backing beyond the safety pad.
pub fn opening(s: &Shell, p: P, n: usize, kind: &str) -> Option<(P, i32)> {
    let back = |dx, dy| plus(p, rot([dx, dy, 1], n));
    if !(0..2).all(|y| crate::style::wall(&s.grid, back(0, y))) {
        return None;
    }
    for side in [-1, 1] {
        for gap in [1, 2] {
            let v = back(gap * side, 0);
            let found = if kind == "door" {
                crate::rugs::door(s, v)
            } else {
                [-1, 0, 1]
                    .iter()
                    .any(|&dy| s.grid.get(plus(v, [0, dy, 0])).contains("glass"))
            };
            if found {
                return Some((v, side));
            }
            if !crate::style::wall(&s.grid, v) {
                break;
            }
        }
    }
    None
}
pub fn tabletop(key: &str) -> bool {
    matches!(
        crate::scenes::family(key),
        "table" | "sideboard" | "endtable" | "island" | "console"
    )
}
