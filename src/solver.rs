//! One physical domain and hard mask for exact conditioning and finite walks.
mod exact;
mod walk;

use crate::{
    Error, P, Result,
    audit::{self, Audit, Checker},
    brief::{Brief, Instance, Plan, Pose},
    catalog::{Catalog, Layer},
    coupling::{Condition, Coupling, Method, activation::Solution},
    ensure,
    rules::{Issue, static_check},
    space::{RegionId, Snapshot},
};
pub use exact::{Distribution, Matrices};
use serde::Serialize;
use std::{
    collections::BTreeMap,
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
    pub layout_checks: u64,
    pub hard_feasible: u64,
    pub zero_prior: u64,
    pub failures: BTreeMap<&'static str, u64>,
}
#[derive(Default, Debug, Serialize)]
pub struct Walk {
    pub rounds: u32,
    pub accepted: u32,
    pub rigid_proposals: u32,
    pub room_proposals: u32,
    pub global_proposals: u32,
    pub frozen: Vec<String>,
    pub interrupted: bool,
    pub released: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct RoomSet {
    pub region: RegionId,
    pub groups: BTreeMap<String, Vec<String>>,
    pub singles: Vec<String>,
}
fn hierarchy(b: &Brief) -> Vec<RoomSet> {
    let mut rooms = BTreeMap::new();
    for i in &b.instances {
        let room = rooms.entry(&i.region).or_insert_with(|| RoomSet {
            region: i.region.clone(),
            groups: BTreeMap::new(),
            singles: vec![],
        });
        if let Some(group) = b.groups.iter().find(|g| g.members.contains(&i.id)) {
            room.groups
                .entry(group.id.clone())
                .or_default()
                .push(i.id.clone());
        } else {
            room.singles.push(i.id.clone());
        }
    }
    rooms.into_values().collect()
}

#[derive(Debug, Serialize)]
pub struct Selection {
    pub features: crate::coupling::activation::Values,
    pub log_prior: f64,
    pub scaled_score: f64,
    pub log_mass: f64,
    pub probability: Option<f64>,
}
#[derive(Debug, Serialize)]
pub struct Trace {
    pub method: Method,
    pub equilibrium: Solution,
    pub condition: Condition,
    pub rooms: Vec<RoomSet>,
    pub pose_counts: BTreeMap<String, usize>,
    pub distribution: &'static str,
    pub posterior: Option<Distribution>,
    pub selected: Option<Selection>,
    pub walk: Option<Walk>,
    pub base_hash: String,
    pub brief_hash: String,
    pub catalog_hash: String,
    pub rules: &'static str,
    pub revision: u64,
    pub seed: u64,
    pub rng: &'static str,
    pub budget: Budget,
    pub counters: Stats,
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
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / 9007199254740992.0
    }
    fn index(&mut self, n: usize) -> usize {
        let bound = n as u64;
        loop {
            let v = self.next();
            if v >= bound.wrapping_neg() % bound {
                return (v % bound) as usize;
            }
        }
    }
    fn mix<T>(&mut self, v: &mut [T]) {
        for n in (2..=v.len()).rev() {
            v.swap(n - 1, self.index(n))
        }
    }
}

#[derive(Debug)]
enum Stop {
    Model(Error),
    Limit,
    Impossible,
    ZeroMass,
    Timing,
    Invalid,
}
impl From<Error> for Stop {
    fn from(e: Error) -> Self {
        Self::Model(e)
    }
}
type Search<T> = std::result::Result<T, Stop>;
struct Measurement {
    features: Vec<f64>,
    scaled_score: f64,
    log_mass: f64,
}
struct Engine<'a> {
    model: Coupling<'a>,
    check: Checker<'a>,
    rng: Shuffle,
    domains: BTreeMap<String, Rc<Vec<Pose>>>,
    start: Instant,
    log: Trace,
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

    fn fail(&mut self, issue: Issue) {
        *self.log.counters.failures.entry(issue.code).or_default() += 1;
        self.log.last_conflict = Some(issue);
    }

    fn domain(&mut self, ins: &Instance) -> Search<Vec<Pose>> {
        let mut states = vec![];
        let s = self.check.s;
        let room = s.room(&ins.region).expect("validated region");
        let mut last = None;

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

                    let pose = Pose {
                        id: ins.id.clone(),
                        model: key.clone(),
                        at,
                        facing,
                    };
                    match static_check(s, &self.check.protected, ins, &pose, m) {
                        Ok(()) => states.push(pose),
                        Err(i) => last = Some(i),
                    }
                }
                Ok(())
            };
            if let Some(p) = ins.lock.at {
                probe(p)?
            } else if matches!(m.layer, Layer::Floor | Layer::Rug | Layer::Equipment) {
                for &[x, z] in &room.columns {
                    probe([x, room.floor_y + 1, z])?
                }
            } else {
                for &[x, z] in &room.columns {
                    for y in room.floor_y + 1..=room.top_y {
                        probe([x, y, z])?
                    }
                }
            }
        }
        if states.is_empty() && ins.mandatory() {
            if let Some(e) = last {
                self.fail(e)
            }

            return Err(Stop::Impossible);
        }
        Ok(states)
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
            self.log.pose_counts.insert(item.id.clone(), domain.len());
            self.domains.insert(item.id.clone(), domain);
        }
        Ok(())
    }

    fn pose(&self, id: &str, index: usize) -> Option<Pose> {
        self.domains[id].get(index).map(|p| Pose {
            id: id.into(),
            ..p.clone()
        })
    }
    fn measure(&mut self, poses: &[Pose]) -> Search<Option<Measurement>> {
        if self.expired()
            || self
                .log
                .budget
                .check_budget
                .is_some_and(|m| self.log.counters.layout_checks >= m)
        {
            return Err(Stop::Limit);
        }
        self.log.counters.layout_checks += 1;
        match self.check.measure(poses, false) {
            Ok((report, all)) => {
                self.log.counters.hard_feasible += 1;
                let base = self.model.log_prior(poses);
                if base == f64::NEG_INFINITY {
                    self.log.counters.zero_prior += 1;
                    return Ok(None);
                }
                let features = self.model.observe(self.check.s, &all, &report);
                let scaled_score = self.model.energy(&features)?;
                let log_mass = base + scaled_score;
                ensure(log_mass.is_finite(), "对数质量溢出")?;
                Ok(Some(Measurement {
                    features,
                    scaled_score,
                    log_mass,
                }))
            }
            Err(issue) => {
                let timing = issue.code == "UNKNOWN_TIMING";
                self.fail(issue);
                if timing { Err(Stop::Timing) } else { Ok(None) }
            }
        }
    }
    fn empty(&self) -> Stop {
        if self.log.counters.hard_feasible > 0 {
            Stop::ZeroMass
        } else {
            Stop::Impossible
        }
    }
    fn search(&mut self) -> Search<Vec<Pose>> {
        self.prepare()?;
        match self.log.method {
            Method::Exact => self.exact(),
            Method::Metropolis => self.walk(),
        }
    }
}

pub fn solve(s: &Snapshot, c: &Catalog, b: &Brief, seed: u64, budget: Budget) -> Result<Outcome> {
    ensure(budget.work > 0, "工作预算必须为正数")?;
    let start = Instant::now();
    let check = Checker::new(s, c, b)?;
    let equilibrium = b.coupling.demand.solve()?;
    let mut rng = Shuffle::new(seed);
    let model = Coupling::compile(s, b, &equilibrium, rng.unit())?;
    let log = Trace {
        method: b.coupling.method,
        equilibrium,
        condition: model.condition.clone(),
        rooms: hierarchy(b),
        pose_counts: BTreeMap::new(),
        distribution: "NOT_COMPUTED",
        posterior: None,
        selected: None,
        walk: None,
        seed,
        base_hash: s.pair().base_hash().into(),
        brief_hash: b.hash()?,
        catalog_hash: c.hash().into(),
        rules: crate::brief::RULES,
        revision: b.revision,
        rng: "mai.joint.v3",
        budget,
        counters: Stats::default(),
        last_conflict: None,
    };
    let mut engine = Engine {
        model,
        check,
        rng,
        domains: BTreeMap::new(),
        start,
        log,
    };
    let status = match engine.search() {
        Ok(mut placements) => {
            placements.sort_by_key(|p| b.instances.iter().position(|i| i.id == p.id));
            let p = Plan::seal(s, c, b, placements, Some(seed))?;
            // No in-search cache, counters, or reachability map are used by this audit.
            let result = audit::audit(s, c, b, &p)?;
            if !result.passed() {
                return Err(Error::new("REJECTED", "最终独立验收与求解检查不一致"));
            }
            // Record the final weight using the independently rebuilt report.
            let all = engine
                .check
                .assemble(&p.placements, false)
                .map_err(|_| Error::new("REJECTED", "复算落位时几何检查不一致"))?;
            let values = engine
                .model
                .observe(s, &all, result.report.as_ref().unwrap());
            let scaled_score = engine.model.energy(&values)?;
            let log_prior = engine.model.log_prior(&p.placements);
            let log_mass = log_prior + scaled_score;
            engine.log.selected = Some(Selection {
                features: engine.model.features(&values),
                log_prior,
                scaled_score,
                log_mass,
                probability: engine
                    .log
                    .posterior
                    .as_ref()
                    .map(|d| (log_mass - d.log_z).exp().min(1.)),
            });
            return Ok(Outcome {
                status: "FEASIBLE",
                plan: Some(p),
                audit: Some(result),
                trace: engine.log,
            });
        }

        Err(Stop::Model(e)) => return Err(e),
        Err(Stop::Invalid) => "INVALID_INPUT",
        Err(Stop::Limit) => "BUDGET_EXHAUSTED",
        Err(Stop::Impossible) => "INFEASIBLE",
        Err(Stop::ZeroMass) => "ZERO_MASS",
        Err(Stop::Timing) => "NEEDS_INPUT",
    };
    Ok(Outcome {
        status,
        plan: None,
        audit: None,
        trace: engine.log,
    })
}
