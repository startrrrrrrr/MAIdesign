//! Indoor adaptation of path-node visibility. Score only already-feasible layouts.
use crate::{
    P, Shell,
    layout::{self, Cells, Zone},
    media::plus,
    rugs,
};
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};

#[derive(Serialize)]
pub struct Profile {
    route: Vec<P>,
    openness: Vec<f64>,
    mean_change: f64,
    peak_change: f64,
}
impl Profile {
    pub fn preference(&self, cozy: bool) -> i64 {
        if self.route.len() < 2 {
            return 0;
        }
        let reveal = (self.openness.last().unwrap() - self.openness[0]).clamp(-0.3, 0.3);
        let target = if cozy { 0.08 } else { 0.03 };
        (15. * reveal
            - 30. * (self.mean_change - target).abs()
            - 16. * (self.peak_change - 0.25).max(0.))
        .round() as i64
    }
}

fn rays(z: &Zone, eye: P, occupied: &crate::geometry::Scene) -> [f64; 8] {
    // Distance to first occluder along each horizontal direction, five cells max.
    // Stop a diagonal ray from escaping through a closed corner.

    [
        (-1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
        (1, 0),
        (1, -1),
        (0, -1),
        (-1, -1),
    ]
    .map(|(x, k)| {
        let from = crate::geometry::eye(eye);
        let to = crate::geometry::eye(plus(eye, [x * 5, 0, k * 5]));
        let clear = |p: P| z.cells.contains(&p) && !occupied.blocked(plus(p, [0, 1, 0]), from, to);
        let mut p = eye;
        let mut reach = 0.;
        for _ in 0..5 {
            let next = plus(p, [x, 0, k]);
            if !clear(next)
                || (x != 0 && k != 0 && !clear(plus(p, [x, 0, 0])) && !clear(plus(p, [0, 0, k])))
            {
                break;
            }
            reach += 1.;
            p = next;
        }
        reach
    })
}
fn change(a: &[f64; 8], b: &[f64; 8]) -> f64 {
    let dot = |x: &[f64; 8], y: &[f64; 8]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let norm = (dot(a, a) * dot(b, b)).sqrt();
    if norm == 0. {
        return if a == b { 0. } else { 1. };
    }
    (1. - dot(a, b) / norm).clamp(0., 1.)
}
pub fn profile(
    s: &Shell,
    z: &Zone,
    entry: P,
    focus: P,
    walk: &Cells,
    occupied: &crate::geometry::Scene,
) -> Option<Profile> {
    if z.kind == "circulation" {
        return None;
    }
    let gates = rugs::portals(s, z, entry);
    let start = *gates
        .intersection(walk)
        .min_by_key(|&&p| layout::distance(p, entry))?;
    let closest = walk.iter().map(|&p| layout::distance(p, focus)).min()?;
    let mut q = VecDeque::from([start]);
    let mut parent = BTreeMap::from([(start, start)]);
    let mut end = loop {
        let p = q.pop_front()?;
        if layout::distance(p, focus) == closest {
            break p;
        }
        for next in layout::neighbors(p) {
            if walk.contains(&next) && !parent.contains_key(&next) {
                parent.insert(next, p);
                q.push_back(next);
            }
        }
    };
    let mut route = vec![end];
    while end != start {
        end = parent[&end];
        route.push(end);
    }
    route.reverse();
    let views = route
        .iter()
        .map(|&p| rays(z, p, occupied))
        .collect::<Vec<_>>();
    let openness = views.iter().map(|v| v.iter().sum::<f64>() / 40.).collect();
    let differences = views
        .windows(2)
        .map(|v| change(&v[0], &v[1]))
        .collect::<Vec<_>>();
    let mean_change = differences.iter().sum::<f64>() / differences.len().max(1) as f64;
    let peak_change = differences.into_iter().fold(0., f64::max);
    Some(Profile {
        route,
        openness,
        mean_change,
        peak_change,
    })
}
