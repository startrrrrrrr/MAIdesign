//! Finite Metropolis transitions on complete assignments at the specified T.
//! Initialization only establishes a feasible starting point. Neither initial
//! attempts nor visited states are collected or normalized into a posterior.
use super::{Engine, Measurement, Pose, Search, Stop, Walk};
use crate::{
    brief::{Group, Instance},
    rules::transform,
};
use std::collections::BTreeSet;

struct Block<'a> {
    root: &'a Instance,
    shape: Option<&'a Group>,
}
impl<'a> Engine<'a> {
    fn blocks(&self, released: &BTreeSet<String>) -> Vec<Block<'a>> {
        let b = self.check.b;
        let mut blocks = vec![];
        for item in &b.instances {
            let shape = b.groups.iter().find(|g| {
                !g.shape.is_empty() && !released.contains(&g.id) && g.members.contains(&item.id)
            });
            if shape.is_none_or(|g| g.shape[0].id == item.id) {
                blocks.push(Block { root: item, shape })
            }
        }
        // Place supports and locked anchors before the objects that depend on them.
        blocks.sort_by_key(|b| {
            (
                b.root
                    .support
                    .as_ref()
                    .is_some_and(|id| b.shape.is_none_or(|g| !g.members.contains(id))),
                b.root.lock.at.is_none(),
                b.shape.is_none(),
                !b.root.mandatory(),
                self.domains[&b.root.id].len(),
            )
        });
        blocks
    }

    // During initialization preserve a supplied configuration as long as an
    // allowed rigid transform can fit. Only the conflicting group is released.
    fn initialize(&mut self, walk: &mut Walk) -> Search<(Vec<Pose>, Measurement)> {
        let mut released = BTreeSet::new();
        'attempt: loop {
            let blocks = self.blocks(&released);
            let mut q = vec![];
            for (step, block) in blocks.iter().enumerate() {
                let item = block.root;
                let len = q.len();
                let domain = &self.domains[&item.id];
                let mut order: Vec<_> = (0..domain.len())
                    .filter(|&k| {
                        block
                            .shape
                            .is_none_or(|g| domain[k].model == g.shape[0].model)
                    })
                    .collect();
                let absent = block.shape.map_or(!item.mandatory(), |g| {
                    !g.lock_shape
                        && g.members
                            .iter()
                            .all(|id| !self.check.defs[id.as_str()].mandatory())
                });
                if absent {
                    order.push(domain.len())
                }
                self.rng.mix(&mut order);
                let mut fallback = None;
                let mut placed = false;
                for index in order {
                    self.tick()?;
                    q.truncate(len);
                    if let Some(p) = self.pose(&item.id, index) {
                        if let Some(g) = block.shape {
                            let root = &g.shape[0];
                            q.extend(transform(
                                &g.shape,
                                root.at,
                                p.at,
                                (p.facing + 4 - root.facing) % 4,
                            ));
                        } else {
                            q.push(p)
                        }
                    }
                    if step + 1 == blocks.len() {
                        if let Some(m) = self.measure(&q)? {
                            return Ok((q, m));
                        }
                        continue;
                    }
                    let prior_conflict = |id: &str| {
                        self.model.config.presence_prior.get(id).is_some_and(|p| {
                            (*p == 0. && q.len() > len) || (*p == 1. && q.len() == len)
                        })
                    };
                    if block.shape.map_or_else(
                        || prior_conflict(&item.id),
                        |g| g.members.iter().any(|id| prior_conflict(id)),
                    ) {
                        continue;
                    }
                    match self.check.check(&q, true) {
                        Ok(report) => {
                            // An unfilled pocket may be filled by a later variable.
                            // Keep a valid prefix even if it is not preferred for strict mode.
                            if self.check.b.strict && report.paths.iter().any(|r| r.isolated > 0) {
                                if fallback.is_none() {
                                    fallback = Some(q[len..].to_vec())
                                }
                                continue;
                            }
                            placed = true;
                            break;
                        }
                        Err(e) => self.fail(e),
                    }
                }
                if placed {
                    continue;
                }
                q.truncate(len);
                if let Some(prefix) = fallback {
                    q.extend(prefix);
                    continue;
                }
                if let Some(g) = block.shape
                    && !g.lock_shape
                {
                    released.insert(g.id.clone());
                    walk.released.push(g.id.clone());
                    continue 'attempt;
                }
                if blocks.len() == 1 {
                    return Err(self.empty());
                }
                // No completeness claim follows from failure under this prefix.
                self.tick()?;
                continue 'attempt;
            }
        }
    }
    // An independent proposal from the item's prior. For an unspecified prior
    // each pose and the optional absent state have unit mass.
    fn prior_draw(&mut self, item: &Instance) -> Option<Pose> {
        let n = self.domains[&item.id].len();
        if n == 0 {
            return None;
        }
        let index = if let Some(&p) = self.model.config.presence_prior.get(&item.id) {
            if self.rng.unit() >= p {
                return None;
            }
            self.rng.index(n)
        } else {
            self.rng.index(n + usize::from(!item.mandatory()))
        };
        self.pose(&item.id, index)
    }
    fn propose(&mut self, q: &[Pose], free: &[&Instance], walk: &mut Walk) -> Vec<Pose> {
        let b = self.check.b;
        let n = free.len();
        let offset = n + b.groups.len();
        let t = self.rng.index(offset + self.log.rooms.len() + 1);
        if t >= offset || t < n {
            // The set of resampled variables depends only on the schedule and
            // the declared hierarchy, never on the score of the current point.
            let draw: Vec<_> = if t < n {
                vec![free[t]]
            } else if let Some(room) = self.log.rooms.get(t - offset) {
                walk.room_proposals += 1;
                free.iter()
                    .copied()
                    .filter(|i| i.region == room.region)
                    .collect()
            } else {
                walk.global_proposals += 1;
                free.to_vec()
            };
            let mut next: Vec<_> = q
                .iter()
                .filter(|p| !draw.iter().any(|i| i.id == p.id))
                .cloned()
                .collect();
            next.extend(draw.into_iter().filter_map(|i| self.prior_draw(i)));
            return next;
        }
        walk.rigid_proposals += 1;
        let g = &b.groups[t - n];
        let mut shape = vec![];
        let mut next = vec![];
        for p in q {
            if g.members.contains(&p.id) {
                shape.push(p.clone())
            } else {
                next.push(p.clone())
            }
        }
        shape.sort_unstable();
        if let Some(root) = shape.first() {
            // Same canonical root, model, occupancy and reverse proposal probability.
            let domain = &self.domains[&root.id];
            let p = &domain[self.rng.index(domain.len())];
            if p.model != root.model {
                return q.to_vec();
            }
            next.extend(transform(
                &shape,
                root.at,
                p.at,
                (p.facing + 4 - root.facing) % 4,
            ));
        }
        next
    }
    pub(super) fn walk(&mut self) -> Search<Vec<Pose>> {
        let mut walk = Walk::default();
        let init = self.initialize(&mut walk);
        let (mut q, mut current) = match init {
            Ok(v) => v,
            Err(stop) => {
                self.log.walk = Some(walk);
                return Err(stop);
            }
        };
        // Hold stable relative poses for this finite walk. This schedule is
        // local to the walk and cannot affect hard feasibility or exact sums.
        let b = self.check.b;
        let mut held = BTreeSet::new();
        for g in &b.groups {
            if !g.shape.is_empty()
                && !walk.released.contains(&g.id)
                && g.members.iter().all(|id| q.iter().any(|p| &p.id == id))
            {
                walk.frozen.push(g.id.clone());
                held.extend(g.members.iter());
            }
        }
        let free: Vec<_> = b
            .instances
            .iter()
            .filter(|i| !held.contains(&i.id))
            .collect();
        q.sort_unstable();
        for _ in 0..self.log.budget.rounds {
            if self.tick().is_err() {
                walk.interrupted = true;
                break;
            }
            let mut next = self.propose(&q, &free, &mut walk);
            next.sort_unstable();
            if q != next {
                match self.measure(&next) {
                    Ok(Some(m)) => {
                        // Single-site/global proposals cancel pi. Rigid moves
                        // are symmetric and leave pi unchanged.
                        if self.rng.unit().ln() < m.scaled_score - current.scaled_score {
                            q = next;
                            current = m;
                            walk.accepted += 1;
                        }
                    }
                    Ok(None) => (),
                    Err(Stop::Limit) => {
                        walk.interrupted = true;
                        break;
                    }
                    Err(e) => return Err(e),
                }
            }
            walk.rounds += 1;
        }
        self.log.walk = Some(walk);
        Ok(q)
    }
}
