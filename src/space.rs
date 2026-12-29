//! Space facts have one interpretation for proposals, final audits and Dot.
//! The zone plan contains intentions. Witnesses come from the actual geometry.
use crate::{
    P, Res, Shell, inside,
    layout::{self, Cells, Room, Zone, distance, neighbors},
    media::{self, plus, rot},
    nbt::NbtVal as V,
    scenes,
    schem::{Grid, air},
    style,
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

fn glazing(s: &Shell, p: P) -> bool {
    s.grid.get(p).contains("glass")
        || s.openings.iter().any(|o| {
            matches!(o.kind.as_str(), "window" | "skylight" | "glazing") && inside(o.bounds, p)
        })
}
// Keep the aperture clear at its actual height. A sill below the glazing
// does not make a tall counter, splashback or hanging object acceptable.
pub fn window(s: &Shell, p: P) -> Option<P> {
    if glazing(s, p) {
        return Some(p);
    }
    for dir in [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]] {
        let first = plus(p, dir);
        if glazing(s, first) {
            return Some(first);
        }
        let second = plus(first, dir);
        if air(s.grid.get(first)) && glazing(s, second) {
            return Some(second);
        }
    }
    None
}
pub fn storage(k: &str) -> bool {
    matches!(
        scenes::family(k),
        "wardrobe"
            | "books"
            | "tower"
            | "sideboard"
            | "larder"
            | "console"
            | "display"
            | "kit_rack"
            | "fridge"
    ) || matches!(crate::library::base(k), "record_rack" | "wash_unit")
}
#[derive(Clone, Copy)]
pub struct Piece<'a> {
    pub key: &'a str,
    pub p: P,
    pub n: usize,
}
impl<'a> Piece<'a> {
    pub fn new(key: &'a str, p: P, n: usize) -> Self {
        Self { key, p, n }
    }
    pub fn centered(key: &'a str, c: P, n: usize) -> Self {
        let [w, _, d] = media::get(key).map_or([1, 1, 1], |a| a.size);
        Self::new(key, plus(c, rot([-((w - 1) / 2), 0, -((d - 1) / 2)], n)), n)
    }
    fn size(self) -> P {
        media::get(self.key).map_or([1, if self.key == "pc" { 2 } else { 1 }, 1], |a| a.size)
    }
    fn layer(self) -> &'static str {
        media::get(self.key).map_or(
            if self.key == "doll" {
                "tabletop"
            } else {
                "equipment"
            },
            |m| m.layer.as_str(),
        )
    }
    fn at(self, x: i32, y: i32, z: i32) -> P {
        plus(self.p, rot([x, y, z], self.n))
    }
    fn footprint(self, y: i32) -> Cells {
        let [w, _, d] = self.size();
        let mut cells = Cells::new();
        let model = media::get(self.key).ok();
        for x in 0..w {
            for z in 0..d {
                let mut p = self.at(x, 0, z);
                if model.is_some_and(|m| m.table_on_rug && m.soft(self.p, self.n, p)) {
                    continue;
                }
                p[1] = y;
                cells.insert(p);
            }
        }
        cells
    }
    fn decor(self) -> bool {
        matches!(self.layer(), "tabletop" | "wall" | "ceiling")
            || scenes::feature(self.key).is_some()
            || matches!(
                scenes::family(self.key),
                "plant" | "display" | "basket" | "blankets" | "rack"
            )
    }
    fn frontage(self) -> bool {
        storage(self.key)
            || matches!(
                scenes::family(self.key),
                "fridge"
                    | "oven"
                    | "sink"
                    | "shower"
                    | "wc"
                    | "seating"
                    | "armchair"
                    | "settee"
                    | "sofa"
                    | "tv"
                    | "island"
                    | "table"
                    | "pc"
                    | "healer"
                    | "upright_piano"
                    | "aquarium"
                    | "hearth"
            )
    }
    // A high cupboard cannot use a virtual split between zones as a wall.
    pub fn backing(self, g: &Grid) -> u8 {
        let [w, h, d] = self.size();
        let backed = |x, z| (0..h).all(|y| style::wall(g, self.at(x, y, z)));
        if (0..w).all(|x| backed(x, d)) {
            return 0;
        }
        if (0..w).any(|x| backed(x, d)) {
            return 1;
        }
        if (0..d).any(|z| backed(-1, z) || backed(w, z)) {
            return 2;
        }
        if (0..w).all(|x| backed(x, d + 1) && air(g.get(self.at(x, 0, d)))) {
            return 3;
        }
        4
    }
    pub fn access(self, walk: &Cells, y: i32) -> Option<P> {
        let base = self.footprint(y);
        let mut choices = Cells::new();
        for &p in &base {
            if matches!(self.layer(), "rug" | "ceiling" | "wall") && walk.contains(&p) {
                choices.insert(p);
            }
            if self.frontage() || self.layer() == "wall" {
                let v = plus(p, rot([0, 0, -1], self.n));
                if !base.contains(&v) && walk.contains(&v) {
                    choices.insert(v);
                }
            } else {
                choices.extend(
                    neighbors(p)
                        .into_iter()
                        .filter(|v| walk.contains(v) && !base.contains(v)),
                );
            }
        }
        if matches!(scenes::family(self.key), "fridge" | "upright_piano")
            && choices.len() < self.size()[0] as usize
        {
            return None;
        }
        choices.into_iter().min_by_key(|&p| distance(p, self.p))
    }
    fn over_support(self, y: i32) -> bool {
        self.layer() == "tabletop" || self.layer() == "wall" && self.p[1] >= y + 2
    }
}

#[derive(Clone, Default)]
pub struct Intent {
    pub activity: Cells,
    pub through: Cells,
    pub portals: Cells,
    pub windows: Cells,
}
impl Intent {
    pub fn derive(s: &Shell, z: &Zone, entry: Option<P>) -> Self {
        let mut portals = entry.map_or_else(Cells::new, |e| crate::rugs::portals(s, z, e));
        let mut windows = Cells::new();
        for &p in &z.cells {
            if neighbors(p).iter().any(|&v| {
                crate::rugs::door(s, v)
                    || s.openings.iter().any(|o| {
                        matches!(o.kind.as_str(), "arch" | "doorway") && inside(o.bounds, v)
                    })
            }) {
                portals.insert(p);
            }
            for y in z.b[1]..=z.b[4] {
                let v = [p[0], y, p[2]];
                if window(s, v).is_some() {
                    windows.insert(v);
                }
            }
        }
        let mut through = portals.clone();
        // Only connect real entrances. The route used for final acceptance is
        // separately recomputed from the furnished building and the stair graph.
        if let Some(&root) = portals.iter().next() {
            let mut parent = BTreeMap::from([(root, root)]);
            let mut queue = VecDeque::from([root]);
            while let Some(p) = queue.pop_front() {
                for v in neighbors(p) {
                    if z.cells.contains(&v) && !parent.contains_key(&v) {
                        parent.insert(v, p);
                        queue.push_back(v);
                    }
                }
            }
            for &dest in &portals {
                let mut v = dest;
                while let Some(&prev) = parent.get(&v) {
                    if prev == v {
                        break;
                    }
                    through.insert(prev);
                    v = prev;
                }
            }
        }
        let mut activity = Cells::new();
        if z.kind == "training" {
            let [x, k] = layout::center(z.b);
            let c = [x.div_euclid(2), z.b[1], k.div_euclid(2)];
            let radius = i32::from((z.b[3] - z.b[0]).min(z.b[5] - z.b[2]) >= 4);
            for &p in &z.cells {
                if (p[0] - c[0]).abs() <= radius && (p[2] - c[2]).abs() <= radius {
                    activity.insert(p);
                }
            }
        }
        Self {
            activity,
            through,
            portals,
            windows,
        }
    }
    pub fn describe(&self) -> Value {
        json!({"window_clearance":self.windows,"entrances":self.portals,"cabinet_free_route":self.through,
            "required_activity":self.activity,"activity_kind":(!self.activity.is_empty()).then_some("training")})
    }
    pub fn cabinet_ok(&self, item: Piece, g: &Grid) -> bool {
        !storage(item.key)
            || (item.backing(g) < 4 && self.through.is_disjoint(&item.footprint(item.p[1])))
    }
}
pub fn plan(s: &Shell, z: &Zone, entry: Option<P>) -> Value {
    Intent::derive(s, z, entry).describe()
}

type Vec3 = [f64; 3];
#[derive(Clone, Copy, Debug)]
struct Box3 {
    lo: Vec3,
    hi: Vec3,
}
impl Box3 {
    fn point(self) -> Vec3 {
        std::array::from_fn(|i| (self.lo[i] + self.hi[i]) * 0.5)
    }
    fn area(self) -> f64 {
        let [x, y, z] = std::array::from_fn(|i| self.hi[i] - self.lo[i]);
        x * y + x * z + y * z
    }
    fn transform(self, o: Piece) -> Self {
        // The native origin is the centre of the master block, including
        // 90° rotations of wide models that extend into negative coordinates.
        let turn = |[x, y, z]: Vec3| {
            let (mut a, mut b) = (x - 0.5, z - 0.5);
            for _ in 0..o.n {
                (a, b) = (-b, a);
            }
            [
                f64::from(o.p[0]) + 0.5 + a,
                f64::from(o.p[1]) + y,
                f64::from(o.p[2]) + 0.5 + b,
            ]
        };
        let (a, b) = (turn(self.lo), turn(self.hi));
        Self {
            lo: std::array::from_fn(|i| a[i].min(b[i])),
            hi: std::array::from_fn(|i| a[i].max(b[i])),
        }
    }
    fn blocks(self, eye: Vec3, to: Vec3) -> bool {
        let (mut enter, mut exit) = (0.00001f64, 0.99999f64);
        for i in 0..3 {
            let d = to[i] - eye[i];
            if d.abs() < 1e-9 {
                if eye[i] < self.lo[i] || eye[i] > self.hi[i] {
                    return false;
                }
            } else {
                let t = (self.lo[i] - eye[i]) / d;
                let u = (self.hi[i] - eye[i]) / d;
                enter = enter.max(t.min(u));
                exit = exit.min(t.max(u));
                if exit < enter {
                    return false;
                }
            }
        }
        true
    }
}

thread_local! {
    static MESH: RefCell<BTreeMap<String,Arc<Vec<Box3>>>>=const{RefCell::new(BTreeMap::new())};
}
fn geometry(o: Piece) -> Res<Arc<Vec<Box3>>> {
    let Ok(asset) = media::get(o.key) else {
        let [x, y, z] = o.size();
        return Ok(Arc::new(vec![Box3 {
            lo: [0.; 3],
            hi: [x as f64, y as f64, z as f64],
        }]));
    };
    MESH.with(|cache| {
        if let Some(boxes) = cache.borrow().get(&asset.sha256) {
            return Ok(boxes.clone());
        }
        let fields = asset.fields()?;
        let mut boxes = vec![];
        for element in fields["Elements"]
            .as_list()
            .ok_or("no furniture elements")?
        {
            let obj = element.as_compound().ok_or("invalid geometry")?;
            if obj.get("Type").and_then(V::as_str) != Some("element") {
                continue;
            }
            let read = |key: &str| -> Res<Vec3> {
                let mut xyz = [0.; 3];
                let values = obj
                    .get(key)
                    .and_then(V::as_list)
                    .filter(|v| v.len() == 3)
                    .ok_or("invalid model corners")?;
                for (out, v) in xyz.iter_mut().zip(values) {
                    *out = v
                        .as_f64()
                        .filter(|f| f.is_finite())
                        .ok_or("bad coordinate")?
                        / 16.;
                }
                Ok(xyz)
            };
            boxes.push(Box3 {
                lo: read("From")?,
                hi: read("To")?,
            });
        }
        if boxes.is_empty() {
            return Err(format!("{} has no visible elements", o.key));
        }
        boxes.sort_by(|a, b| b.area().total_cmp(&a.area()));
        let boxes = Arc::new(boxes);
        cache
            .borrow_mut()
            .insert(asset.sha256.clone(), boxes.clone());
        Ok(boxes)
    })
}

struct Shape<'a> {
    item: Piece<'a>,
    bounds: Box3,
    parts: Vec<Box3>,
}
impl<'a> Shape<'a> {
    fn new(item: Piece<'a>) -> Res<Self> {
        let bounds = Box3 {
            lo: [0.; 3],
            hi: item.size().map(f64::from),
        }
        .transform(item);
        let parts = geometry(item)?.iter().map(|b| b.transform(item)).collect();
        Ok(Self {
            item,
            bounds,
            parts,
        })
    }
}
fn ray_open(g: &Grid, zone: &Zone, shapes: &[Shape], id: usize, eye: Vec3, target: Vec3) -> bool {
    // Supercover the ray against the actual shell. Check all intervening
    // block cells (including edge crossings), then the native model boxes.
    let lo: [i32; 3] = std::array::from_fn(|i| eye[i].min(target[i]).floor() as i32);
    let hi: [i32; 3] = std::array::from_fn(|i| eye[i].max(target[i]).floor() as i32);
    for x in lo[0]..=hi[0] {
        for z in lo[2]..=hi[2] {
            for y in lo[1]..=hi[1] {
                let p = [x, y, z];
                if zone.cells.contains(&[x, zone.b[1], z])
                    && (air(g.get(p)) || g.get(p).contains("_carpet") || g.get(p).starts_with("minecraft:light[")
                       // These cells are tested against the shapes below, including the target itself.
                       || g.mask.contains(&p) || style::known_mod(g.get(p)))
                {
                    continue;
                }
                let block = Box3 {
                    lo: p.map(f64::from),
                    hi: p.map(|v| f64::from(v) + 1.0),
                };
                if block.blocks(eye, target) {
                    return false;
                }
            }
        }
    }
    for (i, other) in shapes.iter().enumerate() {
        if i != id
            && other.bounds.blocks(eye, target)
            && other.parts.iter().any(|b| b.blocks(eye, target))
        {
            return false;
        }
    }
    true
}
#[derive(Debug, serde::Serialize)]
struct View {
    stand: P,
    visible: usize,
    samples: usize,
}
fn visible(
    g: &Grid,
    z: &Zone,
    walk: &Cells,
    shapes: &[Shape],
    id: usize,
    reach: bool,
) -> Option<View> {
    let shape = &shapes[id];
    let o = shape.item;
    let center = shape.bounds.point();
    let front = rot([0, 0, -1], o.n);
    let directional = o.layer() == "wall"
        || scenes::feature(o.key) == Some("plush")
        || matches!(
            scenes::family(o.key),
            "tv" | "hearth" | "aquarium" | "upright_piano" | "display" | "doll"
        );
    let samples = shape.parts.len().min(5);
    let max_sq = if reach { 4.0 } else { 16.0 };
    let mut sites = vec![];
    for x in center[0].floor() as i32 - 4..=center[0].floor() as i32 + 4 {
        for k in center[2].floor() as i32 - 4..=center[2].floor() as i32 + 4 {
            let p = [x, z.b[1], k];
            let dx = f64::from(x) + 0.5 - center[0];
            let dz = f64::from(k) + 0.5 - center[2];
            let range = dx * dx + dz * dz;
            if !(1.0..=max_sq).contains(&range) || !walk.contains(&p) {
                continue;
            }
            if directional && dx * f64::from(front[0]) + dz * f64::from(front[2]) <= 0.0 {
                continue;
            }
            sites.push(((range - 4.).abs(), p));
        }
    }
    sites.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, p) in sites {
        let eye = [
            f64::from(p[0]) + 0.5,
            f64::from(p[1]) + 1.62,
            f64::from(p[2]) + 0.5,
        ];
        let visible = shape
            .parts
            .iter()
            .take(samples)
            .filter(|b| ray_open(g, z, shapes, id, eye, b.point()))
            .count();
        if visible * 2 >= samples {
            return Some(View {
                stand: p,
                visible,
                samples,
            });
        }
    }
    None
}
#[derive(serde::Serialize)]
struct Witness {
    model: String,
    master: P,
    face: &'static str,
    access: P,
    view: Option<View>,
    cabinet_backing: Option<u8>,
}
pub struct Audit {
    items: Vec<Witness>,
}
impl Audit {
    pub fn positions(&self) -> Cells {
        self.items
            .iter()
            .flat_map(|w| std::iter::once(w.access).chain(w.view.as_ref().map(|v| v.stand)))
            .collect()
    }
    fn report(
        &self,
        intent: &Intent,
        zone: &Zone,
        walk: &Cells,
        steps: &BTreeMap<P, usize>,
    ) -> Value {
        let mut cabinets = [0usize; 4];
        let mut functions = vec![];
        let mut views = vec![];
        for item in &self.items {
            if let Some(n) = item.cabinet_backing {
                cabinets[n as usize] += 1;
            }
            functions.push(json!({"key":item.model,"master":item.master,"front":item.face,
                "stand":item.access,"steps_from_entry":steps[&item.access],"cabinet_backing":item.cabinet_backing}));
            if let Some(view) = &item.view {
                views.push(json!({"key":item.model,"master":item.master,"view":view,"steps_from_entry":steps[&view.stand]}));
            }
        }
        json!({"zone":zone.id,
            "L0":{"cells":zone.cells.len(),"walkable":walk.len(),"occupied_on_floor":zone.cells.difference(walk).collect::<Vec<_>>(),
                "window_cells":intent.windows.len(),"masters":self.items.len()},
            "L1":{"use_points":functions,"visible_decor":views,"window_obstructions":0},
            "L2":intent.describe(),
            "L3":{"storage":{"full_back":cabinets[0],"partial_back":cabinets[1],"side":cabinets[2],"one_cell_gap":cabinets[3]},
                "manual_review":["visual_hierarchy","cabinet_alignment","window_view"]}})
    }
}
pub fn inspect(
    s: &Shell,
    view_grid: &Grid,
    z: &Zone,
    intent: &Intent,
    walk: &Cells,
    pieces: &[Piece],
) -> Res<Audit> {
    if let Some(p) = intent.portals.difference(walk).next() {
        return Err(format!("L1 {}: entrance obstructed at {p:?}", z.id));
    }
    if !intent.activity.is_subset(walk) {
        return Err(format!(
            "L2 {}: designated activity area obstructed at {:?}",
            z.id,
            intent.activity.difference(walk).next()
        ));
    }
    let shapes = if pieces.iter().any(|p| p.decor()) {
        pieces
            .iter()
            .copied()
            .map(Shape::new)
            .collect::<Res<Vec<_>>>()?
    } else {
        vec![]
    };
    let mut items = Vec::with_capacity(pieces.len());
    for (i, &o) in pieces.iter().enumerate() {
        let fail = |why: &str| {
            format!(
                "L1 {}: {} at {:?} facing {}: {why}",
                z.id,
                o.key,
                o.p,
                media::DIR[o.n]
            )
        };
        if !intent.cabinet_ok(o, &s.grid) {
            return Err(fail("isolated storage or obstructed through route"));
        }
        let direct = o.access(walk, z.b[1]);
        // A bedside figure or high shelf can be reached over its support.
        // In that case the same near stand must have an unobstructed view.
        let reach = direct.is_none() && o.over_support(z.b[1]);
        let view = if o.decor() {
            Some(
                visible(view_grid, z, walk, &shapes, i, reach).ok_or_else(|| {
                    fail("decoration enclosed or hidden from accessible viewpoints")
                })?,
            )
        } else {
            None
        };
        let access = direct
            .or_else(|| view.as_ref().filter(|_| reach).map(|v| v.stand))
            .ok_or_else(|| fail("no reachable use position"))?;
        items.push(Witness {
            model: o.key.to_owned(),
            master: o.p,
            face: media::DIR[o.n],
            access,
            view,
            cabinet_backing: storage(o.key).then(|| o.backing(&s.grid)),
        });
    }
    Ok(Audit { items })
}

// Recreate each piece from the verified native entity or specific mod block.
// Do not trust the generator's role, optional flag or declared access list.
fn actual(op: &Value) -> Res<Option<Piece<'_>>> {
    let p = crate::aesthetic::position(op)?;
    if crate::aesthetic::primary(op) {
        let (_, n) = media::model(op)?;
        return Ok(Some(Piece::new(crate::aesthetic::key(op), p, n)));
    }
    let b = op["block"].as_str().ok_or("missing block")?;
    let k = if crate::aesthetic::is_doll(b) {
        "doll"
    } else if b.starts_with("cobblemon:pc[") && b.contains("part=bottom") {
        "pc"
    } else if b.starts_with("cobblemon:healing_machine[") {
        "healer"
    } else {
        return Ok(None);
    };
    let n = media::DIR
        .iter()
        .position(|dir| b.contains(&format!("facing={dir}")))
        .ok_or("missing device facing")?;
    Ok(Some(Piece::new(k, p, n)))
}
pub fn final_report(
    s: &Shell,
    g: &Grid,
    rooms: &[Room],
    entry: P,
    ops: &[Value],
    routes: &style::Routes,
) -> Res<Value> {
    let steps = &routes.steps;
    let mut reports = vec![];
    let mut traffic = Cells::new();
    let mut masters = 0;
    let mut decor = 0;
    for zone in rooms.iter().flat_map(|r| &r.zones) {
        let intent = Intent::derive(s, zone, Some(entry));
        let walk = zone
            .cells
            .iter()
            .copied()
            .filter(|p| steps.contains_key(p) && style::stand(g, *p))
            .collect::<Cells>();
        let mut pieces = vec![];
        for op in ops.iter().filter(|op| op["metadata"]["zone"] == zone.id) {
            let p = crate::aesthetic::position(op)?;
            if intent.windows.contains(&p) {
                return Err(format!("L1 {}: blocked window at {p:?}", zone.id));
            }
            if let Some(item) = actual(op)? {
                pieces.push(item);
            }
        }
        let audit = inspect(s, g, zone, &intent, &walk, &pieces)?;
        masters += audit.items.len();
        decor += audit.items.iter().filter(|w| w.view.is_some()).count();
        for mut p in audit
            .positions()
            .into_iter()
            .chain(intent.portals.iter().copied())
        {
            while traffic.insert(p) && p != entry {
                p = routes.parent[&p];
            }
        }
        let mut report = audit.report(&intent, zone, &walk, steps);
        report["L2"]["interaction"] =
            json!(audit.items.iter().map(|v| v.access).collect::<Cells>());
        report["L2"]["observation"] = json!(
            audit
                .items
                .iter()
                .filter_map(|v| v.view.as_ref().map(|v| v.stand))
                .collect::<Cells>()
        );
        reports.push((report, walk, intent));
    }
    // A route to a rear room can cross several earlier rooms. Attribute
    // the union only after all witnesses are known. No declared target
    // can turn an unassigned cell into a measured circulation cell here.
    let reports = reports
        .into_iter()
        .map(|(mut report, walk, intent)| {
            report["L2"]["circulation"] = json!(walk.intersection(&traffic).collect::<Vec<_>>());
            report["L2"]["unassigned"] = json!(
                walk.difference(&traffic)
                    .filter(|p| !intent.activity.contains(*p))
                    .collect::<Vec<_>>()
            );
            report
        })
        .collect::<Vec<_>>();
    // The predecessor tree lets Dot replay any route without storing
    // duplicate paths per item. Each edge goes from a cell toward entry.
    let edges = traffic
        .iter()
        .filter(|&&p| p != entry)
        .map(|p| [*p, routes.parent[p]])
        .collect::<Vec<_>>();
    Ok(
        json!({"schema":"maidesign.space.v1","toward_entry":edges,"entrance":entry,"reachable_furniture":masters,
        "visible_decorations":decor,"eye_height":1.62,"zones":reports}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn shell() -> Shell {
        Shell {
            grid: Grid::empty([0, 0, 0, 6, 5, 6]),
            manifest: Value::Null,
            openings: vec![],
            anchors: vec![],
            protected: vec![],
            reserved: vec![],
        }
    }

    #[test]
    fn sill_and_headroom_are_distinct() {
        let mut s = shell();
        s.grid.put([2, 2, 0], "minecraft:glass_pane").unwrap();
        assert_eq!(window(&s, [2, 2, 2]), Some([2, 2, 0]));
        assert!(window(&s, [2, 1, 1]).is_none());
        assert!(window(&s, [2, 2, 3]).is_none());
        s.grid.put([2, 2, 1], "minecraft:stone").unwrap();
        assert!(window(&s, [2, 2, 2]).is_none());
        s.grid.put([4, 5, 4], "minecraft:glass").unwrap();
        assert_eq!(window(&s, [4, 3, 4]), Some([4, 5, 4]));
    }

    #[test]
    fn cabinet_must_face_reachable_aisle_and_miss_door_route() {
        let mut s = shell();
        let cabinet = Piece::new("sideboard", [3, 1, 2], 1);
        assert_eq!(cabinet.backing(&s.grid), 4);
        for z in 2..=3 {
            s.grid.put([2, 1, z], "minecraft:stone").unwrap();
        }
        assert_eq!(cabinet.backing(&s.grid), 0);
        assert_eq!(
            cabinet.access(&Cells::from([[3, 1, 1], [2, 1, 2]]), 1),
            None
        );
        let front = [4, 1, 3];
        assert_eq!(cabinet.access(&Cells::from([front]), 1), Some(front));
        let mut intent = Intent::default();
        assert!(intent.cabinet_ok(cabinet, &s.grid));
        intent.through.insert([3, 1, 3]);
        assert!(!intent.cabinet_ok(cabinet, &s.grid));
    }

    #[test]
    fn both_fridge_doors_need_a_front_position() {
        let fridge = Piece::new("french_fridge", [3, 1, 3], 0);
        let mut path = Cells::from([[3, 1, 2]]);
        assert_eq!(fridge.access(&path, 1), None);
        path.insert([4, 1, 2]);
        assert!(fridge.access(&path, 1).is_some());
    }

    #[test]
    fn ray_respects_rotated_local_geometry_and_low_tables() {
        let shelf = Box3 {
            lo: [0.; 3],
            hi: [2., 1., 1.],
        }
        .transform(Piece::new("sideboard", [3, 1, 2], 1));
        assert_eq!(shelf.lo, [3., 1., 2.]);
        assert_eq!(shelf.hi, [4., 2., 4.]);
        let (eye, goal) = ([1.5, 2.62, 3.5], [5.5, 2.2, 3.5]);
        assert!(!shelf.blocks(eye, goal));
        let tall = Box3 {
            hi: [4., 4., 4.],
            ..shelf
        };
        assert!(tall.blocks(eye, goal));
        assert!(!tall.blocks(eye, [2.5, 2.2, 3.5]));
    }

    #[test]
    fn elevated_figurine_needs_a_near_visible_stand() {
        let s = shell();
        let z = Zone {
            id: "sleep".into(),
            kind: "sleep".into(),
            b: [1, 1, 1, 5, 4, 5],
            cells: (1..=5)
                .flat_map(|x| (1..=5).map(move |z| [x, 1, z]))
                .collect(),
        };
        let target = Piece::new("doll", [3, 2, 4], 0);
        let intent = Intent::default();
        let audit = |walk: &Cells| inspect(&s, &s.grid, &z, &intent, walk, &[target]);
        let near = Cells::from([[2, 1, 3]]);
        assert_eq!(audit(&near).unwrap().positions(), near);
        assert!(audit(&Cells::from([[3, 1, 1]])).is_err());
        assert!(audit(&Cells::from([[3, 1, 5]])).is_err());
        let target = Shape::new(target).unwrap();
        let blocker = Shape::new(Piece::new("pc", [3, 1, 3], 0)).unwrap();
        assert!(
            visible(
                &s.grid,
                &z,
                &Cells::from([[3, 1, 2]]),
                &[target, blocker],
                0,
                true
            )
            .is_none()
        );
    }
}
