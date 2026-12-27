//! Native furniture compositions for the production workflow.
use crate::{
    P, Res, Shell, inside,
    layout::{self, Cells, Room, Zone, connected, delta, distance},
    media::{self, plus, rot},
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
        "media" => "沙发和电视相向，中心茶几、地毯、边柜，侧面补单椅和台面细节",
        "conversation" => "相向座位、茶几、边几和茶盘",
        "dining" | "conference" => "围桌对坐，边柜和餐具或文具，留出椅后通道",
        "cooking" => "中岛、灶台、水槽、备餐柜与调味罐",
        "sleep" => "主床、双床头柜、衣橱与梳妆收纳",
        "wash" | "laundry" => "淋浴、洗面柜、洁具、收纳、镜面或毛巾",
        "circulation" => "沿通路点缀壁饰，保留入口净空",
        "care" | "counter" => "服务台、接待座位、收纳和留有操作面的功能设施",
        "training" => "训练标识、两侧休息位和器具收纳，留出中央训练面",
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
    shell: &'a Shell,
    z: &'a Zone,
    focal: P,
    turn: usize,
    objects: Vec<Object>,
    volume: Cells,
    floor: Cells,
    walk: Cells,
    access: Cells,
    protected: Cells,
    tables: Cells,
    seats: usize,
    touches: usize,
    entry: Option<P>,
}
fn shift(p: P, x: i32, y: i32, z: i32, n: usize) -> P {
    plus(p, rot([x, y, z], n))
}
impl<'a> Set<'a> {
    fn new(shell: &'a Shell, z: &'a Zone, focal: P, n: usize, q: Option<&Quality>) -> Self {
        let mut protected = Cells::new();
        if let Some(q) = q {
            protected.insert(q.entry);
        }
        for &p in &z.cells {
            if layout::neighbors(p)
                .iter()
                .any(|&v| shell.grid.get(v).contains("_door["))
            {
                protected.insert(p);
            }
        }
        Self {
            shell,
            z,
            focal,
            turn: n,
            objects: vec![],
            volume: Cells::new(),
            floor: Cells::new(),
            walk: z.cells.clone(),
            access: Cells::new(),
            protected,
            tables: Cells::new(),
            seats: 0,
            touches: 0,
            entry: q.map(|q| q.entry),
        }
    }
    fn at(&self, x: i32, z: i32) -> P {
        shift(self.focal, x, 0, z, self.turn)
    }
    fn count(&self) -> usize {
        self.objects
            .iter()
            .filter(|o| media::get(o.key).is_ok_and(|a| a.layer == "floor"))
            .count()
    }
    fn variety(&self) -> usize {
        self.objects
            .iter()
            .filter(|o| media::get(o.key).is_ok_and(|a| a.layer == "floor"))
            .map(|o| o.key)
            .collect::<BTreeSet<_>>()
            .len()
    }
    fn place(&mut self, key: &'static str, role: &'static str, center: P, n: usize) -> bool {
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
        if !inside(self.z.b, p) || self.volume.contains(&p) {
            return false;
        }
        let cells = match asset {
            Some(a) => a.volume(p, n),
            None if key == "pc" => Cells::from([p, plus(p, [0, 1, 0])]),
            None => Cells::from([p]),
        };
        let mut footprint = Cells::new();
        let mut blocks = Cells::new();
        let back = rot([0, 0, 1], n);
        for &v in &cells {
            let at = [v[0], self.focal[1], v[2]];
            if !inside(self.z.b, v)
                || !self.z.cells.contains(&at)
                || self.volume.contains(&v)
                || !self.shell.writable(v)
                || !self.shell.clearance(v)
                || (layer != "rug" && style::reserve_windows(self.shell, v))
            {
                return false;
            }
            if layer == "ceiling"
                && (!crate::aesthetic::ceiling(&self.shell.grid, v) || v[1] < self.focal[1] + 2)
            {
                return false;
            }
            if layer == "wall" && !style::wall(&self.shell.grid, plus(v, back)) {
                return false;
            }
            if layer == "tabletop" && !self.tables.contains(&plus(v, [0, -1, 0])) {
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
        if !blocks.is_disjoint(&self.access) || !blocks.is_disjoint(&self.protected) {
            return false;
        }
        let mut front = None;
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
                front = options.first().copied();
                if front.is_none() {
                    return false;
                }
            }
            let walking: Cells = self.walk.difference(&blocks).copied().collect();
            if walking.len() * 100
                < self.z.cells.len() * (if self.z.kind == "circulation" { 88 } else { 55 })
                || connected(&walking) != walking
            {
                return false;
            }
            self.walk = walking;
        }
        if let Some(v) = front {
            self.access.insert(v);
        }
        if media::tabletop(key) {
            self.tables.extend(&footprint);
        }
        if layer == "floor" {
            self.floor.extend(&footprint);
        }
        if layer == "wall" || layer == "tabletop" {
            self.touches += 1;
        }
        if role == "seat" {
            self.seats += 1;
        }
        self.volume.extend(cells);
        self.objects.push(Object { key, role, p, n });
        true
    }
    fn item(&mut self, key: &'static str, role: &'static str, x: i32, z: i32, face: usize) -> bool {
        self.place(key, role, self.at(x, z), (face + self.turn) % 4)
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
                if !self.item("coffee", "coffee", 0, 0, 0)
                    || !self.item("sofa", "seat", 0, 2, 0)
                    || !(if tv {
                        self.item("tv", "tv_wall", 0, -3, 2) || self.item("tv", "tv_wall", 0, -2, 2)
                    } else {
                        self.item("settee", "seat", 0, -2, 2) || self.item("sofa", "seat", 0, -2, 2)
                    })
                {
                    return false;
                }
                self.item("runner", "rug", 0, 1, 0);
                self.item("endtable", "endtable", -2, 2, 0);
                self.item("endtable", "endtable", 2, 2, 0);
                self.item("armchair", "seat", -3, -1, 1);
                self.item("cloud", "seat", 3, -1, 3);
            }
            "sleep" => {
                if !self.item("bed", "bed", 0, 1, 0)
                    || !self.item("nightstand", "nightstand", -2, 2, 0)
                    || !self.item("nightstand", "nightstand", 2, 2, 0)
                {
                    return false;
                }
                self.item("runner", "rug", 0, -2, 0);
                if !self.near_edge("wardrobe", "wardrobe", [-2, -3]) {
                    return false;
                }
                self.near_edge("endtable", "endtable", [2, -2]);
            }
            "cooking" => {
                if !self.item("island", "island", 0, 0, 0)
                    || !self.item("sink", "sink", -1, -2, 2)
                    || !self.item("oven", "range", 1, -2, 2)
                {
                    return false;
                }
                if !self.near_edge("sideboard", "pantry", [3, -2]) {
                    return false;
                }
                self.item("mat", "rug", 0, -1, 0);
                self.item(chair, "seat", 0, 2, 0);
                self.item(chair, "seat", 1, 2, 0);
            }
            "wash" | "laundry" => {
                if !self.item("sink", "basin", 0, -1, 2)
                    || !self.near_edge("shower", "shower", [-2, -2])
                    || !self.near_edge("wc", "toilet", [2, 2])
                    || !self.near_edge("endtable", "linen", [-2, 2])
                {
                    return false;
                }
                self.item("mat", "rug", 0, 0, 0);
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
            "training" => {
                if !self.item("mat", "rug", 0, 0, 0)
                    || !self.near_edge("sideboard", "equipment", [-3, 0])
                {
                    return false;
                }
                self.near_edge("sofa", "seat", [0, 3]);
                self.near_edge("sofa", "seat", [0, -3]);
            }
            "circulation" => return true,
            _ => {
                let service = matches!(self.z.kind.as_str(), "counter" | "care");
                if !self.item(
                    if service { "island" } else { "table" },
                    if service { "counter" } else { "desk" },
                    0,
                    0,
                    0,
                ) || !self.item(chair, "seat", 0, 2, 0)
                {
                    return false;
                }
                if !self.near_edge(
                    if service { "sideboard" } else { "books" },
                    if service { "filing" } else { "bookcase" },
                    [-2, -2],
                ) {
                    return false;
                }
                self.near_edge("armchair", "seat", [3, 2]);
                self.item("runner", "rug", 0, 1, 0);
            }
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
    fn near_edge(&mut self, key: &'static str, role: &'static str, target: [i32; 2]) -> bool {
        let ideal = self.at(target[0], target[1]);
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
                        "wash" | "laundry" | "cooking" | "dining" => {
                            group.place("sideboard", "storage", p, dir)
                                && group.place(
                                    "plant",
                                    "plant",
                                    shift(p, if side == -1 { -1 } else { 2 }, 0, 0, dir),
                                    dir,
                                )
                        }
                        "sleep" => {
                            group.place("table", "vanity", p, dir)
                                && group.place(
                                    "reed",
                                    "seat",
                                    shift(p, 0, 0, -2, dir),
                                    (dir + 2) % 4,
                                )
                        }
                        _ => {
                            group.place("endtable", "endtable", p, dir)
                                && group.place("cloud", "seat", shift(p, side, 0, 0, dir), dir)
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
        f.sort_by_key(|&p| distance(p, self.focal));
        if !self
            .objects
            .iter()
            .any(|o| matches!(o.key, "mat" | "runner"))
        {
            let mut ok = false;
            for &p in f.iter().take(17) {
                if (0..4).any(|n| self.place("runner", "rug", p, n)) {
                    ok = true;
                    break;
                }
            }
            if !ok {
                return false;
            }
        }
        for item in self
            .objects
            .clone()
            .into_iter()
            .filter(|o| matches!(o.key, "pc" | "healer"))
        {
            let front = shift(item.p, 0, 0, -1, item.n);
            if !self.objects.iter().any(|o| {
                matches!(o.key, "mat" | "runner")
                    && distance(o.p, front) <= 4
                    && distance(o.p, item.p) <= 9
            }) && !(0..4).any(|n| self.place("mat", "service_rug", front, n))
            {
                return false;
            }
            if !self
                .objects
                .iter()
                .any(|o| o.key == "plant" && distance(o.p, item.p) <= 5)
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
        let goal = self.at(-3, -3);
        if !self.edge("tower", "tall_storage", goal) {
            return false;
        }
        let tower = self.objects.last().unwrap().p;
        if !self.edge("plant", "plant", tower) {
            return false;
        }
        // One two-cell worktop for a single figure. Never stack it on sideboards,
        // kitchen prep or an unscreened floor position.
        if plush {
            if !self.edge("table", "display_desk", self.at(3, -2)) {
                return false;
            }
            let p = self.objects.last().unwrap().p;
            let doll = plus(p, [0, 1, 0]);
            if !self.place("doll", "pokedoll", doll, self.facing(p)) {
                return false;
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
        f.sort_by_key(|&p| distance(p, tower));
        f.iter()
            .any(|&p| self.place("vine", "hanging_plant", [p[0], top, p[2]], self.turn))
    }

    fn add_detail(&mut self, typ: &str) {
        self.satellite();
        // Furnish the quietest unclaimed corners as small, purpose-specific pairs.
        let area = self.z.cells.len();
        let (minimum, variety, coverage, _) = quotas(area);
        let goal = minimum + usize::from(area >= 49);
        let desired = (area * 34).div_ceil(100);
        let mut extras = match self.z.kind.as_str() {
            "sleep" => vec![
                ("table", "vanity"),
                ("reed", "seat"),
                ("plant", "plant"),
                ("books", "bookcase"),
                ("endtable", "endtable"),
            ],
            "wash" | "laundry" => vec![
                ("plant", "plant"),
                ("sideboard", "linen"),
                ("endtable", "linen"),
                ("display", "accent"),
            ],
            "cooking" | "dining" => vec![
                ("sideboard", "pantry"),
                ("plant", "plant"),
                ("display", "accent"),
                ("endtable", "endtable"),
                ("island", "serving"),
            ],
            "counter" | "care" | "training" => vec![
                ("armchair", "seat"),
                ("endtable", "endtable"),
                ("plant", "plant"),
                ("display", "accent"),
                ("sideboard", "storage"),
            ],
            _ => vec![
                ("books", "bookcase"),
                ("endtable", "endtable"),
                ("plant", "plant"),
                ("sideboard", "storage"),
                ("armchair", "seat"),
                ("display", "accent"),
            ],
        };
        if style::neutral(typ) {
            extras.rotate_left(1)
        }
        for _ in 0..(area / 5).clamp(4, 38) {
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
                break;
            }
            let mut added = false;
            extras.sort_by_key(|&(key, _)| self.objects.iter().filter(|o| o.key == key).count());
            'search: for &(key, role) in &extras {
                if self.objects.iter().filter(|o| o.key == key).count() >= 3 + area / 80 {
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
            if !added || (self.floor.len() >= coverage && self.floor.len() * 100 >= area * 34) {
                break;
            }
        }
        self.decorate();
    }
    fn decorate(&mut self) {
        let area = self.z.cells.len();
        let mut tables = self.tables.iter().copied().collect::<Vec<_>>();
        tables.sort_by_key(|&p| distance(p, self.focal));
        let mut decorated: Cells = self
            .objects
            .iter()
            .filter(|o| matches!(o.key, "doll" | "flowers"))
            .map(|o| plus(o.p, [0, -1, 0]))
            .collect();
        let details = match self.z.kind.as_str() {
            "cooking" => ["bottles", "flowers", "tray"],
            "wash" | "laundry" => ["bottles", "flowers", "bottles"],
            "study" | "reading" | "conference" | "presentation" => ["writing", "flowers", "tray"],
            "sleep" => ["flowers", "writing", "tray"],
            _ => ["tray", "flowers", "writing"],
        };
        let mut index = decorated.len();
        let limit = match area {
            0..=48 => 1,
            49..=128 => 3,
            _ => 5,
        };
        for table in tables {
            if decorated.contains(&table) {
                continue;
            }
            let has_two = self.objects.iter().any(|o| {
                matches!(o.key, "island" | "table" | "sideboard")
                    && media::get(o.key).unwrap().volume(o.p, o.n).contains(&table)
            });
            if index >= limit
                || layout::neighbors(table)
                    .iter()
                    .any(|p| decorated.contains(p))
            {
                continue;
            }
            if self.place(
                if has_two {
                    details[index % 3]
                } else {
                    "flowers"
                },
                "table_detail",
                plus(table, [0, 1, 0]),
                self.turn,
            ) {
                index += 1;
                decorated.insert(table);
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
                }
            }
        }
        let themes = match self.z.kind.as_str() {
            "wash" | "laundry" => ["mirror", "towels"],
            "sleep" | "conversation" | "circulation" => ["picture", "shelf"],
            _ => ["shelf", "picture"],
        };
        let mut hung = vec![];
        for _ in 0..area.div_ceil(48).clamp(1, 4) {
            walls.sort_by_key(|&(p, _)| {
                let supported = self.floor.contains(&plus(p, [0, -1, 0]));
                (
                    !supported,
                    if hung.is_empty() {
                        distance(p, self.focal)
                    } else {
                        -hung.iter().map(|&v| distance(p, v)).min().unwrap()
                    },
                )
            });
            if let Some(&(p, _)) = walls.iter().find(|&&(p, n)| {
                hung.iter().all(|&v| distance(p, v) >= 12)
                    && self.place(themes[hung.len() % 2], "wall_detail", p, n)
            }) {
                hung.push(p)
            } else {
                break;
            }
        }
    }
    fn ready(&self) -> bool {
        if self.z.kind == "circulation" {
            return true;
        }
        let (minimum, variety, coverage, details) = quotas(self.z.cells.len());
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
    fn score(&self) -> usize {
        self.floor.len().min(self.z.cells.len() * 30 / 100)
            + self.count()
            + self.variety() * 2
            + self.touches * 3
    }
}

fn compose<'a>(
    s: &'a Shell,
    z: &'a Zone,
    typ: &str,
    q: Option<&Quality>,
    pc: bool,
    heal: bool,
    primary: bool,
) -> Res<Set<'a>> {
    let [x, k] = layout::center(z.b);
    let mut centers = z
        .cells
        .iter()
        .copied()
        .filter(|p| (2 * p[0] - x).abs() <= 3 && (2 * p[2] - k).abs() <= 3)
        .collect::<Vec<_>>();
    centers.sort_by_key(|p| (2 * p[0] - x).pow(2) + (2 * p[2] - k).pow(2));
    if z.kind == "circulation" {
        let mut group = Set::new(
            s,
            z,
            *centers
                .first()
                .or_else(|| z.cells.first())
                .ok_or("empty passage")?,
            0,
            q,
        );
        group.decorate();
        return Ok(group);
    }
    let mut best: Option<Set> = None;
    let mut metrics = (0, 0, 0, 0);
    for focal in centers {
        for n in 0..4 {
            let mut group = Set::new(s, z, focal, n, q);
            if !group.core(typ)
                || (pc && !group.near_edge("pc", "trainer_pc", [2, -2]))
                || (heal && !group.near_edge("healer", "healer", [-2, 2]))
            {
                continue;
            }
            if !group.accents(
                primary,
                q.is_some_and(|q| q.mods.contains("pokeblocks"))
                    && crate::aesthetic::doll_room(&z.kind),
            ) {
                continue;
            }
            group.add_detail(typ);
            if primary && !group.objects.iter().any(|o| o.role == "wall_detail") {
                continue;
            }
            metrics = metrics.max((
                group.count(),
                group.variety(),
                group.floor.len(),
                group.touches,
            ));
            if group.ready() && best.as_ref().is_none_or(|b| group.score() > b.score()) {
                best = Some(group);
            }
        }
        if best.is_some() {
            break;
        }
    }
    best.ok_or_else(||format!("{} ({}): no complete accessible Immersive Furniture set. Best (floor pieces, unique models, physical cells, raised details) {metrics:?}, required {:?}. Check room width, windows, headroom and use positions.",z.id,z.kind,quotas(z.cells.len())))
}
pub fn furnish(
    s: &Shell,
    rooms: &[Room],
    typ: &str,
    q: Option<&Quality>,
) -> Res<(Value, Value, Value)> {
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
    let mut circulation = vec![];
    let mut summaries = BTreeMap::<String, usize>::new();
    for r in rooms {
        let palette = crate::aesthetic::finishes(s, r, typ)?;
        let mut walk = r.cells.clone();
        let mut access = Cells::new();
        for z in &r.zones {
            let set = compose(
                s,
                z,
                typ,
                q,
                pc && pc_zone == Some(&z.id),
                healer && heal_zone == Some(&z.id),
                r.zones[0].id == z.id,
            )?;
            let a = s
                .anchors
                .iter()
                .filter(|a| a.kind == "furniture_zone")
                .min_by_key(|a| (!inside(z.b, a.position), distance(a.position, set.focal)))
                .ok_or("missing furniture zone")?;
            let mut ids = vec![];
            for obj in &set.objects {
                let Object { key, role, p, n } = *obj;
                let asset = media::get(key).ok();
                let face = media::DIR[n];
                let blocks = match key {
                    "doll" => vec![(p, format!("{}[facing={face}]", crate::aesthetic::doll(typ)))],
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
            arrangements.push(json!({"zone":z.id,"pieces":set.count(),"models":set.variety(),"floor_cells":set.floor.len(),"accents":set.touches}));
            zones.push(json!({"zone_id":z.id,"room_id":r.id,"theme":z.kind,"bounds":z.b,"center_xz_twice":layout::center(z.b),
                "anchor_id":a.anchor_id,"focal":set.focal,"orientation":set.turn,"primary":set.objects.first().map_or("transition",|o|o.role),"access":set.access,"operation_ids":ids}));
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
    audit["groups"] = json!(arrangements);
    audit["ok"] = json!(true);
    Ok((plan, s.patch("interior", operations), audit))
}
