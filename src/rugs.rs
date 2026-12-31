//! Local coordinates always refer to the actual model origin, including even widths.
use crate::{
    P, Res, Shell, aesthetic, inside,
    layout::{self, Cells, Room, Zone, distance, neighbors},
    media::{self, plus, rot},
    schem::Grid,
    style,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Piece {
    pub key: &'static str,
    pub origin: P,
    pub turn: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Group {
    pub kind: &'static str,
    pub anchor: P,
    pub turn: usize,
    pub pieces: Vec<Piece>,
}
impl Group {
    pub fn cells(&self) -> Cells {
        self.pieces
            .iter()
            .flat_map(|piece| {
                media::get(piece.key)
                    .expect("pinned rug")
                    .volume(piece.origin, piece.turn)
            })
            .collect()
    }
    pub fn integrated(&self) -> bool {
        self.kind == "tea"
    }
}

pub fn attached(key: &str, p: P, n: usize) -> Option<Group> {
    let panel = |key, x, z, d| Piece {
        key,
        origin: plus(p, rot([x, 0, z], n)),
        turn: (n + d) % 4,
    };
    let (kind, pieces) = match crate::library::base(key) {
        "coffee" => ("tea", vec![panel("coffee", 0, 0, 0)]),
        "coffee_compact" => ("tea", vec![panel("coffee_compact", 0, 0, 0)]),
        // The pair tracks the mattress, independently of cabinet count.
        "bed" | "quilt_bed" | "single_bed" => (
            "bedside",
            vec![
                panel("runner", -1, 0, 1),
                panel("runner", media::get(key).ok()?.size[0], 0, 1),
            ],
        ),
        "sink" | "basin" => ("wash", vec![panel("mat", 0, -1, 0)]),
        "pc" | "healer" => ("service", vec![panel("service_mat", 0, -1, 0)]),
        _ => return None,
    };
    Some(Group {
        kind,
        anchor: p,
        turn: n,
        pieces,
    })
}

pub fn door(s: &Shell, p: P) -> bool {
    s.grid.get(p).contains("_door[")
        || s.openings
            .iter()
            .any(|o| o.kind == "door" && p[1] == o.bounds[1] && inside(o.bounds, p))
}
pub fn portals(s: &Shell, z: &Zone, entry: P) -> Cells {
    z.cells
        .iter()
        .copied()
        .filter(|&p| {
            p == entry
                || neighbors(p).into_iter().any(|v| {
                    v == entry
                        || door(s, v)
                        || s.openings
                            .iter()
                            .any(|o| o.kind == "arch" && inside(o.bounds, v))
                })
        })
        .collect()
}

#[derive(Default)]
pub struct Thresholds {
    pub by_zone: BTreeMap<String, Vec<Group>>,
    pub skipped: Cells,
}
impl Thresholds {
    pub fn get(&self, z: &Zone) -> &[Group] {
        self.by_zone.get(&z.id).map_or(&[], Vec::as_slice)
    }
}

// Choose one room side per doorway. A single mat follows the door's normal
// and can step past the shell's safety margin, never past a hole or a wall.
pub fn thresholds(s: &Shell, rooms: &[Room], entry: Option<P>) -> Thresholds {
    let mut doors = BTreeSet::new();
    let mut zones = BTreeMap::new();
    for z in rooms.iter().flat_map(|r| &r.zones) {
        for &p in &z.cells {
            zones.insert(p, z);
            for v in neighbors(p) {
                if door(s, v) {
                    doors.insert(v);
                }
            }
        }
    }
    // An open entrance needs a known boundary and a unique inward normal.
    // Do not turn an arbitrary interior standing cell into a doormat.
    let open = entry.filter(|&e| !doors.iter().any(|&p| distance(p, e) <= 4));
    let mut open_turn = None;
    if let Some(e) = open {
        let dirs = (0..4)
            .filter(|&n| {
                let front = plus(e, rot([0, 0, 1], n));
                let behind = plus(e, rot([0, 0, -1], n));
                zones.contains_key(&front)
                    && !zones.contains_key(&behind)
                    && (if zones.contains_key(&e) {
                        !crate::schem::solid(s.grid.get(behind))
                    } else {
                        !crate::schem::solid(s.grid.get(e))
                    })
            })
            .collect::<Vec<_>>();
        if dirs.len() == 1 {
            doors.insert(e);
            open_turn = Some(dirs[0]);
        }
    }
    let mut choices = BTreeMap::new();
    let mut result = Thresholds::default();
    for &d in &doors {
        let mut candidates = vec![];
        let spec = s.grid.get(d);
        for n in 0..4 {
            if Some(d) == open && Some(n) != open_turn {
                continue;
            }
            let along_z = n % 2 == 0;
            if spec.contains("_door[")
                && spec.contains("facing=")
                && along_z != (spec.contains("facing=north") || spec.contains("facing=south"))
            {
                continue;
            }
            let at = |step| plus(d, rot([0, 0, step], n));
            if doors.contains(&at(-1)) || doors.contains(&at(1)) {
                continue;
            }
            let Some(&z) = zones.get(&at(1)) else {
                continue;
            };
            for step in 1..=3 {
                let p = at(step);
                if !z.cells.contains(&p) {
                    break;
                }
                if s.grid.get(plus(p, [0, -1, 0])).contains("_stairs[")
                    || s.openings
                        .iter()
                        .any(|o| o.kind == "stairwell" && inside(o.bounds, p))
                {
                    break;
                }
                if !s.clearance(p) {
                    continue;
                }
                if s.writable(p) {
                    let inward = entry.map_or(0, |e| distance(e, at(1)));
                    candidates.push((
                        (z.kind == "circulation", std::cmp::Reverse(inward), step, n),
                        p,
                        &z.id,
                    ));
                }
                break;
            }
        }
        candidates.sort();
        if let Some(((_, _, _, n), p, id)) = candidates.first() {
            choices.insert(d, (*n, *p, (*id).clone()));
        } else {
            result.skipped.insert(d);
        }
    }
    let mut used = Cells::new();
    while let Some((&d, _)) = choices.first_key_value() {
        let (n, p, id) = choices.remove(&d).unwrap();
        let mut panel = Piece {
            key: "welcome",
            origin: p,
            turn: n,
        };
        let mut anchor = d;
        for sign in [-1, 1] {
            let offset = rot([sign, 0, 0], n);
            let next = plus(d, offset);
            if let Some((dir, cell, other)) = choices.get(&next)
                && *dir == n
                && *cell == plus(p, offset)
                && *other == id
            {
                panel.key = "double_welcome";
                if sign < 0 {
                    panel.origin = *cell;
                    anchor = next;
                }
                choices.remove(&next);
                break;
            }
        }
        let group = Group {
            kind: "threshold",
            anchor,
            turn: n,
            pieces: vec![panel],
        };
        let cells = group.cells();
        if used.is_disjoint(&cells) {
            used.extend(cells);
            result.by_zone.entry(id).or_default().push(group);
        } else {
            result.skipped.insert(d);
        }
    }
    result
}

// Rebuild the required set from shell openings and real masters. Never accept
// nominal role labels, proxy counts or a nearby patch of unrelated carpet.
pub fn audit(z: &Zone, ops: &[Value], record: &Value, g: &Grid, entries: &[Group]) -> Res<Value> {
    let mut expected = entries.to_vec();
    let mut actual = BTreeSet::new();
    let mut kinds = BTreeMap::new();
    let focus: P = serde_json::from_value(record["focal"].clone()).map_err(|e| e.to_string())?;
    let mut soft = Cells::new();
    for op in ops.iter().filter(|o| o["metadata"]["zone"] == z.id) {
        let p = aesthetic::position(op)?;
        let block = g.get(p);
        let (key, n) = if aesthetic::primary(op) {
            let (a, n) = media::model(op)?;
            let key = aesthetic::key(op);
            if a.layer == "rug" || a.table_on_rug {
                if p[1] != z.b[1] {
                    return Err(format!("{} elevated rug at {p:?}", z.id));
                }
                actual.insert((key, p, n));
                for v in a.volume(p, n) {
                    if a.soft(p, n, v) {
                        if !g.mask.soft(v) || !style::stand(g, v) {
                            return Err(format!("{} blocked textile at {v:?}", z.id));
                        }
                        soft.insert(v);
                    }
                }
            }
            (key, n)
        } else if block.starts_with("cobblemon:") && !block.contains("part=top") {
            let n = media::DIR
                .iter()
                .position(|d| block.contains(&format!("facing={d}")))
                .ok_or("device facing")?;
            (
                if block.starts_with("cobblemon:pc[") {
                    "pc"
                } else {
                    "healer"
                },
                n,
            )
        } else {
            continue;
        };
        if let Some(group) = attached(key, p, n) {
            if group.integrated() {
                let a = media::get(key)?;
                let table: Cells = a
                    .volume(p, n)
                    .into_iter()
                    .filter(|&v| !a.soft(p, n, v))
                    .collect();
                let center = plus(focus, rot([1, 0, 0], n));
                let carpet = group.cells();
                if table != Cells::from([focus, center])
                    || layout::connected(&carpet) != carpet
                    || (0..3).any(|i| {
                        2 * carpet.iter().map(|v| i64::from(v[i])).sum::<i64>()
                            != carpet.len() as i64 * (i64::from(focus[i]) + i64::from(center[i]))
                    })
                {
                    return Err(format!("{} rug centre does not match table", z.id));
                }
            }
            if group.kind == "bedside" {
                let width = media::get(key)?.size[0];
                let local: Cells = group
                    .cells()
                    .iter()
                    .map(|&v| rot(layout::delta(v, p), (4 - n) % 4))
                    .collect();
                if local.len() != 4
                    || !local.iter().all(|&[x, y, k]| {
                        y == 0
                            && (0..=1).contains(&k)
                            && (x == -1 || x == width)
                            && local.contains(&[width - 1 - x, y, k])
                    })
                {
                    return Err(format!("{} unpaired or misaligned bedside runners", z.id));
                }
            }
            *kinds.entry(group.kind).or_insert(0) += 1;
            expected.push(group);
        }
    }
    let required = match z.kind.as_str() {
        "media" | "conversation" => Some("tea"),
        "sleep" => Some("bedside"),
        "wash" | "laundry" | "cooking" => Some("wash"),
        _ => None,
    };
    if required.is_some_and(|k| kinds.get(k) != Some(&1)) {
        return Err(format!(
            "{} missing or duplicate anchor for {required:?}",
            z.id
        ));
    }
    let mut seen = Cells::new();
    for group in &expected {
        let cells = group.cells();
        if !seen.is_disjoint(&cells) || !cells.is_subset(&z.cells) {
            return Err(format!("{} overlapping or out-of-zone textiles", z.id));
        }
        seen.extend(cells);
        for part in &group.pieces {
            if !actual.remove(&(part.key, part.origin, part.turn)) {
                return Err(format!(
                    "{} missing or misplaced {} at {:?}",
                    z.id, group.kind, part.origin
                ));
            }
        }
    }
    if !actual.is_empty() || json!(expected) != record["rug_groups"] {
        return Err(format!("{} orphan textile or changed rug plan", z.id));
    }
    Ok(json!({"groups":expected,"walkable_cells":soft.len(),"textile_cells":seen.len()}))
}
