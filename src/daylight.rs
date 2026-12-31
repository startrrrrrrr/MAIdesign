//! Window daylight in relative units. Each sample integrates the visible
//! glazed sky, never open doors, using the same cell optics as the lamps.
use crate::{
    P, Shell, inside,
    layout::{Cells, Room, Zone},
    light,
    media::{plus, rot},
    schem::Grid,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

struct Ray {
    direction: crate::geometry::Vec3,
    step: P,
    dt: [f64; 3],
    weight: f64,
    horizontal: [f64; 2],
}
static SKY: LazyLock<Vec<Ray>> = LazyLock::new(|| {
    // Four weighted altitude bands of projected solid angle, plus a
    // zenith cap. Alternating azimuths avoid favouring wall orientation.
    let mut rays = vec![];
    for ring in 0..5 {
        let count = if ring == 4 { 16 } else { 24 };
        let z2 = match ring {
            0 => 0.035,
            1 => 0.16,
            2 => 0.4,
            3 => 0.69,
            _ => 0.94_f64,
        };
        let fraction = [0.08, 0.18, 0.28, 0.32, 0.14][ring];
        for i in 0..count {
            let az = std::f64::consts::TAU * (i as f64 + 0.5 * (ring % 2) as f64) / count as f64;
            let (a, b) = az.sin_cos();
            let h = (1. - z2).sqrt();
            let v = [a * h, z2.sqrt(), b * h];
            rays.push(Ray {
                direction: v,
                step: v.map(|d| {
                    if d.abs() < 1e-10 {
                        0
                    } else if d > 0. {
                        1
                    } else {
                        -1
                    }
                }),
                dt: v.map(|d| {
                    if d.abs() < 1e-10 {
                        f64::INFINITY
                    } else {
                        1. / d.abs()
                    }
                }),
                weight: fraction / count as f64,
                horizontal: [a, b],
            });
        }
    }
    rays
});

#[derive(Default, Clone, Copy)]
pub struct Sample {
    pub sky: f64,
    side: f64,
}
fn probe(
    g: &Grid,
    p: P,
    extra: Option<&crate::geometry::Scene>,
    facing: usize,
    panes: Option<&Cells>,
) -> Sample {
    let mut result = Sample::default();
    let [dx, _, dz] = rot([1, 0, 0], facing);
    let from = crate::geometry::center(p);
    'ray: for ray in SKY.iter() {
        let length = (f64::from(g.b[4]) + 1. - from[1]) / ray.direction[1];
        let to = std::array::from_fn(|i| from[i] + length * ray.direction[i]);
        let mut next = ray.dt.map(|d| d * 0.5);
        let mut at = p;
        let mut glazed = false;
        let mut t = ray.weight;
        loop {
            let d = next[0].min(next[1]).min(next[2]);
            for (i, v) in next.iter_mut().enumerate() {
                if *v <= d + 1e-10 {
                    at[i] += ray.step[i];
                    *v += ray.dt[i];
                }
            }
            if !inside(g.b, at) {
                break;
            }
            if panes.is_some_and(|cells| cells.contains(&at)) {
                glazed = true;
                t *= 0.9;
                continue;
            }
            t *= light::crossing(g, at, from, to, extra);
            if t <= 1e-10 {
                continue 'ray;
            }
            glazed |= g.get(at).contains("glass");
        }
        if glazed {
            result.sky += t;
            result.side +=
                t * (ray.horizontal[0] * dx as f64 + ray.horizontal[1] * dz as f64).abs();
        }
    }
    result
}
pub fn sky(g: &Grid, p: P) -> f64 {
    probe(g, p, None, 0, None).sky
}

pub fn target(theme: &str) -> f64 {
    match theme {
        "kitchen" | "study" | "reading" | "prep" | "cooking" | "presentation" => 0.045,
        "sleep" | "conversation" | "dining" | "media" | "care" | "counter" => 0.03,
        "wash" | "laundry" | "circulation" => 0.012,
        _ => 0.02,
    }
}
// Compare all candidate layouts at the same floor positions. Give
// high cabinets in the brightest part of the room a larger penalty.
pub struct Preference {
    samples: Vec<(P, f64)>,
    baseline: f64,
}
impl Preference {
    pub fn new(g: &Grid, z: &Zone) -> Self {
        let samples = z
            .cells
            .iter()
            .step_by(z.cells.len().div_ceil(30).max(1))
            .map(|&v| plus(v, [0, 1, 0]))
            .map(|p| (p, sky(g, p)))
            .filter(|(_, t)| *t > 0.)
            .collect::<Vec<_>>();
        let baseline = samples.iter().map(|v| v.1).sum();
        Self { samples, baseline }
    }
    pub fn score(
        &self,
        g: &Grid,
        volume: &crate::geometry::Scene,
        tasks: impl Iterator<Item = (P, usize)>,
    ) -> i64 {
        if self.baseline < 1e-7 {
            return 0;
        }
        let daylight = self
            .samples
            .iter()
            .filter(|(p, _)| !volume.contains(p))
            .map(|&(p, _)| probe(g, p, Some(volume), 0, None).sky)
            .sum::<f64>();
        let mut bonus = 0.;
        let mut count = 0;
        for (base, n) in tasks {
            // Look at the working face, not through a tabletop accessory.
            let p = plus(base, rot([0, 1, -1], n));
            if !inside(g.b, p) || volume.contains(&p) {
                continue;
            }
            let v = probe(g, p, Some(volume), n, None);
            bonus += 0.45 * (v.sky / 0.075).min(1.) + 0.55 * (v.side / 0.05).min(1.);
            count += 1;
        }
        (32. * daylight / self.baseline + 20. * bonus / count.max(1) as f64).round() as i64
    }
}

// Evaluate edits virtually. These recommendations belong to SVoxel and
// never change a protected volume, the original shell or a delivered patch.
fn suggest(
    s: &Shell,
    r: &Room,
    z: &Zone,
    rooms: &[Room],
    baseline: &BTreeMap<P, f64>,
) -> Vec<Value> {
    let g = &s.grid;
    let high = matches!(z.kind.as_str(), "wash" | "laundry");
    let target = target(&z.kind);
    let sites = z
        .cells
        .iter()
        .step_by(z.cells.len().div_ceil(40).max(1))
        .copied()
        .collect::<Vec<_>>();
    let mut ranked = vec![];
    for n in 0..4 {
        let dir = rot([0, 0, -1], n);
        let mut choices = vec![];
        for &p in &z.cells {
            if inside(r.b, plus(p, dir)) {
                continue;
            }
            let width = if high || z.cells.len() < 50 { 2 } else { 3 };
            let mut panes = Cells::new();
            let mut valid = true;
            for x in -1..=width {
                let site = plus(p, rot([x, 0, 0], n));
                if !z.cells.contains(&site) {
                    valid = false;
                    break;
                }
                for y in if high { 2..=2 } else { 1..=2 } {
                    let cell = plus(plus(site, dir), [0, y, 0]);
                    let beyond = plus(cell, dir);
                    let solid = crate::style::wall(g, cell);
                    if !solid {
                        valid = false;
                        break;
                    }
                    if x < 0 || x == width {
                        continue;
                    }
                    if !s.clearance(cell)
                        || s.protected.iter().any(|v| inside(v.bounds, cell))
                        || s.anchors.iter().any(|a| a.position == cell)
                        || rooms.iter().any(|rr| inside(rr.b, beyond))
                        || (inside(g.b, beyond)
                            && light::structural_transmission(g.get(beyond)) == 0.)
                    {
                        valid = false;
                        break;
                    }
                    panes.insert(cell);
                }
                if !valid {
                    break;
                }
            }
            if valid && !panes.is_empty() {
                choices.push((baseline[&p], panes));
            }
        }
        choices.sort_by(|a, b| a.0.total_cmp(&b.0));
        let stride = choices.len().div_ceil(4).max(1);
        for (_, panes) in choices.iter().step_by(stride) {
            let mut gain = 0.;
            let mut reached = 0;
            for &p in &sites {
                let after = probe(g, plus(p, [0, 1, 0]), None, 0, Some(panes)).sky;
                gain += after.min(target) - baseline[&p].min(target);
                reached += usize::from(after >= target);
            }
            if gain > 1e-8 {
                ranked.push((gain,n,json!({"face":crate::media::DIR[n],"virtual_clear_panes":panes,"privacy_high_sill":high,
                    "sample_size":sites.len(),"estimated_reach":reached as f64/sites.len() as f64,
                    "mean_gain_capped_at_target":gain/sites.len() as f64})));
            }
        }
    }
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut selected = BTreeSet::new();
    ranked
        .into_iter()
        .filter(|v| selected.insert(v.1))
        .take(2)
        .map(|v| v.2)
        .collect()
}

// Contiguous glass panes form one opening. Internal glass, tinted glass
// and covered windows still appear here; only sky rays earn illumination.
pub fn survey(s: &Shell, r: &Room, rooms: &[Room]) -> Value {
    let g = &s.grid;
    let mut faces = BTreeMap::<&str, BTreeSet<P>>::new();
    let mut seats = vec![];
    let mut measured = BTreeMap::new();
    for &p in &r.cells {
        for (face, dir) in [
            ("north", [0, 0, -1]),
            ("east", [1, 0, 0]),
            ("south", [0, 0, 1]),
            ("west", [-1, 0, 0]),
        ] {
            let v = plus(p, dir);
            if r.cells.contains(&v) {
                continue;
            }
            for y in r.b[1]..=r.b[4] {
                let q = [v[0], y, v[2]];
                if g.get(q).contains("glass") {
                    faces.entry(face).or_default().insert(q);
                }
            }
        }
        let top = [p[0], r.b[4] + 1, p[2]];
        if g.get(top).contains("glass") {
            faces.entry("roof").or_default().insert(top);
        }
        let daylight = sky(g, plus(p, [0, 1, 0]));
        measured.insert(p, daylight);
        if daylight > 0. {
            seats.push((p, daylight));
        }
    }
    let mut apertures = vec![];
    for (face, mut rest) in faces {
        while let Some(start) = rest.pop_first() {
            let mut stack = vec![start];
            let mut cells = vec![];
            let mut materials = BTreeMap::new();
            while let Some(p) = stack.pop() {
                cells.push(p);
                *materials
                    .entry(g.get(p).split('[').next().unwrap_or("glass"))
                    .or_insert(0usize) += 1;
                for i in 0..3 {
                    for d in [-1, 1] {
                        let mut q = p;
                        q[i] += d;
                        if rest.remove(&q) {
                            stack.push(q)
                        }
                    }
                }
            }
            apertures.push(json!({"face":face,"panes":cells,"materials":materials}));
        }
    }
    seats.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut choices: Vec<(P, f64)> = vec![];
    for (p, v) in seats {
        if choices
            .iter()
            .all(|&(q, _)| crate::layout::distance(p, q) >= 4)
        {
            choices.push((p, v));
            if choices.len() == 6 {
                break;
            }
        }
    }
    let glazed: usize = apertures
        .iter()
        .map(|v| v["panes"].as_array().map_or(0, Vec::len))
        .sum();
    let tasks=r.zones.iter().map(|z|{
        let threshold=target(&z.kind);
        let mut coverage=0;
        let mut options=vec![];
        for &p in &z.cells{
            let fraction=measured[&p];
            if fraction>=threshold {coverage+=1;}
            if fraction>0.{options.push((p,fraction));}
        }
        options.sort_by(|a,b|b.1.total_cmp(&a.1));
        let reach=coverage as f64/z.cells.len() as f64;
        let advice=if options.is_empty(){
            "未测到透窗天空。核对玻璃、外墙与檐口。居住和读写区优先回到结构方案补窗。"
        }else if reach<0.20{
            "窗光进深不足。检查深檐、树冠和隔墙，优先第二方向侧窗或顶层天窗。"
        }else{match z.kind.as_str(){
            "wash"|"laundry"=>"优先高窗或透光遮挡，核对隐私与站位。",
            "study"|"reading"|"cooking"|"prep"=>"桌面或操作台靠近亮区，光从侧面进入，高柜置于较暗一侧。",
            "media"=>"电视墙与窗尽量垂直，避免亮窗与屏幕正对。",
            _=>"低矮陈设靠近亮区，柜体、窗帘和悬挂绿植避开主要进光路径。"
        }};
        let proposals=if reach<0.20&&z.kind!="circulation"{
            suggest(s,r,z,rooms,&measured)
        }else{vec![]};
        options.truncate(4);
        json!({"zone":z.id,"reach":reach,"threshold":threshold,"bright_sites":options,"advice":advice,"svoxel_window_options":proposals})
    }).collect::<Vec<_>>();
    json!({"openings":apertures,"pane_cells_per_floor_cell":glazed as f64/r.cells.len() as f64,"zoning":tasks,"best_floor_positions_and_sky_fraction":choices,
        "night_lights_required":true,"no_glazed_sky":choices.is_empty()})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_air_has_no_window_credit_and_tinted_glass_does_not_transmit() {
        let p = [0, 1, 0];
        let mut g = Grid::empty([-6, 0, -6, 6, 7, 6]);
        assert_eq!(sky(&g, p), 0.);
        let mut plane = |material: &str| {
            for x in -6..=6 {
                for z in -6..=6 {
                    g.put([x, 2, z], material).unwrap()
                }
            }
            sky(&g, p)
        };
        let clear = plane("minecraft:glass");
        let coloured = plane("minecraft:blue_stained_glass");
        assert!(clear > coloured && coloured > 0.);
        assert_eq!(plane("minecraft:tinted_glass"), 0.);
        assert_eq!(plane("minecraft:stone"), 0.);
    }
    #[test]
    fn loss_through_multiple_glazing_and_occlusion() {
        let mut g = Grid::empty([-4, 0, -4, 4, 6, 4]);
        for x in -4..=4 {
            for z in -4..=4 {
                g.put([x, 3, z], "minecraft:glass").unwrap()
            }
        }
        let p = [0, 1, 0];
        let direct = sky(&g, p);
        assert!(direct > 0. && direct <= 0.9 + 1e-9);
        g.mask.insert([0, 2, 0]);
        let shaded = sky(&g, p);
        assert!(shaded < direct);
        g.mask.clear();
        for x in -4..=4 {
            for z in -4..=4 {
                g.put([x, 4, z], "minecraft:glass").unwrap()
            }
        }
        assert!(sky(&g, p) < direct);
    }
}
