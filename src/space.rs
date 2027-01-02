//! World coordinates are always SVoxel model coordinates. Walk and target cells are feet.
use crate::{
    DIR, Error, P, Result, UP, Xz, add,
    pair::{Pair, Status, Wall},
    schematic::Grid,
    sub,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

pub type RegionId = [String; 2];
#[derive(Serialize)]
pub struct Room {
    pub id: RegionId,
    pub room: String,
    pub function: String,
    pub floor_y: i32,
    pub top_y: i32,
    pub columns: BTreeSet<Xz>,
    pub floor_anchors: Vec<P>,
}
pub struct Snapshot {
    pair: Pair,
    rooms: BTreeMap<RegionId, Room>,
    protected: BTreeSet<P>,
    standing: Vec<bool>,
}
pub type Reach = HashMap<P, u32>;

impl Snapshot {
    pub fn new(pair: Pair) -> Self {
        let g = &pair.grid;
        let mut protected = BTreeSet::new();
        let mut rooms = BTreeMap::new();
        let mut standing = vec![false; g.blocks.len()];
        for (i, &block) in g.blocks.iter().enumerate() {
            if block == 0 {
                continue;
            }
            let foot = add(g.point(i), UP);
            if g.air(foot) && g.air(add(foot, UP)) {
                standing[g.index(foot).unwrap()] = true
            }
        }
        let ys: BTreeSet<_> = pair.regions.levels.iter().map(|l| l.y).collect();
        for level in &pair.regions.levels {
            let top_y = ys
                .range((level.y + 1)..)
                .next()
                .copied()
                .unwrap_or(g.offset[1] + g.size[1] as i32)
                - 1;
            let mut walls = HashSet::new();
            for b in &level.boundaries {
                protected.extend(b.openings.iter().copied());
                if !matches!(b.construction, Wall::Virtual | Wall::Open) {
                    walls.extend(b.line.iter().copied())
                }
            }
            for &[x, z] in &level.void_cells {
                protected.insert([x, level.y, z]);
            }
            for r in &level.regions {
                let id = [level.id.clone(), r.id.clone()];
                let columns: BTreeSet<_> = r
                    .cells
                    .iter()
                    .copied()
                    .filter(|c| !walls.contains(c))
                    .collect();
                rooms.insert(
                    id.clone(),
                    Room {
                        id,
                        room: r.room.clone(),
                        function: r.function.clone(),
                        floor_y: level.y,
                        top_y,
                        columns,
                        floor_anchors: vec![],
                    },
                );
            }
        }
        for r in rooms.values_mut() {
            r.floor_anchors = r
                .columns
                .iter()
                .map(|&[x, z]| [x, r.floor_y + 1, z])
                .filter(|p| {
                    p[1] <= r.top_y && g.solid(sub(*p, UP)) && g.air(*p) && !protected.contains(p)
                })
                .collect();
        }
        Self {
            pair,
            rooms,
            protected,
            standing,
        }
    }
    pub fn pair(&self) -> &Pair {
        &self.pair
    }
    pub fn grid(&self) -> &Grid {
        self.pair.grid()
    }
    pub fn room(&self, id: &RegionId) -> Option<&Room> {
        self.rooms.get(id)
    }
    pub fn protected(&self, p: P) -> bool {
        self.protected.contains(&p)
    }
    pub fn can_plan(&self) -> bool {
        let proof = self.pair.proof();
        self.pair.regions.status == Status::Ready
            && (proof.reverse_bound || proof.legacy_confirmed)
            && self
                .rooms
                .values()
                .any(|r| r.floor_anchors.iter().any(|&p| self.standable(p)))
    }
    pub fn require_ready(&self) -> Result<()> {
        if self.can_plan() {
            Ok(())
        } else {
            Err(Error::need("分区尚未 ready、未确认旧稿或无站立空间"))
        }
    }
    pub fn summary(&self) -> Value {
        let g = self.grid();
        json!({"schema":"mai.snapshot.v1","status":self.pair.regions.status,"can_plan":self.can_plan(),
          "proof":self.pair.proof(),"base_hash":self.pair.base_hash(),"size":g.size,"offset":g.offset,
          "building_id":self.pair.regions.building_id,"revision":self.pair.regions.revision,
          "data_version":self.pair.regions.data_version,
          "non_air":g.blocks.iter().filter(|&&x|x!=0).count(),
          "region_count":self.rooms.len(),"standable":self.standing.iter().filter(|&&v|v).count()})
    }
    pub fn describe(&self) -> Value {
        let mut v = self.summary();
        let g = self.grid();
        let mut runs: Vec<(u16, u32)> = Vec::new();
        for &id in &g.blocks {
            match runs.last_mut() {
                Some((last, len)) if *last == id => *len += 1,
                _ => runs.push((id, 1)),
            }
        }
        v["palette"] = json!(g.palette);
        v["blocks_yzx_rle"] = json!(runs);
        let mut spans: Vec<(usize, usize)> = vec![];
        for (i, _) in self.standing.iter().enumerate().filter(|&(_, ok)| *ok) {
            match spans.last_mut() {
                Some((start, len)) if *start + *len == i => *len += 1,
                _ => spans.push((i, 1)),
            }
        }
        v["standing_yzx_spans"] = json!(spans);
        v["walk"] = json!({"anchor":"feet","clear_height":2,"step_height":1,"horizontal_neighbors":4,"support":"non_air"});
        v["levels"] = json!(self.pair.regions.levels);
        v["protected"] = json!(self.protected);
        v["regions"] = json!(self.rooms.values().collect::<Vec<_>>());
        v
    }
    pub fn standable(&self, p: P) -> bool {
        self.grid().index(p).is_some_and(|i| self.standing[i])
    }
    fn neighbors(&self, p: P) -> impl Iterator<Item = P> {
        DIR.into_iter().flat_map(move |direction| {
            let q = add(p, direction);
            [q, add(q, UP), sub(q, UP)]
        })
    }
    fn head_sweep(a: P, b: P) -> Option<P> {
        if a[1] == b[1] {
            None
        } else {
            Some(add(if a[1] < b[1] { a } else { b }, [0, 2, 0]))
        }
    }
    /// One deterministic baseline route, traced from the destination. This is a
    /// diagnostic witness only. It cannot establish a unique cause of a cut.
    pub(crate) fn blocked_on_route(
        &self,
        dist: &Reach,
        mut p: P,
        blocked: &HashSet<P>,
    ) -> Option<P> {
        loop {
            for v in [p, add(p, UP)] {
                if blocked.contains(&v) {
                    return Some(v);
                }
            }
            let n = *dist.get(&p)?;
            if n == 0 {
                return None;
            }
            let prev = self.neighbors(p).find(|q| {
                dist.get(q) == Some(&(n - 1))
                    && Self::head_sweep(p, *q).is_none_or(|u| self.grid().air(u))
            })?;
            if let Some(v) = Self::head_sweep(p, prev)
                && blocked.contains(&v)
            {
                return Some(v);
            }
            p = prev;
        }
    }
    pub fn route(&self, entry: P, blocked: &HashSet<P>) -> Reach {
        let mut reached = Reach::new();
        if !self.clear(entry, blocked) {
            return reached;
        }
        reached.insert(entry, 0);
        let mut queue = VecDeque::from([entry]);
        while let Some(p) = queue.pop_front() {
            let steps = reached[&p] + 1;
            for dest in self.neighbors(p) {
                if reached.contains_key(&dest) || !self.clear(dest, blocked) {
                    continue;
                }
                if let Some(overhead) = Self::head_sweep(p, dest)
                    && (!self.grid().air(overhead) || blocked.contains(&overhead))
                {
                    continue;
                }
                reached.insert(dest, steps);
                queue.push_back(dest);
            }
        }
        reached
    }
    pub fn clear(&self, p: P, blocked: &HashSet<P>) -> bool {
        self.standable(p) && !blocked.contains(&p) && !blocked.contains(&add(p, UP))
    }
}
