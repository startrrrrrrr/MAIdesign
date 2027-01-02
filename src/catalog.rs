//! Convert the project's own measurements to local-space, versioned model contracts.
use crate::{DIR, Error, P, Result, UP, add, ensure, fingerprint, hash, json, rotate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const INDEX: &[u8] = include_bytes!("../furniture/collection.json");
const GEOM: &[u8] = include_bytes!("../furniture/geometry.json");
const PLACEMENT: &[u8] = include_bytes!("../furniture/placement.json");
const SCENES: &[u8] = include_bytes!("../furniture/scenes.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    Floor,
    Tabletop,
    Wall,
    Ceiling,
    Rug,
    Equipment,
}
#[derive(Deserialize)]
struct Row {
    size: P,
    layer: Layer,
    sha256: String,
    height_px: i32,
}
#[derive(Clone, Deserialize)]
struct Context {
    label: String,
    zones: Vec<String>,
    family: Option<String>,
    #[serde(default)]
    only: Vec<String>,
    #[serde(default)]
    on: Vec<String>,
}
#[derive(Deserialize)]
struct Device {
    key: String,
    name: String,
    size: P,
    layer: Layer,
}
#[derive(Deserialize)]
struct PlacementMap {
    devices: BTreeMap<String, Device>,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Element {
    #[serde(rename = "Type")]
    kind: String,
    from: [f64; 3],
    to: [f64; 3],
    rotation: f64,
    axis: String,
    player_pose: Option<PlayerPose>,
}
#[derive(Deserialize)]
struct PlayerPose {
    #[serde(rename = "Pose")]
    pose: String,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Seat {
    pub center_px: [f64; 3],
    pub yaw_deg: f64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub family: Option<String>,
    pub size: P,
    pub layer: Layer,
    pub native_sha256: Option<String>,
    pub rotations: [u8; 4],
    pub zones: Vec<String>,
    pub only: Vec<String>,
    pub on: Vec<String>,
    pub blocks: Vec<P>,
    pub support: Vec<P>,
    pub navigation: Vec<P>,
    pub use_points: Vec<Vec<P>>,
    pub seats: Vec<Seat>,
    pub solids_px: Vec<[[f64; 3]; 2]>,
    pub clearance: Vec<P>,
}
impl Model {
    pub fn map(&self, at: P, facing: u8) -> World {
        let transform = |points: &[P]| {
            points
                .iter()
                .map(|&p| add(at, rotate(p, facing)))
                .collect::<Vec<_>>()
        };
        World {
            blocks: transform(&self.blocks),
            support: transform(&self.support),
            navigation: transform(&self.navigation),
            clearance: transform(&self.clearance),
            use_points: self.use_points.iter().map(|alts| transform(alts)).collect(),
            seats: self
                .seats
                .iter()
                .map(|seat| Seat {
                    center_px: world_px(at, facing, seat.center_px),
                    yaw_deg: (seat.yaw_deg + 90. * f64::from(facing)).rem_euclid(360.),
                })
                .collect(),
            solids_px: self
                .solids_px
                .iter()
                .map(|&[a, b]| {
                    let a = world_px(at, facing, a);
                    let b = world_px(at, facing, b);
                    [
                        std::array::from_fn(|i| a[i].min(b[i])),
                        std::array::from_fn(|i| a[i].max(b[i])),
                    ]
                })
                .collect(),
        }
    }
}
fn world_px(at: P, r: u8, [x, y, z]: [f64; 3]) -> [f64; 3] {
    // Rotate around the centre of the anchor block, keeping cell and pixel coordinates consistent.
    let (x, z) = match r % 4 {
        0 => (x, z),
        1 => (16. - z, x),
        2 => (16. - x, 16. - z),
        _ => (z, 16. - x),
    };
    [
        x + 16. * at[0] as f64,
        y + 16. * at[1] as f64,
        z + 16. * at[2] as f64,
    ]
}
#[derive(Debug, Serialize)]
pub struct World {
    pub blocks: Vec<P>,
    pub support: Vec<P>,
    pub navigation: Vec<P>,
    pub use_points: Vec<Vec<P>>,
    pub clearance: Vec<P>,
    pub seats: Vec<Seat>,
    pub solids_px: Vec<[[f64; 3]; 2]>,
}

pub struct Catalog {
    models: BTreeMap<String, Model>,
    hash: String,
}
impl Catalog {
    pub fn load() -> Result<Self> {
        let mut geometry: BTreeMap<String, Value> = json(GEOM)?;
        let index: BTreeMap<String, Row> = json(INDEX)?;
        let scenes: BTreeMap<String, Context> = json(SCENES)?;
        let placement: PlacementMap = json(PLACEMENT)?;
        let mut models = BTreeMap::new();
        for (id, row) in index {
            let data = geometry
                .remove(&id)
                .ok_or_else(|| Error::input(format!("{id} 缺少几何")))?;
            ensure(
                hash(&native(&data)?) == row.sha256,
                format!("{id} 原始家具摘要不符"),
            )?;
            ensure(
                [
                    data["SizeX"].as_i64(),
                    data["SizeY"].as_i64(),
                    data["SizeZ"].as_i64(),
                ] == row.size.map(|v| Some(i64::from(v))),
                "家具尺寸不一致",
            )?;
            let s = scenes
                .get(&id)
                .ok_or_else(|| Error::input("缺少场景"))?
                .clone();
            let parts: Vec<Element> = serde_json::from_value(data["Elements"].clone())?;
            let model = build(&id, row.size, row.layer, s, Some(row.sha256), parts)?;
            ensure(
                model.solids_px.iter().map(|p| p[1][1].ceil() as i32).max() == Some(row.height_px),
                format!("{id} 高度异常"),
            )?;
            models.insert(id, model);
        }
        ensure(geometry.is_empty(), "存在未收录的几何")?;
        for (id, d) in placement.devices {
            let mut s = scenes
                .get(&d.key)
                .ok_or_else(|| Error::input("模组缺少场景"))?
                .clone();
            s.label = d.name;
            let model = build(&id, d.size, d.layer, s, None, vec![])?;
            ensure(models.insert(id, model).is_none(), "模型 ID 重复")?;
        }
        for m in models.values() {
            ensure(
                m.on.iter().all(|k| models.contains_key(k)),
                "承托引用不存在",
            )?;
        }
        let hash = fingerprint(&("mai.models.v1", &models))?;
        Ok(Self { models, hash })
    }
    pub fn get(&self, k: &str) -> Result<&Model> {
        self.models
            .get(k)
            .ok_or_else(|| Error::input(format!("未知模型 {k}")))
    }
    pub fn models(&self) -> &BTreeMap<String, Model> {
        &self.models
    }
    pub fn hash(&self) -> &str {
        &self.hash
    }
}
fn build(
    id: &str,
    size: P,
    layer: Layer,
    s: Context,
    native_sha256: Option<String>,
    parts: Vec<Element>,
) -> Result<Model> {
    ensure(size.iter().all(|n| (1..=32).contains(n)), "模型尺寸无效")?;
    let [w, h, d] = size;
    let mut blocks = vec![];
    let mut support = vec![];
    for x in 0..w {
        for z in 0..d {
            for y in 0..h {
                blocks.push([x, y, z])
            }
            match layer {
                Layer::Wall => {
                    if z == d - 1 {
                        for y in 0..h {
                            support.push([x, y, d])
                        }
                    }
                }
                Layer::Ceiling => support.push([x, h, z]),
                _ => support.push([x, -1, z]),
            }
        }
    }
    let mut seats = vec![];
    let mut solids_px = vec![];
    let mut use_points = vec![];
    let mut clearance = BTreeSet::new();
    for e in parts {
        match e.kind.as_str() {
            "element" => {
                ensure(
                    e.rotation == 0.
                        && (0..3).all(|a| {
                            e.from[a] >= 0.
                                && e.from[a] < e.to[a]
                                && e.to[a] <= 16. * size[a] as f64
                        }),
                    "实体部件越界或含未支持的旋转",
                )?;
                solids_px.push([e.from, e.to]);
            }
            "player_pose" => {
                ensure(
                    e.axis == "y"
                        && e.rotation == 180.
                        && e.player_pose.is_some_and(|p| p.pose == "SITTING"),
                    format!("{id} 包含尚未建模的坐姿类型或方向"),
                )?;
                let p: [f64; 3] = std::array::from_fn(|a| (e.from[a] + e.to[a]) / 2.);
                ensure(
                    (0..3).all(|a| p[a] >= 0. && p[a] < 16. * size[a] as f64),
                    "坐姿中心越界",
                )?;
                seats.push(Seat {
                    center_px: p,
                    yaw_deg: e.rotation,
                });
                let x = (p[0] / 16.).floor() as i32;
                let z = (p[2] / 16.).floor() as i32;
                let side = if w == 1 && d == 1 {
                    DIR.to_vec()
                } else {
                    vec![[x, 0, -1]]
                };
                use_points.push(side);
                clearance.insert(add([x, 0, z], UP));
            }
            _ => return Err(Error::input("不支持的模型部件")),
        }
    }
    if layer == Layer::Equipment
        || matches!(
            id,
            "fridge"
                | "french_fridge"
                | "icebox"
                | "oven"
                | "sink"
                | "upright_piano"
                | "wardrobe"
                | "louvre_wardrobe"
                | "wc"
                | "compact_wc"
        )
    {
        use_points.push((0..w).map(|x| [x, 0, -1]).collect());
    }
    // Keep all proxy cells reserved. Low textile surfaces alone don't block walking.
    let navigation = blocks
        .iter()
        .copied()
        .filter(|&[x, y, z]| {
            if native_sha256.is_none() {
                return true;
            }
            solids_px.iter().any(|[lo, hi]| {
                (hi[1] > 2. || !matches!(id, "coffee" | "coffee_compact") && layer != Layer::Rug)
                    && [x, y, z]
                        .iter()
                        .enumerate()
                        .all(|(i, &v)| lo[i] < f64::from(v + 1) * 16. && hi[i] > f64::from(v) * 16.)
            })
        })
        .collect();
    Ok(Model {
        id: id.into(),
        name: s.label,
        family: s.family,
        size,
        layer,
        native_sha256,
        rotations: [0, 1, 2, 3],
        zones: s.zones,
        only: s.only,
        on: s.on,
        blocks,
        support,
        navigation,
        use_points,
        seats,
        solids_px,
        clearance: clearance.into_iter().collect(),
    })
}

// Preserve JSON field order for byte-for-byte verification of the original model digests.
fn native(v: &Value) -> Result<Vec<u8>> {
    fn kind(k: &str, v: &Value) -> Result<u8> {
        match v {
            Value::Number(_) if matches!(k, "ToggleLight" | "ToggleWithRightClick") => Ok(1),
            Value::Number(n) => Ok(if n.is_f64() { 5 } else { 3 }),
            Value::String(_) => Ok(8),
            Value::Array(_) => Ok(9),
            Value::Object(_) => Ok(10),
            _ => Err(Error::input("不支持的家具字段")),
        }
    }
    fn text(out: &mut Vec<u8>, v: &str) -> Result<()> {
        let n = u16::try_from(v.len()).map_err(|_| Error::input("家具字段过长"))?;
        out.extend(n.to_be_bytes());
        out.extend(v.as_bytes());
        Ok(())
    }
    fn encode(out: &mut Vec<u8>, ty: u8, v: &Value) -> Result<()> {
        match (ty, v) {
            (10, Value::Object(m)) => {
                for (k, child) in m {
                    let tag = kind(k, child)?;
                    out.push(tag);
                    text(out, k)?;
                    encode(out, tag, child)?
                }
                out.push(0);
            }
            (9, Value::Array(a)) => {
                let t = if let Some(first) = a.first() {
                    kind("", first)?
                } else {
                    0
                };
                out.push(t);
                out.extend((a.len() as i32).to_be_bytes());
                for item in a {
                    ensure(kind("", item)? == t, "NBT 列表类型不一致")?;
                    encode(out, t, item)?
                }
            }
            (8, Value::String(s)) => text(out, s)?,
            (5, Value::Number(n)) => out.extend(
                (n.as_f64().ok_or_else(|| Error::input("无效浮点数"))? as f32).to_be_bytes(),
            ),
            (3, Value::Number(n)) => out.extend(
                n.as_i64()
                    .and_then(|x| i32::try_from(x).ok())
                    .ok_or_else(|| Error::input("无效整数"))?
                    .to_be_bytes(),
            ),
            (1, Value::Number(n)) => out.push(
                n.as_u64()
                    .and_then(|x| u8::try_from(x).ok())
                    .ok_or_else(|| Error::input("无效开关"))?,
            ),
            _ => return Err(Error::input("原始家具字段不符")),
        }
        Ok(())
    }
    let mut out = vec![10, 0, 0];
    encode(&mut out, 10, v)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measured_models() {
        let c = Catalog::load().unwrap();
        assert_eq!(c.models.len(), 146);
        assert_eq!(
            c.models
                .values()
                .filter(|m| m.native_sha256.is_some())
                .count(),
            141
        );
        assert_eq!(c.models.values().map(|m| m.seats.len()).sum::<usize>(), 15);
        assert_eq!(
            c.models.values().map(|m| m.solids_px.len()).sum::<usize>(),
            2530
        );
        let couch = c.get("sofa").unwrap();
        assert_eq!(couch.seats.len(), 2);
        assert_eq!(
            couch.map([2, 1, 3], 1).seats[0],
            Seat {
                center_px: [35., 26., 63.],
                yaw_deg: 270.
            }
        );
        assert_eq!(c.get("coffee_compact").unwrap().blocks.len(), 6);
        for m in c.models.values() {
            let start = m.map([0; 3], 0);
            let round = m.map([0; 3], 4);
            assert_eq!(start.blocks, round.blocks);
            assert_eq!(start.solids_px, round.solids_px);
            assert_eq!(start.use_points, round.use_points);
            assert_eq!(start.seats, round.seats);
            assert_eq!(start.support, round.support);
            let east = m.map([0; 3], 1);
            for (p, q) in start.blocks.iter().zip(&east.blocks) {
                assert_eq!(rotate(*q, 3), *p);
            }
        }
    }
}
