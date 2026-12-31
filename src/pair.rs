//! SVoxel WB exchange adapter. Only data is imported. A WB scene never
//! synthesizes a legacy structure audit or launches the recipe compiler.
use crate::{
    Grid, P, Res, Shell, air,
    contract::{Anchor, Volume},
    digest::sha256_bytes_hex as hash,
    inside,
    io_guard::read_file_bounded,
    layout::{Cells, RoomSpec},
    schem::solid,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    job: PathBuf,
    /// 导入建筑，使用 WB 导出原稿
    #[arg(long)]
    building: Option<PathBuf>,
    /// 导入功能分区
    #[arg(long)]
    regions: Option<PathBuf>,
    /// Switch back to the original recipe workflow without deleting files.
    #[arg(long,conflicts_with_all=["building","regions"])]
    recipe: bool,
    /// Discard an incomplete selection, retaining the last confirmed scene.
    #[arg(long,conflicts_with_all=["recipe","building","regions"])]
    cancel: bool,
}
#[derive(Default, Serialize, Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
struct Files {
    building: Option<PathBuf>,
    regions: Option<PathBuf>,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    selected: Option<Files>,
    pending: Option<Files>,
    proof: Value,
    #[serde(default)]
    revisions: BTreeMap<String, String>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Regions {
    schema: String,
    building_id: String,
    revision: String,
    pair_id: String,
    schematic_sha256: String,
    size: P,
    schematic_offset: P,
    data_version: i32,
    status: String,
    levels: Vec<Level>,
}
// WB's reverse binding hashes the compact tuple [status,levels]. The
// following field order is part of its serialization contract.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Level {
    id: String,
    y: i32,
    regions: Vec<Region>,
    boundaries: Vec<Boundary>,
    void_cells: Vec<[i32; 2]>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Region {
    id: String,
    room: String,
    function: String,
    cells: Vec<[i32; 2]>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Boundary {
    id: String,
    construction: String,
    adjacent: Vec<String>,
    line: Vec<[i32; 2]>,
    openings: Vec<P>,
    occupied_openings: Vec<P>,
}
#[derive(Default, Debug)]
pub struct Mask {
    pub rooms: Vec<(RoomSpec, Cells)>,
    columns: BTreeMap<[i32; 2], Vec<(i32, i32)>>,
}
impl Mask {
    pub fn contains(&self, [x, y, z]: P) -> bool {
        self.columns
            .get(&[x, z])
            .is_some_and(|v| v.iter().any(|&(a, b)| (a..=b).contains(&y)))
    }
}
pub struct Scene {
    pub shell: Shell,
    pub proof: Value,
    pub files: Value,
}
fn io(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn label(s: &str) -> bool {
    !s.trim().is_empty() && !s.chars().any(char::is_control)
}
fn identity(r: &Regions) -> Res<String> {
    if r.schema != "svoxel.regions.v1" {
        return Err("unsupported schema, expected svoxel.regions.v1".into());
    }
    if !matches!(r.status.as_str(), "ready" | "unassigned" | "needs_review")
        || (r.status == "unassigned") != r.levels.is_empty()
    {
        return Err("status / levels mismatch".into());
    }
    if [&r.building_id, &r.revision]
        .iter()
        .any(|v| !label(v) || v.contains('@'))
        || r.pair_id != format!("{}@{}", r.building_id, r.revision)
    {
        return Err("pair_id must equal building_id@revision".into());
    }
    Ok(hash(
        &serde_json::to_vec(&(&r.status, &r.levels)).map_err(io)?,
    ))
}
fn decode(bytes: &[u8]) -> Res<Regions> {
    serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes))
        .map_err(|e| format!("regions JSON: {e}"))
}
fn program(region: &Region) -> Option<&'static str> {
    for v in [&region.function, &region.room] {
        let lower = v.to_lowercase();
        for (key, words) in [
            (
                "passage",
                &[
                    "交通",
                    "走廊",
                    "楼梯",
                    "过厅",
                    "入口厅",
                    "玄关",
                    "通道",
                    "corridor",
                    "passage",
                    "stairwell",
                ][..],
            ),
            (
                "outside",
                &["室外", "露台", "阳台", "庭院", "outdoor", "terrace"],
            ),
            ("kitchen", &["厨房", "备餐", "烹饪", "kitchen"]),
            ("dining", &["餐厅", "就餐", "用餐", "dining"]),
            (
                "bath",
                &[
                    "浴室",
                    "卫生间",
                    "卫浴",
                    "洗手间",
                    "厕所",
                    "盥洗",
                    "bath",
                    "wc",
                ],
            ),
            (
                "bedroom",
                &[
                    "卧室", "睡眠", "主卧", "次卧", "寝室", "客房", "bedroom", "sleep",
                ],
            ),
            ("living", &["客厅", "起居", "living"]),
            ("study", &["书房", "学习", "study"]),
            ("reading", &["阅读", "reading"]),
            ("work", &["办公", "工作", "实验", "work", "office"]),
            ("lounge", &["会客", "休闲", "lounge"]),
            ("meeting", &["会议", "meeting"]),
            ("reception", &["接待", "前台", "大堂", "reception"]),
            ("care", &["治疗", "护理", "care"]),
            ("training", &["训练", "training"]),
        ] {
            if words
                .iter()
                .any(|w| lower == *w || !w.is_ascii() && lower.contains(w))
            {
                return Some(key);
            }
        }
    }
    None
}
fn volume(kind: &str, p: P, height: i32) -> Volume {
    Volume {
        bounds: [p[0], p[1], p[2], p[0], height, p[2]],
        volume_id: None,
        kind: kind.into(),
    }
}
fn validate(r: &Regions, g: &Grid) -> Res<Vec<Volume>> {
    let mut seen = BTreeSet::new();
    let mut floors = BTreeSet::new();
    let mut openings = vec![];
    for l in &r.levels {
        if !label(&l.id)
            || !floors.insert(&l.id)
            || l.regions.is_empty()
            || !(g.b[1]..=g.b[4]).contains(&l.y)
        {
            return Err(format!("invalid level id/y/regions {}", l.id));
        }
        let mut ids = BTreeSet::new();
        for a in &l.regions {
            if !label(&a.id)
                || !ids.insert(&a.id)
                || !label(&a.function)
                || !label(&a.room)
                || a.cells.is_empty()
            {
                return Err(format!("invalid region or function {}/{}", l.id, a.id));
            }
        }
        for &[x, z] in l
            .void_cells
            .iter()
            .chain(l.regions.iter().flat_map(|a| &a.cells))
        {
            let p = [x, l.y, z];
            if !inside(g.b, p) || !seen.insert(p) {
                return Err(format!(
                    "{} overlapping or out-of-range cells/void_cells {p:?}",
                    l.id
                ));
            }
        }
        let mut edges = BTreeSet::new();
        for b in &l.boundaries {
            if !label(&b.id)
                || !edges.insert(&b.id)
                || !matches!(
                    b.construction.as_str(),
                    "exterior" | "partition" | "virtual" | "open" | "existing"
                )
                || b.adjacent.iter().any(|k| !ids.contains(k))
                || b.line.is_empty()
                || b.line.iter().any(|&[x, z]| !inside(g.b, [x, l.y, z]))
            {
                return Err(format!("invalid boundary or adjacent {}/{}", l.id, b.id));
            }
            let mut occupied = BTreeSet::new();
            for &p in &b.occupied_openings {
                if !occupied.insert(p) {
                    return Err(format!("duplicate occupied_openings {p:?}"));
                }
            }
            let foot = b
                .openings
                .iter()
                .filter(|p| p[1] == l.y + 1)
                .map(|p| [p[0], p[2]])
                .collect::<BTreeSet<_>>();
            let mut points = BTreeSet::new();
            for &p in &b.openings {
                if !inside(g.b, p) || !points.insert(p) {
                    return Err(format!("{} invalid openings {p:?}", b.id));
                }
                let block = g.get(p);
                if occupied.remove(&p) == air(block) {
                    return Err(format!(
                        "{}/{} occupied_openings mismatch at {p:?}",
                        l.id, b.id
                    ));
                }
                let kind = if block.contains("glass") {
                    "window"
                } else if block.contains("_door[")
                    || p[1] <= l.y + 2 && foot.contains(&[p[0], p[2]])
                {
                    "door"
                } else {
                    "window"
                };
                openings.push(volume(kind, p, p[1]));
            }
            if let Some(p) = occupied.first() {
                return Err(format!("{} stale occupied_openings {p:?}", b.id));
            }
        }
    }
    Ok(openings)
}
fn plan(r: &Regions, g: &Grid, openings: &mut Vec<Volume>) -> Res<(Mask, Vec<Anchor>)> {
    let mut mask = Mask::default();
    let mut anchors = vec![];
    let mut ids = BTreeSet::new();
    for l in &r.levels {
        let y = l.y + 1;
        let top = r
            .levels
            .iter()
            .map(|v| v.y)
            .filter(|&v| v > l.y)
            .min()
            .unwrap_or(g.b[4])
            - 1;
        for &[x, z] in &l.void_cells {
            openings.push(volume("stairwell", [x, l.y, z], top));
        }
        let boundary = l
            .boundaries
            .iter()
            .filter(|b| !matches!(b.construction.as_str(), "virtual" | "open"))
            .flat_map(|b| b.line.iter().copied())
            .collect::<BTreeSet<_>>();
        for a in &l.regions {
            let id = format!("{}/{}", l.id, a.id);
            if !ids.insert(id.clone()) {
                return Err(format!("duplicate combined region {id}"));
            }
            let kind = program(a).ok_or_else(|| {
                format!(
                    "{id}: unrecognised room/function {} / {}",
                    a.room, a.function
                )
            })?;
            if kind == "outside" {
                continue;
            }
            let mut cells = Cells::new();
            let mut heights = BTreeMap::<i32, usize>::new();
            for &[x, z] in &a.cells {
                let p = [x, y, z];
                if boundary.contains(&[x, z]) {
                    continue;
                }
                if !solid(g.get([x, l.y, z])) {
                    if kind == "passage" && g.get([x, l.y, z]).contains("_stairs") {
                        continue;
                    }
                    return Err(format!("{id}: missing floor at {:?}", [x, l.y, z]));
                }
                let h = (y..=top)
                    .take_while(|&h| air(g.get([x, h, z])))
                    .last()
                    .unwrap_or(y - 1);
                if h < y + 2 {
                    continue;
                }
                if solid(g.get([x, h + 1, z])) && !g.get([x, h + 1, z]).contains("glass") {
                    *heights.entry(h).or_default() += 1;
                }
                cells.insert(p);
            }
            let ceiling = heights
                .into_iter()
                .max_by_key(|&(h, n)| (n, h))
                .map(|(h, _)| h)
                .ok_or_else(|| format!("{id}: no ceiling support above floor y={}", l.y))?;
            if crate::layout::connected(&cells) != cells {
                return Err(format!(
                    "{id}: disconnected furnishing cells above y={}",
                    l.y
                ));
            }
            let mut b = [i32::MAX, y, i32::MAX, i32::MIN, ceiling, i32::MIN];
            let mut mount = None;
            for &[x, _, z] in &cells {
                b[0] = b[0].min(x);
                b[2] = b[2].min(z);
                b[3] = b[3].max(x);
                b[5] = b[5].max(z);
                let hi = (y..=ceiling)
                    .take_while(|&h| air(g.get([x, h, z])))
                    .last()
                    .unwrap();
                // Standing clearance is not permission to write lower layers in passages.
                mask.columns
                    .entry([x, z])
                    .or_default()
                    .push((if kind == "passage" { y + 2 } else { y }, hi));
                if hi == ceiling
                    && solid(g.get([x, hi + 1, z]))
                    && !g.get([x, hi + 1, z]).contains("glass")
                {
                    mount = Some([x, hi, z]);
                }
            }
            for (tag, p) in [
                ("furniture_zone", *cells.first().unwrap()),
                ("fixture_mount", mount.unwrap()),
            ] {
                anchors.push(Anchor {
                    anchor_id: format!("wb.{}", anchors.len()),
                    kind: tag.into(),
                    position: p,
                });
            }
            mask.rooms.push((
                RoomSpec {
                    id,
                    bounds: b,
                    function: Some(kind.to_owned()),
                },
                cells,
            ));
        }
    }
    if mask.rooms.is_empty() {
        return Err("WB has no indoor rooms".into());
    }
    Ok((mask, anchors))
}
fn load(files: &Files) -> Res<Scene> {
    let a = files.building.as_ref().ok_or("missing building")?;
    let b = files.regions.as_ref().ok_or("missing regions")?;
    let raw = read_file_bounded(a, 96 << 20, "WB building")?;
    let data = read_file_bounded(b, 128 << 20, "WB regions")?;
    let r = decode(&data)?;
    let binding = identity(&r)?;
    let mut grid = Grid::load(&raw)?;
    let (id, reverse, version) = grid.binding()?;
    if r.pair_id != id {
        return Err("svoxel:pair_id mismatch".into());
    }
    if r.schematic_sha256 != hash(&raw) {
        return Err("schematic_sha256 mismatch".into());
    }
    if r.schematic_offset != grid.offset {
        return Err("schematic_offset mismatch".into());
    }
    if (0..3).any(|i| r.size[i] != grid.b[i + 3] - grid.b[i] + 1) {
        return Err("size mismatch".into());
    }
    if r.data_version != version || version != 3955 {
        return Err("data_version mismatch".into());
    }
    if reverse.is_some_and(|v| v != binding) {
        return Err("svoxel:regions_sha256 mismatch".into());
    }
    let enhanced = reverse.is_some();
    let mut openings = validate(&r, &grid)?;
    let overview=r.levels.iter().map(|l|json!({"id":l.id,"y":l.y,"void_cells":l.void_cells.len(),"regions":l.regions.iter().map(|a|json!({"id":a.id,"room":a.room,"function":a.function,"cells":a.cells.len()})).collect::<Vec<_>>()})).collect::<Vec<_>>();
    let mut anchors = vec![];
    let mut blocked = None;
    if r.status == "ready" {
        match plan(&r, &grid, &mut openings) {
            Ok((m, a)) => {
                grid.wb = Some(m.into());
                anchors = a;
            }
            Err(e) => blocked = Some(e),
        }
    }
    let proof = json!({"pair_id":r.pair_id,"status":r.status,"schematic_sha256":r.schematic_sha256,
        "regions_sha256":binding,"regions_file_sha256":hash(&data),"reverse_binding":enhanced,
        "levels":overview,"size":r.size,"offset":grid.offset,"data_version":version,"blocked":blocked,"can_plan":grid.wb.is_some()});
    let manifest = json!({"build_id":r.pair_id,"bounds":grid.b,"seed":0,"mc_version":"1.21.1",
        "base_hash":format!("sha256:{}",hash(&serde_json::to_vec(&proof).map_err(io)?)),"workbench":proof});
    let shell = Shell {
        manifest,
        grid,
        openings,
        anchors,
        protected: vec![],
        reserved: vec![],
    };
    Ok(Scene {
        shell,
        proof,
        files: json!(files),
    })
}
fn state(path: &Path) -> Res<State> {
    if !path.try_exists().map_err(io)? {
        return Ok(State::default());
    }
    serde_json::from_value(crate::read_json(path)?).map_err(io)
}
pub fn active(job: &Path) -> Res<Option<Scene>> {
    let state = state(&job.join(".maidesign/wb.json"))?;
    if state.pending.is_some() {
        return Err("WB selection incomplete. Supply the other file or select --recipe".into());
    }
    let Some(files) = state.selected else {
        return Ok(None);
    };
    let scene = load(&files)?;
    if scene.proof != state.proof {
        return Err("WB pair changed since import. Select both files again".into());
    }
    if scene.shell.grid.wb.is_none() {
        return Err(format!("WB preview only: {}", scene.proof));
    }
    Ok(Some(scene))
}
pub fn select(args: Args) -> Res<Value> {
    let job = args.job.canonicalize().map_err(io)?;
    let path = job.join(".maidesign/wb.json");
    let mut st = state(&path)?;
    if args.cancel {
        st.pending = None;
        crate::dot::store(&path, &json!(st))?;
        return Ok(json!({"selected":st.selected,"proof":st.proof}));
    }
    if args.recipe {
        st.pending = None;
        st.selected = None;
        st.proof = Value::Null;
        crate::dot::store(&path, &json!(st))?;
        return Ok(json!({"mode":"recipe"}));
    }
    let mut files = st.pending.take().unwrap_or_default();
    if args.building.is_none() && args.regions.is_none() {
        return Ok(json!({"selected":st.selected,"proof":st.proof,"pending":files}));
    }
    if let Some(p) = args.building {
        let p = p.canonicalize().map_err(io)?;
        Grid::load(&read_file_bounded(&p, 96 << 20, "WB building")?)?.binding()?;
        files.building = Some(p);
    }
    if let Some(p) = args.regions {
        let p = p.canonicalize().map_err(io)?;
        identity(&decode(&read_file_bounded(&p, 128 << 20, "WB regions")?)?)?;
        files.regions = Some(p);
    }
    if files.building.is_none() || files.regions.is_none() {
        let need = if files.building.is_none() {
            "building"
        } else {
            "regions"
        };
        st.pending = Some(files);
        crate::dot::store(&path, &json!(st))?;
        return Ok(json!({"waiting_for":need,"previous":st.proof}));
    }
    let scene = load(&files)?;
    if let Some(reason) = scene.proof["blocked"].as_str() {
        return Err(format!("WB geometry: {reason}"));
    }
    let key = scene.proof["pair_id"].as_str().unwrap();
    let content = format!(
        "{}:{}",
        scene.proof["schematic_sha256"], scene.proof["regions_sha256"]
    );
    if st
        .revisions
        .insert(key.into(), content.clone())
        .is_some_and(|old| old != content)
    {
        return Err(format!("{key}: changed content requires a new revision"));
    }
    st.selected = Some(files);
    st.proof = scene.proof;
    crate::dot::store(&path, &json!(st))?;
    Ok(
        json!({"pair":st.proof,"files":st.selected,"preview":scene.shell.grid.wb.as_ref().map(|m|m.rooms.iter().map(|(r,c)|json!({"room":r,"cells":c.len()})).collect::<Vec<_>>())}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> Regions {
        serde_json::from_value(json!({
            "schema":"svoxel.regions.v1","building_id":"one","pair_id":"one@r1","revision":"r1",
            "status":"ready","schematic_sha256":"0".repeat(64),"size":[3,5,3],"schematic_offset":[-1,0,-1],"data_version":3955,
            "levels":[{"id":"f","y":0,"regions":[{"id":"a","function":"sleep","room":"bedroom","cells":[[-1,-1],[-1,0],[0,0]]}],
            "boundaries":[{"id":"w","construction":"exterior","adjacent":["a"],"line":[[1,0]],"openings":[[1,2,0]],"occupied_openings":[]}],
            "void_cells":[[0,-1]]}]
        })).unwrap()
    }
    #[test]
    fn status_and_use_bind_the_same_revision() {
        let mut r = input();
        let ready = identity(&r).unwrap();
        r.levels[0].regions[0].function = "study".into();
        assert_ne!(ready, identity(&r).unwrap());
        r.status = "needs_review".into();
        assert_ne!(ready, identity(&r).unwrap());
        r.status = "unassigned".into();
        assert!(identity(&r).is_err());
        r.levels.clear();
        assert!(identity(&r).is_ok());
        r.status = "unknown".into();
        assert!(identity(&r).is_err());
    }
    #[test]
    fn exact_cells_void_and_occupied_openings() {
        let mut r = input();
        let mut g = Grid::empty([-1, 0, -1, 1, 4, 1]);
        assert!(validate(&r, &g).is_ok());
        g.put([1, 2, 0], "minecraft:glass").unwrap();
        assert!(
            validate(&r, &g)
                .err()
                .unwrap()
                .contains("occupied_openings")
        );
        r.levels[0].boundaries[0].occupied_openings.push([1, 2, 0]);
        let mut openings = validate(&r, &g).unwrap();
        for &[x, z] in &r.levels[0].regions[0].cells {
            for y in [0, 4] {
                g.put([x, y, z], "minecraft:stone").unwrap();
            }
        }
        let (mask, _) = plan(&r, &g, &mut openings).unwrap();
        assert_eq!(mask.rooms[0].1.len(), 3);
        assert!(mask.contains([-1, 1, -1]));
        assert!(!mask.contains([0, 1, -1]));
        assert!(!mask.contains([-1, 0, -1]));
        r.levels[0].void_cells.push([-1, 0]);
        assert!(validate(&r, &g).is_err());
        r.levels[0].void_cells.clear();
        r.levels[0].boundaries[0].adjacent.push("missing".into());
        assert!(validate(&r, &g).is_err());
    }
}
