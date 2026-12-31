//! L0. The proxy volume is a reservation. Only transformed solid parts
//! intersect optical rays. Unknown cells cannot borrow another model's mesh.
use crate::{
    P, Res,
    layout::Cells,
    media::{self, plus, rot},
    nbt::NbtVal as V,
    solid::Solid,
};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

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
    pub fn size(self) -> P {
        media::get(self.key).map_or([1, if self.key == "pc" { 2 } else { 1 }, 1], |a| a.size)
    }
    pub fn layer(self) -> &'static str {
        media::get(self.key).map_or(
            if self.key == "doll" {
                "tabletop"
            } else {
                "equipment"
            },
            |m| m.layer.as_str(),
        )
    }
    pub fn at(self, x: i32, y: i32, z: i32) -> P {
        plus(self.p, rot([x, y, z], self.n))
    }
    pub fn footprint(self, y: i32) -> Cells {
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
    pub fn cells(self) -> Cells {
        if let Ok(model) = media::get(self.key) {
            return model.volume(self.p, self.n);
        }
        (0..self.size()[1]).map(|h| self.at(0, h, 0)).collect()
    }
    pub fn soft(self, p: P) -> bool {
        media::get(self.key).is_ok_and(|a| a.soft(self.p, self.n, p))
    }
}
pub type Vec3 = [f64; 3];
#[derive(Clone, Copy, Debug)]
pub struct Box3 {
    pub lo: Vec3,
    pub hi: Vec3,
}
impl Box3 {
    pub fn point(self) -> Vec3 {
        std::array::from_fn(|i| (self.lo[i] + self.hi[i]) * 0.5)
    }
    fn area(self) -> f64 {
        let [x, y, z] = std::array::from_fn(|i| self.hi[i] - self.lo[i]);
        x * y + x * z + y * z
    }
    pub fn transform(self, o: Piece) -> Self {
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
    pub fn blocks(self, eye: Vec3, to: Vec3) -> bool {
        self.clip(eye, to, (0.00001, 0.99999)).is_some()
    }
    pub fn clip(
        self,
        eye: Vec3,
        to: Vec3,
        (mut enter, mut exit): (f64, f64),
    ) -> Option<(f64, f64)> {
        for i in 0..3 {
            let d = to[i] - eye[i];
            if d.abs() < 1e-9 {
                if eye[i] < self.lo[i] || eye[i] > self.hi[i] {
                    return None;
                }
            } else {
                let t = (self.lo[i] - eye[i]) / d;
                let u = (self.hi[i] - eye[i]) / d;
                enter = enter.max(t.min(u));
                exit = exit.min(t.max(u));
                if exit < enter {
                    return None;
                }
            }
        }
        Some((enter, exit))
    }
}

thread_local! {
    static MESH: RefCell<BTreeMap<String,Optics>>=const{RefCell::new(BTreeMap::new())};
}
type Optics = (Arc<Vec<Solid>>, bool);
fn geometry(o: Piece) -> Res<Optics> {
    let Ok(asset) = media::get(o.key) else {
        if !matches!(o.key, "pc" | "healer" | "doll") {
            return Err(format!("unverified L0 geometry {}", o.key));
        }
        let [x, y, z] = o.size();
        return Ok((
            Arc::new(vec![Solid::plain(Box3 {
                lo: [0.; 3],
                hi: [x as f64, y as f64, z as f64],
            })]),
            false,
        ));
    };
    MESH.with(|cache| {
        if let Some(boxes) = cache.borrow().get(&asset.sha256) {
            return Ok(boxes.clone());
        }
        let fields = asset.fields()?;
        if asset.lift != 8 {
            return Err("unknown native sub-offset".into());
        }
        let boxes = optics(&fields, asset.size);
        cache
            .borrow_mut()
            .insert(asset.sha256.clone(), boxes.clone());
        Ok(boxes)
    })
}

// Optical detail is independent of placement. Restrict every ray to the
// declared block envelope. Non-geometric emitters and interaction poses
// are not obstacles. If geometry cannot be resolved, disclose the fallback.
fn optics(fields: &BTreeMap<String, V>, size: crate::P) -> Optics {
    let envelope = Box3 {
        lo: [0.; 3],
        hi: size.map(f64::from),
    };
    let mut parts = vec![];
    let mut uncertain = false;
    for part in fields
        .get("Elements")
        .and_then(V::as_list)
        .into_iter()
        .flatten()
    {
        let Some(e) = part.as_compound() else {
            uncertain = true;
            continue;
        };
        match e.get("Type").and_then(V::as_str) {
            Some("player_pose" | "sound_emitter" | "particle_emitter") => continue,
            Some("element" | "sprite") => {}
            _ => uncertain = true,
        }
        if let Some(b) = Solid::optical(e) {
            let b = b.in_blocks();
            if (0..3).all(|i| b.hull.hi[i] > 0. && b.hull.lo[i] < envelope.hi[i]) {
                parts.push(b)
            }
        } else {
            uncertain = true;
        }
    }
    if parts.is_empty() || uncertain {
        return (Arc::new(vec![Solid::plain(envelope)]), true);
    }
    parts.sort_by(|a, b| b.hull.area().total_cmp(&a.hull.area()));
    (Arc::new(parts), false)
}

// Recreate each piece from the verified native entity or specific mod block.
// Do not trust the generator's role, optional flag or declared access list.
pub fn actual(op: &Value) -> Res<Option<Piece<'_>>> {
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

#[derive(Clone, Debug)]
pub struct Shape {
    key: Arc<str>,
    pub p: P,
    pub n: usize,
    pub bounds: Box3,
    pub parts: Arc<Vec<Solid>>,
    fallback: bool,
}
impl Shape {
    pub fn new(item: Piece) -> Res<Self> {
        if item.n >= media::DIR.len() {
            return Err("invalid quarter-turn for L0".into());
        }
        let bounds = Box3 {
            lo: [0.; 3],
            hi: item.size().map(f64::from),
        }
        .transform(item);
        let (mesh, fallback) = geometry(item)?;
        let parts = mesh.iter().map(|b| b.transform(item)).collect();
        Ok(Self {
            key: item.key.into(),
            p: item.p,
            n: item.n,
            bounds,
            parts: Arc::new(parts),
            fallback,
        })
    }
    pub fn piece(&self) -> Piece<'_> {
        Piece::new(&self.key, self.p, self.n)
    }
    pub fn hit(&self, eye: Vec3, to: Vec3) -> Option<usize> {
        if !self.bounds.blocks(eye, to) {
            return None;
        }
        self.parts
            .iter()
            .position(|b| b.blocks(eye, to, Some(self.bounds)))
    }
    // Clip to the traversed cell. A different part of a multi-cell object
    // further down the ray must not be attributed to this proxy.
    pub fn hit_cell(&self, p: P, from: Vec3, to: Vec3) -> Option<usize> {
        if (0..3)
            .any(|i| f64::from(p[i]) < self.bounds.lo[i] || f64::from(p[i]) >= self.bounds.hi[i])
        {
            return None;
        }
        let cell = Box3 {
            lo: p.map(f64::from),
            hi: p.map(|v| f64::from(v) + 1.),
        };
        self.parts
            .iter()
            .position(|b| b.blocks(from, to, Some(cell)))
    }
    fn precision(&self) -> &'static str {
        if self.fallback {
            "declared_envelope"
        } else if self.parts.iter().any(|s| s.rotated()) {
            "native_obb"
        } else if media::get(&self.key).is_ok() {
            "native_aabb"
        } else {
            "device_envelope"
        }
    }
    pub fn facts(&self) -> Value {
        let o = self.piece();
        let reserved = o.cells();
        let soft = reserved.iter().filter(|&&p| o.soft(p)).collect::<Vec<_>>();
        json!({"key":o.key,"master":o.p,"turn":o.n,"model_sha256":media::get(o.key).ok().map(|a|&a.sha256),
            "reservation":reserved,"walkable_textile":soft,"optics":self.precision(),"parts":self.parts.len(),
            "world_bounds":[self.bounds.lo,self.bounds.hi]})
    }
    pub fn evidence(&self, i: usize) -> Value {
        let part = self.parts[i];
        json!({"key":self.key.as_ref(),"master":self.p,"turn":self.n,"part_by_area":i,
            "world_bounds":[part.hull.lo,part.hull.hi],"axis":part.axis(),"degrees":part.angle(),"center":part.point(),"precision":self.precision()})
    }
}

#[derive(Default, Clone, Debug)]
pub struct Scene {
    owners: BTreeMap<P, usize>,
    shapes: Vec<Shape>,
}
impl Scene {
    pub fn contains(&self, p: &P) -> bool {
        self.owners.contains_key(p)
    }
    pub fn soft(&self, p: P) -> bool {
        self.owner(p).is_some_and(|s| s.piece().soft(p))
    }
    pub fn models(&self) -> &[Shape] {
        &self.shapes
    }
    pub fn owner(&self, p: P) -> Option<&Shape> {
        self.owners.get(&p).and_then(|i| self.shapes.get(*i))
    }
    pub fn verified(&self, item: Piece) -> Res<&Shape> {
        self.owner(item.p)
            .filter(|sh| sh.p == item.p && sh.n == item.n && sh.key.as_ref() == item.key)
            .ok_or_else(|| {
                format!(
                    "L0 missing or inconsistent shape for {} at {:?}",
                    item.key, item.p
                )
            })
    }
    pub fn add(&mut self, shape: Shape) -> Res<()> {
        let cells = shape.piece().cells();
        if let Some(p) = cells.iter().find(|p| self.contains(p)) {
            return Err(format!("overlap at {p:?}"));
        }
        let id = self.shapes.len();
        self.owners.extend(cells.into_iter().map(|p| (p, id)));
        self.shapes.push(shape);
        Ok(())
    }
    pub fn blocked(&self, p: P, from: Vec3, to: Vec3) -> bool {
        match self.owners.get(&p) {
            None => false,
            Some(i) => self
                .shapes
                .get(*i)
                .is_none_or(|o| o.hit_cell(p, from, to).is_some()),
        }
    }
    pub fn report(&self) -> Value {
        let mut devices = 0;
        let mut parts = 0;
        let mut entries = Vec::new();
        let mut ordered = self.shapes.iter().collect::<Vec<_>>();
        ordered.sort_by_key(|sh| sh.p);
        for sh in ordered {
            let asset = media::get(&sh.key).ok();
            if asset.is_none() {
                devices += 1;
            }
            parts += sh.parts.len();
            // Include the actual transformed part corners and textile
            // exceptions, independently of the insertion order of devices.
            let mut raw = Vec::with_capacity(64 * sh.parts.len());
            for part in sh.parts.iter() {
                part.digest(&mut raw)
            }
            let item = sh.piece();
            let cells = item
                .cells()
                .into_iter()
                .map(|v| (v, item.soft(v)))
                .collect::<Vec<_>>();
            entries.push(json!([
                sh.p,
                sh.n,
                sh.key.as_ref(),
                asset.map(|a| &a.sha256),
                cells,
                crate::digest::sha256_bytes_hex(&raw)
            ]));
        }
        json!({"schema":"maidesign.geometry.v1","models":self.shapes.len(),"device_envelopes":devices,
              "reserved_cells":self.owners.len(),"parts":parts,
              "placement_sha256":crate::digest::sha256_bytes_hex(&serde_json::to_vec(&entries).expect("placement identifiers")),
              "rules":policy()})
    }
    #[cfg(test)]
    pub fn insert(&mut self, p: P) {
        self.owners.insert(p, usize::MAX);
    }
    #[cfg(test)]
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}
pub fn policy() -> Value {
    use crate::light::structural_transmission as transmit;
    json!({"version":1,"coordinates":"manifest XYZ, 16 units/block, yaw about master XZ center",
        "scope":"verified interior placements only, shell keyed by base_hash, fixtures audited separately",
        "reservation":"declared occupied cells only, master and all rotated proxies, no interpenetration even in model voids",
        "collision":"conservative cell bounds for placement and walking, not a physics engine",
        "movement":"solid reservations except soft textile cells, two-block headroom",
        "interaction":"rotated footprint and reachable standing cells inside the functional zone",
        "windows":"pane mask when glass present, declared bounds otherwise, two cells at glazing height or below skylights",
        "writes":"entire declared opening and protected bounds reserved independently of pane masks",
        "stairs":"standable storey landings within declared shaft, oriented steps with headroom",
        "sampling":"unoccupied reference cells, sky retention includes occupied cells as lost",
        "optics":"opaque static solids, AABB broad phase and OBB ray clipping, player poses excluded, devices and unknown cells conservative",
        "sight":"eye height 1.62, target excluded, closed edge test",
        "light":"center segments, voxel DDA skips endpoints and advances tied axes, opaque native part intersections",
        "structural_transmission":{"clear_glass":transmit("minecraft:glass"),"stained_glass":transmit("minecraft:white_stained_glass"),
            "leaves":transmit("minecraft:oak_leaves"),"tinted_glass":transmit("minecraft:tinted_glass"),"other_solid":transmit("minecraft:stone")},
        "limitations":"static geometry, no material alpha on model parts, dynamic poses, doors in motion or reflected light",
        "daylight":"112 sky directions, same furniture intersections, glazing required"})
}
pub fn center(p: P) -> Vec3 {
    p.map(|v| f64::from(v) + 0.5)
}
pub fn eye(p: P) -> Vec3 {
    let mut v = center(p);
    v[1] += 1.12;
    v
}

// This traversal deliberately retains the previous cell-edge convention.
// Endpoints are not blockers. Advancing every tied axis is symmetric.
pub fn segment(a: P, b: P, mut visit: impl FnMut(P) -> bool) {
    let mut p = a;
    let diff = crate::layout::delta(b, a);
    let step = diff.map(i32::signum);
    let dt = diff.map(|v| 1.0 / f64::from(v.abs()));
    let mut next = dt.map(|v| v * 0.5);
    while p != b {
        let d = next[0].min(next[1]).min(next[2]);
        for i in 0..3 {
            if next[i] <= d + 1e-10 {
                p[i] += step[i];
                next[i] += dt[i];
            }
        }
        if p == b || !visit(p) {
            break;
        }
    }
}

fn glazing(s: &crate::Shell, p: P) -> bool {
    s.grid.get(p).contains("glass")
        || s.openings
            .iter()
            .any(|o| o.is_window() && o.contains(&s.grid, p))
}
// Keep the aperture clear at its actual height. A sill below the glazing
// does not make a tall counter, splashback or hanging object acceptable.
pub fn window(s: &crate::Shell, p: P) -> Option<P> {
    if glazing(s, p) {
        return Some(p);
    }
    for dir in [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1], [0, 1, 0]] {
        let first = plus(p, dir);
        if glazing(s, first) {
            return Some(first);
        }
        let second = plus(first, dir);
        if crate::schem::air(s.grid.get(first)) && glazing(s, second) {
            return Some(second);
        }
    }
    None
}

#[cfg(test)]
mod regression {
    use super::*;
    use crate::{Shell, contract::Volume, layout::Zone, light, schem::Grid, space::Intent};

    fn shell() -> Shell {
        Shell {
            grid: Grid::empty([0, 0, 0, 12, 7, 12]),
            manifest: Value::Null,
            openings: vec![],
            anchors: vec![],
            protected: vec![],
            reserved: vec![Volume {
                volume_id: None,
                kind: "interior".into(),
                bounds: [0, 1, 0, 12, 6, 12],
            }],
        }
    }

    #[test]
    fn native_light_paths_from_wall_furniture_report() {
        // Measured coordinates in the provided report, using the local
        // wall orientations (wide pieces may cross a proxy boundary).
        for (key, p, n, source, target, blocked) in [
            ("art_print", [6, 3, 1], 2, [6, 5, 2], [6, 2, 1], false),
            (
                "postcard_line",
                [22, 3, 2],
                3,
                [21, 5, 2],
                [22, 2, 2],
                false,
            ),
            ("shelf", [22, 3, 8], 3, [21, 5, 8], [22, 2, 8], false),
            (
                "keepsake_shelf",
                [13, 9, 9],
                0,
                [12, 11, 8],
                [13, 8, 9],
                true,
            ),
            ("towels", [25, 9, 9], 0, [25, 11, 8], [25, 8, 9], false),
        ] {
            let piece = Piece::new(key, p, n);
            let shape = Shape::new(piece).unwrap();
            let mut grid = Grid::empty([0, 0, 0, 30, 12, 12]);
            for (pos, block) in media::get(key).unwrap().blocks(p, n) {
                grid.put(pos, &block).unwrap();
            }
            let a = center(source);
            let b = center(target);
            assert_eq!(shape.hit(a, b).is_some(), blocked, "{key}");
            grid.mask.add(shape).unwrap();
            assert!(grid.mask.contains(&p));
            assert_eq!(
                light::transmission(&grid, source, target),
                if blocked { 0. } else { 1. },
                "{key}"
            );
            assert_eq!(
                light::transmission(&grid, source, target),
                light::transmission(&grid, target, source),
                "{key}"
            );
            assert!(grid.mask.add(Shape::new(piece).unwrap()).is_err());
        }
    }
    #[test]
    fn proxy_has_one_rotated_owner_but_does_not_fill_air() {
        for n in 0..4 {
            let mut g = Grid::empty([0, 0, 0, 12, 7, 12]);
            let piece = Piece::new("towels", [5, 3, 5], n);
            let proxy = piece.at(1, 0, 0);
            g.mask.add(Shape::new(piece).unwrap()).unwrap();
            assert_eq!(g.mask.owner(proxy).unwrap().p, piece.p);
            let a = piece.at(1, -1, 0);
            let b = piece.at(1, 1, 0);
            assert_eq!(light::transmission(&g, a, b), 1.);
            assert_eq!(light::crossing(&g, proxy, center(a), center(b), None), 1.);
            assert_eq!(
                light::transmission(&g, piece.at(1, 0, -1), piece.at(1, 0, 1)),
                0.
            );
            g.put(a, "minecraft:stone").unwrap();
            assert!(!crate::style::stand(&g, proxy));
            g.mask.clear();
            assert!(crate::style::stand(&g, proxy));
        }
    }
    #[test]
    fn placement_digest_is_order_independent_and_pose_sensitive() {
        let pc = Piece::new("pc", [2, 1, 2], 0);
        let runner = Piece::new("runner", [5, 1, 5], 0);
        let build = |items: [Piece; 2]| {
            let mut scene = Scene::default();
            for o in items {
                scene.add(Shape::new(o).unwrap()).unwrap();
            }
            scene
        };
        let scene = build([pc, runner]);
        assert!(scene.soft(runner.p));
        assert!(!scene.soft(pc.p));
        assert_eq!(scene.owner([2, 2, 2]).unwrap().p, pc.p);
        assert_eq!(scene.report(), build([runner, pc]).report());
        let rotated = Piece::new("pc", pc.p, 1);
        assert!(scene.verified(rotated).is_err());
        assert_ne!(
            scene.report()["placement_sha256"],
            build([runner, rotated]).report()["placement_sha256"]
        );
        assert!(Shape::new(Piece::new("unknown", pc.p, 0)).is_err());
    }
    #[test]
    fn sky_proposal_and_installed_paths_agree() {
        let mut g = Grid::empty([0, 0, 0, 12, 7, 12]);
        for x in 0..=12 {
            for z in 0..=12 {
                g.put([x, 5, z], "minecraft:glass").unwrap();
            }
        }
        let piece = Piece::new("art_print", [6, 3, 6], 0);
        let mut hypothetical = Scene::default();
        hypothetical.add(Shape::new(piece).unwrap()).unwrap();
        let a = [6, 2, 6];
        let b = [6, 5, 6];
        assert_eq!(
            light::crossing(&g, piece.p, center(a), center(b), Some(&hypothetical)),
            1.
        );
        for (p, s) in media::get(piece.key).unwrap().blocks(piece.p, 0) {
            g.put(p, &s).unwrap();
        }
        g.mask = hypothetical;
        assert_eq!(light::transmission(&g, a, b), 1.);
        let partial = crate::daylight::sky(&g, a);
        g.mask.clear();
        g.put(piece.p, "minecraft:stone").unwrap();
        assert!(partial > crate::daylight::sky(&g, a));
    }
    #[test]
    fn physical_l_panes_and_registered_sill_share_clearance() {
        let mut s = shell();
        s.openings.push(Volume {
            volume_id: None,
            kind: "window".into(),
            bounds: [1, 2, 1, 9, 3, 9],
        });
        for i in 1..=9 {
            s.grid.put([1, 2, i], "minecraft:glass").unwrap();
            s.grid.put([i, 2, 1], "minecraft:glass").unwrap();
        }
        assert!(s.clearance([5, 2, 5]));
        assert!(!s.writable([5, 2, 5]));
        assert!(window(&s, [5, 2, 5]).is_none());
        for p in [[2, 1, 5], [5, 1, 2]] {
            assert!(s.clearance(p) && s.writable(p) && window(&s, p).is_none());
            let above = plus(p, [0, 1, 0]);
            assert!(!s.clearance(above) && window(&s, above).is_some());
        }
        assert!(!s.clearance([3, 2, 5]));
        assert!(!s.clearance([5, 2, 3]));
        s.openings.push(Volume {
            volume_id: None,
            kind: "window".into(),
            bounds: [10, 2, 4, 10, 3, 6],
        });
        assert!(!s.writable([10, 2, 5]));
        assert!(!s.clearance([9, 2, 5]));
    }
    #[test]
    fn activity_moves_as_one_intact_square() {
        let s = shell();
        let mut z = Zone {
            id: "exercise".into(),
            kind: "training".into(),
            b: [1, 1, 1, 9, 5, 9],
            cells: (1..=9)
                .flat_map(|x| (1..=9).map(move |k| [x, 1, k]))
                .filter(|p| !(4..=6).contains(&p[0]) || !(4..=6).contains(&p[2]))
                .collect(),
        };
        let intent = Intent::derive(&s, &z, None);
        assert_eq!(intent.activity.len(), 9);
        assert!(intent.activity.is_subset(&z.cells));
        z.cells.retain(|p| p[0] % 2 == 0);
        let no_fit = Intent::derive(&s, &z, None);
        assert!(crate::space::inspect(&s, &s.grid, &z, &no_fit, &z.cells, &[]).is_err());
    }
}
