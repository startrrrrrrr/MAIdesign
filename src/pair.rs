//! Protocol types are in WB digest order. JSON input key order is immaterial.
use crate::{
    Error, P, Result, Xz, ensure, fingerprint, hash, json, label,
    schematic::{self, Grid},
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const JSON_LIMIT: usize = 128 << 20;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ready,
    NeedsReview,
    Unassigned,
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Wall {
    Exterior,
    Partition,
    Virtual,
    Open,
    Existing,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Boundary {
    pub id: String,
    pub construction: Wall,
    pub adjacent: Vec<String>,
    pub line: Vec<Xz>,
    pub openings: Vec<P>,
    pub occupied_openings: Vec<P>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub id: String,
    pub room: String,
    pub function: String,
    pub cells: Vec<Xz>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub id: String,
    pub y: i32,
    pub regions: Vec<Region>,
    pub boundaries: Vec<Boundary>,
    pub void_cells: Vec<Xz>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Regions {
    pub schema: String,
    pub building_id: String,
    pub revision: String,
    pub pair_id: String,
    pub schematic_sha256: String,
    pub size: [usize; 3],
    pub schematic_offset: P,
    pub data_version: i32,
    pub status: Status,
    pub levels: Vec<Level>,
}
#[derive(Serialize, Debug)]
pub struct Proof {
    pub pair_id: String,
    pub schematic_sha256: String,
    pub regions_file_sha256: String,
    pub regions_sha256: String,
    pub reverse_bound: bool,
    pub legacy_confirmed: bool,
}
pub struct Pair {
    pub(crate) grid: Grid,
    pub(crate) regions: Regions,
    pub(crate) proof: Proof,
    pub(crate) base_hash: String,
}
impl Pair {
    pub fn regions(&self) -> &Regions {
        &self.regions
    }
    pub fn grid(&self) -> &Grid {
        &self.grid
    }
    pub fn proof(&self) -> &Proof {
        &self.proof
    }
    pub fn base_hash(&self) -> &str {
        &self.base_hash
    }
    pub fn parse(schem: &[u8], doc: &[u8], confirm_legacy: bool) -> Result<Self> {
        ensure(
            doc.len() <= JSON_LIMIT && schem.len() <= schematic::LIMIT,
            "双文件大小超限",
        )?;
        let r: Regions = json(doc)?;
        ensure(r.schema == "svoxel.regions.v1", "未知分区 schema")?;
        ensure(
            [&r.building_id, &r.revision]
                .iter()
                .all(|v| label(v) && !v.contains('@'))
                && r.pair_id == format!("{}@{}", r.building_id, r.revision),
            "pair_id 与楼稿不一致",
        )?;
        ensure(hash(schem) == r.schematic_sha256, "schematic_sha256 不匹配")?;
        let g = schematic::parse(schem)?;
        ensure(g.id == r.pair_id, "NBT pair_id 不匹配")?;
        ensure(g.offset == r.schematic_offset, "schematic_offset 不匹配")?;
        ensure(
            g.size == r.size && r.data_version == 3955,
            "size 或 data_version 不匹配",
        )?;
        ensure(
            (r.status == Status::Unassigned) == r.levels.is_empty(),
            "status 与 levels 不符",
        )?;
        let digest = hash(&serde_json::to_vec(&(r.status, &r.levels))?);
        ensure(
            g.reverse.as_ref().is_none_or(|d| d == &digest),
            "svoxel:regions_sha256 反向绑定不符",
        )?;
        validate(&r, &g)?;
        let proof = Proof {
            pair_id: r.pair_id.clone(),
            schematic_sha256: r.schematic_sha256.clone(),
            regions_file_sha256: hash(doc),
            regions_sha256: digest,
            reverse_bound: g.reverse.is_some(),
            legacy_confirmed: g.reverse.is_none() && confirm_legacy,
        };
        let base_hash = fingerprint(&proof)?;
        Ok(Self {
            grid: g,
            regions: r,
            proof,
            base_hash,
        })
    }
}
fn validate(r: &Regions, g: &Grid) -> Result<()> {
    let mut levels = HashSet::new();
    let mut mask = vec![false; g.blocks.len()];
    for l in &r.levels {
        ensure(
            label(&l.id) && levels.insert(&l.id) && !l.regions.is_empty(),
            "楼层重复或没有分区",
        )?;
        let on_floor = |[x, z]: Xz| [x, l.y, z];
        let mut regions = HashSet::new();
        for room in &l.regions {
            ensure(
                label(&room.id)
                    && regions.insert(&room.id)
                    && label(&room.function)
                    && label(&room.room)
                    && !room.cells.is_empty(),
                "分区重复或缺少名称、用途或格点",
            )?;
        }
        for &c in l
            .regions
            .iter()
            .flat_map(|v| v.cells.iter())
            .chain(&l.void_cells)
        {
            let i = g
                .index(on_floor(c))
                .ok_or_else(|| Error::input(format!("{} 地格越界 {c:?}", l.id)))?;
            ensure(!std::mem::replace(&mut mask[i], true), "楼面或洞口重复覆盖")?;
        }
        let mut walls = HashSet::new();
        for b in &l.boundaries {
            ensure(
                label(&b.id)
                    && walls.insert(&b.id)
                    && !b.line.is_empty()
                    && b.adjacent.iter().all(|k| regions.contains(k))
                    && b.line.iter().all(|&c| g.index(on_floor(c)).is_some())
                    && b.openings.iter().all(|&p| g.index(p).is_some()),
                "分区边界、开口或引用错误",
            )?;
            let mut actual: Vec<P> = b.openings.iter().copied().filter(|&p| g.solid(p)).collect();
            let mut marked = b.occupied_openings.clone();
            actual.sort_unstable();
            marked.sort_unstable();
            ensure(
                actual == marked,
                format!("{} occupied_openings 与建筑不符", b.id),
            )?;
        }
    }
    Ok(())
}
