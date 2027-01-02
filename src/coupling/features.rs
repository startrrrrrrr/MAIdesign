//! Each feature contributes a column of the score matrix. A zero feature
//! value never eliminates a state; only the separate hard mask may do that.
use super::activation::Values;
use crate::{
    DIR, P, Result, add,
    audit::Report,
    brief::{Brief, Relation},
    ensure,
    rules::{PlacedMap, aligned_gap, distance, relations},
    space::{RegionId, Snapshot},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Term {
    pub id: String,
    pub feature: Feature,
    #[serde(default)]
    pub bias: f64,
    #[serde(default)]
    pub weights: Values,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Feature {
    Present {
        item: String,
    },
    Model {
        item: String,
        model: String,
    },
    Product {
        factors: Vec<Feature>,
    },
    OppositePairs {
        items: Vec<String>,
    },
    Facing {
        item: String,
        direction: u8,
    },
    Adjacent {
        a: String,
        b: String,
    },
    Relation {
        test: Relation,
    },
    WallFraction {
        items: Vec<String>,
        #[serde(default)]
        back: bool,
    },
    Count {
        items: Vec<String>,
        #[serde(default)]
        above: usize,
    },
    DistanceTo {
        item: String,
        at: P,
    },
    GapDeviation {
        a: String,
        b: String,
        ideal: u32,
    },
    Contact {
        left: Vec<String>,
        right: Vec<String>,
    },
    FreeSquare {
        region: RegionId,
    },
    Path {
        target: P,
        #[serde(default)]
        baseline: u32,
    },
    Isolated,
}
impl Feature {
    pub fn validate(&self, b: &Brief, s: &Snapshot) -> Result<()> {
        use Feature::*;
        let known = |k: &str| b.instances.iter().any(|x| x.id == k);
        let list = |l: &Vec<String>| {
            !l.is_empty()
                && l.iter().all(|k| known(k))
                && l.iter().collect::<BTreeSet<_>>().len() == l.len()
        };
        let ok = match self {
            Present { item } => known(item),
            Model { item, model } => b
                .instances
                .iter()
                .any(|i| i.id == *item && i.models.contains(model)),
            Facing { item, direction } => known(item) && *direction < 4,
            Adjacent { a, b } | GapDeviation { a, b, .. } => known(a) && known(b) && a != b,
            Relation { test } => {
                let ids = test.refs().1;
                ids.iter().all(|k| known(k))
                    && ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
                    && !matches!(test,crate::brief::Relation::Opposed{min_gap,max_gap,..} if min_gap>max_gap)
            }
            WallFraction { items, .. } | Count { items, .. } | OppositePairs { items } => {
                list(items)
            }
            Product { factors } => {
                for f in factors {
                    f.validate(b, s)?;
                }
                !factors.is_empty()
            }
            DistanceTo { item, at } => known(item) && s.grid().index(*at).is_some(),
            Contact { left, right } => {
                list(left) && list(right) && left.iter().all(|k| !right.contains(k))
            }
            FreeSquare { region } => s.room(region).is_some(),
            Path { target, .. } => b.targets.contains(target),
            Isolated => true,
        };
        ensure(ok, format!("无效的软特征或引用 {self:?}"))
    }
    pub fn value(&self, s: &Snapshot, all: &PlacedMap<'_>, report: Option<&Report>) -> f64 {
        use Feature::*;
        let get = |id: &String| all.get(id.as_str());
        match self {
            Present { item } => f64::from(get(item).is_some()),
            Model { item, model } => f64::from(get(item).is_some_and(|x| x.pose.model == *model)),
            Product { factors } => factors.iter().map(|f| f.value(s, all, report)).product(),
            OppositePairs { items } => {
                let chairs: Vec<_> = items.iter().filter_map(get).collect();
                chairs
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        chairs[i + 1..]
                            .iter()
                            .filter(|b| aligned_gap(a, b).is_some())
                            .count()
                    })
                    .sum::<usize>() as f64
            }
            Facing { item, direction } => {
                f64::from(get(item).is_some_and(|x| x.pose.facing == *direction))
            }
            Adjacent { a, b } => {
                f64::from(get(a).zip(get(b)).is_some_and(|(x, y)| distance(x, y) == 1))
            }
            Relation { test } => f64::from(
                test.refs().1.iter().all(|id| all.contains_key(id))
                    && relations(std::slice::from_ref(test), all, false).is_ok(),
            ),
            WallFraction { items, back } => {
                let mut count = 0;
                let mut hits = 0;
                for item in items.iter().filter_map(get) {
                    count += 1;
                    let rear = (usize::from(item.pose.facing) + 2) % 4;
                    if item.world.blocks.iter().any(|&v| {
                        v[1] == item.pose.at[1]
                            && DIR
                                .iter()
                                .enumerate()
                                .any(|(i, &d)| (!*back || i == rear) && s.grid().solid(add(v, d)))
                    }) {
                        hits += 1
                    }
                }
                f64::from(hits) / f64::from(count.max(1))
            }
            Count { items, above } => {
                items.iter().filter_map(get).count().saturating_sub(*above) as f64
            }
            DistanceTo { item, at } => get(item)
                .and_then(|x| {
                    x.world
                        .blocks
                        .iter()
                        .map(|p| p[0].abs_diff(at[0]) + p[2].abs_diff(at[2]))
                        .min()
                })
                .map_or(0., f64::from),
            GapDeviation { a, b, ideal } => get(a)
                .zip(get(b))
                .and_then(|(x, y)| aligned_gap(x, y))
                .map_or(0., |n| f64::from(n.abs_diff(*ideal))),
            Contact { left, right } => {
                let footprint = |ids: &[String]| {
                    ids.iter()
                        .filter_map(get)
                        .flat_map(|x| {
                            x.world
                                .blocks
                                .iter()
                                .copied()
                                .filter(|p| p[1] == x.pose.at[1])
                        })
                        .collect::<BTreeSet<_>>()
                };
                let other = footprint(right);
                footprint(left)
                    .iter()
                    .map(|&p| DIR.iter().filter(|&&d| other.contains(&add(p, d))).count())
                    .sum::<usize>() as f64
            }
            FreeSquare { region } => {
                let room = s.room(region).unwrap();
                let blocked: BTreeSet<_> = all
                    .values()
                    .flat_map(|x| x.world.navigation.iter().copied())
                    .collect();
                let mut dp = BTreeMap::new();
                let mut best = 0;
                for &[x, z] in &room.columns {
                    if !s.standable([x, room.floor_y + 1, z])
                        || [1, 2]
                            .iter()
                            .any(|dy| blocked.contains(&[x, room.floor_y + dy, z]))
                    {
                        continue;
                    }
                    let size = 1 + [[x - 1, z], [x, z - 1], [x - 1, z - 1]]
                        .iter()
                        .map(|p| *dp.get(p).unwrap_or(&0))
                        .min()
                        .unwrap();
                    dp.insert([x, z], size);
                    best = best.max(size);
                }
                f64::from(best)
            }
            Path { target, baseline } => report
                .and_then(|r| r.paths[0].targets.iter().find(|(p, _)| p == target))
                .map_or(0., |(_, d)| f64::from(*d) - f64::from(*baseline)),
            Isolated => report.map_or(0., |r| r.paths.iter().map(|p| p.isolated as f64).sum()),
        }
    }
}
