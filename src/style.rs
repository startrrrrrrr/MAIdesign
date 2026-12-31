//! Dot acceptance. Structural checks are hard gates. Material proxies are reported
//! separately from the visual observations that only the reviewer can supply.
use crate::{
    Design, P, Res, Shell, inside,
    layout::{self, Cells, Room, neighbors},
    read_json,
    schem::{Grid, air, solid},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Quality {
    /// First standing cell inside the entrance or on the connected entry veranda.
    pub entry: P,
    /// Namespaces confirmed by the target client. Never download a mod to fill a gap.
    pub mods: BTreeSet<String>,
}
pub fn neutral(t: &str) -> bool {
    matches!(
        t,
        "public"
            | "公共服务"
            | "office"
            | "办公"
            | "research"
            | "研究所"
            | "pokecenter"
            | "宝可梦中心"
            | "gym"
            | "道馆"
    )
}
pub fn service(t: &str) -> bool {
    matches!(
        t,
        "public"
            | "公共服务"
            | "shop"
            | "商店"
            | "hotel"
            | "酒店"
            | "homestay"
            | "民宿"
            | "gym"
            | "道馆"
            | "pokecenter"
            | "宝可梦中心"
            | "research"
            | "研究所"
    )
}
pub fn home(t: &str) -> bool {
    matches!(t, "residential" | "住宅" | "courtyard" | "古风院落")
}
fn palette(t: &str) -> (&'static str, &'static str, &'static str, f64, f64) {
    match t {
        "research" | "研究所" | "pokecenter" | "宝可梦中心" => (
            "clinical",
            "洁净米白、青色导向、冷静明亮的工作光",
            "white_carpet",
            0.055,
            0.42,
        ),
        "gym" | "道馆" => (
            "athletic",
            "深色石材、明晰对比与开阔训练面",
            "orange_carpet",
            0.04,
            0.42,
        ),
        "office" | "办公" | "public" | "公共服务" => (
            "public",
            "浅木石与暖灰、中性功能照明",
            "light_gray_carpet",
            0.055,
            0.46,
        ),
        "courtyard" | "古风院落" => (
            "timber",
            "沉稳木石、素墙、深木边框与暖灯",
            "brown_carpet",
            0.07,
            0.50,
        ),
        "shop" | "商店" => (
            "retail",
            "浅木基底、展示焦点、暖色迎客区",
            "red_carpet",
            0.08,
            0.50,
        ),
        "hotel" | "酒店" | "homestay" | "民宿" => (
            "hospitality",
            "温润木色、浅米织物、柔和暖灯与迎宾缓冲",
            "white_carpet",
            0.09,
            0.56,
        ),
        "cafe" | "咖啡馆" => (
            "tea",
            "橡木与陶色、桌面植物、亲切暖光",
            "brown_carpet",
            0.10,
            0.56,
        ),
        _ => (
            "home",
            "暖木与米白、低反差大面、局部绿植、暖色吊灯",
            "brown_carpet",
            0.085,
            0.54,
        ),
    }
}
pub fn intent(t: &str) -> Res<Value> {
    layout::missing(t, &[])?;
    let (name, description, ..) = palette(t);
    Ok(
        json!({"profile":name,"intent":description,"fixture_family":if neutral(t){"neutral"}else{"warm"},"palette":crate::aesthetic::palette(t),"density_bounds":[0.30,0.45],"density_basis":"floor model footprints only"}),
    )
}
fn name(s: &str) -> &str {
    s.split('[').next().unwrap_or("")
}
pub fn known_mod(s: &str) -> bool {
    crate::aesthetic::is_doll(s) || matches!(name(s), "cobblemon:pc" | "cobblemon:healing_machine")
}
fn base(p: P) -> P {
    [p[0], p[1] - 1, p[2]]
}
fn point(v: &Value) -> Res<P> {
    serde_json::from_value(v.clone()).map_err(|e| e.to_string())
}
fn text<'a>(v: &'a Value, k: &str) -> Res<&'a str> {
    v[k].as_str().ok_or_else(|| format!("missing {k}"))
}
fn clear(g: &Grid, p: P) -> bool {
    let b = g.get(p);
    g.mask.soft(p)
        || !g.mask.contains(&p)
            && (air(b) || b.contains("_carpet") || b.contains("_door[") && !b.contains("iron_door"))
}
pub fn stand(g: &Grid, p: P) -> bool {
    let floor = g.get(base(p));
    inside(g.b, p)
        && inside(g.b, [p[0], p[1] + 1, p[2]])
        && (solid(floor) || floor.contains("_stairs[") && !floor.contains("half=top"))
        && clear(g, p)
        && clear(g, [p[0], p[1] + 1, p[2]])
}
pub fn wall(g: &Grid, p: P) -> bool {
    let spec = g.get(p);
    inside(g.b, p)
        && solid(spec)
        && ![
            "glass", "door", "slab", "fence", "wall[", "leaves", "water", "stairs",
        ]
        .iter()
        .any(|k| spec.contains(k))
}
pub fn supported(s: &Shell, g: &Grid, p: P, op: &Value) -> Res<bool> {
    if crate::aesthetic::is_doll(op["block"].as_str().unwrap_or("")) {
        return Ok(g.get(base(p)).starts_with("immersive_furniture:"));
    }
    if op["metadata"]["layer"] == "pc_upper" {
        return Ok(
            g.get(base(p)).starts_with("cobblemon:pc[") && g.get(base(p)).contains("part=bottom")
        );
    }
    Ok(inside(g.b, base(p)) && solid(s.grid.get(base(p))))
}
pub fn eligible_pc(t: &str) -> bool {
    matches!(t, "study" | "reading" | "sleep" | "care" | "counter")
}
pub fn eligible_heal(t: &str) -> bool {
    matches!(t, "care" | "counter")
}
pub fn beside_door(s: &Shell, p: P) -> bool {
    let [x, y, z] = p;
    neighbors([x, y, z])
        .iter()
        .any(|&v| s.grid.get(v).contains("_door"))
}

pub(crate) struct Routes {
    pub lanes: Cells,
    pub steps: BTreeMap<P, usize>,
    pub parent: BTreeMap<P, P>,
}
// Doorway cells can bridge adjacent room masks. Outside terrain and furniture
// cannot serve as detours. A storey change needs a real stair in the shell.
fn paths(s: &Shell, g: &Grid, rooms: &[Room], entry: P, targets: &Cells) -> Res<Routes> {
    let mut nodes = Cells::new();
    for r in rooms {
        for &p in &r.cells {
            if stand(g, p) {
                nodes.insert(p);
            }
            for n in neighbors(p) {
                let doorway = n == entry
                    || crate::rugs::door(s, n)
                    || s.openings.iter().any(|o| {
                        matches!(o.kind.as_str(), "door" | "arch" | "doorway")
                            && inside(o.bounds, n)
                    });
                let opposite = [2 * n[0] - p[0], n[1], 2 * n[2] - p[2]];
                let between_rooms = rooms
                    .iter()
                    .any(|other| other.id != r.id && other.cells.contains(&opposite));
                if (doorway
                    || !inside(r.b, n) && between_rooms
                    || inside(r.b, n)
                        && !r.cells.contains(&n)
                        && !air(s.grid.get([n[0], n[1] + 2, n[2]])))
                    && stand(&s.grid, n)
                    && stand(g, n)
                {
                    nodes.insert(n);
                }
            }
        }
    }
    let inside_route = |p: P| {
        rooms.iter().any(|r| {
            r.b[1] == p[1]
                && p[0] >= r.b[0] - 1
                && p[0] <= r.b[3] + 1
                && p[2] >= r.b[2] - 1
                && p[2] <= r.b[5] + 1
        })
    };
    if !nodes.contains(&entry) || !inside_route(entry) {
        return Err(format!("invalid entrance standing cell {entry:?}"));
    }
    // Landings may be outside every room rectangle. Only add the
    // standable floor within a declared shaft at a real storey level.
    // The declaration cannot create vertical links. Those still need
    // a bottom stair in the correct direction plus riser headroom.
    let shafts = s
        .openings
        .iter()
        .filter(|o| o.kind == "stairwell")
        .collect::<Vec<_>>();
    let levels = rooms.iter().map(|r| r.b[1]).collect::<BTreeSet<_>>();
    for shaft in &shafts {
        let [x, y, z, a, h, b] = shaft.bounds;
        for &level in levels.range(y..=h) {
            for u in x..=a {
                for v in z..=b {
                    let p = [u, level, v];
                    if stand(&s.grid, p) && stand(g, p) {
                        nodes.insert(p);
                    }
                }
            }
        }
    }
    for [x, y, z] in s
        .grid
        .coords()
        .filter(|&p| s.grid.get(p).contains("_stairs[") && !s.grid.get(p).contains("half=top"))
    {
        let p = [x, y + 1, z];
        let shaft = shafts
            .iter()
            .any(|o| inside(o.bounds, p) || inside(o.bounds, [x, y, z]));
        let internal = rooms
            .iter()
            .any(|r| inside(r.b, p) || inside(r.b, [x, y, z]));
        if (!shaft && !internal) || !stand(&s.grid, p) || !stand(g, p) {
            continue;
        }
        nodes.insert(p);
        for n in neighbors(p) {
            for d in [0, -1] {
                let target = [n[0], n[1] + d, n[2]];
                if inside_route(target)
                    && stand(&s.grid, target)
                    && stand(g, target)
                    && (rooms.iter().any(|r| r.cells.contains(&target))
                        || crate::rugs::door(s, target))
                {
                    nodes.insert(target);
                }
            }
        }
    }
    let mut steps = BTreeMap::from([(entry, 0usize)]);
    let mut parent = BTreeMap::from([(entry, entry)]);
    let mut queue = VecDeque::from([entry]);
    while let Some(p) = queue.pop_front() {
        for [x, y, z] in neighbors(p) {
            for dy in [0, 1, -1] {
                let n = [x, y + dy, z];
                if parent.contains_key(&n) || !nodes.contains(&n) {
                    continue;
                }
                if dy != 0 {
                    let (lo, hi) = if dy == 1 { (p, n) } else { (n, p) };
                    let stair = s.grid.get(base(hi));
                    let dir = match (hi[0] - lo[0], hi[2] - lo[2]) {
                        (1, 0) => "east",
                        (-1, 0) => "west",
                        (0, 1) => "south",
                        _ => "north",
                    };
                    if !stair.contains("_stairs[")
                        || stair.contains("half=top")
                        || !stair.contains(&format!("facing={dir}"))
                        || !clear(g, [lo[0], lo[1] + 2, lo[2]])
                    {
                        continue;
                    }
                }
                queue.push_back(n);
                parent.insert(n, p);
                steps.insert(n, steps[&p] + 1);
            }
        }
    }
    let mut lanes = Cells::new();
    for &dest in targets {
        if !parent.contains_key(&dest) {
            return Err(format!("unreachable use position {dest:?} from {entry:?}"));
        }
        let mut p = dest;
        while lanes.insert(p) && p != entry {
            p = parent[&p]
        }
    }
    for r in rooms {
        for p in &r.cells {
            if stand(g, *p) && !parent.contains_key(p) {
                return Err(format!("{} disconnected space {p:?}", r.id));
            }
        }
    }
    Ok(Routes {
        lanes,
        steps,
        parent,
    })
}
pub fn largest_blank(cells: &Cells, used: &Cells, lanes: &Cells) -> usize {
    let mut size = BTreeMap::new();
    let mut best = 0;
    for &p @ [x, y, z] in cells {
        if used.contains(&p) || lanes.contains(&p) {
            continue;
        }
        let v = 1 + [[x - 1, y, z], [x, y, z - 1], [x - 1, y, z - 1]]
            .iter()
            .map(|k| *size.get(k).unwrap_or(&0))
            .min()
            .unwrap_or(0);
        size.insert(p, v);
        best = best.max(v)
    }
    best
}
fn finish_materials(s: &Shell, r: &Room) -> Value {
    let mut counts = BTreeMap::<String, usize>::new();
    let mut edges = 0;
    let mut switches = 0;
    let mut walls = 0;
    let mut busy = 0;
    for &p in &r.cells {
        let material = name(s.grid.get(base(p)));
        *counts.entry(material.to_owned()).or_default() += 1;
        for n in neighbors(p) {
            if r.cells.contains(&n) {
                edges += 1;
                if name(s.grid.get(base(n))) != material {
                    switches += 1
                }
            } else if !inside(r.b, n) {
                for y in r.b[1]..r.b[4] {
                    let q = [n[0], y, n[2]];
                    if !wall(&s.grid, q) {
                        continue;
                    }
                    walls += 1;
                    let block = s.grid.get(q);
                    if [
                        "ore",
                        "bookshelf",
                        "glazed",
                        "mosaic",
                        "chiseled",
                        "pattern",
                        "mossy",
                    ]
                    .iter()
                    .any(|v| block.contains(v))
                    {
                        busy += 1
                    }
                }
            }
        }
    }
    let transition = switches as f64 / edges.max(1) as f64;
    let wall_detail = busy as f64 / walls.max(1) as f64;
    json!({"floor_materials":counts,"floor_transition_ratio":transition,"busy_wall_ratio":wall_detail,
        "review_texture_noise":transition>0.42||wall_detail>0.30})
}
pub fn audit(s: &Shell, d: &Design, result: &Path, raw: &[u8]) -> Res<Value> {
    let q = d
        .quality
        .as_ref()
        .ok_or("Dot delivery requires quality.entry and quality.mods")?;
    let rooms = layout::plan(s, &d.building_type, &d.rooms)?;
    let interior = read_json(&result.join("interior/interior.patch.json"))?;
    let lighting = read_json(&result.join("lighting/lighting.patch.json"))?;
    let plan = read_json(&result.join("interior/interior_plan.json"))?;
    let audit = read_json(&result.join("interior/interior_audit.json"))?;
    let groups = audit["groups"]
        .as_array()
        .ok_or("missing furniture rating groups")?;
    let lights = read_json(&result.join("lighting/lighting_plan.json"))?;
    let g = crate::apply(s, &[("interior", &interior), ("lighting", &lighting)])?;
    let light_audit = read_json(&result.join("lighting/lighting_audit.json"))?;
    let facts = g.mask.report();
    if audit["geometry"] != facts || light_audit["geometry"] != facts {
        return Err("L0 interior, illumination and final geometry disagree".into());
    }
    let mut final_grid = Grid::load(raw)?;
    final_grid.align(s.grid.b)?;
    if g.encode()? != raw || final_grid.offset != s.grid.offset {
        return Err("final payload/offset changed after composition".into());
    }
    let mut writes = Cells::new();
    let mut all_layers = BTreeSet::new();
    let mut visible = BTreeMap::<String, usize>::new();
    let mut used = BTreeMap::<String, Cells>::new();
    let mut operations = BTreeMap::new();
    let mut targets = Cells::new();
    let mut facilities = vec![];
    let mut accents = BTreeMap::<String, usize>::new();
    let mut pieces = BTreeMap::<String, Vec<&str>>::new();
    let mut catalog = BTreeMap::<String, BTreeMap<String, usize>>::new();
    let mut distinct_models = BTreeMap::new();
    let mut actual = final_grid.furniture_entities()?;
    for (p, original) in s.grid.furniture_entities()? {
        if actual.remove(&p) != Some(original) {
            return Err(format!("pre-existing furniture changed at {p:?}"));
        }
    }
    let mut roots = 0usize;
    let mut proxy_count = 0usize;
    let mut mandatory = BTreeSet::new();
    for (patch, fixture) in [(&interior, false), (&lighting, true)] {
        for op in patch["operations"].as_array().ok_or("missing operations")? {
            let m = &op["metadata"];
            let id = text(m, "zone")?;
            let (r, z) = rooms
                .iter()
                .find_map(|r| r.zones.iter().find(|z| z.id == id).map(|z| (r, z)))
                .ok_or_else(|| format!("unknown zone {id}"))?;
            let p = point(&op["position"])?;
            let floor = [p[0], z.b[1], p[2]];
            let block = text(op, "block")?;
            if !inside(z.b, p)
                || !z.cells.contains(&floor)
                || !writes.insert(p)
                || g.get(p) != block
                || !s.writable(p)
            {
                return Err(format!(
                    "outside zone, wrong block or conflicting write {id} {p:?}"
                ));
            }
            let ns = block.split(':').next().unwrap();
            if ns != "minecraft" && !q.mods.contains(ns) {
                return Err(format!("undeclared mod {ns}"));
            }
            if let Some(pane) = crate::space::window(s, p) {
                return Err(format!(
                    "L1 {id}: {block} at {p:?} obstructs glazing {pane:?}"
                ));
            }
            if fixture {
                let family = if d.lighting.level == 15 && neutral(&d.building_type) {
                    "minecraft:sea_lantern"
                } else if d.lighting.level == 10 {
                    "minecraft:soul_lantern"
                } else if d.lighting.level == 15 {
                    "minecraft:lantern"
                } else {
                    "minecraft:light"
                };
                if name(block) != family {
                    return Err(format!("wrong fixture family for {id}"));
                }
                all_layers.insert("ceiling");
                *visible.entry(id.into()).or_default() += 1;
                continue;
            }
            if text(m, "room")? != r.id {
                return Err(format!("room mismatch at {p:?}"));
            }
            if operations.insert(text(op, "op_id")?, id).is_some() {
                return Err("duplicate interior operation identifier".into());
            }
            let layer = text(m, "layer")?;
            if block.starts_with(crate::media::PROXY) {
                proxy_count += 1;
                continue;
            }
            if block.starts_with(crate::media::MAIN) {
                let (asset, n) = crate::media::model(op)?;
                let key = text(&m["model"], "key")?;
                if matches!(crate::scenes::family(key), "bed" | "seating" | "table")
                    && let Some(previous) = distinct_models.insert(&asset.sha256, &r.id)
                    && previous != &r.id
                {
                    return Err(format!(
                        "{} and {} repeat the same model {key}",
                        previous, r.id
                    ));
                }

                let data = actual
                    .remove(&p)
                    .ok_or_else(|| format!("no embedded Immersive Furniture at {p:?}"))?;
                if data
                    .get("Furniture")
                    .and_then(crate::nbt::NbtVal::as_compound)
                    != Some(&crate::aesthetic::recolor(asset.fields()?, &m["palette"])?)
                    || ["SubOffsetX", "SubOffsetY", "SubOffsetZ"]
                        .iter()
                        .enumerate()
                        .any(|(i, k)| {
                            data.get(*k).and_then(crate::nbt::NbtVal::as_i32)
                                != Some([8, asset.lift, 8][i])
                        })
                {
                    return Err(format!("incomplete or altered {} at {p:?}", asset.name));
                }
                roots += 1;
                all_layers.insert(layer);
                *catalog
                    .entry(r.id.clone())
                    .or_default()
                    .entry(asset.name.clone())
                    .or_default() += 1;
                if (layer == "wall" || layer == "tabletop")
                    && !matches!(crate::scenes::family(key), "door" | "curtain")
                {
                    *accents.entry(id.into()).or_default() += 1;
                }
                if layer == "floor" && crate::scenes::substantial(key) {
                    pieces.entry(id.into()).or_default().push(key);
                }
                for loc in asset.volume(p, n) {
                    let ground = [loc[0], z.b[1], loc[2]];
                    if !inside(z.b, loc) || !z.cells.contains(&ground) {
                        return Err(format!("model extends out of {id} at {loc:?}"));
                    }
                    if layer == "floor"
                        && crate::scenes::substantial(key)
                        && loc == ground
                        && !asset.soft(p, n, loc)
                    {
                        used.entry(id.into()).or_default().insert(ground);
                    }
                }
                continue;
            }
            if !known_mod(block) {
                return Err(format!("non-Immersive furniture rejected in {id}: {block}"));
            }
            if matches!(text(m, "role")?, "trainer_pc" | "healer") {
                let pc = name(block) == "cobblemon:pc";
                mandatory.insert(if pc { "pc" } else { "heal" });
                if (pc && !eligible_pc(&z.kind)) || (!pc && !eligible_heal(&z.kind)) {
                    return Err(format!("misplaced service facility in {id}"));
                }
                let f = ["north", "east", "south", "west"]
                    .iter()
                    .position(|v| block.contains(&format!("facing={v}")))
                    .ok_or("missing facing")?;
                let (dx, dz) = layout::turn(0, -1, f);
                let access = [p[0] + dx, p[1], p[2] + dz];
                if !z.cells.contains(&access) || !stand(&g, access) {
                    return Err(format!("blocked interaction face at {p:?}"));
                }
                if pc && !g.get([p[0], p[1] + 1, p[2]]).contains("part=top") {
                    return Err("incomplete PC".into());
                }
                targets.insert(access);
                facilities.push(json!({"block":block,"zone":id,"front":access}));
            }
        }
    }
    for p in s.grid.coords() {
        if !writes.contains(&p) && final_grid.get(p) != s.grid.get(p) {
            return Err(format!("unowned edit to the building at {p:?}"));
        }
    }
    for z in plan["furniture_zones"].as_array().ok_or("no zones")? {
        let id = text(z, "zone_id")?;
        for op in z["operation_ids"]
            .as_array()
            .ok_or("missing operation list")?
        {
            if operations.remove(op.as_str().ok_or("bad op id")?) != Some(id) {
                return Err(format!("misattributed group {id}"));
            }
        }
        for p in z["access"].as_array().ok_or("missing access list")? {
            targets.insert(point(p)?);
        }
    }
    if actual
        .keys()
        .any(|&p| !s.grid.get(p).starts_with(crate::media::MAIN))
    {
        return Err("untracked furniture entity in final schematic".into());
    }
    if !operations.is_empty() {
        return Err("objects outside a group".into());
    }
    let routes = paths(s, &g, &rooms, q.entry, &targets)?;
    let lanes = &routes.lanes;
    let spatial = crate::space::final_report(
        s,
        &g,
        &rooms,
        q.entry,
        interior["operations"].as_array().ok_or("missing objects")?,
        &routes,
    )?;
    let (lo, hi) = (0.30, 0.45);
    let mut aesthetics = vec![];
    for room in &rooms {
        aesthetics.push(crate::aesthetic::audit_room(
            s,
            room,
            d,
            q,
            interior["operations"].as_array().unwrap(),
            plan["furniture_zones"].as_array().unwrap(),
            &g,
        )?);
    }
    let mut zones = vec![];
    let mut surfaces = vec![];
    let mut warnings = vec![];
    let reserved = crate::light::reserved(s, &rooms, &d.lighting)?;
    let thresholds = crate::rugs::thresholds(s, &rooms, Some(q.entry));
    for p in &thresholds.skipped {
        warnings.push(format!(
            "No safe threshold mat at {p:?}. Review the opening."
        ));
    }
    for room in &rooms {
        surfaces.push(json!({"room":room.id,"walkable_cells":room.cells.iter().filter(|&&p|stand(&g,p)).count(),"total_cells":room.cells.len(),"materials":finish_materials(s,room)}));
        for z in &room.zones {
            let covered = used.entry(z.id.clone()).or_default();
            let models = pieces.entry(z.id.clone()).or_default();
            let distinct = models.iter().copied().collect::<BTreeSet<_>>().len();
            let (minimum, variety, coverage, details) = crate::furniture::quotas(z.cells.len());
            let fraction = covered.len() as f64 / z.cells.len() as f64;
            let clear = z.cells.iter().filter(|&&p| stand(&g, p)).count();
            let limits = crate::scenes::bounds(&z.kind);
            if !crate::scenes::in_range(&z.kind, clear, z.cells.len()) {
                return Err(format!(
                    "{}: walkable {}/{} cells, required {}–{}%",
                    z.id,
                    clear,
                    z.cells.len(),
                    limits[0],
                    limits[1]
                ));
            }
            let density = (z.cells.len() - clear) as f64 / z.cells.len() as f64;
            let [x, z0] = layout::center(z.b);
            let near_center = covered
                .iter()
                .any(|p| (2 * p[0] - x).abs() <= 3 && (2 * p[2] - z0).abs() <= 3);
            let blank = largest_blank(&z.cells, covered, lanes);
            let accent = accents.get(&z.id).copied().unwrap_or(0);
            if z.kind != "circulation" {
                let centered = near_center || z.kind == "training";
                if !centered
                    || fraction < lo
                    || fraction > hi
                    || density > 0.45
                    || covered.len() < coverage
                    || models.len() < minimum
                    || distinct < variety
                    || accent < details
                    || blank >= 5
                {
                    return Err(format!(
                        "{} sparse or obstructed: {} floor models (min {minimum}), {distinct} kinds (min {variety}), {accent} raised details (min {details}), {:.1}% physical coverage, largest unused square {blank}, focal {centered}",
                        z.id,
                        models.len(),
                        100. * fraction
                    ));
                }
            } else if density > 0.12 {
                return Err(format!("{} obstructs a transition", z.id));
            }
            if !visible.contains_key(&z.id) {
                return Err(format!("{} lacks ceiling lighting", z.id));
            }
            let record = plan["furniture_zones"]
                .as_array()
                .ok_or("missing zone plan")?
                .iter()
                .find(|rec| rec["zone_id"] == z.id)
                .ok_or("missing textile group plan")?;
            let rugs = crate::rugs::audit(
                z,
                interior["operations"].as_array().ok_or("missing patch")?,
                record,
                &g,
                thresholds.get(z),
            )?;
            let scene = crate::scenes::audit(
                room,
                z,
                interior["operations"]
                    .as_array()
                    .ok_or("missing interior")?,
                &g,
                &reserved,
                &d.furniture_preferences.resolve(&d.building_type, z),
            )?;
            let group = groups
                .iter()
                .find(|v| v["zone"] == z.id)
                .ok_or("missing zone ratings")?;
            if group["arrangement"] != scene["arrangement"] {
                return Err(format!(
                    "{}: layout or decor differs from installed geometry",
                    z.id
                ));
            }
            if group["bedside"] != scene["bedside"] {
                return Err(format!(
                    "{}: bedside arrangement differs from the installed geometry",
                    z.id
                ));
            }
            if group["scoring"] != scene["scoring"] || group["ratings"] != scene["ratings"] {
                return Err(format!(
                    "{}: actual model ratings differ from the furniture plan",
                    z.id
                ));
            }
            zones.push(json!({"zone":z.id,"room":room.id,"rejection_reasons":group["rejection_reasons"],"scene":scene,"rugs":rugs,"floor_pieces":models.len(),"model_types":distinct,"floor_models":models,"coverage":fraction,"walkable_cells":clear,"total_cells":z.cells.len(),"walkable_percent":100.0*clear as f64/z.cells.len() as f64,"walkable_bounds":limits,"blocked_fraction":density,"central_focus":near_center,"largest_unassigned_square":blank,"elevated_accents":accent}));
        }
    }
    let room_decor = crate::decor::by_room(&zones);
    if room_decor != audit["room_decor"] {
        return Err("decor summary differs from the installed rooms".into());
    }
    for key in ["floor", "tabletop", "ceiling"] {
        if !all_layers.contains(key) {
            return Err(format!("missing furnishing layer {key}"));
        }
    }
    if !all_layers.contains("wall") {
        return Err(
            "no supported Immersive wall decor. Provide a clear two-block wall segment".into(),
        );
    }
    if q.mods.contains("cobblemon") {
        if (home(&d.building_type)
            || matches!(
                d.building_type.as_str(),
                "research" | "研究所" | "pokecenter" | "宝可梦中心" | "public" | "公共服务"
            ))
            && !mandatory.contains("pc")
        {
            return Err("missing trainer PC".into());
        }
        if service(&d.building_type) && !mandatory.contains("heal") {
            return Err("missing healing machine".into());
        }
    }
    for surface in &surfaces {
        if surface["materials"]["review_texture_noise"] == true {
            warnings.push(format!(
                "{}: review broad surface contrast",
                surface["room"]
            ));
        }
    }
    let planes = lights["coverage"]["planes"]
        .as_array()
        .ok_or("missing lighting coverage")?;
    if planes.iter().any(|v| v["pairs"].as_u64().unwrap_or(0) == 0) {
        return Err("symmetry has no paired samples on a plane".into());
    }
    Ok(
        json!({"space":spatial,"style":intent(&d.building_type)?,"art_director_review":warnings,"routes":{"entry":q.entry,"path_cells":lanes.len(),"reachable_use_positions":targets.len()},
        "room_decor":room_decor,"aesthetics":aesthetics,"immersive_entities":roots,"proxy_blocks":proxy_count,"furniture_by_room":catalog,"vanilla_furniture":0,"facilities":facilities,"layers":all_layers,"zones":zones,"surfaces":surfaces,"planes":planes,"preserved_structure":true}),
    )
}

#[cfg(test)]
mod landing_tests {
    use super::*;
    use crate::contract::Volume;
    #[test]
    fn external_landing_needs_shaft_direction_and_clear_head() {
        let a = [6, 1, 1];
        let b = [6, 3, 4];
        let room = |p: P, name: &str| Room {
            id: name.into(),
            kind: "study".into(),
            level: 0,
            cells: Cells::from([p]),
            zones: vec![],
            b: [p[0], p[1], p[2], p[0], p[1] + 2, p[2]],
        };
        let rooms = [room(a, "a"), room(b, "b")];
        let mut s = Shell {
            grid: Grid::empty([0, 0, 0, 8, 6, 6]),
            manifest: Value::Null,
            openings: vec![],
            protected: vec![],
            reserved: vec![],
            anchors: vec![],
        };
        for [_, y, z] in [a, b] {
            for x in 3..=6 {
                s.grid.put([x, y - 1, z], "minecraft:stone").unwrap();
            }
            s.openings.push(Volume {
                kind: "door".into(),
                bounds: [5, y, z, 5, y + 1, z],
                volume_id: None,
            });
        }
        let stair = "minecraft:oak_stairs[facing=south,half=bottom]";
        for i in 0..2 {
            s.grid.put([3, i + 1, i + 2], stair).unwrap();
        }
        let route = |s: &Shell| paths(s, &s.grid, &rooms, a, &Cells::from([b]));
        assert!(route(&s).is_err());
        s.openings.push(Volume {
            kind: "stairwell".into(),
            bounds: [3, 1, 1, 4, 5, 4],
            volume_id: None,
        });
        assert_eq!(route(&s).unwrap().steps[&b], 9);
        s.grid.put([3, 3, 1], "minecraft:stone").unwrap();
        assert!(route(&s).is_err());
        s.grid.put([3, 3, 1], "minecraft:air").unwrap();
        s.grid
            .put([3, 2, 3], "minecraft:oak_stairs[facing=north,half=bottom]")
            .unwrap();
        assert!(route(&s).is_err());
        s.grid.put([3, 2, 3], "minecraft:air").unwrap();
        assert!(route(&s).is_err());
    }
}

#[cfg(test)]
mod entrance_test {
    use super::*;
    #[test]
    fn two_clear_cells_inside_the_room_are_a_valid_entry() {
        let b = [0, 0, 0, 3, 5, 2];
        let mut g = Grid::empty(b);
        for x in 0..=3 {
            g.put([x, 0, 1], "minecraft:stone").unwrap();
        }
        let entry = [1, 1, 1];
        g.put([1, 3, 1], "minecraft:stone").unwrap();
        let mut s = Shell {
            grid: g,
            manifest: Value::Null,
            anchors: vec![],
            protected: vec![],
            reserved: vec![],
            openings: vec![],
        };
        let rooms = [Room {
            id: "r".into(),
            kind: "study".into(),
            level: 0,
            b: [0, 1, 0, 3, 4, 2],
            cells: Cells::from([[2, 1, 1], [3, 1, 1]]),
            zones: vec![],
        }];
        let targets = Cells::from([[3, 1, 1]]);
        assert!(paths(&s, &s.grid, &rooms, entry, &targets).is_ok());
        s.grid.put([1, 2, 1], "minecraft:stone").unwrap();
        assert!(paths(&s, &s.grid, &rooms, entry, &targets).is_err());
    }
}
