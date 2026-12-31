//! Native furniture compositions for the production workflow.
#[path = "arrange.rs"]
mod arrange;
use crate::{
    P, Res, Shell, inside,
    layout::{self, Cells, Room, Zone, connected, delta, distance},
    media::{self, plus, rot},
    rugs, scenes,
    space::{self, Intent, Piece},
    style::{self, Quality},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub fn quotas(area: usize) -> (usize, usize, usize, usize) {
    // Full-sized pieces, unique models, physical floor cells and raised accents.
    (
        (2 + area.div_ceil(22)).max(4),
        if area >= 60 { 4 } else { 3 },
        (area * 30).div_ceil(100),
        area.div_ceil(55),
    )
}
pub fn brief(theme: &str) -> &'static str {
    match theme {
        "media" => "沙发对电视，茶几与整毯共中心，毯边留给座位与进出，配边柜和单椅",
        "conversation" => "相向座位、整毯正中茶几、边几和茶盘",
        "dining" => "围桌对坐，餐盘配较高的茶具、水果或细颈瓶，餐边柜或墙上另配餐具，留出椅后通道",
        "conference" => "围桌对坐，边柜和文具，留出椅后通道",
        "cooking" => {
            "仅烹饪。冰箱正面留操作位，中岛、灶台、水槽、备餐柜，挂勺、砧板和香料瓶。无椅子、沙发或餐桌"
        }
        "prep" => "备餐收纳区，操作台、杯碟架、食品柜和香草盆。无座位和餐桌",
        "equipment" => "器械架、器材柜和清点台面，无沙发",
        "study" | "reading" | "presentation" => {
            "书桌只配一把正对桌面的直背椅，搭配书柜、文具与挂画，无沙发"
        }
        "laundry" => "洗衣机、水槽、编织衣篮与毛巾架",
        "sleep" => {
            "主床两侧下床处各一条顺床地毯，床尾不横铺，单人床只配一侧床头柜，双人床可配一侧或两侧。柜位可错开，灯具可以不同，也可一灯配叠书茶杯。配衣橱与叠毯架。有空间才布置一桌一椅，禁止沙发、单人沙发和散椅"
        }
        "wash" => "按空间选择淋浴房或浴缸、洗面柜、坐便器、收纳、镜面或毛巾，干湿错开",
        "circulation" => "沿通路点缀壁饰，门前按门宽铺垫，保留入口净空",
        "care" | "counter" => "服务台、接待座位、收纳和留有操作面的功能设施",
        "training" => "训练标识、两侧器具架和收纳柜，留出中央训练面",
        _ => "书桌、配套座椅、藏书、文具和阅读角",
    }
}

#[derive(Clone)]
struct Object {
    key: &'static str,
    role: &'static str,
    p: P,
    n: usize,
}

#[derive(Clone)]
struct Set<'a> {
    reserved: std::sync::Arc<Cells>,
    rejections: std::rc::Rc<std::cell::RefCell<BTreeMap<&'static str, usize>>>,
    beams: Option<&'a crate::light::Beams>,
    scoring: &'a crate::scoring::Context,
    history: std::sync::Arc<BTreeMap<&'static str, usize>>,
    shell: &'a Shell,
    room: &'a Room,
    z: &'a Zone,
    focal: P,
    turn: usize,
    seed: u64,
    objects: Vec<Object>,
    volume: crate::geometry::Scene,
    floor: Cells,
    walk: Cells,
    access: Cells,
    protected: Cells,
    intent: std::sync::Arc<Intent>,
    tables: BTreeMap<P, &'static str>,
    seats: usize,
    touches: usize,
    cozy: bool,
    rugs: Vec<rugs::Group>,
    soft: Cells,
    entry: Option<P>,
}
fn shift(p: P, x: i32, y: i32, z: i32, n: usize) -> P {
    plus(p, rot([x, y, z], n))
}
impl<'a> Set<'a> {
    fn new(
        shell: &'a Shell,
        room: &'a Room,
        z: &'a Zone,
        pose: (P, usize),
        q: Option<&Quality>,
        intent: std::sync::Arc<Intent>,
        scoring: &'a crate::scoring::Context,
    ) -> Self {
        let (focal, n) = pose;
        let protected = intent.portals.union(&intent.activity).copied().collect();
        Self {
            beams: None,
            reserved: Default::default(),
            rejections: Default::default(),
            history: Default::default(),
            scoring,
            shell,
            room,
            z,
            focal,
            turn: n,
            seed: 0,
            objects: vec![],
            volume: Default::default(),
            floor: Cells::new(),
            walk: z.cells.clone(),
            access: Cells::new(),
            protected,
            intent,
            tables: BTreeMap::new(),
            seats: 0,
            touches: 0,
            cozy: false,
            rugs: vec![],
            soft: Cells::new(),
            entry: q.map(|q| q.entry),
        }
    }
    fn at(&self, x: i32, z: i32) -> P {
        shift(self.focal, x, 0, z, self.turn)
    }
    fn count(&self) -> usize {
        self.objects
            .iter()
            .filter(|o| {
                media::get(o.key).is_ok_and(|a| a.layer == "floor" && scenes::substantial(o.key))
            })
            .count()
    }
    fn variety(&self) -> usize {
        self.objects
            .iter()
            .filter(|o| {
                media::get(o.key).is_ok_and(|a| a.layer == "floor" && scenes::substantial(o.key))
            })
            .map(|o| o.key)
            .collect::<BTreeSet<_>>()
            .len()
    }
    fn thresholds(&mut self, entries: &[rugs::Group]) -> bool {
        for g in entries {
            if !self.add_rug(g.clone()) {
                return false;
            }
        }
        true
    }
    fn add_rug(&mut self, g: rugs::Group) -> bool {
        if !g.integrated() {
            for part in &g.pieces {
                if !self.place(part.key, g.kind, part.origin, part.turn) {
                    return false;
                }
            }
        }
        self.rugs.push(g);
        true
    }
    fn variant(&self, key: &'static str) -> &'static str {
        match (self.cozy, key) {
            (true, "willow" | "reed") => "linen_chair",
            (true, "sofa") => "linen_sofa",
            (true, "settee") => "linen_settee",
            (true, "armchair") => "linen_armchair",
            (true, "bed") => "quilt_bed",
            _ => key,
        }
    }
    fn preference(&self, key: &str) -> std::cmp::Reverse<u32> {
        let prior = self.objects.iter().filter(|o| o.key == key).count();
        std::cmp::Reverse(self.scoring.rate(self.z, key, prior).score_100)
    }
    fn ranked(&self, layer: &str, kind: Option<&str>) -> Vec<&'static str> {
        let mut keys = scenes::models()
            .filter(|k| {
                let function = scenes::family(k);
                kind.map_or(
                    !matches!(function, "door" | "curtain")
                        && scenes::feature(k).is_none()
                        && crate::scoring::decorative(k),
                    |target| target == function,
                ) && scenes::allows(&self.room.kind, &self.z.kind, k)
                    && media::get(k).is_ok_and(|a| a.layer == layer)
            })
            .collect::<Vec<_>>();
        keys.sort_by_cached_key(|&k| {
            (
                !self.scoring.requested(k),
                crate::library::priority(k),
                self.preference(k),
                scenes::rank(self.seed, k),
            )
        });
        if matches!(kind, Some("plant" | "vine" | "flowers" | "tower")) {
            keys.sort_by_cached_key(|&k| self.decor_order(k));
        }
        if self.z.kind == "wash" && matches!(kind, Some("shower" | "wc" | "sink"))
            || self.z.kind == "cooking" && matches!(kind, Some("fridge" | "oven"))
        {
            // Respect explicit requests, then alternate the wet fixture type.
            let bath = scenes::rank(self.seed, "bathe") & 1 == 0;
            keys.sort_by_cached_key(|&k| {
                (
                    !self.scoring.requested(k),
                    crate::library::priority(k),
                    kind == Some("shower")
                        && matches!(crate::library::base(k), "bath_tub" | "cedar_tub") != bath,
                    self.decor_order(k),
                )
            });
        }
        keys
    }
    fn room_piece(&mut self, key: &'static str, role: &'static str, center: P, n: usize) -> bool {
        let family = scenes::family(key);
        let target = self.variant(key);
        let mut pool = scenes::models()
            .filter(|&k| {
                if self.scoring.other_rooms.contains(k) {
                    return false;
                }
                if family == "seating" {
                    return scenes::task_chair(k)
                        && match crate::library::base(k) {
                            "linen_chair" => self.cozy,
                            _ => !self.cozy || crate::library::model(k).is_some(),
                        };
                }
                crate::library::base(k) == target
            })
            .collect::<Vec<_>>();
        let pair = self
            .objects
            .iter()
            .find(|o| scenes::family(o.key) == family)
            .map(|o| o.key);
        pool.sort_by_cached_key(|&k| {
            let rating = self.scoring.rate(self.z, k, 0).score_100;
            (
                Some(k) != pair,
                self.scoring
                    .preferred
                    .get(family)
                    .is_some_and(|&pick| pick != k),
                crate::library::priority(k) != 0,
                std::cmp::Reverse(
                    rating
                        + if crate::library::model(k).is_some() {
                            900
                        } else {
                            0
                        },
                ),
                scenes::rank(self.seed, k),
            )
        });
        pool.into_iter().any(|k| self.exact(k, role, center, n))
    }
    fn place(&mut self, key: &'static str, role: &'static str, center: P, n: usize) -> bool {
        if matches!(scenes::family(key), "bed" | "seating" | "table") {
            return self.room_piece(key, role, center, n);
        }
        if matches!(key, "plant" | "flowers" | "vine" | "tower") {
            let layer = media::get(key).unwrap().layer.as_str();
            return self
                .ranked(layer, Some(key))
                .into_iter()
                .any(|k| self.exact(k, role, center, n));
        }
        if matches!(key, "sofa" | "armchair") {
            let role_key = self.variant(key);
            let mut pool = crate::library::entries()
                .filter(|(_, m)| m.slot == role_key)
                .map(|(k, _)| k.as_str())
                .collect::<Vec<_>>();
            pool.sort_by_cached_key(|&k| self.decor_order(k));
            if pool.into_iter().any(|k| self.exact(k, role, center, n)) {
                return true;
            }
        }
        if matches!(
            key,
            "coffee"
                | "sideboard"
                | "oven"
                | "sink"
                | "wc"
                | "books"
                | "wardrobe"
                | "fridge"
                | "shower"
        ) {
            let keys = self.ranked("floor", Some(key));
            return keys
                .into_iter()
                .any(|model| self.exact(model, role, center, n));
        }
        self.exact(key, role, center, n)
    }
    fn exact(&mut self, key: &'static str, role: &'static str, center: P, n: usize) -> bool {
        let key = self.variant(key);
        // Substitute the exact pin only at the corresponding functional
        // anchor. A chair must still belong to an actual table composition.
        let key = crate::library::targets(self.z)
            .find(|t| {
                t.n == n
                    && scenes::family(t.key) == scenes::family(key)
                    && Piece::centered(t.key, center, n).p == t.p
            })
            .map_or(key, |t| t.key);
        if self.scoring.other_rooms.contains(key) {
            return self.reject("model_used_in_other_room");
        }
        if !scenes::allows(&self.room.kind, &self.z.kind, key)
            || crate::decor::tier(&self.z.kind, key, self.scoring.restrained) == "forbidden"
        {
            return self.reject("forbidden_scene");
        }
        if !crate::decor::feature_ok(
            key,
            self.objects
                .iter()
                .any(|o| scenes::feature(o.key).is_some()),
            self.z.id == self.room.zones[0].id,
        ) {
            return self.reject("feature_cap");
        }
        if crate::decor::accent(key)
            && self.accent_count()
                >= crate::decor::quota(&self.z.kind, self.z.cells.len(), self.scoring.restrained)
        {
            return self.reject("restraint_stop");
        }
        if !matches!(
            crate::library::base(key),
            "pc" | "healer"
                | "sink"
                | "basin"
                | "quilt_bed"
                | "single_bed"
                | "bed"
                | "coffee"
                | "coffee_compact"
        ) {
            return self.place_one(key, role, center, n);
        }
        // A failed accessory must roll back the whole anchor, including access.
        let mut trial = self.clone();
        if !trial.place_one(key, role, center, n) {
            return false;
        }
        let p = trial.objects.last().unwrap().p;
        if !trial.add_rug(rugs::attached(key, p, n).expect("anchored textile")) {
            return false;
        }
        *self = trial;
        true
    }
    fn place_one(&mut self, key: &'static str, role: &'static str, center: P, n: usize) -> bool {
        let service = matches!(key, "pc" | "healer" | "doll");
        let asset = media::get(key).ok();
        if asset.is_none() && !service {
            return false;
        }
        let layer = asset.map_or(
            if key == "doll" {
                "tabletop"
            } else {
                "equipment"
            },
            |a| a.layer.as_str(),
        );
        let [w, _, d] = asset.map_or([1, 1, 1], |a| a.size);
        let p = shift(center, -((w - 1) / 2), 0, -((d - 1) / 2), n);
        if !inside(self.z.b, p)
            || self.volume.contains(&p)
            || !self
                .intent
                .cabinet_ok(Piece::new(key, p, n), &self.shell.grid)
        {
            return false;
        }
        let piece = Piece::new(key, p, n);
        let cells = piece.cells();
        if !self.intent.windows.is_disjoint(&cells) {
            return self.reject("window_buffer");
        }
        if let Err(code) = crate::decor::elevated(piece, self.focal[1], &self.reserved, |below| {
            self.objects.iter().any(|o| {
                let prior = Piece::new(o.key, o.p, o.n);
                prior.layer() == "floor" && prior.size()[1] >= 2 && prior.cells().contains(&below)
            })
        }) {
            return self.reject(code);
        }
        if layer == "tabletop"
            && role != "pillow_doll"
            && let Err(code) = self.check_top(key, p)
        {
            return self.reject(code);
        }
        if layer == "wall"
            && crate::decor::accent(key)
            && self.objects.iter().any(|o| {
                crate::decor::accent(o.key)
                    && Piece::new(o.key, o.p, o.n).layer() == "wall"
                    && distance(p, o.p) < 9
            })
        {
            return self.reject("wall_spacing");
        }
        if crate::library::targets(self.z)
            .any(|t| !t.cells.is_disjoint(&cells) && (t.key != key || t.p != p || t.n != n))
        {
            return false;
        }
        let mut footprint = Cells::new();
        let mut blocks = Cells::new();
        let mut soft = Cells::new();
        let back = rot([0, 0, 1], n);
        for &v in &cells {
            let at = [v[0], self.focal[1], v[2]];
            let textile = piece.soft(v);
            if !inside(self.z.b, v)
                || !self.z.cells.contains(&at)
                || self.volume.contains(&v)
                || !self.shell.writable(v)
                || !self.shell.clearance(v)
                || self.intent.windows.contains(&v)
                || (!textile && style::beside_door(self.shell, v))
            {
                return false;
            }
            if layer == "ceiling"
                && (!crate::aesthetic::ceiling(&self.shell.grid, v) || v[1] < self.focal[1] + 2)
            {
                return false;
            }
            if crate::library::base(key) == "hearth" && !scenes::hearth_wall(&self.shell.grid, p, n)
            {
                return false;
            }
            if layer == "wall"
                && self
                    .shell
                    .anchors
                    .iter()
                    .any(|a| a.kind == "fixture_mount" && a.position == v)
            {
                return false;
            }
            if layer == "wall" && !style::wall(&self.shell.grid, plus(v, back)) {
                return false;
            }
            if textile {
                if !self.walk.contains(&at)
                    || at != v
                    || self
                        .shell
                        .grid
                        .get(plus(v, [0, -1, 0]))
                        .contains("_stairs[")
                {
                    return false;
                }
                soft.insert(at);
                continue;
            }
            if layer == "tabletop"
                && !(self
                    .tables
                    .get(&plus(v, [0, -1, 0]))
                    .is_some_and(|base| scenes::supports(key, base))
                    || key == "doll"
                        && self.objects.iter().any(|o| {
                            crate::bedside::pillow_support(o.key)
                                && o.n == n
                                && crate::aesthetic::pillow(o.p, o.n) == v
                        }))
            {
                return false;
            }
            if v[1] == at[1] {
                footprint.insert(at);
            }
            if matches!(layer, "floor" | "equipment" | "wall") && v[1] < at[1] + 2 {
                blocks.insert(at);
            }
        }
        if layer == "floor" && (self.floor.len() + footprint.len()) * 100 > self.z.cells.len() * 45
        {
            return false;
        }
        if !blocks.is_disjoint(&self.soft)
            || !blocks.is_disjoint(&self.access)
            || !blocks.is_disjoint(&self.protected)
        {
            return self.reject("sightline_or_access_blocked");
        }
        let mut front = vec![];
        let mut next_walk = None;
        if !blocks.is_empty() {
            if !matches!(
                role,
                "plant" | "coffee" | "nightstand" | "bench" | "accent" | "wall_detail"
            ) {
                let mut options = blocks
                    .iter()
                    .map(|&v| shift(v, 0, 0, -1, n))
                    .filter(|v| self.walk.contains(v) && !blocks.contains(v))
                    .collect::<Vec<_>>();
                options.sort_by_key(|&v| distance(v, self.focal));
                if options.is_empty() {
                    return false;
                }
                if scenes::family(key) == "fridge" || crate::library::base(key) == "upright_piano" {
                    if options.len() != w as usize {
                        return false;
                    }
                    front = options;
                } else {
                    front.push(options[0]);
                }
            }
            let walking: Cells = self.walk.difference(&blocks).copied().collect();
            if walking.len() * 100 < self.z.cells.len() * scenes::bounds(&self.z.kind)[0]
                || connected(&walking) != walking
            {
                return false;
            }
            next_walk = Some(walking);
        }
        // A later candidate can trap an earlier piece or cut off its only
        // view. Recompute the witnesses before mutating any part of the set.
        let Ok(shape) = crate::geometry::Shape::new(piece) else {
            return false;
        };
        // Keep a real beam clear by trying another anchor before committing
        // an elevated decoration. No proxy-only or soft-cell veto here.
        if matches!(layer, "wall" | "ceiling")
            && self.beams.is_some_and(|r| r.intersects(&shape, &cells))
        {
            return self.reject("beam_intersection");
        }
        let mut proposed = self.volume.clone();
        if proposed.add(shape).is_err()
            || self
                .probe_space(next_walk.as_ref().unwrap_or(&self.walk), &proposed)
                .is_err()
        {
            return self.reject("sightline_or_access_blocked");
        }
        if let Some(walking) = next_walk {
            self.walk = walking;
        }
        self.access.extend(front);
        if media::tabletop(key) {
            self.tables.extend(footprint.iter().map(|&p| (p, key)));
        }
        if layer == "floor" && scenes::substantial(key) {
            self.floor.extend(&footprint);
        }
        if (layer == "wall" && !matches!(scenes::family(key), "door" | "curtain"))
            || (layer == "tabletop" && key != "doll")
        {
            self.touches += 1;
        }
        if role == "seat" {
            self.seats += 1;
        }
        self.soft.extend(soft);
        self.volume = proposed;
        self.objects.push(Object { key, role, p, n });
        true
    }
    fn item(&mut self, key: &'static str, role: &'static str, x: i32, z: i32, face: usize) -> bool {
        self.place(key, role, self.at(x, z), (face + self.turn) % 4)
    }
    // The seat, facing direction and clear knee space belong to the desk.
    fn desk_pair(&mut self, p: P, n: usize, chair: &'static str) -> bool {
        let first = (self.draw("desk", p, n) & 1) as i32;
        for x in [first, 1 - first] {
            let mut trial = self.clone();
            let seat = shift(p, x, 0, -2, n);
            if trial.place("table", "desk", p, n) && trial.place(chair, "seat", seat, (n + 2) % 4) {
                *self = trial;
                return true;
            }
        }
        false
    }
    fn bedroom_desk(&mut self) {
        if self.room.zones.len() != 1 || self.z.cells.len() < 56 {
            return;
        }
        let mut sites = self
            .walk
            .iter()
            .copied()
            .filter(|p| !self.volume.contains(p) && crate::aesthetic::perimeter(self.z, *p))
            .collect::<Vec<_>>();
        sites.sort_by_cached_key(|&p| {
            (
                self.intent
                    .windows
                    .iter()
                    .map(|&v| distance(p, v))
                    .min()
                    .unwrap_or(0)
                    / 5,
                self.draw("reading", p, 0),
            )
        });
        for p in sites {
            let n = self.facing(p);
            for dir in [n, (n + 1) % 4, (n + 3) % 4] {
                let mut trial = self.clone();
                if trial.desk_pair(p, dir, "reed") && trial.sight_clear() {
                    *self = trial;
                    return;
                }
            }
        }
    }
    fn native(&self) -> Vec<(&'static str, P, usize)> {
        self.objects
            .iter()
            .filter(|o| media::get(o.key).is_ok())
            .map(|o| (o.key, o.p, o.n))
            .collect()
    }
    fn bedside_report(&self) -> Res<Value> {
        if self.z.kind != "sleep" {
            return Ok(Value::Null);
        }
        crate::bedside::audit(&self.native(), self.scoring.bed_size)
    }
    fn sleep(&mut self) -> bool {
        let Some(size) = self.scoring.bed_size else {
            return false;
        };
        let model = match size {
            crate::bedside::Size::Single => "single_bed",
            crate::bedside::Size::Double => "bed",
        };
        if !self.item(model, "bed", 0, 1, 0) {
            return false;
        }
        let Some(b) = self.objects.iter().find(|o| scenes::family(o.key) == "bed") else {
            return false;
        };
        if crate::bedside::Size::of(b.key) != Some(size) {
            return false;
        }
        let bed = Piece::new(b.key, b.p, b.n);
        let slots = crate::bedside::slots(bed);
        // Prefer the side with more usable headroom away from a portal.
        // A seed only breaks ties. Try the opposite side if placement fails.
        let mut sides = [0usize, 1];
        let order = scenes::rank(self.seed, "bedside");
        sides.sort_by_key(|&i| {
            let free = slots[i]
                .iter()
                .filter(|&&p| {
                    self.walk.contains(&p)
                        && !self.protected.contains(&p)
                        && self.shell.writable(p)
                        && self.shell.clearance(p)
                        && self.shell.writable(plus(p, [0, 1, 0]))
                        && self.shell.clearance(plus(p, [0, 1, 0]))
                })
                .count();
            (std::cmp::Reverse(free), i ^ (order as usize & 1))
        });
        let mut placed = 0usize;
        let mut first = None;
        let mut one_side = None;
        for side in sides {
            let mut positions = slots[side];
            if (order >> (1 + side)) & 1 != 0 {
                positions.reverse();
            }
            let mut choices = scenes::models()
                .filter(|k| {
                    scenes::family(k) == "nightstand"
                        && scenes::allows(&self.room.kind, &self.z.kind, k)
                })
                .collect::<Vec<_>>();
            // Prefer a lamp on the first side. Across the bed, alternate
            // between a second lamp silhouette and the book-and-cup cabinet.
            let want_lamp = placed == 0 || order & 8 != 0;
            choices.sort_by_cached_key(|&k| {
                (
                    first == Some(k),
                    crate::bedside::lamp(k).is_some() != want_lamp,
                    self.decor_order(k),
                )
            });
            if positions.into_iter().any(|p| {
                choices
                    .iter()
                    .any(|&k| self.exact(k, "nightstand", p, bed.n))
            }) {
                placed += 1;
                if placed == size.max_stands() {
                    break;
                }
                first = self.objects.last().map(|o| o.key);
                one_side = Some(self.clone());
            }
        }
        if placed == 0 {
            return false;
        }
        // Keep the unused strip open. A generic filler must not become a
        // second cabinet on a single bed, or block the drawer front.
        let finish = |group: &mut Self| {
            group.protected.extend(slots.into_iter().flatten());
            group.wall_storage("wardrobe", "wardrobe", group.wall_goal("wardrobe"))
        };
        if !finish(self) {
            let Some(mut alternative) = one_side else {
                return false;
            };
            if !finish(&mut alternative) {
                return false;
            }
            *self = alternative;
        }
        self.edge("endtable", "endtable", self.wall_goal("bed-display"));
        true
    }
    fn core(&mut self, typ: &str) -> bool {
        let chair = if style::neutral(typ) {
            "chair"
        } else if matches!(typ, "courtyard" | "古风院落") {
            "reed"
        } else {
            "willow"
        };
        match self.z.kind.as_str() {
            "media" | "conversation" => {
                let tv = self.z.kind == "media";
                if !(self.item("coffee", "coffee", 0, 0, 0)
                    || self.item("coffee_compact", "coffee", 0, 0, 0))
                    || !self.item("sofa", "seat", 0, 2, 0)
                    || !(if tv {
                        self.item("tv", "tv_wall", 0, -3, 2) || self.item("tv", "tv_wall", 0, -2, 2)
                    } else {
                        self.item("settee", "seat", 0, -2, 2) || self.item("sofa", "seat", 0, -2, 2)
                    })
                {
                    return false;
                }
                let side = if scenes::rank(self.seed, "seat") & 1 == 0 {
                    1
                } else {
                    -1
                };
                if !self.item("endtable", "endtable", 2 * side, 2, 0)
                    || scenes::rank(self.seed, "pair") & 1 == 0
                {
                    self.item("endtable", "endtable", -2 * side, 2, 0);
                }
                for (key, sign) in [("armchair", side), ("cloud", -side)] {
                    self.item(key, "seat", 3 * sign, -1, if sign < 0 { 1 } else { 3 });
                }
            }
            "sleep" => return self.sleep(),
            "cooking" | "wash" => return self.wet_core(),
            "prep" => {
                if !self.item("island", "prep_counter", 0, 0, 0)
                    || !self.wall_storage("larder", "pantry", self.wall_goal("prep"))
                    || !self.wall_storage("sideboard", "pantry", self.wall_goal("pantry"))
                {
                    return false;
                }
                self.wall_storage("display", "crockery", self.wall_goal("crockery"));
            }
            "laundry" => {
                if !self.item("sink", "basin", 0, 0, 0)
                    || !self.wall_storage("wash_unit", "washer", self.wall_goal("washer"))
                    || !self.edge("basket", "linen", self.wall_goal("basket"))
                    || !self.wall_storage("sideboard", "linen", self.wall_goal("linen"))
                {
                    return false;
                }
            }
            "dining" | "conference" => {
                if !self.item("table", "table", 0, 0, 0) {
                    return false;
                }
                for x in [0, 1] {
                    self.item(chair, "seat", x, 2, 0);
                    self.item(chair, "seat", x, -2, 2);
                }
                if self.seats < 2
                    || !self
                        .objects
                        .iter()
                        .any(|o| o.role == "seat" && o.n == self.turn)
                    || !self
                        .objects
                        .iter()
                        .any(|o| o.role == "seat" && o.n == (self.turn + 2) % 4)
                {
                    return false;
                }
                self.near_edge("sideboard", "sideboard", [-3, 0]);
            }
            "training" | "equipment" => {
                if !self.near_edge("kit_rack", "equipment", [-3, 0])
                    || !self.near_edge("sideboard", "equipment", [3, 0])
                {
                    return false;
                }
                if self.z.kind == "equipment" && !self.item("endtable", "endtable", 0, 0, 0) {
                    return false;
                }
                self.near_edge("kit_rack", "equipment", [0, 3]);
            }
            "circulation" => return true,
            "study" | "reading" | "presentation" | "counter" | "care" => {
                let service = matches!(self.z.kind.as_str(), "counter" | "care");
                if service {
                    if !self.item("island", "counter", 0, 0, 0)
                        || !self.item(chair, "seat", 0, 2, 0)
                    {
                        return false;
                    }
                } else if !self.desk_pair(self.focal, self.turn, chair) {
                    return false;
                }
                if !self.near_edge(
                    if service { "sideboard" } else { "books" },
                    if service { "filing" } else { "bookcase" },
                    [-2, -2],
                ) {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }
    fn facing(&self, p: P) -> usize {
        let dx = self.focal[0] - p[0];
        let dz = self.focal[2] - p[2];
        if dz.abs() >= dx.abs() {
            if dz >= 0 { 2 } else { 0 }
        } else if dx >= 0 {
            1
        } else {
            3
        }
    }
    // Rank the complete rotated back, not the distance to an arbitrary
    // corner of a sub-zone. Physical checks still decide every placement.
    fn wall_storage(&mut self, key: &'static str, role: &'static str, goal: P) -> bool {
        let models = if matches!(key, "wardrobe" | "fridge" | "sideboard" | "books" | "tower") {
            self.ranked("floor", Some(key))
        } else {
            vec![key]
        };
        let mut sites = vec![];
        for (rank, &model) in models.iter().enumerate() {
            for &p in &self.z.cells {
                if self.volume.contains(&p)
                    || self.protected.contains(&p)
                    || self.access.contains(&p)
                    || self.intent.through.contains(&p)
                {
                    continue;
                }
                for n in 0..4 {
                    let piece = Piece::centered(model, p, n);
                    let backing = piece.backing(&self.shell.grid);
                    if backing >= 4 {
                        continue;
                    }
                    sites.push((backing, rank, distance(p, goal), n != self.facing(p), p, n));
                }
            }
        }
        sites.sort_unstable();
        sites
            .into_iter()
            .any(|(_, rank, _, _, p, n)| self.exact(models[rank], role, p, n))
    }
    fn near_edge(&mut self, key: &'static str, role: &'static str, target: [i32; 2]) -> bool {
        let ideal = self.at(target[0], target[1]);
        if space::storage(key) {
            return self.wall_storage(key, role, ideal);
        }
        let mut points = self.z.cells.iter().copied().collect::<Vec<_>>();
        points.sort_by_key(|&p| distance(p, ideal));
        for p in points.into_iter().take(65) {
            if distance(p, self.focal) < 4 || self.volume.contains(&p) {
                continue;
            }
            let n = self.facing(p);
            for k in [n, (n + 1) % 4, (n + 3) % 4] {
                if self.place(key, role, p, k) {
                    return true;
                }
            }
        }
        false
    }
    // Give a secondary grouping one shared anchor, orientation and use face.
    // Commit a pair only when both pieces and their clearances fit.
    fn satellite(&mut self) {
        if self.z.kind == "sleep" {
            self.bedroom_desk();
            return;
        }
        if self.z.cells.len() < 56 || self.floor.len() * 100 >= self.z.cells.len() * 26 {
            return;
        }
        let mut sites = self
            .walk
            .iter()
            .copied()
            .filter(|p| !self.volume.contains(p) && !self.access.contains(p))
            .map(|p| {
                (
                    std::cmp::Reverse(
                        self.floor
                            .iter()
                            .map(|&v| distance(v, p))
                            .min()
                            .unwrap_or(0),
                    ),
                    p,
                )
            })
            .collect::<Vec<_>>();
        sites.sort();
        for (std::cmp::Reverse(gap), p) in sites.into_iter().take(36) {
            if gap < 5 {
                break;
            }
            let n = self.facing(p);
            for dir in [n, (n + 1) % 4, (n + 3) % 4] {
                for side in [-1, 1] {
                    let mut group = self.clone();
                    let ok = match self.z.kind.as_str() {
                        "media" | "conversation" => {
                            group.place("endtable", "endtable", p, dir)
                                && group.place("cloud", "seat", shift(p, side, 0, 0, dir), dir)
                        }
                        _ => {
                            group.place("sideboard", "storage", p, dir)
                                && group.place(
                                    "plant",
                                    "plant",
                                    shift(p, if side < 0 { -1 } else { 2 }, 0, 0, dir),
                                    dir,
                                )
                        }
                    };
                    if ok {
                        *self = group;
                        return;
                    }
                }
            }
        }
    }
    fn edge(&mut self, key: &'static str, role: &'static str, goal: P) -> bool {
        if space::storage(key) {
            return self.wall_storage(key, role, goal);
        }
        let mut sites = self
            .z
            .cells
            .iter()
            .copied()
            .filter(|&p| crate::aesthetic::perimeter(self.z, p))
            .collect::<Vec<_>>();
        sites.sort_by_key(|&p| distance(p, goal));
        for p in sites {
            let n = self.facing(p);
            for dir in [n, (n + 1) % 4, (n + 3) % 4] {
                if self.place(key, role, p, dir) {
                    return true;
                }
            }
        }
        false
    }
    fn accents(&mut self, primary: bool, plush: bool) -> bool {
        let mut f = self.z.cells.iter().copied().collect::<Vec<_>>();
        for item in self
            .objects
            .clone()
            .into_iter()
            .filter(|o| matches!(o.key, "pc" | "healer"))
        {
            if !self
                .objects
                .iter()
                .any(|o| scenes::family(o.key) == "plant" && distance(o.p, item.p) <= 5)
            {
                let mut sites = f.clone();
                sites.sort_by_key(|&p| distance(p, item.p));
                if !sites
                    .into_iter()
                    .take_while(|&p| distance(p, item.p) <= 5)
                    .any(|p| self.place("plant", "plant", p, self.facing(p)))
                {
                    return false;
                }
            }
        }
        if !primary {
            return true;
        }
        let goal = self.wall_goal("high-contrast");
        if !self.edge("tower", "tall_storage", goal) {
            return false;
        }
        let tower = self.objects.last().unwrap().p;
        if !self.edge("plant", "plant", tower) {
            return false;
        }
        if plush {
            let bed = self
                .objects
                .iter()
                .find(|o| crate::bedside::pillow_support(o.key))
                .cloned();
            let on_bed = bed.is_some_and(|b| {
                self.place(
                    "doll",
                    "pillow_doll",
                    crate::aesthetic::pillow(b.p, b.n),
                    b.n,
                )
            });
            if !on_bed {
                if !self.edge("console", "display_console", self.at(3, -2)) {
                    return false;
                }
                let desk = self.objects.last().unwrap().clone();
                if ![desk.p, shift(desk.p, 1, 0, 0, desk.n)]
                    .into_iter()
                    .any(|p| {
                        p != self.focal
                            && self.place("doll", "pokedoll", plus(p, [0, 1, 0]), self.facing(p))
                    })
                {
                    return false;
                }
            }
        }
        if !self.edge("endtable", "endtable", tower) {
            return false;
        }
        let t = self.objects.last().unwrap().p;
        if !self.place("flowers", "table_detail", plus(t, [0, 1, 0]), self.turn) {
            return false;
        }
        let top = self.z.b[4];
        // A hanging plant cannot occupy a declared light mount. A single
        // missing mount can break the whole mirrored lighting orbit.
        f.retain(|p| {
            !self
                .shell
                .anchors
                .iter()
                .any(|a| a.kind == "fixture_mount" && a.position == [p[0], top, p[2]])
        });
        f.sort_by_cached_key(|&p| (distance(p, tower) / 5, self.draw("vine", p, 0)));
        f.iter()
            .any(|&p| self.place("vine", "hanging_plant", [p[0], top, p[2]], self.turn))
    }

    // Diversity is scoped to one job. Never feed historical penalties into
    // user-facing ratings or share observations across independent runs.
    fn decor_order(&self, key: &str) -> (bool, usize, usize, u8, std::cmp::Reverse<u32>, u64) {
        let seed = scenes::rank(self.seed, key);
        let score = self.preference(key).0;
        (
            !self.scoring.requested(key),
            self.objects.iter().filter(|o| o.key == key).count(),
            crate::decor::prior_uses(&self.history, key),
            crate::library::priority(key),
            std::cmp::Reverse(score + (seed % 850) as u32),
            seed,
        )
    }

    fn meal(&mut self) -> bool {
        let Some(rule) = scenes::meal(&self.z.kind) else {
            return true;
        };
        let mut pairs = vec![];
        let variants = |group: &[&'static str]| {
            group
                .iter()
                .copied()
                .chain(
                    crate::library::entries()
                        .filter(|(_, m)| group.contains(&m.slot))
                        .map(|(k, _)| k.as_str()),
                )
                .collect::<Vec<_>>()
        };
        let highs = variants(rule.high);
        for a in variants(rule.low) {
            for &b in &highs {
                if rule.fits(a, b) {
                    pairs.push((a, b));
                }
            }
        }
        for top in self
            .objects
            .clone()
            .into_iter()
            .filter(|o| crate::library::base(o.key) == rule.base)
        {
            pairs.sort_by_cached_key(|&(a, b)| {
                let roll = self.draw(a, top.p, top.n) ^ scenes::rank(self.seed, b);
                let score = self.preference(a).0 + self.preference(b).0;
                (
                    !self.scoring.requested(a) && !self.scoring.requested(b),
                    self.history.get(a).copied().unwrap_or(0)
                        + self.history.get(b).copied().unwrap_or(0),
                    crate::library::priority(a) + crate::library::priority(b),
                    std::cmp::Reverse(score + (roll % 1500) as u32),
                    roll,
                )
            });
            let orientation = (self.draw("setting", top.p, top.n) % 2) as i32;
            if !pairs.iter().any(|&(low, high)| {
                [orientation, 1 - orientation].into_iter().any(|x| {
                    let mut trial = self.clone();
                    if trial.exact(low, "table_detail", shift(top.p, x, 1, 0, top.n), top.n)
                        && trial.exact(
                            high,
                            "table_detail",
                            shift(top.p, 1 - x, 1, 0, top.n),
                            top.n,
                        )
                        && trial.sight_clear()
                    {
                        *self = trial;
                        return true;
                    }
                    false
                })
            }) {
                return false;
            }
        }
        true
    }

    fn apply_fixed(&mut self) -> bool {
        for t in crate::library::targets(self.z) {
            if self
                .objects
                .iter()
                .any(|o| o.key == t.key && o.p == t.p && o.n == t.n)
            {
                continue;
            }
            // A fixed anchor must have been placed by the normal core. Standalone
            // additions are limited to supported details and ancillary pieces.
            let Ok(a) = media::get(t.key) else {
                return false;
            };
            let role = match a.layer.as_str() {
                "wall" => "wall_detail",
                "tabletop" => "table_detail",
                "ceiling" => "hanging_plant",
                "floor" if scenes::feature(t.key).is_some() => "feature",
                "floor" if scenes::family(t.key) == "plant" => "plant",
                "floor" if scenes::family(t.key) == "books" => "bookcase",
                _ => return false,
            };
            let c = shift(t.p, (a.size[0] - 1) / 2, 0, (a.size[2] - 1) / 2, t.n);
            if !self.exact(t.key, role, c, t.n) {
                return false;
            }
        }
        true
    }
    fn focal_detail(&mut self) -> bool {
        if self
            .objects
            .iter()
            .any(|o| scenes::feature(o.key).is_some())
            || self.z.id != self.room.zones[0].id
        {
            return false;
        }
        let dolls = self.objects.iter().any(|o| o.key == "doll");
        let mut options = scenes::models()
            .filter(|&k| {
                scenes::feature(k).is_some()
                    && crate::scoring::decorative(k)
                    && scenes::allows(&self.room.kind, &self.z.kind, k)
                    && scenes::eligible_feature(k, self.cozy, dolls)
            })
            .collect::<Vec<_>>();
        if options.is_empty() {
            return false;
        }
        let optional = !matches!(self.z.kind.as_str(), "sleep" | "media" | "conversation");
        if optional
            && scenes::rank(self.seed, "restrained").is_multiple_of(3)
            && !options.iter().any(|k| self.scoring.requested(k))
        {
            return false;
        }
        // Evaluate actual free wall runs and usable tops *after* the essentials.
        // This is advice, not an exclusion by room area or by style.
        let floor_sites = options
            .iter()
            .copied()
            .filter(|k| media::get(k).is_ok_and(|m| m.layer == "floor"))
            .map(|k| (k, self.display_sites(k)))
            .collect::<BTreeMap<_, _>>();
        let spacious = floor_sites
            .iter()
            .any(|(&k, sites)| crate::decor::scale(k) == Some("large") && !sites.is_empty());
        let prefer_big = spacious && !scenes::rank(self.seed, "scale").is_multiple_of(3);
        let surface_sites = options
            .iter()
            .copied()
            .filter(|k| media::get(k).is_ok_and(|m| m.layer == "tabletop"))
            .map(|k| (k, self.available_tops(k)))
            .collect::<BTreeMap<_, _>>();
        // Pick the motif first, otherwise a large family wins on model count.
        options.sort_by_cached_key(|&k| {
            let motif = scenes::feature(k).unwrap();
            let uses = self
                .history
                .iter()
                .filter(|(other, _)| scenes::feature(other) == Some(motif))
                .map(|(_, n)| n)
                .sum::<usize>();
            (
                !self.scoring.requested(k),
                uses,
                floor_sites.get(k).is_some_and(Vec::is_empty)
                    || surface_sites.get(k).is_some_and(Vec::is_empty),
                (crate::decor::scale(k) == Some("large")) != prefer_big,
                crate::library::priority(k),
                scenes::rank(self.seed, motif),
                self.decor_order(k),
            )
        });
        for key in options {
            let mut trial = self.clone();
            let model = media::get(key).unwrap();
            let placed = match model.layer.as_str() {
                "floor" => floor_sites[key].iter().any(|&(p, n)| {
                    let mut candidate = self.clone();
                    if candidate.exact(key, "feature", p, n) && candidate.sight_clear() {
                        trial = candidate;
                        true
                    } else {
                        false
                    }
                }),
                "tabletop" => {
                    let mut placed = surface_sites[key].iter().any(|&(p, n)| {
                        let mut candidate = self.clone();
                        if candidate.exact(key, "table_detail", p, n) && candidate.sight_clear() {
                            trial = candidate;
                            true
                        } else {
                            false
                        }
                    });
                    if !placed
                        && crate::aesthetic::table_fraction(key) <= 0.60
                        && trial.edge("endtable", "endtable", self.wall_goal(key))
                    {
                        let t = trial.objects.last().unwrap().clone();
                        placed = trial.exact(key, "table_detail", plus(t.p, [0, 1, 0]), t.n);
                    }
                    placed
                }
                "wall" => self.z.cells.iter().any(|&p| {
                    [1, 2].into_iter().any(|y| {
                        (0..4).any(|n| trial.exact(key, "wall_detail", plus(p, [0, y, 0]), n))
                    })
                }),
                _ => false,
            };
            if placed && trial.sight_clear() {
                *self = trial;
                return true;
            }
        }
        false
    }
    fn add_detail(&mut self, typ: &str) {
        let mut featured = self.clone();
        if featured.focal_detail() {
            featured.fill(typ);
            if featured.ready() && featured.objects.iter().any(|o| o.role == "wall_detail") {
                *self = featured;
                return;
            }
        }
        self.fill(typ);
    }

    fn fill(&mut self, typ: &str) {
        self.satellite();
        // Furnish the quietest unclaimed corners as small, purpose-specific pairs.
        let area = self.z.cells.len();
        let (minimum, variety, coverage, _) = quotas(area);
        let goal = minimum + usize::from(area >= 49);
        let [lo, hi] = scenes::bounds(&self.z.kind);
        let desired = (area * (100 - (lo + hi) / 2)).div_ceil(100);
        let mut extras = match self.z.kind.as_str() {
            "sleep" => vec![
                ("console", "display_console"),
                ("blankets", "linen"),
                ("basket", "linen"),
                ("books", "bookcase"),
                ("plant", "plant"),
                ("endtable", "endtable"),
                ("sideboard", "storage"),
            ],
            "study" | "reading" | "presentation" | "conference" => vec![
                ("books", "bookcase"),
                ("sideboard", "storage"),
                ("plant", "plant"),
                ("endtable", "endtable"),
                ("tower", "filing"),
            ],
            "wash" | "laundry" => vec![
                ("basket", "linen"),
                ("sideboard", "linen"),
                ("plant", "plant"),
                ("endtable", "linen"),
                ("tower", "linen"),
            ],
            "cooking" | "prep" => vec![
                ("larder", "pantry"),
                ("sideboard", "pantry"),
                ("display", "crockery"),
                ("plant", "plant"),
                ("endtable", "endtable"),
                ("tower", "pantry"),
            ],
            "dining" => vec![
                ("sideboard", "pantry"),
                ("plant", "plant"),
                ("display", "crockery"),
                ("endtable", "endtable"),
                ("island", "serving"),
                ("larder", "pantry"),
            ],
            "counter" | "care" => vec![
                ("sideboard", "storage"),
                ("console", "display_console"),
                ("endtable", "endtable"),
                ("plant", "plant"),
                ("tower", "filing"),
            ],
            "training" | "equipment" => vec![
                ("kit_rack", "equipment"),
                ("sideboard", "equipment"),
                ("tower", "equipment"),
                ("endtable", "endtable"),
                ("plant", "plant"),
            ],
            "media" | "conversation" => vec![
                ("console", "display_console"),
                ("books", "bookcase"),
                ("endtable", "endtable"),
                ("plant", "plant"),
                ("sideboard", "storage"),
                ("display", "accent"),
            ],
            _ => vec![],
        };
        for key in [
            "market_crate",
            "serving_cart",
            "floor_basket",
            "record_rack",
        ] {
            if scenes::allows(&self.room.kind, &self.z.kind, key) {
                extras.push((key, "accent"));
            }
        }
        if style::neutral(typ) && !extras.is_empty() {
            extras.rotate_left(1)
        }
        for (key, _) in &mut extras {
            *key = self.variant(key);
        }
        for round in 0..(area / 5).clamp(4, 38) {
            let mut candidates = self
                .walk
                .iter()
                .copied()
                .filter(|p| {
                    !self.volume.contains(p)
                        && !self.access.contains(p)
                        && !self.protected.contains(p)
                        && distance(*p, self.focal) > 3
                })
                .map(|p| {
                    let gap = self
                        .floor
                        .iter()
                        .map(|&q| distance(p, q))
                        .min()
                        .unwrap_or(0);
                    (std::cmp::Reverse(gap), p)
                })
                .collect::<Vec<_>>();
            candidates.sort();
            let gap = candidates.first().map_or(0, |v| v.0.0);
            if self.count() >= goal
                && self.variety() >= variety
                && self.floor.len() >= desired
                && gap < 13
            {
                // An explicit secondary purpose can still use residual floor budget.
                extras.retain(|(key, _)| {
                    round == 0
                        && self.scoring.requested(key)
                        && !self
                            .objects
                            .iter()
                            .any(|o| scenes::family(o.key) == scenes::family(key))
                });
                if extras.is_empty() {
                    break;
                }
            }
            let mut added = false;
            let qty = |key: &str| {
                self.objects
                    .iter()
                    .filter(|o| scenes::family(o.key) == scenes::family(key))
                    .count()
            };
            extras.sort_by_cached_key(|&(key, _)| {
                let rank = if matches!(key, "books" | "sideboard") {
                    self.ranked("floor", Some(key))
                        .first()
                        .copied()
                        .unwrap_or(key)
                } else {
                    key
                };
                (
                    !self.scoring.requested(rank),
                    qty(key) > 0,
                    self.objects
                        .iter()
                        .filter(|o| {
                            media::get(o.key).is_ok_and(|m| {
                                m.layer == "floor"
                                    && (m.height_px - media::get(rank).unwrap().height_px).abs() < 4
                            })
                        })
                        .count(),
                    qty(key),
                    self.decor_order(rank),
                )
            });
            'search: for &(key, role) in &extras {
                if !scenes::substantial(key)
                    && (self.objects.iter().any(|o| !scenes::substantial(o.key))
                        || self.floor.len() + 1 >= self.z.cells.len() * 45 / 100
                            && self.floor.len() < coverage)
                {
                    continue;
                }
                if self
                    .objects
                    .iter()
                    .filter(|o| scenes::family(o.key) == scenes::family(key))
                    .count()
                    >= 3 + area / 80
                {
                    continue;
                }
                if space::storage(key) {
                    if let Some(&(_, goal)) = candidates.first()
                        && self.wall_storage(key, role, goal)
                    {
                        added = true;
                        break 'search;
                    }
                    continue;
                }
                for &(_, p) in candidates.iter().take(32) {
                    let n = self.facing(p);
                    if self.place(key, role, p, n) {
                        added = true;
                        break 'search;
                    }
                }
            }
            if !added || (self.floor.len() >= coverage && self.floor.len() >= desired) {
                break;
            }
        }
        let mut decorated = self.clone();
        decorated.companions();
        decorated.decorate();
        if decorated.ready() || decorated.objects.iter().filter(|o| o.key == "doll").count() <= 1 {
            *self = decorated;
        } else {
            // Extra displays may not cost the room its mandatory wall or work surface.
            self.decorate();
        }
    }
    fn companions(&mut self) {
        if !self.objects.iter().any(|o| o.key == "doll") {
            return;
        }
        let goal = scenes::doll_target(self.z.cells.len());
        for index in 1..goal {
            let dolls = self
                .objects
                .iter()
                .filter(|o| o.key == "doll")
                .map(|o| o.p)
                .collect::<Vec<_>>();
            let mut candidates = self
                .objects
                .iter()
                .filter(|o| matches!(scenes::family(o.key), "console" | "sideboard"))
                .filter(|o| {
                    [o.p, shift(o.p, 1, 0, 0, o.n)]
                        .iter()
                        .all(|&p| !self.volume.contains(&plus(p, [0, 1, 0])))
                })
                .flat_map(|o| [o.p, shift(o.p, 1, 0, 0, o.n)])
                .map(|p| plus(p, [0, 1, 0]))
                .filter(|&p| dolls.iter().all(|&d| distance(p, d) >= 9))
                .collect::<Vec<_>>();
            candidates
                .sort_by_key(|&p| std::cmp::Reverse(dolls.iter().map(|&d| distance(d, p)).min()));
            let mut added = false;
            let role = if index == 1 {
                "companion"
            } else {
                "third_doll"
            };
            for p in candidates {
                let mut trial = self.clone();
                if trial.place("doll", role, p, self.facing(p)) && trial.sight_clear() {
                    *self = trial;
                    added = true;
                    break;
                }
            }
            if !added && !self.display_corner(role, &dolls) {
                break;
            }
        }
    }

    fn display_corner(&mut self, role: &'static str, dolls: &[P]) -> bool {
        // Spare capacity only. A built-in display belongs against an opaque
        // wall and needs its own unobstructed front.
        if (self.floor.len() + 2) * 100 > self.z.cells.len() * 45 {
            return false;
        }
        let mut edges = self
            .walk
            .iter()
            .copied()
            .filter(|&p| crate::aesthetic::perimeter(self.z, p) && !self.volume.contains(&p))
            .collect::<Vec<_>>();
        edges.sort_by_key(|&p| {
            std::cmp::Reverse(dolls.iter().map(|&v| distance(plus(p, [0, 1, 0]), v)).min())
        });
        for p in edges {
            for n in 0..4 {
                if !(0..2).all(|x| style::wall(&self.shell.grid, shift(p, x, 0, 1, n))) {
                    continue;
                }
                let mut trial = self.clone();
                if !trial.place("console", "display_console", p, n) {
                    continue;
                }
                for x in 0..2 {
                    let at = shift(p, x, 1, 0, n);
                    if dolls.iter().any(|&d| distance(at, d) < 9) {
                        continue;
                    }
                    let mut furnished = trial.clone();
                    if furnished.place("doll", role, at, self.facing(at)) && furnished.sight_clear()
                    {
                        *self = furnished;
                        return true;
                    }
                }
            }
        }
        false
    }
    fn probe_space(&self, walk: &Cells, scene: &crate::geometry::Scene) -> Res<space::Audit> {
        space::inspect(
            self.shell,
            &self.shell.grid,
            self.z,
            &self.intent,
            walk,
            scene.models(),
        )
    }
    fn space_check(&self) -> Res<space::Audit> {
        self.probe_space(&self.walk, &self.volume)
    }
    fn sight_clear(&self) -> bool {
        self.entry.is_none_or(|e| {
            crate::aesthetic::visible(self.shell, self.z, e, self.focal, &self.volume)
        })
    }
    fn raised(&self) -> Vec<&'static str> {
        self.objects
            .iter()
            .filter(|o| {
                !matches!(scenes::family(o.key), "curtain" | "door")
                    && media::get(o.key)
                        .is_ok_and(|m| matches!(m.layer.as_str(), "tabletop" | "wall"))
            })
            .map(|o| o.key)
            .collect()
    }
    fn frames(&mut self) {
        // Keep a matching pair of curtains when both jambs are available.
        // Optional architectural details may never close a service lane.
        for kind in ["curtain", "door"] {
            let choices = self.ranked("wall", Some(kind));
            let mut sites = BTreeMap::<(P, usize), Vec<P>>::new();
            for &at in &self.z.cells {
                let p = plus(at, [0, i32::from(kind == "curtain"), 0]);
                for n in 0..4 {
                    let Some((mut opening, _)) = media::opening(self.shell, p, n, kind) else {
                        continue;
                    };
                    // Collapse contiguous panes to a canonical jamb.
                    for _ in 0..self.z.cells.len() {
                        let v = shift(opening, -1, 0, 0, n);
                        if !(if kind == "door" {
                            rugs::door(self.shell, v)
                        } else {
                            [-1, 0, 1].iter().any(|&dy| {
                                self.shell.grid.get(plus(v, [0, dy, 0])).contains("glass")
                            })
                        }) {
                            break;
                        }
                        opening = v;
                    }
                    sites.entry((opening, n)).or_default().push(p);
                }
            }
            for ((opening, n), mut points) in sites {
                let side = self.draw(kind, opening, n);
                if kind == "curtain" && side & 1 != 0 {
                    points.reverse();
                }
                let limit = if kind == "door" || side & 2 != 0 {
                    1
                } else {
                    2
                };
                for &key in &choices {
                    let mut trial = self.clone();
                    let mut count = 0;
                    for &p in &points {
                        let mut option = trial.clone();
                        if option.place(key, "wall_detail", p, n) && option.sight_clear() {
                            trial = option;
                            count += 1;
                            if count == limit {
                                break;
                            }
                        }
                    }
                    if count > 0 {
                        *self = trial;
                        break;
                    }
                }
            }
        }
    }
    fn decorate(&mut self) {
        if !self.meal() {
            return;
        }
        let food = scenes::meal(&self.z.kind).is_some();
        let area = self.z.cells.len();
        let mut surfaces = self
            .objects
            .iter()
            .filter(|o| media::tabletop(o.key))
            .cloned()
            .collect::<Vec<_>>();
        surfaces.sort_by_key(|o| {
            (
                food && scenes::family(o.key) != "sideboard",
                !matches!(o.role, "desk" | "prep_counter" | "island" | "table"),
                distance(o.p, self.focal) / 4,
                self.draw("support", o.p, o.n),
            )
        });
        let details = self.ranked("tabletop", None);
        let rich = self.cozy
            || matches!(
                self.z.kind.as_str(),
                "cooking" | "prep" | "dining" | "wash" | "laundry"
            );
        let limit = if rich {
            area.div_ceil(14).clamp(4, 9).max(if food { 5 } else { 4 })
        } else {
            area.div_ceil(35).clamp(1, 5)
        };
        let mut decorated = self
            .objects
            .iter()
            .filter(|o| o.key == "doll" || media::get(o.key).is_ok_and(|m| m.layer == "tabletop"))
            .map(|o| plus(o.p, [0, -1, 0]))
            .collect::<Cells>();
        let mut count = decorated.len();
        for top in surfaces {
            if count >= limit || self.restrained_addition(false) {
                break;
            }
            let a = media::get(top.key).unwrap();
            let surface = a.volume(top.p, top.n);
            if !decorated.is_disjoint(&surface) {
                continue;
            }
            let mut choices = details.clone();
            if top.role == "desk" {
                choices.retain(|&k| {
                    matches!(
                        k,
                        "writing" | "pencil_cup" | "book_stack" | "mail_tray" | "terrarium"
                    )
                });
            }
            choices.retain(|key| {
                scenes::supports(key, top.key)
                    && (!food || scenes::prefers(&self.z.kind, key))
                    && crate::aesthetic::table_fraction(key) / surface.len() as f64 <= 0.60
            });
            choices.sort_by_cached_key(|&key| {
                let fit = media::get(key).unwrap();
                let near_window = self
                    .intent
                    .windows
                    .iter()
                    .any(|&p| distance(p, plus(top.p, [0, 1, 0])) <= 2);
                let previous = self
                    .objects
                    .iter()
                    .filter(|o| {
                        media::get(o.key).is_ok_and(|m| {
                            m.layer == "tabletop" && (m.height_px - fit.height_px).abs() < 3
                        })
                    })
                    .count();
                (
                    food && !matches!(
                        key,
                        "kettle"
                            | "fruit_bowl"
                            | "utensil_pot"
                            | "spice_jars"
                            | "herb_pots"
                            | "mint_bowl"
                            | "chive_crock"
                            | "bottles"
                            | "tea_duo"
                            | "tray"
                    ),
                    !self.scoring.requested(key),
                    !scenes::prefers(&self.z.kind, key),
                    self.objects.iter().any(|o| o.key == key),
                    near_window && fit.height_px > 10,
                    previous,
                    self.decor_order(key),
                )
            });
            let mut cells = surface.iter().copied().collect::<Vec<_>>();
            cells.sort_by_cached_key(|&p| self.draw("table-detail", p, top.n));
            'surface: for key in choices {
                for &cell in &cells {
                    if !food
                        && layout::neighbors(cell)
                            .iter()
                            .any(|p| decorated.contains(p))
                    {
                        continue;
                    }
                    let mut trial = self.clone();
                    if trial.exact(key, "table_detail", plus(cell, [0, 1, 0]), top.n)
                        && trial.sight_clear()
                    {
                        *self = trial;
                        count += 1;
                        decorated.insert(cell);
                        break 'surface;
                    }
                }
            }
        }
        let mut walls = vec![];
        for &p in &self.z.cells {
            for n in 0..4 {
                let v = plus(p, [0, 1, 0]);
                let behind = shift(v, 0, 0, 1, n);
                if !inside(self.z.b, behind)
                    && style::wall(&self.shell.grid, behind)
                    && style::wall(&self.shell.grid, plus(behind, [0, -1, 0]))
                {
                    walls.push((v, n));
                    if v[1] < self.z.b[4] && style::wall(&self.shell.grid, plus(behind, [0, 1, 0]))
                    {
                        walls.push((plus(v, [0, 1, 0]), n));
                    }
                }
            }
        }
        let mut themes = self.ranked("wall", None);
        let mut hung = vec![];
        let spacing = if rich { 24 } else { 48 };
        let need = scenes::minimum(&self.z.kind, area).saturating_sub(self.raised().len());
        let target = area
            .div_ceil(spacing)
            .clamp(if food { 2 } else { 1 }, 5)
            .max(need);
        for _ in 0..target {
            if self.restrained_addition(true) {
                break;
            }
            walls.sort_by_key(|&(p, _)| {
                let supported = self.floor.contains(&[p[0], self.focal[1], p[2]]);
                (
                    !supported,
                    p[1] != self.focal[1] + 1,
                    if hung.is_empty() {
                        distance(p, self.focal) / 5
                    } else {
                        -hung.iter().map(|&v| distance(p, v)).min().unwrap() / 5
                    },
                    self.draw("wall", p, 0),
                )
            });
            let mut added = false;
            let raised = self.raised();
            themes.sort_by_cached_key(|&k| {
                let first = hung.is_empty();
                let secondary = first
                    && match self.z.kind.as_str() {
                        "circulation" => k != "key_board",
                        "wash" => k != "mirror",
                        "cooking" | "prep" => {
                            !matches!(k, "mug_rail" | "kitchen_rail" | "spice_wall" | "tea_towels")
                        }
                        "dining" => !matches!(k, "cup_shelf" | "mug_rail"),
                        _ => false,
                    };
                (
                    secondary,
                    !scenes::prefers(&self.z.kind, k),
                    raised.contains(&k),
                    self.decor_order(k),
                )
            });
            'find: for &key in &themes {
                for &(p, n) in &walls {
                    if self.volume.contains(&p) || hung.iter().any(|&v| distance(p, v) < 9) {
                        continue;
                    }
                    let mut trial = self.clone();
                    if trial.place(key, "wall_detail", p, n) && trial.sight_clear() {
                        *self = trial;
                        hung.push(p);
                        added = true;
                        break 'find;
                    }
                }
            }
            if !added {
                break;
            }
        }
    }
    fn ready(&self) -> bool {
        if self.z.kind == "sleep" && self.bedside_report().is_err() {
            return false;
        }
        if scenes::meal(&self.z.kind).is_some()
            && scenes::meal_audit(
                &self.z.kind,
                &self
                    .objects
                    .iter()
                    .map(|o| (o.key, o.p, o.n))
                    .collect::<Vec<_>>(),
            )
            .is_err()
        {
            return false;
        }
        if self.z.id == self.room.zones[0].id && self.z.kind != "circulation" {
            let profile = self
                .objects
                .iter()
                .filter_map(|o| {
                    let m = media::get(o.key).ok()?;
                    (m.layer == "floor" && crate::aesthetic::perimeter(self.z, o.p))
                        .then_some((o.p, m.height_px))
                })
                .collect::<Vec<_>>();
            if !crate::aesthetic::stepped(&profile) {
                return false;
            }
        }
        if !scenes::in_range(&self.z.kind, self.walk.len(), self.z.cells.len())
            || !scenes::missing(&self.z.kind, self.objects.iter().map(|o| o.key)).is_empty()
        {
            return false;
        }
        if !self
            .raised()
            .iter()
            .any(|key| !matches!(scenes::family(key), "door" | "curtain"))
        {
            return false;
        }
        if self.space_check().is_err() {
            return false;
        }
        if self.z.kind == "circulation" {
            return self.touches >= 1;
        }
        let (minimum, variety, coverage, details) = quotas(self.z.cells.len());
        let raised = self.raised();
        let needed = scenes::minimum(&self.z.kind, self.z.cells.len());
        if raised.len() < needed
            || (needed >= 3 && raised.iter().collect::<BTreeSet<_>>().len() < 2)
        {
            return false;
        }
        let [cx, cz] = layout::center(self.z.b);
        let centered = self.z.kind == "training"
            || self
                .floor
                .iter()
                .any(|p| (2 * p[0] - cx).abs() <= 3 && (2 * p[2] - cz).abs() <= 3);
        centered
            && self.entry.is_none_or(|entry| {
                crate::aesthetic::visible(self.shell, self.z, entry, self.focal, &self.volume)
                    && crate::aesthetic::transit(
                        self.shell, self.z, entry, self.focal, self.turn, &self.walk,
                    )
            })
            && self.count() >= minimum
            && self.variety() >= variety
            && self.floor.len() >= coverage
            && self.touches >= details
            && style::largest_blank(&self.z.cells, &self.floor, &self.access) < 5
    }
    fn view(&self) -> Option<crate::view::Profile> {
        crate::view::profile(
            self.shell,
            self.z,
            self.entry?,
            self.focal,
            &self.walk,
            &self.volume,
        )
    }
    fn score(&self) -> i64 {
        let arrangement = self.floor.len().min(self.z.cells.len() * 30 / 100)
            + self.count()
            + self.variety() * 2
            + self.touches * 3;
        let integrated = self.objects.iter().any(|o| o.key == "coffee");
        let pillow = self.objects.iter().any(|o| o.role == "pillow_doll");
        let path = self.view().map_or(0, |v| v.preference(self.cozy));
        let details = self.raised().into_iter().collect::<BTreeSet<_>>().len();
        let dolls = self.objects.iter().filter(|o| o.key == "doll").count();
        let workspace =
            self.room.kind == "bedroom" && self.objects.iter().any(|o| o.role == "desk");
        let fallback = self
            .objects
            .iter()
            .filter(|o| !scenes::prefers(&self.z.kind, o.key))
            .count();
        // Compare complete viable layouts using the same per-item preferences.
        let mut seen = BTreeMap::new();
        let mut sum = 0i64;
        for o in &self.objects {
            let scored = self.scoring.resolved_key(self.z, o.key, o.role);
            let n = seen.entry(scored).or_insert(0usize);
            sum += i64::from(self.scoring.rate(self.z, scored, *n).score_100);
            *n += 1;
        }
        let taste = sum / (500 * self.objects.len().max(1) as i64);
        let backing_cost = self
            .objects
            .iter()
            .filter(|o| space::storage(o.key))
            .map(|o| i64::from(Piece::new(o.key, o.p, o.n).backing(&self.shell.grid)))
            .sum::<i64>();
        arrangement as i64 + taste - 2 * fallback as i64 - 3 * backing_cost
            + path
            + 10 * i64::from(integrated)
            + 5 * i64::from(pillow)
            + 3 * details as i64
            + 6 * dolls as i64
            + 5 * i64::from(workspace)
    }
}

#[derive(Clone)]
struct Brief<'a> {
    reserved: std::sync::Arc<Cells>,
    previous: std::sync::Arc<BTreeSet<crate::decor::Signature>>,
    beams: Option<&'a crate::light::Beams>,
    history: std::sync::Arc<BTreeMap<&'static str, usize>>,
    scoring: &'a crate::scoring::Context,
    seed: u64,
    primary: bool,
    pc: bool,
    heal: bool,
    cozy: bool,
    plush: bool,
    entries: &'a [rugs::Group],
}
fn compose<'a>(
    s: &'a Shell,
    room: &'a Room,
    z: &'a Zone,
    typ: &str,
    q: Option<&Quality>,
    brief: Brief<'a>,
) -> Res<Set<'a>> {
    let Brief {
        reserved,
        previous,
        beams,
        history,
        scoring,
        seed,
        primary,
        pc,
        heal,
        cozy,
        plush,
        entries,
    } = brief;
    let [x, k] = layout::center(z.b);
    let mut centers = z
        .cells
        .iter()
        .copied()
        .filter(|p| (2 * p[0] - x).abs() <= 3 && (2 * p[2] - k).abs() <= 3)
        .collect::<Vec<_>>();
    centers.sort_by_cached_key(|p| {
        (
            (2 * p[0] - x).pow(2) + (2 * p[2] - k).pow(2),
            scenes::rank(seed, &format!("{p:?}")),
        )
    });
    let intent = std::sync::Arc::new(Intent::derive(s, z, q.map(|v| v.entry)));
    if z.kind == "training" && intent.activity.len() != 9 {
        return Err(format!(
            "L2 {}: no complete 3x3 training area outside entrances",
            z.id
        ));
    }
    if z.kind == "circulation" {
        let mut group = Set::new(
            s,
            room,
            z,
            (
                *centers
                    .first()
                    .or_else(|| z.cells.first())
                    .ok_or("empty passage")?,
                0,
            ),
            q,
            intent.clone(),
            scoring,
        );
        group.reserved = reserved.clone();
        group.beams = beams;
        if !group.thresholds(entries) || !group.apply_fixed() {
            return Err(format!(
                "{} invalid threshold or fixed wall decoration",
                z.id
            ));
        }
        group.seed = seed;
        let plain = group.clone();
        group.frames();
        group.decorate();
        if !group.ready() {
            group = plain;
            group.decorate();
        }
        if !group.ready() {
            return Err(format!(
                "{}: passage requires a supported wayfinding detail and 88% clear floor",
                z.id
            ));
        }
        return Ok(group);
    }
    let mut best: Option<Set> = None;
    let mut metrics = (0, 0, 0, 0);
    let sky = crate::daylight::Preference::new(&s.grid, z);
    let mut best_score = (false, i64::MIN, 0u64);
    let vary = crate::decor::anchors(&z.kind).is_some();
    let start = (scenes::rank(seed, "turn") % 4) as usize;
    let mut viable = 0;
    let mut spatial_error = None;
    let trials = std::rc::Rc::new(std::cell::RefCell::new(BTreeMap::new()));
    for focal in centers {
        for turn in 0..4 {
            let n = (start + turn) % 4;
            let mut group = Set::new(s, room, z, (focal, n), q, intent.clone(), scoring);
            group.rejections = trials.clone();
            group.reserved = reserved.clone();
            group.beams = beams;
            group.cozy = cozy;
            group.history = history.clone();
            group.seed = scenes::rank(seed, &format!("{focal:?}/{n}"));
            if !group.thresholds(entries)
                || !group.core(typ)
                || !scenes::missing(&z.kind, group.objects.iter().map(|o| o.key)).is_empty()
                || (pc && !group.near_edge("pc", "trainer_pc", [2, -2]))
                || (heal && !group.near_edge("healer", "healer", [-2, 2]))
            {
                continue;
            }
            if !group.accents(primary, plush) || !group.apply_fixed() {
                continue;
            }
            let core = group.clone();
            group.frames();
            let framed = group.objects.len() > core.objects.len();
            group.add_detail(typ);
            if framed && !group.ready() {
                group = core;
                group.add_detail(typ);
            }
            if primary && !group.objects.iter().any(|o| o.role == "wall_detail") {
                continue;
            }
            metrics = metrics.max((
                group.count(),
                group.variety(),
                group.floor.len(),
                group.touches,
            ));
            if let Err(e) = group.space_check() {
                spatial_error = Some(e);
                continue;
            }
            if group.ready() {
                viable += 1;
                let work = group
                    .objects
                    .iter()
                    .filter(|o| {
                        matches!(
                            o.role,
                            "desk" | "prep_counter" | "island" | "counter" | "table"
                        )
                    })
                    .map(|o| (o.p, o.n));
                let value = group.score() + sky.score(&s.grid, &group.volume, work);
                let fresh = previous.is_empty()
                    || crate::decor::signature(&z.kind, &group.native())
                        .is_some_and(|sig| !previous.contains(&sig));
                // Compare only fully viable plans. Small seeded differences
                // let near-equivalent designs alternate without altering audit scores.
                let draw = scenes::rank(group.seed, "layout");
                let score = (fresh, value + (draw % 5) as i64, draw);
                if score > best_score {
                    best_score = score;
                    best = Some(group);
                }
            }
        }
        let enough = if vary {
            viable >= 12 || (viable >= 6 && best_score.0)
        } else {
            viable >= 4 || (best.is_some() && q.is_none())
        };
        if enough {
            break;
        }
    }
    let (pieces, unique, cells, _) = quotas(z.cells.len());
    let required = (
        pieces,
        unique,
        cells,
        scenes::minimum(&z.kind, z.cells.len()),
    );
    let essentials = scenes::required(&z.kind);
    let free = scenes::bounds(&z.kind);
    if best.is_none()
        && let Some(message) = spatial_error
    {
        return Err(message);
    }
    if best.is_none()
        && let Some(t) = crate::library::targets(z).next()
    {
        return Err(format!(
            "{}: no valid layout with fixed {} at {:?} facing {}. Check the functional anchor, support, access, view and quotas.",
            z.id,
            t.key,
            t.p,
            media::DIR[t.n]
        ));
    }
    best.ok_or_else(||format!("{} ({}): no complete accessible Immersive Furniture set. Required families {essentials:?}, walkable bounds {free:?}%. Best (floor pieces, unique models, physical cells, raised details) {metrics:?}, required {required:?}. Check room width, windows, headroom, use positions, entry mats and full clearance for the table rug or both bed runners.",z.id,z.kind))
}
#[cfg(test)]
pub fn furnish(
    s: &Shell,
    rooms: &[Room],
    typ: &str,
    layout_seed: u64,
    config: &crate::scoring::Config,
    q: Option<&Quality>,
) -> Res<(Value, Value, Value)> {
    furnish_lit(s, rooms, typ, layout_seed, config, q, &Default::default())
}
pub fn furnish_lit(
    s: &Shell,
    rooms: &[Room],
    typ: &str,
    layout_seed: u64,
    config: &crate::scoring::Config,
    q: Option<&Quality>,
    limits: &crate::light::Limits,
) -> Res<(Value, Value, Value)> {
    config.check_beds(rooms)?;
    let reserved = std::sync::Arc::new(crate::light::reserved(s, rooms, limits)?);
    let beams = crate::light::Beams::map(s, rooms, limits);
    let mut retried = vec![];
    if q.is_some_and(|q| !q.mods.contains("immersive_furniture")) {
        return Err("Immersive Furniture required. No vanilla furniture fallback.".into());
    }
    let has_mod = q.is_some_and(|q| q.mods.contains("cobblemon"));
    let core = matches!(
        typ,
        "研究所" | "research" | "pokecenter" | "宝可梦中心" | "public" | "公共服务"
    );
    if core && !has_mod {
        return Err("core service requires Cobblemon".into());
    }
    let ordered = rooms
        .iter()
        .flat_map(|r| r.zones.iter().map(move |z| (r, z)))
        .collect::<Vec<_>>();
    let pc_zone = ordered
        .iter()
        .filter(|(_, z)| style::eligible_pc(&z.kind) && (z.kind != "counter" || core))
        .min_by_key(|(_, z)| match z.kind.as_str() {
            "care" => 0,
            "counter" if core => 0,
            "study" => 1,
            "reading" => 2,
            _ => 3,
        })
        .map(|(_, z)| &z.id);
    let heal_zone = ordered
        .iter()
        .filter(|(_, z)| style::eligible_heal(&z.kind))
        .min_by_key(|(r, z)| {
            if z.kind == "care" {
                0
            } else if r.kind == "reception" {
                1
            } else {
                2
            }
        })
        .map(|(_, z)| &z.id);
    let pc = has_mod && (style::home(typ) || core);
    let healer = has_mod && style::service(typ);
    if pc && pc_zone.is_none() || healer && heal_zone.is_none() {
        return Err("missing room for required Cobblemon facility".into());
    }
    let mut zones = vec![];
    let mut operations = vec![];
    let mut arrangements = vec![];
    let mut proposed = crate::geometry::Scene::default();
    let mut circulation = vec![];
    let mut summaries = BTreeMap::<String, usize>::new();
    let thresholds = rugs::thresholds(s, rooms, q.map(|q| q.entry));
    let base_seed = scenes::rank(layout_seed, &s.manifest["seed"].to_string());
    let mut history = BTreeMap::<&'static str, usize>::new();
    let mut layouts = BTreeMap::<&str, BTreeSet<crate::decor::Signature>>::new();
    for r in rooms {
        let palette = crate::aesthetic::finishes(s, r, typ)?;
        let previous = history
            .keys()
            .copied()
            .filter(|k| matches!(scenes::family(k), "bed" | "seating" | "table"))
            .collect::<BTreeSet<&str>>();
        let mut walk = r.cells.clone();
        let mut access = Cells::new();
        for z in &r.zones {
            let seed = scenes::rank(base_seed, &z.id);
            let mut scoring = config.resolve(typ, z);
            if q.is_some() {
                scoring.other_rooms.extend(previous.iter().copied());
            }
            let request = Brief {
                reserved: reserved.clone(),
                previous: std::sync::Arc::new(
                    layouts.get(z.kind.as_str()).cloned().unwrap_or_default(),
                ),
                beams: beams.active().then_some(&beams),
                history: std::sync::Arc::new(history.clone()),
                scoring: &scoring,
                seed,
                pc: pc && pc_zone == Some(&z.id),
                heal: healer && heal_zone == Some(&z.id),
                primary: r.zones[0].id == z.id,
                cozy: crate::aesthetic::cozy(typ, &r.kind),
                plush: q.is_some_and(|q| q.mods.contains("pokeblocks"))
                    && crate::aesthetic::doll_room(typ, &r.kind, &z.kind),
                entries: thresholds.get(z),
            };
            let mut set = match compose(s, r, z, typ, q, request.clone()) {
                Ok(set) => set,
                Err(_) if beams.active() => {
                    // Feasible layouts may use overlapping light sources.
                    // Retry normal selection, retaining every final hard gate.
                    retried.push(z.id.clone());
                    compose(
                        s,
                        r,
                        z,
                        typ,
                        q,
                        Brief {
                            beams: None,
                            ..request
                        },
                    )?
                }
                Err(e) => return Err(e),
            };
            set.access.extend(set.space_check()?.positions());
            for model in set.volume.models() {
                proposed.add(model.clone())?;
            }
            let a = s
                .anchors
                .iter()
                .filter(|a| a.kind == "furniture_zone")
                .min_by_key(|a| (!inside(z.b, a.position), distance(a.position, set.focal)))
                .ok_or("missing furniture zone")?;
            let mut ids = vec![];
            for obj in &set.objects {
                *history.entry(obj.key).or_insert(0usize) += 1;
                let Object { key, role, p, n } = *obj;
                let asset = media::get(key).ok();
                let face = media::DIR[n];
                let blocks = match key {
                    "doll" => vec![(
                        p,
                        format!("{}[facing={face}]", scoring.resolved_key(z, key, role)),
                    )],
                    "pc" => vec![
                        (
                            p,
                            format!("cobblemon:pc[facing={face},on=false,part=bottom]"),
                        ),
                        (
                            plus(p, [0, 1, 0]),
                            format!("cobblemon:pc[facing={face},on=false,part=top]"),
                        ),
                    ],
                    "healer" => vec![(
                        p,
                        format!("cobblemon:healing_machine[charge=0,facing={face},natural=false]"),
                    )],
                    _ => asset.ok_or("unknown piece")?.blocks(p, n),
                };
                if asset.is_some() {
                    *summaries.entry(key.to_string()).or_default() += 1;
                }
                for (at, b) in blocks {
                    let id = format!("{}.{}", z.id, ids.len());
                    let layer = asset.map_or(
                        if key == "doll" {
                            "tabletop"
                        } else if at == p {
                            "floor"
                        } else {
                            "pc_upper"
                        },
                        |m| m.layer.as_str(),
                    );
                    let mut meta = json!({"room":r.id,"zone":z.id,"role":if asset.is_none()&&p!=at{"pc_display"}else{role},"master":p,"layer":layer,"focal":set.focal,"offset":delta(at,a.position),"rotation_degrees":n*90});
                    meta["palette"] = palette.clone();
                    if let Some(asset) = asset {
                        meta["model"] = asset.stamp(key);
                    }
                    operations.push(json!({"op_id":id,"kind":"place_furniture","position":at,"block":b,"anchor_id":a.anchor_id,"optional":false,"metadata":meta}));
                    ids.push(id);
                }
            }
            walk.retain(|p| !z.cells.contains(p) || set.walk.contains(p));
            access.extend(&set.access);
            let mut seen = BTreeMap::new();
            let ratings = set
                .objects
                .iter()
                .map(|o| {
                    let scored = scoring.resolved_key(z, o.key, o.role);
                    let n = seen.entry(scored).or_insert(0usize);
                    let rating = scoring.rate(z, scored, *n);
                    *n += 1;
                    json!({"key":o.key,"model":scored,"position":o.p,"role":o.role,"rating":rating})
                })
                .collect::<Vec<_>>();
            let bedside = set.bedside_report()?;
            let native = set.native();
            if let Some(sig) = crate::decor::signature(&z.kind, &native) {
                layouts.entry(&z.kind).or_default().insert(sig);
            }
            let arrangement = crate::decor::report(
                &z.kind,
                &native,
                &ratings,
                scoring.restrained,
                z.cells.len(),
            );
            arrangements.push(json!({"zone":z.id,"room":r.id,"arrangement":arrangement,"rejection_reasons":*set.rejections.borrow(),"bedside":bedside,"ratings":ratings,"scoring":scoring,"pieces":set.count(),"models":set.variety(),"floor_cells":set.floor.len(),"accents":set.touches}));
            zones.push(json!({"zone_id":z.id,"room_id":r.id,"theme":z.kind,"bounds":z.b,"center_xz_twice":layout::center(z.b),
                "anchor_id":a.anchor_id,"focal":set.focal,"orientation":set.turn,"rug_groups":set.rugs,"entry_view":set.view(),"primary":set.objects.iter().find(|o|o.role!="threshold").map_or("transition",|o|o.role),"access":set.access,"operation_ids":ids}));
        }
        if walk.is_empty() || connected(&walk) != walk || !access.is_subset(&walk) {
            return Err(format!("{} disconnected across clusters", r.id));
        }
        circulation.push(json!({"room_id":r.id,"walkable":walk.len(),"access":access,"reserved_path_cells":walk.iter().filter(|&&p|!s.clearance(p)).collect::<Vec<_>>()}));
    }
    let mounts = s
        .anchors
        .iter()
        .filter(|a| a.kind == "fixture_mount")
        .map(|a| &a.anchor_id)
        .collect::<Vec<_>>();
    let plan = json!({"build_id":s.manifest["build_id"],"base_hash":s.manifest["base_hash"],"schema":"svoxel.interior_plan.v1",
        "rooms":rooms.iter().map(|r|{let mut v=layout::room_value(r);v["stamp"]=s.meta();v["building_type"]=json!(typ);v}).collect::<Vec<_>>(),
        "circulation":circulation,"furniture_zones":zones,"reserved_light_mounts":mounts});
    let mut audit = s.meta();
    audit["unassigned_functions"] = json!(layout::missing(typ, rooms)?);
    audit["operations"] = json!(operations.len());
    audit["models"] = json!(summaries);
    audit["geometry"] = proposed.report();
    audit["unavailable_thresholds"] = json!(thresholds.skipped);
    audit["beam_preference"] = json!({"enabled":beams.active(),"retry_without_preference":retried});
    audit["layout_seed"] = json!(layout_seed);
    audit["room_decor"] = crate::decor::by_room(&arrangements);
    audit["groups"] = json!(arrangements);
    audit["ok"] = json!(true);
    Ok((plan, s.patch("interior", operations), audit))
}
