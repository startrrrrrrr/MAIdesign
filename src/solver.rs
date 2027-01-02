//! Finite and exact supports for the coupled model. Hard predicates only mask
//! states. Every choice on nonempty support goes through the probability kernels.
use crate::{
    Error, P, Result,
    audit::{self, Audit, Checker},
    brief::{Brief, Group, Instance, Plan, Pose},
    catalog::{Catalog, Layer},
    coupling::{Candidate, Coupling, Decision, Method, activation::Solution},
    ensure,
    rules::{Issue, static_check, transform},
    space::Snapshot,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Budget {
    pub work: u64,
    pub rounds: u32,
    pub check_budget: Option<u64>,
    pub timeout_ms: Option<u64>,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            work: 250_000,
            rounds: 100,
            check_budget: None,
            timeout_ms: None,
        }
    }
}
#[derive(Default, Debug, Serialize)]
pub struct Stats {
    pub work: u64,
    pub static_probes: u64,
    pub domain_reuses: u64,
    pub local_candidates: u64,
    pub rigid_trials: u64,
    pub candidate_checks: u64,
    pub scans: u64,
    pub thaws: u64,
    pub rollbacks: u64,
    pub moves: u64,
    pub round: u32,
    pub failures: BTreeMap<&'static str, u64>,
}
#[derive(Debug, Serialize)]
pub struct Step {
    pub group: String,
    pub stage: &'static str,
    pub temperature: f64,
    pub probabilities: Decision,
}
#[derive(Debug, Serialize)]
pub struct Event {
    pub round: u32,
    pub group: String,
    pub kind: &'static str,
    pub tried: usize,
    pub total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<Issue>,
}
#[derive(Debug, Serialize)]
pub struct Trace {
    pub method: Method,
    pub equilibrium: Solution,
    pub decisions: Vec<Step>,
    pub posterior: Option<Decision>,
    pub pool_interrupted: bool,
    pub base_hash: String,
    pub brief_hash: String,
    pub catalog_hash: String,
    pub rules: &'static str,
    pub revision: u64,
    pub seed: u64,
    pub rng: &'static str,
    pub budget: Budget,
    pub counters: Stats,
    pub events: Vec<Event>,
    pub pending: Vec<String>,
    pub last_conflict: Option<Issue>,
}
#[derive(Debug, Serialize)]
pub struct Outcome {
    pub status: &'static str,
    pub trace: Trace,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audit: Option<Audit>,
}
struct Shuffle(u64);
impl Shuffle {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_add(0x9e3779b97f4a7c15))
    }
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let mut n = self.0;
        n ^= n >> 18;
        n = n.wrapping_mul(0xd6e8feb86659fd93);
        n ^ (n >> 32)
    }
    fn units(&mut self) -> [f64; 4] {
        std::array::from_fn(|_| (self.next() >> 11) as f64 / 9007199254740992.0)
    }
    fn mix<T>(&mut self, v: &mut [T]) {
        for n in (2..=v.len()).rev() {
            let j = ((self.next() as u128 * n as u128) >> 64) as usize;
            v.swap(n - 1, j);
        }
    }
}

#[derive(Debug)]
enum Stop {
    Matrix(Error),
    Limit,
    Impossible,
    Timing,
    Invalid,
}
type Search<T> = std::result::Result<T, Stop>;
#[derive(Default)]
struct Progress {
    shape: Vec<Pose>,
    placed: Option<Vec<Pose>>,
    last_failed: Option<u64>,
}

#[derive(PartialEq, Clone, Copy)]
enum Phase {
    Shape,
    Repair,
    Exact,
}

struct Engine<'a> {
    model: Coupling<'a>,
    check: Checker<'a>,
    rng: Shuffle,
    domains: BTreeMap<String, Rc<Vec<Pose>>>,
    start: Instant,
    log: Trace,
    partial: bool,
}
impl Engine<'_> {
    fn expired(&self) -> bool {
        self.log
            .budget
            .timeout_ms
            .is_some_and(|n| self.start.elapsed() >= Duration::from_millis(n))
    }
    fn tick(&mut self) -> Search<()> {
        if self.log.counters.work >= self.log.budget.work || self.expired() {
            return Err(Stop::Limit);
        }
        self.log.counters.work += 1;
        Ok(())
    }
    fn event(
        &mut self,
        group: &str,
        kind: &'static str,
        tried: usize,
        total: usize,
        conflict: Option<Issue>,
    ) {
        self.log.events.push(Event {
            round: self.log.counters.round,
            group: group.into(),
            kind,
            tried,
            total,
            conflict,
        });
    }
    fn fail(&mut self, issue: Issue) {
        *self.log.counters.failures.entry(issue.code).or_default() += 1;
        self.log.last_conflict = Some(issue);
    }
    fn domain(&mut self, ins: &Instance) -> Search<Vec<Pose>> {
        let mut candidates = vec![];
        let s = self.check.s;
        let room = s.room(&ins.region).expect("validated region");
        let mut last = None;
        let mut tried = 0;
        for key in &ins.models {
            if ins.lock.model.as_ref().is_some_and(|m| m != key) {
                continue;
            }
            let m = &self.check.c.models()[key];
            let mut probe = |at: P| -> Search<()> {
                for &facing in &m.rotations {
                    if ins.lock.facing.is_some_and(|f| f != facing) {
                        continue;
                    }
                    self.tick()?;
                    self.log.counters.static_probes += 1;
                    tried += 1;
                    let pose = Pose {
                        id: ins.id.clone(),
                        model: key.clone(),
                        at,
                        facing,
                    };
                    match static_check(s, &self.check.protected, ins, &pose, m) {
                        Ok(()) => candidates.push(pose),
                        Err(i) => last = Some(i),
                    }
                }
                Ok(())
            };
            if let Some(p) = ins.lock.at {
                probe(p)?
            } else if matches!(m.layer, Layer::Floor | Layer::Rug | Layer::Equipment) {
                for &at in &room.floor_anchors {
                    probe(at)?
                }
            } else {
                for &[x, z] in &room.columns {
                    for y in room.floor_y + 1..=room.top_y {
                        probe([x, y, z])?
                    }
                }
            }
        }
        if candidates.is_empty() && ins.mandatory() {
            if let Some(e) = last.clone() {
                self.fail(e)
            }
            self.event(&ins.id, "EMPTY_STATIC_DOMAIN", tried, tried, last);
            return Err(Stop::Impossible);
        }
        Ok(candidates)
    }
    fn checks_exhausted(&self) -> bool {
        self.log
            .budget
            .check_budget
            .is_some_and(|max| self.log.counters.candidate_checks >= max)
    }
    fn observe(&mut self, poses: Vec<Pose>, local: bool) -> Search<Option<Candidate>> {
        if self.expired() || (!local && self.checks_exhausted()) {
            return Err(Stop::Limit);
        }
        let s = self.check.s;
        let evidence = if local {
            self.check
                .assemble(&poses, true)
                .map(|all| self.model.observe(s, &all, None))
        } else {
            self.log.counters.candidate_checks += 1;
            self.check
                .measure(&poses, self.partial)
                .map(|(report, all)| self.model.observe(s, &all, Some(&report)))
        };
        match evidence {
            Ok(evidence) => Ok(Some(Candidate { poses, evidence })),
            Err(issue) => {
                self.fail(issue);
                Ok(None)
            }
        }
    }

    fn draw(
        &mut self,
        mut choices: Vec<Candidate>,
        g: &Group,
        stage: &'static str,
    ) -> Search<Vec<Pose>> {
        // The ten-step finite proposal schedule of chapter 7. The final
        // distribution is evaluated at the requested temperature without annealing.
        const T: [f64; 10] = [1.25, 0.82, 0.53, 0.37, 0.29, 0.22, 0.15, 0.10, 0.075, 0.055];
        let t = T[self.log.counters.round.saturating_sub(1) as usize % T.len()];
        let (k, probabilities) = self
            .model
            .choose(&choices, self.rng.units(), t, false)
            .map_err(Stop::Matrix)?;
        self.log.decisions.push(Step {
            group: g.id.clone(),
            stage,
            temperature: t * self.check.b.coupling.temperature,
            probabilities,
        });
        let mut accepted = choices.swap_remove(k).poses;
        accepted.retain(|p| g.members.contains(&p.id));
        Ok(accepted)
    }

    /// Enumerate a whole finite joint domain or propose a bounded local support.
    /// Absence is a distinct state. No probability is assigned to an unfinished prefix.
    fn enumerate(
        &mut self,
        ids: &[String],
        others: &[Pose],
        phase: Phase,
    ) -> Search<Vec<Candidate>> {
        let exact = phase == Phase::Exact;
        let mut members: Vec<_> = ids.iter().map(|id| self.check.defs[id.as_str()]).collect();
        members.sort_by_key(|v| {
            (
                v.support.is_some(),
                !v.mandatory(),
                self.domains[&v.id].len(),
            )
        });
        let n = members.len();
        let mut order: Vec<Vec<usize>> = Vec::new();
        for item in &members {
            let len = self.domains[&item.id].len();
            let mut idx: Vec<_> = (0..len).collect();
            if !exact {
                self.rng.mix(&mut idx)
            }
            if !item.mandatory() {
                idx.insert(0, len)
            }
            order.push(idx)
        }
        let mut next = vec![0; n];
        let mut selected = vec![None; n];
        let mut i = 0;
        let mut candidates = vec![];
        let mut unknown = false;
        let mut after_hit = 0;
        loop {
            if i == n {
                let mut batch = others.to_vec();
                batch.extend(selected.iter().flatten().cloned());
                match self.observe(batch, phase == Phase::Shape) {
                    Ok(Some(q)) => candidates.push(q),
                    Ok(None) => {
                        unknown |= self
                            .log
                            .last_conflict
                            .as_ref()
                            .is_some_and(|x| x.code == "UNKNOWN_TIMING")
                    }
                    Err(Stop::Limit) if !exact && !candidates.is_empty() => break,
                    Err(e) => return Err(e),
                }
                if !exact && candidates.len() >= 32 {
                    break;
                }
                i -= 1;
                continue;
            }
            if next[i] >= order[i].len() {
                next[i] = 0;
                selected[i] = None;
                if i == 0 {
                    break;
                }
                i -= 1;
                continue;
            }
            if !exact && !candidates.is_empty() {
                after_hit += 1;
                if after_hit > 512 || self.log.counters.work == self.log.budget.work {
                    break;
                }
            }
            self.tick()?;
            self.log.counters.local_candidates += 1;
            let d = members[i];
            let idx = order[i][next[i]];
            next[i] += 1;
            selected[i] = self.domains[&d.id].get(idx).map(|p| Pose {
                id: d.id.clone(),
                ..p.clone()
            });
            if i + 1 < n {
                let mut prefix = others.to_vec();
                prefix.extend(selected[..=i].iter().flatten().cloned());
                if let Err(e) = self.check.assemble(&prefix, true) {
                    self.fail(e);
                    continue;
                }
            }
            if selected[..=i].iter().flatten().any(|q| {
                self.check.defs[q.id.as_str()]
                    .support
                    .as_ref()
                    .is_some_and(|id| {
                        (0..=i).any(|t| members[t].id == *id && selected[t].is_none())
                    })
            }) {
                continue;
            }
            i += 1;
        }
        if unknown && (exact || candidates.is_empty()) {
            return Err(Stop::Timing);
        }
        Ok(candidates)
    }
    fn arrange(&mut self, g: &Group, others: &[Pose], local: bool) -> Search<Option<Vec<Pose>>> {
        let phase = if local { Phase::Shape } else { Phase::Repair };
        let proposals = self.enumerate(&g.members, others, phase)?;
        if proposals.is_empty() {
            return Ok(None);
        }
        self.draw(proposals, g, if local { "SHAPE" } else { "REPAIR" })
            .map(Some)
    }

    /// No replacement: if no positive sample exists, visit every remaining
    /// rigid pose once before permitting a change of relative geometry.
    fn scan(
        &mut self,
        g: &Group,
        shape: &[Pose],
        others: &[Pose],
        moving: bool,
    ) -> Search<Option<Vec<Pose>>> {
        let Some(root) = shape.first() else {
            if self.observe(others.to_vec(), false)?.is_some() {
                return Ok(Some(vec![]));
            }
            if self
                .log
                .last_conflict
                .as_ref()
                .is_some_and(|c| c.code == "UNKNOWN_TIMING")
            {
                return Err(Stop::Timing);
            }
            self.event(&g.id, "NO_RIGID_POSE", 1, 1, self.log.last_conflict.clone());
            return Ok(None);
        };
        let mut ids: Vec<_> = self.domains[&root.id]
            .iter()
            .enumerate()
            .filter(|(_, p)| p.model == root.model)
            .map(|(k, _)| k)
            .collect();
        self.rng.mix(&mut ids);
        let total = ids.len();
        let mut tried = 0;
        let mut proposals = vec![];
        let mut conflict = None;
        let mut unknown = false;
        for i in ids {
            if tried >= 16 && !proposals.is_empty() {
                break;
            }
            if self.checks_exhausted() || self.tick().is_err() {
                if !proposals.is_empty() {
                    break;
                }
                self.event(&g.id, "SCAN_INTERRUPTED", tried, total, conflict);
                return Err(Stop::Limit);
            }
            if tried == 16 {
                self.log.counters.scans += 1
            }
            self.log.counters.rigid_trials += 1;
            tried += 1;
            let p = &self.domains[&root.id][i];
            let trial = transform(shape, root.at, p.at, (p.facing + 4 - root.facing) % 4);
            if moving && trial == shape {
                continue;
            }
            let mut batch = others.to_vec();
            batch.extend(trial);
            match self.observe(batch, false) {
                Ok(Some(q)) => proposals.push(q),
                Ok(None) => {
                    conflict = self.log.last_conflict.clone();
                    unknown |= conflict
                        .as_ref()
                        .is_some_and(|e| e.code == "UNKNOWN_TIMING")
                }
                Err(e) => {
                    self.event(&g.id, "SCAN_INTERRUPTED", tried - 1, total, conflict);
                    return Err(e);
                }
            }
        }
        if !proposals.is_empty() {
            let kind = if moving {
                "RIGID_MOVE"
            } else if tried <= 16 {
                "SAMPLE_HIT"
            } else {
                "SCAN_HIT"
            };
            let posed = self.draw(proposals, g, kind)?;
            self.event(&g.id, kind, tried, total, None);
            return Ok(Some(posed));
        }
        if moving {
            self.event(&g.id, "MOVE_ROLLED_BACK", total, total, conflict);
            self.log.counters.rollbacks += 1;
            return Ok(None);
        }
        if unknown {
            self.event(&g.id, "TIMING_UNRESOLVED", total, total, conflict);
            return Err(Stop::Timing);
        }
        self.event(&g.id, "NO_RIGID_POSE", total, total, conflict);
        Ok(None)
    }
    fn insert(&mut self, g: &Group, shape: &[Pose], others: &[Pose]) -> Search<Option<Vec<Pose>>> {
        if let Some(candidate) = self.scan(g, shape, others, false)? {
            return Ok(Some(candidate));
        }
        if !g.allow_rearrange {
            return Ok(None);
        }
        self.log.counters.thaws += 1;
        let before = self.log.counters.local_candidates;
        let result = self.arrange(g, others, false);
        let n = (self.log.counters.local_candidates - before) as usize;
        if matches!(result, Ok(Some(_))) {
            self.event(&g.id, "REFROZEN", n, n, None)
        } else {
            self.log.counters.rollbacks += 1;
            self.event(
                &g.id,
                "REPAIR_ROLLED_BACK",
                n,
                n,
                self.log.last_conflict.clone(),
            )
        }
        result
    }

    fn prepare(&mut self) -> Search<()> {
        if let Err(issue) = self.check.baseline() {
            self.fail(issue);
            return Err(Stop::Invalid);
        }
        let b = self.check.b;
        // Reuse only a static domain within the same immutable brief and building.
        // The ID and the dynamic support owner are applied anew for each placement.
        let mut cache = BTreeMap::new();
        for item in &b.instances {
            let key = (
                &item.region,
                &item.zone,
                &item.models,
                &item.allowed_facings,
                item.mandatory(),
                &item.lock.model,
                item.lock.at,
                item.lock.facing,
                item.min_seats,
                &item.clearance,
            );
            let domain = if let Some(d) = cache.get(&key) {
                self.log.counters.domain_reuses += 1;
                Rc::clone(d)
            } else {
                let domain = Rc::new(self.domain(item)?);
                cache.insert(key, Rc::clone(&domain));
                domain
            };
            self.model.sizes.insert(item.id.clone(), domain.len());
            self.domains.insert(item.id.clone(), domain);
        }
        Ok(())
    }
    fn propose(&mut self, groups: &[Group]) -> Search<Candidate> {
        self.partial = true;
        self.log.counters.round = 0;
        self.log.pending = groups.iter().map(|g| g.id.clone()).collect();
        let mut progress = vec![];
        for g in groups {
            let shape = if g.shape.is_empty() {
                let Some(x) = self.arrange(g, &[], true)? else {
                    self.event(
                        &g.id,
                        "LOCAL_DOMAIN_EMPTY",
                        0,
                        0,
                        self.log.last_conflict.clone(),
                    );
                    return Err(Stop::Impossible);
                };
                x
            } else {
                g.shape.clone()
            };
            progress.push(Progress {
                shape,
                ..Progress::default()
            });
        }
        let mut order: Vec<_> = (0..groups.len()).collect();
        let mut version = 0u64;
        for round in 1..=self.log.budget.rounds {
            self.log.counters.round = round;
            self.rng.mix(&mut order);
            order.sort_by_key(|&i| {
                let g = &groups[i];
                (
                    progress[i].placed.is_none(),
                    g.members.iter().any(|k| {
                        self.check.defs[k.as_str()].support.is_some()
                            && self.check.defs[k.as_str()]
                                .support
                                .as_ref()
                                .is_some_and(|x| !g.members.contains(x))
                    }),
                    !g.members
                        .iter()
                        .any(|k| self.check.defs[k.as_str()].mandatory()),
                    g.members
                        .iter()
                        .map(|k| self.domains[k].len())
                        .min()
                        .unwrap_or(0),
                )
            });
            for &i in &order {
                let group = &groups[i];
                let moving = progress[i].placed.is_some();
                if moving && (round % 4 != 0 || progress[i].shape.is_empty()) {
                    continue;
                }
                if !moving && progress[i].last_failed == Some(version) {
                    continue;
                }
                self.partial = progress
                    .iter()
                    .enumerate()
                    .any(|(j, p)| j != i && p.placed.is_none());
                let others: Vec<_> = progress
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .filter_map(|(_, v)| v.placed.as_ref())
                    .flatten()
                    .cloned()
                    .collect();
                let placed = if moving {
                    self.scan(group, &progress[i].shape, &others, true)?
                } else {
                    self.insert(group, &progress[i].shape, &others)?
                };
                if let Some(selected) = placed {
                    if moving {
                        self.log.counters.moves += 1
                    }
                    progress[i].shape = selected.clone();
                    progress[i].placed = Some(selected);
                    self.log.pending.retain(|k| k != &group.id);
                    version += 1;
                } else if !moving {
                    progress[i].last_failed = Some(version);
                }
            }
            if progress.iter().all(|x| x.placed.is_some()) {
                let placed: Vec<_> = progress
                    .iter()
                    .filter_map(|g| g.placed.as_ref())
                    .flatten()
                    .cloned()
                    .collect();
                self.partial = false;
                if let Some(candidate) = self.observe_terminal(placed) {
                    return Ok(candidate);
                }
            }
        }
        Err(Stop::Limit)
    }

    // A separate full measurement never consumes the proposal-check budget.
    fn observe_terminal(&mut self, poses: Vec<Pose>) -> Option<Candidate> {
        match self.check.measure(&poses, false) {
            Ok((report, all)) => {
                let evidence = self.model.observe(self.check.s, &all, Some(&report));
                drop(all);
                Some(Candidate { poses, evidence })
            }
            Err(i) => {
                self.fail(i);
                None
            }
        }
    }
    fn search(&mut self, groups: &[Group]) -> Search<Vec<Pose>> {
        self.prepare()?;
        let mut support = vec![];
        match self.check.b.coupling.method {
            Method::Exact => {
                self.partial = false;
                let items: Vec<_> = self
                    .check
                    .b
                    .instances
                    .iter()
                    .map(|i| i.id.clone())
                    .collect();
                support = self.enumerate(&items, &[], Phase::Exact)?;
                if support.is_empty() {
                    self.event(
                        "*",
                        "EMPTY_JOINT_DOMAIN",
                        0,
                        0,
                        self.log.last_conflict.clone(),
                    );
                    return Err(Stop::Impossible);
                }
            }
            Method::G => {
                let mut seen = BTreeMap::new();
                for _ in 0..self.check.b.coupling.pool {
                    let trial = self.propose(groups);
                    match trial {
                        Ok(q) => {
                            let mut key = q.poses.clone();
                            key.sort_unstable();
                            if seen.insert(key, ()).is_none() {
                                support.push(q)
                            }
                        }
                        Err(Stop::Limit) if !support.is_empty() => {
                            self.log.pool_interrupted = true;
                            break;
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        let (chosen, posterior) = self
            .model
            .choose(&support, self.rng.units(), 1., true)
            .map_err(Stop::Matrix)?;
        self.log.posterior = Some(posterior);
        self.log.pending.clear();
        Ok(support.swap_remove(chosen).poses)
    }
}

fn groups(b: &Brief) -> Vec<Group> {
    let mut groups = b.groups.clone();
    let used: HashSet<_> = b.groups.iter().flat_map(|g| &g.members).collect();
    for i in &b.instances {
        if !used.contains(&i.id) {
            groups.push(Group {
                id: format!("@{}", i.id),
                members: vec![i.id.clone()],
                shape: vec![],
                allow_rearrange: true,
            });
        }
    }
    groups
}

pub fn solve(s: &Snapshot, c: &Catalog, b: &Brief, seed: u64, budget: Budget) -> Result<Outcome> {
    ensure(budget.rounds > 0 && budget.work > 0, "搜索预算应大于零")?;
    let start = Instant::now();
    let group_list = groups(b);
    let check = Checker::new(s, c, b)?;
    let model = Coupling::compile(s, b)?;
    let equilibrium = model.solution.clone();
    let mut engine = Engine {
        model,
        check,
        rng: Shuffle::new(seed),
        domains: BTreeMap::new(),
        start,
        partial: true,
        log: Trace {
            method: b.coupling.method.clone(),
            equilibrium,
            decisions: vec![],
            posterior: None,
            pool_interrupted: false,
            seed,
            base_hash: s.pair().base_hash().into(),
            brief_hash: b.hash()?,
            catalog_hash: c.hash().into(),
            rules: crate::brief::RULES,
            revision: b.revision,
            rng: "mai.conditional.v2",
            budget,
            counters: Stats::default(),
            events: vec![],
            pending: group_list.iter().map(|g| g.id.clone()).collect(),
            last_conflict: None,
        },
    };
    let status = match engine.search(&group_list) {
        Ok(placements) => {
            let p = Plan::seal(s, c, b, placements, Some(seed))?;
            // No in-search cache, counters, or reachability map are used by this audit.
            let result = audit::audit(s, c, b, &p)?;
            if !result.passed() {
                return Err(Error::new("REJECTED", "最终独立验收与候选检查不一致"));
            }
            return Ok(Outcome {
                status: "FEASIBLE",
                plan: Some(p),
                audit: Some(result),
                trace: engine.log,
            });
        }
        Err(Stop::Matrix(e)) => return Err(e),
        Err(Stop::Invalid) => "INVALID_INPUT",
        Err(Stop::Limit) => "BUDGET_EXHAUSTED",
        Err(Stop::Impossible) => "INFEASIBLE",
        Err(Stop::Timing) => "NEEDS_INPUT",
    };
    Ok(Outcome {
        status,
        plan: None,
        audit: None,
        trace: engine.log,
    })
}
