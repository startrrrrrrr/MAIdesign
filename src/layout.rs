use crate::{
    B, P, Res,
    contract::{Shell, valid_bounds},
    inside,
    schem::{Grid, air, solid},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub type Cells = BTreeSet<P>;
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoomSpec {
    pub id: String,
    pub bounds: B,
    #[serde(default)]
    pub function: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Zone {
    pub id: String,
    pub kind: String,
    pub b: B,
    pub cells: Cells,
}
#[derive(Clone, Debug)]
pub struct Room {
    pub id: String,
    pub kind: String,
    pub b: B,
    pub cells: Cells,
    pub zones: Vec<Zone>,
    pub level: usize,
}
pub fn center(b: B) -> [i32; 2] {
    [b[0] + b[3], b[2] + b[5]]
}
pub fn neighbors([x, y, z]: P) -> [P; 4] {
    [[x - 1, y, z], [x + 1, y, z], [x, y, z - 1], [x, y, z + 1]]
}
pub fn connected(cells: &Cells) -> Cells {
    let mut seen = Cells::new();
    if let Some(&first) = cells.first() {
        let mut q = VecDeque::from([first]);
        seen.insert(first);
        while let Some(p) = q.pop_front() {
            for n in neighbors(p) {
                if cells.contains(&n) && seen.insert(n) {
                    q.push_back(n)
                }
            }
        }
    }
    seen
}
fn usable(g: &Grid, [x, y, z]: P) -> bool {
    let floor = g.get([x, y - 1, z]);
    solid(floor) && !floor.contains("glass") && (0..=2).all(|d| air(g.get([x, y + d, z])))
}
fn auto(s: &Shell) -> Res<Vec<(RoomSpec, Cells)>> {
    let g = &s.grid;
    let mut floors = BTreeMap::<i32, Cells>::new();
    for p @ [x, y, z] in g.coords() {
        if !inside(
            [
                g.b[0] + 1,
                g.b[1] + 1,
                g.b[2] + 1,
                g.b[3] - 1,
                g.b[4] - 3,
                g.b[5] - 1,
            ],
            p,
        ) || !usable(g, p)
        {
            continue;
        }
        if s.writable(p)
            && !s.openings.iter().any(|o| o.contains(&s.grid, p))
            && (3..=17).any(|h| y + h <= g.b[4] && solid(g.get([x, y + h, z])))
        {
            floors.entry(y).or_default().insert(p);
        }
    }
    let mut found = vec![];
    for (y, mut cells) in floors {
        while !cells.is_empty() {
            let part = connected(&cells);
            for p in &part {
                cells.remove(p);
            }
            if part.len() < 25 {
                continue;
            }
            // Open terraces and tree canopies can also have a floor and a "ceiling".
            // Require a perimeter made chiefly of walls, glazing or door frames.
            let mut perimeter = 0;
            let mut walls = 0;
            for &p in &part {
                for q in neighbors(p) {
                    if part.contains(&q) {
                        continue;
                    }
                    perimeter += 1;
                    let block = g.get([q[0], y + 1, q[2]]);
                    if solid(block) || block.contains("glass") || block.contains("_door") {
                        walls += 1
                    }
                }
            }
            if walls * 2 < perimeter {
                continue;
            }
            let mut b = [i32::MAX, y, i32::MAX, i32::MIN, y + 16, i32::MIN];
            for &[x, _, z] in &part {
                b[0] = b[0].min(x);
                b[2] = b[2].min(z);
                b[3] = b[3].max(x);
                b[5] = b[5].max(z);
                let top = (3..=17)
                    .find(|d| y + d <= g.b[4] && solid(g.get([x, y + d, z])))
                    .unwrap();
                b[4] = b[4].min(y + top - 1);
            }
            if b[3] - b[0] >= 4 && b[5] - b[2] >= 4 {
                found.push((
                    RoomSpec {
                        id: format!("r{:02}", found.len() + 1),
                        bounds: b,
                        function: None,
                    },
                    part,
                ))
            }
        }
    }
    Ok(found)
}
fn program(use_type: &str) -> Res<(&'static [&'static str], &'static [&'static str])> {
    match use_type {
        "courtyard" | "古风院落" | "residential" | "住宅" => {
            Ok((&["living", "kitchen"], &["bedroom", "bath"]))
        }
        "homestay" | "民宿" | "hotel" | "酒店" => {
            Ok((&["reception", "dining"], &["bedroom", "bath", "bedroom"]))
        }
        "shop" | "商店" => Ok((&["reception", "dining"], &["work", "reading"])),
        "pokecenter" | "宝可梦中心" => Ok((&["care", "reception"], &["work", "reading"])),
        "research" | "研究所" => Ok((&["care", "work"], &["study", "reading"])),
        "gym" | "道馆" => Ok((&["reception", "training"], &["meeting", "work"])),
        "public" | "公共服务" | "office" | "办公" => {
            Ok((&["reception", "meeting"], &["work", "reading"]))
        }
        "cafe" | "咖啡馆" => Ok((&["dining", "kitchen"], &["reading", "lounge"])),
        _ => Err(format!("unknown building type {use_type}")),
    }
}
pub fn missing(usage: &str, rooms: &[Room]) -> Res<BTreeSet<&'static str>> {
    let (a, b) = program(usage)?;
    Ok(a.iter()
        .chain(b)
        .copied()
        .filter(|&t| !rooms.iter().any(|r| r.kind == t))
        .collect())
}
pub(crate) fn themes(kind: &str) -> Res<(&'static str, &'static str)> {
    match kind {
        "training" => Ok(("training", "equipment")),
        "care" => Ok(("care", "counter")),
        "passage" => Ok(("circulation", "circulation")),
        "living" => Ok(("media", "reading")),
        "lounge" => Ok(("conversation", "reading")),
        "kitchen" => Ok(("cooking", "prep")),
        "bedroom" => Ok(("sleep", "study")),
        "bath" => Ok(("wash", "laundry")),
        "reception" => Ok(("counter", "conversation")),
        "work" | "study" => Ok(("study", "reading")),
        "reading" => Ok(("reading", "study")),
        "dining" => Ok(("dining", "counter")),
        "meeting" => Ok(("conference", "presentation")),
        _ => Err(format!("unknown room function {kind}")),
    }
}
fn divide(b: B) -> Option<[B; 2]> {
    let axis = if b[3] - b[0] >= b[5] - b[2] { 0 } else { 2 };
    let size = b[axis + 3] - b[axis] + 1;
    if size < 14 || (b[5] - b[2] + 1).min(b[3] - b[0] + 1) < 7 {
        return None;
    }
    let mut left = b;
    let mut right = b;
    right[axis] = b[axis] + size / 2;
    left[axis + 3] = right[axis] - 1;
    Some([left, right])
}
pub fn plan(s: &Shell, usage: &str, specs: &[RoomSpec]) -> Res<Vec<Room>> {
    let (active, quiet) = program(usage)?;
    let mut input = vec![];
    if let Some(wb) = &s.grid.wb {
        if !specs.is_empty() {
            return Err(
                "WB provides exact rooms. Remove design.rooms or use the recipe entry".into(),
            );
        }
        input = wb.rooms.clone();
    } else if specs.is_empty() {
        input = auto(s)?
    } else {
        for spec in specs {
            let b = spec.bounds;
            if !valid_bounds(s.grid.b, b)
                || b[4] - b[1] < 2
                || b[1] <= s.grid.b[1]
                || b[4] >= s.grid.b[4]
            {
                return Err(format!("invalid room bounds {}", spec.id));
            }
            let cells: Cells = (b[0]..=b[3])
                .flat_map(|x| (b[2]..=b[5]).map(move |z| [x, b[1], z]))
                .filter(|&p| usable(&s.grid, p))
                .collect();
            if cells.is_empty() || cells != connected(&cells) {
                return Err(format!("room {} lacks connected headroom", spec.id));
            }
            input.push((spec.clone(), cells))
        }
    }
    if input.is_empty() {
        return Err("no interior found; specify rooms in design.json".into());
    }
    let levels: BTreeSet<_> = input.iter().map(|(r, _)| r.bounds[1]).collect();
    // In a large, open shell, subdivide into functional rooms before planning clusters.
    if specs.is_empty() && s.grid.wb.is_none() {
        for &y in &levels {
            let need = if levels.len() == 1 {
                active.len() + quiet.len()
            } else {
                2
            };
            while input.iter().filter(|(r, _)| r.bounds[1] == y).count() < need {
                let Some(i) = input
                    .iter()
                    .enumerate()
                    .filter(|(_, (r, _))| r.bounds[1] == y && divide(r.bounds).is_some())
                    .max_by_key(|(_, (_, c))| c.len())
                    .map(|(i, _)| i)
                else {
                    break;
                };
                let (r, cells) = input[i].clone();
                let mut split = vec![];
                for (j, b) in divide(r.bounds).unwrap().into_iter().enumerate() {
                    let part: Cells = cells.iter().copied().filter(|&p| inside(b, p)).collect();
                    if part.len() < 25 || connected(&part) != part {
                        break;
                    }
                    split.push((
                        RoomSpec {
                            id: format!("{}-{}", r.id, j + 1),
                            bounds: b,
                            function: None,
                        },
                        part,
                    ));
                }
                if split.len() != 2 {
                    break;
                }
                input.splice(i..=i, split);
            }
        }
    }
    input.sort_by_key(|(r, c)| (r.bounds[1], std::cmp::Reverse(c.len()), r.id.clone()));
    let mut rooms = vec![];
    let mut ids = BTreeSet::new();
    // Subtract the named uses as a multiset, including repeated hotel bedrooms.
    let mut named: BTreeMap<_, usize> = BTreeMap::new();
    for (spec, _) in &input {
        if let Some(kind) = &spec.function {
            *named
                .entry((
                    levels.len() > 1 && spec.bounds[1] != *levels.first().unwrap(),
                    kind.clone(),
                ))
                .or_default() += 1;
        }
    }
    let mut missing = BTreeMap::new();
    let mut counts = BTreeMap::new();
    let mut used = Cells::new();
    for (r, cells) in input {
        if r.id.is_empty() || !ids.insert(r.id.clone()) || cells.iter().any(|p| !used.insert(*p)) {
            return Err(format!("overlapping room or duplicate id {}", r.id));
        }
        let b = r.bounds;
        let level = levels.iter().position(|&y| y == b[1]).unwrap();
        let sequence = if levels.len() == 1 {
            [active, quiet].concat()
        } else if level == 0 {
            active.to_vec()
        } else {
            quiet.to_vec()
        };
        let upper = level != 0;
        let pending = missing.entry(upper).or_insert_with(|| {
            sequence
                .iter()
                .copied()
                .filter(|&k| {
                    let count = named.entry((upper, k.to_owned())).or_default();
                    if *count == 0 {
                        true
                    } else {
                        *count -= 1;
                        false
                    }
                })
                .collect::<VecDeque<_>>()
        });
        let kind = r.function.unwrap_or_else(|| {
            pending
                .pop_front()
                .unwrap_or_else(|| {
                    let i = counts.entry(upper).or_insert(0usize);
                    let k = sequence[*i % sequence.len()];
                    *i += 1;
                    k
                })
                .to_owned()
        });
        let (a, t) = themes(&kind)?;
        let parts = divide(b).map_or_else(|| vec![b], |parts| parts.to_vec());
        let mut zones = vec![];
        for (i, b) in parts.into_iter().enumerate() {
            let zcells: Cells = cells.iter().copied().filter(|&p| inside(b, p)).collect();
            if zcells.len() < 15 || connected(&zcells) != zcells {
                // An irregular room must not be forced into disconnected halves.
                zones = vec![Zone {
                    id: format!("{}.1", r.id),
                    kind: a.into(),
                    b: r.bounds,
                    cells: cells.clone(),
                }];
                break;
            }
            zones.push(Zone {
                id: format!("{}.{}", r.id, i + 1),
                kind: if i == 0 { a } else { t }.to_string(),
                b,
                cells: zcells,
            })
        }
        rooms.push(Room {
            id: r.id,
            kind,
            b,
            cells,
            zones,
            level,
        })
    }
    Ok(rooms)
}

pub fn turn(mut x: i32, mut z: i32, n: usize) -> (i32, i32) {
    for _ in 0..n {
        (x, z) = (-z, x)
    }
    (x, z)
}
pub fn room_value(r: &Room) -> Value {
    let privacy = match r.kind.as_str() {
        "bedroom" | "bath" => "private",
        "work" | "reading" | "study" => "quiet",
        _ => "public",
    };
    json!({"room_id":r.id,"bounds":r.b,"room_type":r.kind,"floor_index":r.level,"privacy":privacy,"center_xz_twice":center(r.b)})
}
pub fn delta(p: P, a: P) -> P {
    [p[0] - a[0], p[1] - a[1], p[2] - a[2]]
}
pub fn distance(x: P, y: P) -> i64 {
    delta(x, y).iter().map(|&v| i64::from(v).pow(2)).sum()
}
