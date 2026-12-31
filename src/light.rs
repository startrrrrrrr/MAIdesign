use crate::{
    P, Res,
    contract::Shell,
    inside,
    layout::{Room, center, delta, distance},
    schem::{Grid, air, solid},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub min: f64,
    pub max: f64,
    pub min_uniformity: f64,
    pub max_step: f64,
    pub symmetry_tolerance: f64,
    pub heights: Vec<i32>,
    pub budget: usize,
    pub sky_level: f64,
    pub min_sky_retained: f64,
    pub gain: f64,
    pub beam_slope: f64,
    pub level: i32,
    pub expand_mounts: bool,
    pub mount_pitch: i32,
    pub neutral: bool,
    pub emission: BTreeMap<String, i32>,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            min: 5.,
            max: 14.,
            min_uniformity: 0.65,
            max_step: 5.,
            symmetry_tolerance: 1e-7,
            heights: vec![2],
            budget: 128,
            sky_level: 10.,
            min_sky_retained: 0.5,
            gain: 6.,
            beam_slope: 0.66,
            level: 15,
            expand_mounts: false,
            mount_pitch: 1,
            neutral: false,
            emission: BTreeMap::new(),
        }
    }
}
impl Limits {
    pub fn check(&self) -> Res<()> {
        if self.heights.is_empty()
            || self.heights.len() > 12
            || self.heights.iter().copied().collect::<BTreeSet<_>>().len() != self.heights.len()
            || self.heights.iter().any(|&v| !(1..=16).contains(&v))
            || !(self.min > 0. && self.max > self.min && self.max <= 1e6)
            || !(0.0..=1.0).contains(&self.min_uniformity)
            || self.max_step < 0.
            || self.symmetry_tolerance < 0.
            || !(1..=16).contains(&self.mount_pitch)
            || self.budget > 4096
            || !(0.1..=100.).contains(&self.sky_level)
            || !(0.0..=1.).contains(&self.min_sky_retained)
            || !(0.01..=1000.).contains(&self.gain)
            || !(0.1..=20.).contains(&self.beam_slope)
            || !(1..=15).contains(&self.level)
            || self.emission.values().any(|&v| !(0..=15).contains(&v))
        {
            return Err("invalid lighting bounds, heights, beam, budget or light level".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
struct Lamp {
    p: P,
    level: i32,
    anchor: String,
    block: String,
    zone: String,
    existing: bool,
    offset: P,
}
#[derive(Debug)]
struct Plane {
    label: String,
    y: i32,
    indices: Vec<usize>,
    pairs: Vec<(usize, usize)>,
    edges: Vec<(usize, usize)>,
}
#[derive(Debug)]
struct Field {
    points: Vec<P>,
    planes: Vec<Plane>,
}
impl Field {
    fn new(g: &Grid, rooms: &[Room], limits: &Limits) -> Res<Self> {
        let mut points = vec![];
        let mut planes = vec![];
        for r in rooms {
            for &height in &limits.heights {
                let y = r.b[1] + height - 1;
                if y >= r.b[4] {
                    return Err(format!("invalid reference height {height} in {}", r.id));
                }
                let mut lookup = BTreeMap::new();
                for &[x, _, z] in &r.cells {
                    let p = [x, y, z];
                    if !g.mask.soft(p)
                        && (g.mask.contains(&p) || !air(g.get(p)) && !g.get(p).contains("carpet"))
                    {
                        continue;
                    }
                    lookup.insert(p, points.len());
                    points.push(p);
                }
                // Compare pairs in each parent room AND each child, including cross-cluster spill.
                let groups =
                    std::iter::once((&r.id, r.b)).chain(r.zones.iter().map(|z| (&z.id, z.b)));
                for (id, b) in groups {
                    let [cx, cz] = center(b);
                    let mut pairs = vec![];
                    let mut edges = vec![];
                    let mut indices = vec![];
                    for (&p @ [x, _, z], &i) in &lookup {
                        if !inside(b, p) {
                            continue;
                        }
                        indices.push(i);
                        if let Some(&j) = lookup.get(&[cx - x, y, cz - z])
                            && j > i
                        {
                            pairs.push((i, j))
                        }
                        for q in [[x + 1, y, z], [x, y, z + 1]] {
                            if inside(b, q)
                                && let Some(&j) = lookup.get(&q)
                            {
                                edges.push((i, j))
                            }
                        }
                    }
                    if indices.is_empty() {
                        return Err(format!("empty reference plane {id} y={y}"));
                    }
                    planes.push(Plane {
                        label: id.clone(),
                        y,
                        indices,
                        pairs,
                        edges,
                    });
                }
            }
        }
        Ok(Self { points, planes })
    }
}

pub fn structural_transmission(b: &str) -> f64 {
    if air(b) || b.contains(":light[") || b.contains("carpet") {
        1.
    } else if b.contains("tinted_glass") {
        0.
    } else if b.contains("stained_glass") {
        0.6
    } else if b.contains("glass") {
        0.9
    } else if b.contains("leaves") {
        0.35
    } else {
        0.
    }
}
// Both sky and lamp rays consult the owner of a crossed proxy. An
// unindexed reservation or unrecognised solid remains fully occluding.
pub fn crossing(
    g: &Grid,
    p: P,
    from: crate::geometry::Vec3,
    to: crate::geometry::Vec3,
    proposal: Option<&crate::geometry::Scene>,
) -> f64 {
    if proposal.is_some_and(|m| m.blocked(p, from, to)) {
        return 0.;
    }
    if g.mask.contains(&p) {
        if g.mask.blocked(p, from, to) { 0. } else { 1. }
    } else {
        structural_transmission(g.get(p))
    }
}
fn trace(g: &Grid, a: P, b: P) -> (f64, Option<P>) {
    let (from, to) = (crate::geometry::center(a), crate::geometry::center(b));
    let mut t = 1.;
    let mut hit = None;
    crate::geometry::segment(a, b, |p| {
        t *= crossing(g, p, from, to, None);
        if t == 0. {
            hit = Some(p);
            false
        } else {
            true
        }
    });
    (t, hit)
}
pub fn transmission(g: &Grid, a: P, b: P) -> f64 {
    trace(g, a, b).0
}
fn potential(l: &Lamp, p: P, c: &Limits) -> f64 {
    let h = f64::from(l.p[1] - p[1]);
    if h <= 0. {
        return 0.;
    }
    let d2 = distance(l.p, p) as f64;
    if !l.existing && d2 - h * h > (h * c.beam_slope).powi(2) {
        return 0.;
    }
    c.gain * f64::from(l.level) * h / (d2 * d2.sqrt())
}
fn intensity(g: &Grid, l: &Lamp, p: P, c: &Limits) -> f64 {
    let v = potential(l, p, c);
    if v == 0. {
        0.
    } else {
        v * transmission(g, l.p, p)
    }
}

fn diagnosis(
    g: &Grid,
    p: P,
    fixed: &[Lamp],
    lamps: &[Lamp],
    chosen: &[usize],
    c: &Limits,
) -> Value {
    let mut possible = 0.;
    let mut in_beam = 0;
    let mut obstacles = vec![];
    let mut blocked = 0;
    for (i, l) in lamps
        .iter()
        .enumerate()
        .chain(fixed.iter().map(|l| (usize::MAX, l)))
    {
        let direct = potential(l, p, c);
        if direct <= 0. {
            continue;
        }
        in_beam += 1;
        let (t, hit) = trace(g, l.p, p);
        possible += direct * t;
        if let Some(cell) = hit {
            blocked += 1;
            if obstacles.len() >= 12 {
                continue;
            }
            let model = g.mask.owner(cell).and_then(|owner| {
                owner
                    .hit_cell(
                        cell,
                        crate::geometry::center(l.p),
                        crate::geometry::center(p),
                    )
                    .map(|idx| owner.evidence(idx))
            });
            obstacles.push(
                json!({"source":l.p,"selected":l.existing||chosen.contains(&i),"cell":cell,
                   "block":g.get(cell),"model":model}),
            );
        }
    }
    json!({"at":p,"in_beam":in_beam,"blocked":blocked,"all_on_upper_bound":possible,
       "cannot_reach_min_with_candidates":possible<c.min,"first_blockers":obstacles})
}
fn emission(s: &str, c: &Limits) -> i32 {
    let base = s.split('[').next().unwrap();
    if let Some(&v) = c.emission.get(s).or_else(|| c.emission.get(base)) {
        return v;
    }
    if s.contains("lit=false") {
        return 0;
    }
    match base {
        "minecraft:sea_lantern"
        | "minecraft:glowstone"
        | "minecraft:shroomlight"
        | "minecraft:lantern"
        | "minecraft:jack_o_lantern"
        | "minecraft:ochre_froglight"
        | "minecraft:pearlescent_froglight"
        | "minecraft:verdant_froglight"
        | "minecraft:lava"
        | "minecraft:campfire" => 15,
        "minecraft:redstone_lamp" if s.contains("lit=true") => 15,
        "minecraft:torch" | "minecraft:wall_torch" | "minecraft:end_rod" => 14,
        "minecraft:soul_lantern"
        | "minecraft:soul_torch"
        | "minecraft:soul_wall_torch"
        | "minecraft:soul_campfire" => 10,
        "immersive_furniture:furniture_entity" => s
            .split("light=")
            .nth(1)
            .and_then(|v| v.split([',', ']']).next()?.parse().ok())
            .unwrap_or(0),
        "minecraft:light" => s
            .split("level=")
            .nth(1)
            .and_then(|v| v.split([',', ']']).next()?.parse().ok())
            .unwrap_or(15),
        _ => 0,
    }
}
pub(crate) fn on_pitch(x: i32, z: i32, b: crate::B, pitch: i32) -> bool {
    let axis = |p: i32, lo: i32, hi: i32| {
        let margin = ((hi - lo) % pitch) / 2;
        (p - lo - margin).rem_euclid(pitch) == 0
    };
    axis(x, b[0], b[3]) && axis(z, b[2], b[5])
}
pub(crate) fn mount_buffer(points: impl IntoIterator<Item = P>) -> BTreeSet<P> {
    points
        .into_iter()
        .flat_map(|[x, y, z]| [[x, y, z], [x, y - 1, z]])
        .collect()
}
/// Use the pre-furnishing grid and exactly the solver's mount enumeration.
/// Unlike beam preference, these exclusions survive any layout retry.
pub fn reserved(s: &Shell, rooms: &[Room], c: &Limits) -> Res<BTreeSet<P>> {
    c.check()?;
    let (_, lamps) = candidates(s, &s.grid, rooms, c)?;
    Ok(mount_buffer(
        lamps.into_iter().map(|l| l.p).chain(
            s.anchors
                .iter()
                .filter(|a| a.kind == "fixture_mount")
                .map(|a| a.position),
        ),
    ))
}
fn pitch_match(r: &Room, z: &crate::layout::Zone, x: i32, k: i32, c: &Limits) -> bool {
    let test = |a: i32, b: i32| {
        on_pitch(a, b, z.b, c.mount_pitch)
            || (c.expand_mounts
                && on_pitch(z.b[0] + z.b[3] - a, z.b[2] + z.b[5] - b, z.b, c.mount_pitch))
    };
    if test(x, k) {
        return true;
    }
    if !c.expand_mounts {
        return false;
    }
    let [a, b] = center(r.b);
    let mirror = [a - x, r.b[1], b - k];
    r.zones.iter().any(|other| {
        other.cells.contains(&mirror)
            && (on_pitch(mirror[0], mirror[2], other.b, c.mount_pitch)
                || on_pitch(
                    other.b[0] + other.b[3] - mirror[0],
                    other.b[2] + other.b[5] - mirror[2],
                    other.b,
                    c.mount_pitch,
                ))
    })
}
fn candidates(s: &Shell, g: &Grid, rooms: &[Room], c: &Limits) -> Res<(Vec<Lamp>, Vec<Lamp>)> {
    let mut fixed = vec![];
    for p in g.coords() {
        let level = emission(g.get(p), c);
        if level > 0 {
            fixed.push(Lamp {
                p,
                level,
                block: g.get(p).to_owned(),
                existing: true,
                anchor: String::new(),
                zone: String::new(),
                offset: [0; 3],
            })
        }
    }
    let anchors: Vec<_> = s
        .anchors
        .iter()
        .filter(|a| a.kind == "fixture_mount")
        .collect();
    let mut available = vec![];
    if anchors.is_empty() {
        return Ok((fixed, available));
    }
    let map = anchors
        .iter()
        .map(|a| (a.position, *a))
        .collect::<BTreeMap<_, _>>();
    for r in rooms {
        for z in &r.zones {
            for &[x, y, k] in &z.cells {
                if !pitch_match(r, z, x, k, c) {
                    continue;
                }
                let p = [x, r.b[4], k];
                if p[1] < y + 2
                    || !s.writable(p)
                    || !s.clearance(p)
                    || g.mask.contains(&p)
                    || !air(g.get(p))
                    || !solid(g.get([x, p[1] + 1, k]))
                {
                    continue;
                }
                let a = if let Some(&a) = map.get(&p) {
                    a
                } else if c.expand_mounts || s.grid.wb.is_some() {
                    *anchors
                        .iter()
                        .min_by_key(|a| distance(a.position, p))
                        .unwrap()
                } else {
                    continue;
                };
                let block = match c.level {
                    15 if c.neutral => "minecraft:sea_lantern".into(),
                    15 => "minecraft:lantern[hanging=true,waterlogged=false]".into(),
                    10 => "minecraft:soul_lantern[hanging=true,waterlogged=false]".into(),
                    _ => format!("minecraft:light[level={},waterlogged=false]", c.level),
                };
                available.push(Lamp {
                    p,
                    level: c.level,
                    anchor: a.anchor_id.clone(),
                    block,
                    zone: z.id.clone(),
                    existing: false,
                    offset: delta(p, a.position),
                })
            }
        }
    }
    Ok((fixed, available))
}

// Build linked sets under 180-degree rotation at each level of the hierarchy.
// A placement preference, never a substitute for the installed field.
// Build once from the actual mounts and the very same reference heights,
// beams and structural transmission as solve(). Bound the auxiliary index.
#[derive(Default)]
pub struct Beams {
    segments: BTreeMap<P, Vec<(P, P)>>,
}
impl Beams {
    pub fn map(s: &Shell, rooms: &[Room], limits: &Limits) -> Self {
        if limits.budget == 0 {
            return Self::default();
        }
        let Ok(field) = Field::new(&s.grid, rooms, limits) else {
            return Self::default();
        };
        let Ok((fixed, lamps)) = candidates(s, &s.grid, rooms, limits) else {
            return Self::default();
        };
        if field.points.len().saturating_mul(lamps.len() + fixed.len()) > 16_000_000 {
            return Self::default();
        }
        let mut result = Self::default();
        let mut n = 0;
        for lamp in lamps.iter().chain(&fixed) {
            for &p in &field.points {
                if potential(lamp, p, limits) <= 0. || transmission(&s.grid, lamp.p, p) == 0. {
                    continue;
                }
                crate::geometry::segment(lamp.p, p, |cell| {
                    result.segments.entry(cell).or_default().push((lamp.p, p));
                    n += 1;
                    n < 500_000
                });
                if n >= 500_000 {
                    return Self::default();
                }
            }
        }
        result
    }
    pub fn active(&self) -> bool {
        !self.segments.is_empty()
    }
    pub fn intersects(&self, shape: &crate::geometry::Shape, cells: &crate::layout::Cells) -> bool {
        cells.iter().any(|&p| {
            self.segments.get(&p).is_some_and(|segs| {
                segs.iter().any(|&(a, b)| {
                    shape
                        .hit_cell(p, crate::geometry::center(a), crate::geometry::center(b))
                        .is_some()
                })
            })
        })
    }
}
fn orbits(lamps: &[Lamp], rooms: &[Room]) -> Vec<Vec<usize>> {
    let table: BTreeMap<_, _> = lamps.iter().enumerate().map(|(i, l)| (l.p, i)).collect();
    let mut seen = BTreeSet::new();
    let mut groups = vec![];
    for i in 0..lamps.len() {
        if !seen.insert(i) {
            continue;
        }
        let mut orbit = vec![i];
        let mut k = 0;
        while k < orbit.len() {
            let [x, y, z] = lamps[orbit[k]].p;
            k += 1;
            for r in rooms.iter().filter(|r| inside(r.b, [x, y, z])) {
                for b in std::iter::once(r.b)
                    .chain(r.zones.iter().map(|v| v.b))
                    .filter(|&b| inside(b, [x, y, z]))
                {
                    let [u, v] = center(b);
                    if let Some(&j) = table.get(&[u - x, y, v - z])
                        && seen.insert(j)
                    {
                        orbit.push(j)
                    }
                }
            }
        }
        groups.push(orbit)
    }
    groups
}
fn stats(plane: &Plane, values: &[f64]) -> (f64, f64, f64, f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = 0f64;
    let mut sum = 0.;
    for &i in &plane.indices {
        lo = lo.min(values[i]);
        hi = hi.max(values[i]);
        sum += values[i]
    }
    let diff = |pairs: &[(usize, usize)]| {
        pairs
            .iter()
            .map(|&(i, j)| (values[i] - values[j]).abs())
            .fold(0., f64::max)
    };
    (
        lo,
        hi,
        sum / plane.indices.len() as f64,
        diff(&plane.pairs),
        diff(&plane.edges),
    )
}
fn score(f: &Field, v: &[f64], c: &Limits, daylight: &[f64]) -> (usize, f64) {
    let mut bad = 0;
    let mut loss = 0.;
    for (i, &e) in v.iter().enumerate() {
        let sun = daylight[i];
        let err = (c.min - e).max(e + sun - c.max).max(0.);
        loss += 0.015 * (e + sun - (c.min + c.max) * 0.5).powi(2);
        if err > 0. {
            bad += 1
        }
        loss += 30. * err * err + 0.02 * (e - (c.min + c.max) * 0.5).powi(2);
    }
    for plane in &f.planes {
        let (lo, _, avg, sym, step) = stats(plane, v);
        let uniform = if avg > 0. { lo / avg } else { 0. };
        if uniform < c.min_uniformity || sym > c.symmetry_tolerance || step > c.max_step {
            bad += 1
        }
        loss += 2. * (c.min_uniformity * avg - lo).max(0.).powi(2)
            + 3. * (step - c.max_step).max(0.).powi(2);
        for &(i, j) in &plane.pairs {
            loss += ((v[i] - v[j]).abs() - c.symmetry_tolerance).max(0.).powi(2) * 2.
        }
    }
    (bad, loss)
}
fn optimize(
    f: &Field,
    g: &Grid,
    rooms: &[Room],
    fixed: &[Lamp],
    lamps: &[Lamp],
    c: &Limits,
) -> Res<(Vec<usize>, Vec<f64>, Grid)> {
    if f.points.len().saturating_mul(lamps.len() + fixed.len()) > 16_000_000 || lamps.len() > 2400 {
        return Err("light search too large; provide a sparser mount layout".into());
    }
    let compute = |l: &Lamp| {
        f.points
            .iter()
            .map(|&p| intensity(g, l, p, c))
            .collect::<Vec<_>>()
    };
    let mut base = vec![0.; f.points.len()];
    let change = |v: &mut [f64], row: &[f64], sign: f64| {
        for (x, d) in v.iter_mut().zip(row) {
            *x += sign * d
        }
    };
    for l in fixed {
        change(&mut base, &compute(l), 1.)
    }
    let matrix = lamps.iter().map(compute).collect::<Vec<_>>();
    // Reserve headroom for a bright overcast sky. Every trial still has
    // to light the whole room after dark, without any daylight credit.
    let daylight = f
        .points
        .iter()
        .map(|&p| crate::daylight::sky(g, p) * c.sky_level)
        .collect::<Vec<_>>();
    let mut v = base.clone();
    let mut chosen = BTreeSet::<usize>::new();
    let zones = rooms
        .iter()
        .flat_map(|r| &r.zones)
        .map(|z| z.id.as_str())
        .collect::<BTreeSet<_>>();
    let mut coverage = BTreeMap::<&str, usize>::new();
    let groups = orbits(lamps, rooms);
    let mut remaining = 150_000_000usize / f.points.len().max(1);
    // Compare coordinated additions/removals first, then single-lamp corrections.
    for candidates in [groups, (0..lamps.len()).map(|i| vec![i]).collect()] {
        for _ in 0..c.budget.saturating_mul(2).min(512) {
            let (bad, loss) = score(f, &v, c, &daylight);
            let missing = zones.len() - coverage.len();
            if bad == 0 && missing == 0 || remaining == 0 {
                break;
            }
            let mut best = (missing, loss);
            let mut action = None;
            for group in &candidates {
                if remaining == 0 {
                    break;
                }
                let remove = chosen.contains(&group[0]);
                if !remove && chosen.len() + group.len() > c.budget {
                    continue;
                }
                remaining -= 1;
                let mut next = v.clone();
                for &i in group {
                    change(&mut next, &matrix[i], if remove { -1. } else { 1. })
                }
                let (errors, cost) = score(f, &next, c, &daylight);
                let mut holes = missing;
                let mut changes = BTreeMap::new();
                for &i in group {
                    let z = lamps[i].zone.as_str();
                    if zones.contains(z) {
                        *changes.entry(z).or_insert(0usize) += 1;
                    }
                }
                for (z, n) in changes {
                    if remove && coverage.get(z) == Some(&n) {
                        holes += 1
                    }
                    if !remove && !coverage.contains_key(z) {
                        holes -= 1
                    }
                }
                if errors == 0 && holes == 0 || (holes, cost + 1e-9) < best {
                    action = Some((group, remove, next));
                    best = (holes, cost);
                    if errors == 0 && holes == 0 {
                        break;
                    }
                }
            }
            let Some((group, remove, values)) = action else {
                break;
            };
            for &i in group {
                let z = lamps[i].zone.as_str();
                if zones.contains(z) {
                    let n = coverage.entry(z).or_default();
                    if remove {
                        *n -= 1;
                        if *n == 0 {
                            coverage.remove(z);
                        }
                    } else {
                        *n += 1;
                    }
                }
                if remove {
                    chosen.remove(&i);
                } else {
                    chosen.insert(i);
                }
            }
            v = values;
        }
    }
    // The matrix is a search heuristic. Only the installed grid is authoritative.
    let mut installed = g.clone();
    for &i in &chosen {
        installed.put(lamps[i].p, &lamps[i].block)?;
    }
    base.fill(0.);
    for lamp in fixed.iter().chain(chosen.iter().map(|&i| &lamps[i])) {
        for (&p, out) in f.points.iter().zip(&mut base) {
            *out += intensity(&installed, lamp, p, c);
        }
    }
    Ok((chosen.into_iter().collect(), base, installed))
}
fn day_report(
    empty: &Grid,
    installed: &Grid,
    rooms: &[Room],
    f: &Field,
    night: &[f64],
    c: &Limits,
    defects: &mut Vec<Value>,
) -> (Value, Value) {
    let before = defects.len();
    let mut airborne = BTreeMap::new();
    let mut samples = vec![];
    let mut combined = vec![];
    for (&p, &e) in f.points.iter().zip(night) {
        let clear = crate::daylight::sky(empty, p);
        let visible = crate::daylight::sky(installed, p);
        let day = e + visible * c.sky_level;
        if day > c.max || day < c.min {
            defects.push(json!({"type":"combined_daylight_bounds","at":p,"value":day}));
        }
        airborne.insert(p, (clear, visible));
        samples.push(json!([p[0], p[1], p[2], clear, visible, e, day]));
        combined.push(day);
    }
    let mut rows = vec![];
    let mut notes = Vec::new();
    let mut planes = f.planes.iter();
    for r in rooms {
        for &height in &c.heights {
            let groups = std::iter::once((&r.cells, r.kind.as_str()))
                .chain(r.zones.iter().map(|z| (&z.cells, z.kind.as_str())));
            for (group, (cells, theme)) in groups.enumerate() {
                let plane = planes
                    .next()
                    .expect("same room and zone order as the field");
                let (lo, hi, mean, sym, step) = stats(plane, &combined);
                let mut targets = BTreeMap::new();
                let mut valid = 0usize;
                let (mut clear, mut lit, mut useful) = (0., 0., 0usize);
                // Count occupied reference cells as lost sky, rather than
                // dropping them from both sides of the comparison.
                for &[x, _, z] in cells {
                    let p = [x, r.b[1] + height - 1, z];
                    let sampled = airborne.contains_key(&p);
                    let (a, b) = airborne
                        .get(&p)
                        .copied()
                        .unwrap_or_else(|| (crate::daylight::sky(empty, p), 0.));
                    clear += a;
                    lit += b;
                    if sampled {
                        let task = if group == 0 {
                            r.zones
                                .iter()
                                .find(|zone| zone.cells.contains(&[x, r.b[1], z]))
                                .map_or(theme, |z| z.kind.as_str())
                        } else {
                            theme
                        };
                        let target = crate::daylight::target(task);
                        *targets
                            .entry((target * 1000.).round() as u32)
                            .or_insert(0usize) += 1;
                        valid += 1;
                        useful += usize::from(b >= target);
                    }
                }
                let retained = if clear > 1e-9 {
                    Some(lit / clear)
                } else {
                    None
                };
                let share = useful as f64 / valid.max(1) as f64;
                let target = (targets.len() == 1)
                    .then(|| f64::from(*targets.keys().next().unwrap()) / 1000.);
                if clear >= 0.15 && lit + 1e-9 < clear * c.min_sky_retained {
                    defects.push(json!({"type":"window_blocked","area":plane.label,"y":plane.y,"retained":retained,"required":c.min_sky_retained}));
                }
                let advice = if clear < 1e-9 {
                    "no_glazed_sky"
                } else if share < 0.20 {
                    "low_window_reach"
                } else if step > c.max_step || lo < mean * c.min_uniformity {
                    "review_daylight_gradient"
                } else {
                    "ok"
                };
                if advice != "ok" {
                    notes.push(json!({"area":plane.label,"y":plane.y,"review":advice}));
                }
                rows.push(json!({"area":plane.label,"y":plane.y,"retained":retained,"useful_fraction":share,
                  "target_sky_fraction":target,"thresholds_per_mille":targets,"sampled_cells":valid,"useful_cells":useful,"empty_sky_mean":clear/cells.len() as f64,"final_sky_mean":lit/cells.len() as f64,
                  "day_min":lo,"day_mean":mean,"day_max":hi,"day_uniformity":if mean>0.{lo/mean}else{0.},
                  "day_adjacent_max":step,"day_symmetry_max":sym,"review":advice}));
            }
        }
    }
    (
        json!({"model":"glazed diffuse sky / 112 rays / relative units","sky_level":c.sky_level,"min_retained":c.min_sky_retained,
        "ok":before==defects.len(),"planes":rows,"review":notes}),
        Value::Array(samples),
    )
}

pub struct Lighting {
    pub plan: Value,
    pub patch: Option<Value>,
    pub audit: Value,
    pub field: Value,
}
pub fn solve(s: &Shell, g: &Grid, rooms: &[Room], c: &Limits) -> Res<Lighting> {
    c.check()?;
    let f = Field::new(g, rooms, c)?;
    let (fixed, lamps) = candidates(s, g, rooms, c)?;
    let (chosen, values, installed) = optimize(&f, g, rooms, &fixed, &lamps, c)?;
    let mut planes = vec![];
    let mut defects = vec![];
    let mut conflicts = vec![];
    for z in rooms.iter().flat_map(|r| &r.zones) {
        if !chosen.iter().any(|&i| lamps[i].zone == z.id) {
            defects.push(json!({"type":"missing_zone_fixture","area":z.id,"pitch":c.mount_pitch,"expand_mounts":c.expand_mounts}));
        }
        if !c.expand_mounts {
            let [cx, cz] = center(z.b);
            let mounts = lamps
                .iter()
                .filter(|l| l.zone == z.id)
                .map(|l| l.p)
                .collect::<BTreeSet<_>>();
            for &[x, y, k] in &mounts {
                let mirror = [cx - x, y, cz - k];
                if !mounts.contains(&mirror) {
                    conflicts.push(json!({"zone":z.id,"at":[x,y,k],"missing_mirror":mirror,"pitch":c.mount_pitch}));
                }
            }
        }
    }
    let mut dark = 0;
    let mut bright = 0;
    for plane in &f.planes {
        let (lo, hi, mean, sym, step) = stats(plane, &values);
        let uniform = if mean == 0. { 0. } else { lo / mean };
        if lo < c.min {
            dark += 1
        }
        if hi > c.max {
            bright += 1
        }
        if uniform < c.min_uniformity {
            defects
                .push(json!({"type":"uniformity","area":plane.label,"y":plane.y,"value":uniform}))
        }
        for (pairs, limit, kind) in [
            (&plane.pairs, c.symmetry_tolerance, "symmetry"),
            (&plane.edges, c.max_step, "step"),
        ] {
            for &(i, j) in pairs {
                let d = (values[i] - values[j]).abs();
                if d > limit {
                    defects.push(json!({"type":kind,"area":plane.label,"at":f.points[i],"opposite":f.points[j],"error":d}))
                }
            }
        }
        planes.push(json!({"area":plane.label,"y":plane.y,"samples":plane.indices.len(),"pairs":plane.pairs.len(),"min":lo,"max":hi,"mean":mean,"uniformity":uniform,"symmetry_max":sym,"adjacent_max":step}));
    }
    let mut blocked_samples = vec![];
    let mut samples = vec![];
    for (p, &v) in f.points.iter().zip(&values) {
        if v < c.min && blocked_samples.len() < 64 {
            blocked_samples.push(diagnosis(&installed, *p, &fixed, &lamps, &chosen, c));
        }
        if v < c.min || v > c.max {
            defects.push(json!({"type":if v<c.min{"dark"}else{"overexposed"},"at":p,"value":v}))
        }
        samples.push(json!([p[0], p[1], p[2], v]))
    }
    let mut fixtures = vec![];
    let mut ops = vec![];
    for &i in &chosen {
        let l = &lamps[i];
        let id = format!("fixture.{i}");
        fixtures.push(json!({"fixture_id":id,"anchor_id":l.anchor,"position":l.p,"zone":l.zone,"light_level":l.level,"style":l.block}));
        ops.push(json!({"op_id":id,"kind":"place_fixture","block":l.block,"position":l.p,"anchor_id":l.anchor,"optional":false,
          "metadata":{"zone":l.zone,"offset":l.offset,"light_level":l.level}}));
    }
    // Include the final visible fittings in the daylight occlusion pass.
    let (daylight, sky_samples) =
        day_report(&s.grid, &installed, rooms, &f, &values, c, &mut defects);
    let ok = defects.is_empty() && chosen.len() <= c.budget;
    let mut plan = json!({"build_id":s.manifest["build_id"],"base_hash":s.manifest["base_hash"]});
    plan["schema"] = json!("svoxel.lighting_plan.v1");
    plan["fixtures"] = json!(fixtures);
    plan["coverage"] = json!({"stamp":s.meta(),"dark_zone_count":dark,"overexposed_zone_count":bright,"planes":planes,"valid_points":f.points.len(),"accepted":ok});
    let mut audit = s.meta();
    audit["ok"] = json!(ok);
    audit["model"] = json!(
        "relative cosine inverse-square + structural voxels and native part intersections, finite beam on added lights"
    );
    audit["geometry"] = g.mask.report();
    audit["dark_diagnostics"] = json!(blocked_samples);
    audit["limits"] = json!(c);
    audit["daylight"] = daylight;
    audit["gates"] = json!({"fixture_support":true,"floating_fixture":true,"fixture_collision":true,"window_obstruction":true,"light_budget":chosen.len()<=c.budget,
        "dark_zone":dark==0,"overexposure":bright==0,"symmetry":planes.iter().all(|p|p["symmetry_max"].as_f64().unwrap()<=c.symmetry_tolerance),
        "horizontal_uniformity":planes.iter().all(|p|p["uniformity"].as_f64().unwrap()>=c.min_uniformity && p["adjacent_max"].as_f64().unwrap()<=c.max_step)});
    audit["gates"]["daylight"] = audit["daylight"]["ok"].clone();
    audit["existing_sources"] = json!(
        fixed
            .iter()
            .map(|l| json!({"position":l.p,"level":l.level}))
            .collect::<Vec<_>>()
    );
    audit["candidates"] = json!(lamps.len());
    audit["fixed_mount_conflicts"] = json!(conflicts);
    audit["field_source"] = json!("installed_grid");
    audit["gates"]["zone_fixture"] =
        json!(defects.iter().all(|d| d["type"] != "missing_zone_fixture"));
    audit["installed"] = json!(if ok { chosen.len() } else { 0 });
    audit["violations"] = json!(defects);
    let mut field = s.meta();
    field["columns"] = json!(["x", "y", "z", "relative_illuminance"]);
    field["samples"] = json!(samples);
    field["sky_columns"] = json!([
        "x",
        "y",
        "z",
        "sky_empty",
        "sky_furnished",
        "night",
        "combined"
    ]);
    field["sky_samples"] = sky_samples;
    Ok(Lighting {
        plan,
        patch: ok.then(|| s.patch("lighting", ops)),
        audit,
        field,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inverse_square_cosine_and_two_real_sources() {
        let mut g = Grid::empty([-5, 0, -5, 5, 8, 5]);
        let c = Limits {
            beam_slope: 2.,
            ..Default::default()
        };
        let mut l = Lamp {
            p: [0, 5, 0],
            level: 15,
            anchor: "m".into(),
            block: "minecraft:lantern".into(),
            zone: "a".into(),
            existing: false,
            offset: [0; 3],
        };
        let p = [0, 2, 0];
        assert!((intensity(&g, &l, p, &c) - 10.).abs() < 1e-10);
        l.p = [-2, 5, 0];
        let left = intensity(&g, &l, p, &c);
        l.p = [2, 5, 0];
        let right = intensity(&g, &l, p, &c);
        let mut other = l.clone();
        other.p = [-2, 5, 0];
        let f = Field {
            points: vec![p],
            planes: vec![],
        };
        let fixed = [l.clone(), other.clone()];
        let (_, v, _) = optimize(&f, &g, &[], &fixed, &[], &c).unwrap();
        assert!(
            (left + right - v[0]).abs() < 1e-12 && (left - 270. / 13f64.powf(1.5)).abs() < 1e-12
        );
        g.put([1, 4, 0], "minecraft:bookshelf").unwrap();
        let (_, v, _) = optimize(&f, &g, &[], &fixed, &[], &c).unwrap();
        assert!((v[0] - left).abs() < 1e-12);
    }
    #[test]
    fn local_diagnosis_distinguishes_a_part_hit_from_an_empty_reservation() {
        let light = Lamp {
            p: [12, 11, 8],
            level: 15,
            anchor: "test".into(),
            block: "minecraft:lantern".into(),
            zone: "test".into(),
            existing: false,
            offset: [0; 3],
        };
        let lamps = [light];
        let p = [13, 8, 9];
        let at = [13, 9, 9];
        let limits = Limits::default();
        let mut g = Grid::empty([0, 0, 0, 20, 12, 20]);
        let sample = |g: &Grid| diagnosis(g, p, &[], &lamps, &[0], &limits);
        let beams = Beams {
            segments: BTreeMap::from([(at, vec![(lamps[0].p, p)])]),
        };
        for key in ["keepsake_shelf", "art_print"] {
            let piece = crate::geometry::Piece::new(key, at, 0);
            let shape = crate::geometry::Shape::new(piece).unwrap();
            let expected = key == "keepsake_shelf";
            assert_eq!(beams.intersects(&shape, &piece.cells()), expected);
            g.mask.clear();
            g.mask.add(shape).unwrap();
            let data = sample(&g);
            assert_eq!(data["cannot_reach_min_with_candidates"], expected);
            if expected {
                assert_eq!(data["all_on_upper_bound"], 0.);
                assert_eq!(data["first_blockers"][0]["model"]["key"], key);
                assert_eq!(data["first_blockers"][0]["source"], json!(lamps[0].p));
            } else {
                assert_eq!(data["blocked"], 0);
                assert!(data["first_blockers"].as_array().unwrap().is_empty());
            }
        }
    }
    #[test]
    fn symmetry_and_uniformity_are_separate_gates() {
        let f = Field {
            points: vec![[0, 2, 0], [1, 2, 0], [2, 2, 0]],
            planes: vec![Plane {
                label: "cross".into(),
                y: 2,
                indices: vec![0, 1, 2],
                edges: vec![(0, 1), (1, 2)],
                pairs: vec![(0, 2)],
            }],
        };
        let c = Limits::default();
        assert_eq!(score(&f, &[9., 9., 9.], &c, &[0.; 3]).0, 0);
        assert!(score(&f, &[9.; 3], &c, &[6., 0., 0.]).0 > 0);
        assert!(score(&f, &[4.; 3], &c, &[3.; 3]).0 > 0);
        assert!(score(&f, &[9., 9., 9.1], &c, &[0.; 3]).0 > 0);
        assert!(score(&f, &[6., 14., 6.], &c, &[0.; 3]).0 > 0);
    }
}

#[cfg(test)]
mod installed_tests {
    use super::*;
    use crate::layout::{Cells, Zone};
    fn room() -> Room {
        let cells: Cells = (-2..=2)
            .flat_map(|x| (-1..=1).map(move |z| [x, 0, z]))
            .collect();
        let b = [-2, 0, -1, 2, 7, 1];
        Room {
            id: "r".into(),
            kind: "kitchen".into(),
            b,
            level: 0,
            cells: cells.clone(),
            zones: vec![Zone {
                id: "z".into(),
                kind: "prep".into(),
                b,
                cells,
            }],
        }
    }
    #[test]
    fn five_by_three_recomputes_ten_dark_samples_and_requires_new_mount() {
        let mut g = Grid::empty([-3, 0, -2, 3, 8, 2]);
        let c = Limits {
            gain: 19.0,
            beam_slope: 0.18,
            ..Default::default()
        };
        let rooms = [room()];
        let f = Field::new(&g, &rooms, &c).unwrap();
        let old = Lamp {
            p: [0, 8, 0],
            block: "minecraft:sea_lantern".into(),
            level: 15,
            anchor: String::new(),
            zone: String::new(),
            offset: [0; 3],
            existing: true,
        };
        let lamp = Lamp {
            p: [0, 7, 0],
            block: "minecraft:sea_lantern".into(),
            level: 15,
            anchor: "a".into(),
            zone: "z".into(),
            offset: [0; 3],
            existing: false,
        };
        assert_eq!(f.points.len(), 15);
        g.put(old.p, &old.block).unwrap();
        let before = f
            .points
            .iter()
            .map(|&p| intensity(&g, &old, p, &c))
            .collect::<Vec<_>>();
        assert!(before.iter().all(|&v| v >= c.min));
        assert!(
            f.points
                .iter()
                .all(|&p| intensity(&g, &old, p, &c) + intensity(&g, &lamp, p, &c) >= c.min)
        );
        let (chosen, night, installed) =
            optimize(&f, &g, &rooms, &[old], std::slice::from_ref(&lamp), &c).unwrap();
        assert_eq!(chosen, [0]);
        assert_eq!(night.iter().filter(|&&v| v < c.min).count(), 10);
        assert_eq!(installed.get(lamp.p), lamp.block);
        let (day, sky) = day_report(&g, &installed, &rooms, &f, &night, &c, &mut vec![]);
        assert_eq!(day["planes"][0]["target_sky_fraction"], 0.045);
        for (i, row) in sky.as_array().unwrap().iter().enumerate() {
            assert_eq!(row[5], night[i]);
        }
    }
    #[test]
    fn odd_remainder_has_a_mirror_only_when_expansion_is_allowed() {
        let r = room();
        let z = &r.zones[0];
        let mut c = Limits {
            mount_pitch: 3,
            ..Default::default()
        };
        assert!(pitch_match(&r, z, -2, 0, &c));
        assert!(!pitch_match(&r, z, 2, 0, &c));
        c.expand_mounts = true;
        assert!(pitch_match(&r, z, 2, 0, &c));
    }
}
