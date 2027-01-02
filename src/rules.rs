//! Pure geometry predicates. No search state, scores, or caches are read here.
use crate::{
    DIR, P, UP, add,
    brief::{Group, Instance, Pose, Relation},
    catalog::{Layer, Model, World},
    rotate,
    space::Snapshot,
    sub,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, Serialize)]
pub struct Issue {
    pub code: &'static str,
    pub subjects: Vec<String>,
    pub at: Option<P>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_at: Option<P>,
}
impl Issue {
    pub fn new(code: &'static str, ids: &[&str], at: Option<P>) -> Self {
        Self {
            code,
            subjects: ids.iter().map(|s| s.to_string()).collect(),
            at,
            relation: None,
            scene: None,
            blocked_at: None,
        }
    }
}
pub type Check<T> = std::result::Result<T, Issue>;

pub fn static_check(
    s: &Snapshot,
    protected: &HashSet<P>,
    ins: &Instance,
    p: &Pose,
    m: &Model,
) -> Check<()> {
    let fail = |code, pos| Issue::new(code, &[&p.id], Some(pos));
    if !m.rotations.contains(&p.facing) || !ins.permits(p) {
        return Err(fail("LOCK_OR_MODEL", p.at));
    }
    if m.seats.len() < ins.min_seats {
        return Err(fail("SEAT_CAPACITY", p.at));
    }
    if !m.only.is_empty() && !m.only.contains(&ins.zone) {
        return Err(fail("ZONE", p.at));
    }
    let Some(room) = s.room(&ins.region) else {
        return Err(fail("REGION", p.at));
    };
    if s.grid().index(p.at).is_none() {
        return Err(fail("OUTSIDE", p.at));
    }
    if matches!(m.layer, Layer::Floor | Layer::Rug | Layer::Equipment)
        && p.at[1] != room.floor_y + 1
    {
        return Err(fail("FLOOR_HEIGHT", p.at));
    }
    let transform = |v| add(p.at, rotate(v, p.facing));
    for &local in &m.blocks {
        let pos = transform(local);
        let [x, y, z] = pos;
        if !room.columns.contains(&[x, z]) || y <= room.floor_y || y > room.top_y {
            return Err(fail("REGION", pos));
        }
        if protected.contains(&pos) || s.protected(pos) {
            return Err(fail("PROTECTED", pos));
        }
        if !s.grid().air(pos) {
            return Err(fail("BUILDING_COLLISION", pos));
        }
    }
    if m.layer != Layer::Tabletop {
        for &local in &m.support {
            let pos = transform(local);
            if !s.grid().solid(pos) {
                return Err(fail("NO_SUPPORT", pos));
            }
        }
    }
    for &offset in m.clearance.iter().chain(&ins.clearance) {
        let pos = transform(offset);
        if !s.grid().air(pos) {
            return Err(fail("NO_CLEARANCE", pos));
        }
    }
    Ok(())
}

pub struct Placed<'a> {
    pub pose: &'a Pose,
    pub def: &'a Instance,
    pub model: &'a Model,
    pub world: World,
}
pub type PlacedMap<'a> = BTreeMap<&'a str, Placed<'a>>;

pub(crate) fn distance(a: &Placed, b: &Placed) -> u32 {
    a.world
        .blocks
        .iter()
        .flat_map(|x| {
            b.world
                .blocks
                .iter()
                .map(move |y| x[0].abs_diff(y[0]) + x[1].abs_diff(y[1]) + x[2].abs_diff(y[2]))
        })
        .min()
        .unwrap_or(u32::MAX)
}
pub(crate) fn front(p: &Placed) -> Vec<P> {
    (0..p.model.size[0])
        .map(|x| add(p.pose.at, rotate([x, 0, 0], p.pose.facing)))
        .collect()
}
pub(crate) fn facing(a: &Placed, b: &Placed) -> bool {
    let d = DIR[a.pose.facing as usize];
    front(a)
        .iter()
        .any(|&v| b.world.blocks.contains(&add(v, d)))
}
pub(crate) fn aligned_gap(a: &Placed, b: &Placed) -> Option<u32> {
    if a.pose.at[1] != b.pose.at[1] || (a.pose.facing + 2) % 4 != b.pose.facing {
        return None;
    }
    let dir = DIR[a.pose.facing as usize];
    let mut u = front(a);
    let mut v = front(b);
    u.sort();
    v.sort();
    if u.len() != v.len() {
        return None;
    }
    let diff = sub(v[0], u[0]);
    let span = diff[0] * dir[0] + diff[2] * dir[2];
    if span < 1 || diff != dir.map(|q| q * span) {
        return None;
    }
    Some(span as u32 - 1)
}
pub fn relations(rules: &[Relation], all: &PlacedMap<'_>, partial: bool) -> Check<()> {
    let mut reserved = BTreeMap::new();
    for rule in rules {
        let (name, refs) = rule.refs();
        let fail = |code, at| {
            let mut issue = Issue::new(code, &refs, at);
            issue.relation = Some(name.into());
            issue
        };
        let Some(first) = all.get(refs[0]) else {
            continue;
        };
        if refs[1..].iter().any(|k| !all.contains_key(k)) {
            if partial {
                continue;
            }
            return Err(fail("MISSING_RELATION_TARGET", Some(first.pose.at)));
        }
        let second = &all[refs[1]];
        let valid = match rule {
            Relation::Faces { .. } => facing(first, second),
            Relation::Near { max, .. } => distance(first, second) <= *max,
            Relation::Opposed {
                min_gap, max_gap, ..
            } => aligned_gap(first, second).is_some_and(|d| (*min_gap..=*max_gap).contains(&d)),
            Relation::Between { min_distance, .. } => {
                let a = second;
                let b = &all[refs[2]];
                let Some(gap) = aligned_gap(a, b) else {
                    return Err(fail("NOT_OPPOSED", Some(a.pose.at)));
                };
                let direction = DIR[a.pose.facing as usize];
                let start = front(a);
                let inside = first.world.blocks.iter().all(|&cell| {
                    start.iter().any(|&origin| {
                        let off = sub(cell, origin);
                        let along = off[0] * direction[0] + off[2] * direction[2];
                        along >= 1
                            && along as u32 <= gap
                            && off[0] == along * direction[0]
                            && off[2] == along * direction[2]
                    })
                });
                for owner in [a, b] {
                    let dir = DIR[owner.pose.facing as usize];
                    for mut u in front(owner) {
                        for _ in 0..2 {
                            u = add(u, dir);
                            if reserved
                                .insert(u, name)
                                .is_some_and(|previous| previous != name)
                                || all.iter().any(|(&k, o)| {
                                    k != refs[0]
                                        && (o.world.blocks.contains(&u)
                                            || o.world.blocks.contains(&add(u, UP)))
                                })
                            {
                                return Err(fail("GROUP_CLEARANCE", Some(u)));
                            }
                        }
                    }
                }
                inside
                    && first.pose.at[1] == a.pose.at[1]
                    && distance(a, first) >= *min_distance
                    && distance(b, first) >= *min_distance
            }
        };
        if !valid {
            return Err(fail("RELATION", Some(first.pose.at)));
        }
    }
    Ok(())
}

/// Poses use the local origin block rather than a re-normalized corner of a bounding box.
pub fn transform(shape: &[Pose], origin: P, at: P, turn: u8) -> Vec<Pose> {
    shape
        .iter()
        .map(|q| Pose {
            id: q.id.clone(),
            model: q.model.clone(),
            at: add(at, rotate(sub(q.at, origin), turn)),
            facing: (q.facing + turn) % 4,
        })
        .collect()
}
pub fn preserves_shape(g: &Group, placed: &PlacedMap<'_>) -> bool {
    if g.allow_rearrange || g.shape.is_empty() {
        return true;
    }
    let root = &g.shape[0];
    let Some(found) = placed.get(root.id.as_str()) else {
        return g.members.iter().all(|id| !placed.contains_key(id.as_str()));
    };
    let turn = (found.pose.facing + 4 - root.facing) % 4;
    transform(&g.shape, root.at, found.pose.at, turn)
        .into_iter()
        .all(|p| {
            placed
                .get(p.id.as_str())
                .is_some_and(|actual| *actual.pose == p)
        })
}
