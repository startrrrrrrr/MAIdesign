//! Rebuild every ownership, support and reachability check from exact coordinates.
//! The verifier never asks a solver to complete, move or discard an instance.
use crate::{
    Error, P, Result, add,
    brief::{Brief, Instance, Plan, Pose, Timing},
    catalog::{Catalog, Layer, Seat},
    rotate,
    rules::{Check, Issue, Placed, PlacedMap, preserves_shape, relations, static_check},
    space::{Reach, Snapshot},
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Serialize, Debug)]
pub struct Access {
    pub scene: String,
    pub reachable: usize,
    pub isolated: usize,
    pub isolated_example: Option<P>,
    pub targets: Vec<(P, u32)>,
    pub approaches: Vec<(String, P, u32)>,
}
#[derive(Serialize, Debug)]
pub struct Report {
    pub instances: usize,
    pub occupied: usize,
    pub seat_markers: usize,
    pub paths: Vec<Access>,
    pub seats: BTreeMap<String, Vec<Seat>>,
}
#[derive(Serialize, Debug)]
pub struct Audit {
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<Report>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<Issue>,
}
impl Audit {
    pub fn passed(&self) -> bool {
        self.status == "FEASIBLE"
    }
    fn from_check(check: Check<Report>) -> Self {
        match check {
            Ok(r) => Self {
                status: "FEASIBLE",
                report: Some(r),
                issue: None,
            },
            Err(issue) => {
                let status = match issue.code {
                    "UNKNOWN_TIMING" => "NEEDS_INPUT",
                    "BASE_ENTRY" | "BASE_TARGET" => "INVALID_INPUT",
                    _ => "REJECTED",
                };
                Self {
                    status,
                    report: None,
                    issue: Some(issue),
                }
            }
        }
    }
}

pub(crate) struct Checker<'a> {
    pub s: &'a Snapshot,
    pub c: &'a Catalog,
    pub b: &'a Brief,
    pub defs: BTreeMap<&'a str, &'a Instance>,
    pub protected: HashSet<P>,
    baseline: Reach,
}
impl<'a> Checker<'a> {
    pub fn new(s: &'a Snapshot, c: &'a Catalog, b: &'a Brief) -> Result<Self> {
        b.validate(s, c)?;
        let defs = b.instances.iter().map(|x| (x.id.as_str(), x)).collect();
        let protected = b.protected.iter().copied().collect();
        let baseline = s.route(b.entry, &HashSet::new());
        Ok(Self {
            s,
            c,
            b,
            defs,
            protected,
            baseline,
        })
    }
    pub fn baseline(&self) -> Check<()> {
        if self.baseline.is_empty() {
            return Err(Issue::new("BASE_ENTRY", &[], Some(self.b.entry)));
        }
        for &p in &self.b.targets {
            if !self.baseline.contains_key(&p) {
                return Err(Issue::new("BASE_TARGET", &[], Some(p)));
            }
        }
        Ok(())
    }
    pub fn assemble<'b>(&'b self, poses: &'b [Pose], partial: bool) -> Check<PlacedMap<'b>> {
        let mut all = PlacedMap::new();
        let mut owners = HashMap::new();
        for p in poses {
            let fail = |code| Issue::new(code, &[&p.id], Some(p.at));
            let def = *self
                .defs
                .get(p.id.as_str())
                .ok_or_else(|| fail("UNKNOWN_INSTANCE"))?;
            if all.contains_key(p.id.as_str()) {
                return Err(fail("DUPLICATE_INSTANCE"));
            }
            let model = self.c.get(&p.model).map_err(|_| fail("UNKNOWN_MODEL"))?;
            static_check(self.s, &self.protected, def, p, model)?;
            let world = model.map(p.at, p.facing);
            for &pos in &world.blocks {
                if let Some(id) = owners.insert(pos, p.id.as_str()) {
                    return Err(Issue::new("OVERLAP", &[id, &p.id], Some(pos)));
                }
            }
            all.insert(
                p.id.as_str(),
                Placed {
                    pose: p,
                    def,
                    model,
                    world,
                },
            );
        }
        if !partial {
            for d in self.b.instances.iter().filter(|v| v.mandatory()) {
                if !all.contains_key(d.id.as_str()) {
                    return Err(Issue::new("MISSING_REQUIRED", &[&d.id], None));
                }
            }
        }
        for g in &self.b.groups {
            if (!partial || g.members.iter().all(|id| all.contains_key(id.as_str())))
                && !preserves_shape(g, &all)
            {
                return Err(Issue::new("FROZEN_SHAPE", &[&g.id], None));
            }
        }
        for (&id, o) in &all {
            if o.model.layer == Layer::Tabletop {
                let parent = o.def.support.as_deref().unwrap_or("");
                if let Some(base) = all.get(parent) {
                    if !o.model.on.contains(&base.pose.model)
                        || o.world
                            .support
                            .iter()
                            .any(|p| owners.get(p).copied() != Some(parent))
                    {
                        return Err(Issue::new("WRONG_SUPPORT", &[id, parent], Some(o.pose.at)));
                    }
                } else if !partial {
                    return Err(Issue::new(
                        "MISSING_SUPPORT",
                        &[id, parent],
                        Some(o.pose.at),
                    ));
                }
            }
            for cell in o.world.clearance.iter().copied().chain(
                o.def
                    .clearance
                    .iter()
                    .map(|&u| add(o.pose.at, rotate(u, o.pose.facing))),
            ) {
                if let Some(&other) = owners.get(&cell)
                    && (other != id
                        || o.def
                            .clearance
                            .iter()
                            .any(|&u| add(o.pose.at, rotate(u, o.pose.facing)) == cell))
                {
                    return Err(Issue::new("NO_CLEARANCE", &[id, other], Some(cell)));
                }
            }
        }
        relations(&self.b.relations, &all, partial)?;
        Ok(all)
    }
    fn access(
        &self,
        all: &PlacedMap<'_>,
        blocked: &HashSet<P>,
        name: &str,
        partial: bool,
    ) -> Check<Access> {
        let issue = |code, ids: &[&str], at| {
            let mut x = Issue::new(code, ids, Some(at));
            x.scene = Some(name.to_string());
            if let Some(cell) = self.s.blocked_on_route(&self.baseline, at, blocked) {
                x.blocked_at = Some(cell);
                if let Some((&id, _)) = all.iter().find(|(_, o)| o.world.navigation.contains(&cell))
                    && !ids.contains(&id)
                {
                    x.subjects.push(id.to_owned())
                }
            }
            x
        };
        let reached = self.s.route(self.b.entry, blocked);
        if reached.is_empty() {
            return Err(issue("ENTRY_BLOCKED", &[], self.b.entry));
        }
        let mut targets = vec![];
        for &goal in &self.b.targets {
            let Some(&n) = reached.get(&goal) else {
                return Err(issue("TARGET_UNREACHABLE", &[], goal));
            };
            targets.push((goal, n));
        }
        let mut approaches = vec![];
        for (&id, item) in all {
            let record = |choices: &[P]| -> Check<(String, P, u32)> {
                let best = choices
                    .iter()
                    .filter_map(|p| reached.get(p).map(|&steps| (steps, *p)))
                    .min();
                if let Some((steps, p)) = best {
                    Ok((id.into(), p, steps))
                } else {
                    Err(issue(
                        "USE_UNREACHABLE",
                        &[id],
                        choices.first().copied().unwrap_or(item.pose.at),
                    ))
                }
            };
            for choices in &item.world.use_points {
                approaches.push(record(choices)?)
            }
            for &u in &item.def.approach {
                approaches.push(record(&[add(item.pose.at, rotate(u, item.pose.facing))])?)
            }
        }
        let mut lost = self
            .baseline
            .keys()
            .copied()
            .filter(|&p| !reached.contains_key(&p) && self.s.clear(p, blocked));
        let first = lost.clone().min();
        let isolated = lost.by_ref().count();
        // An isolated cell may be filled by an undecided group. Only the final
        // layout has to meet the strict open-space requirement.
        if self.b.strict
            && !partial
            && let Some(p) = first
        {
            return Err(issue("ISOLATED_SPACE", &[], p));
        }
        Ok(Access {
            scene: name.into(),
            reachable: reached.len(),
            isolated,
            isolated_example: first,
            targets,
            approaches,
        })
    }
    pub fn check(&self, poses: &[Pose], partial: bool) -> Check<Report> {
        self.measure(poses, partial).map(|(report, _)| report)
    }
    pub(crate) fn measure<'b>(
        &'b self,
        poses: &'b [Pose],
        partial: bool,
    ) -> Check<(Report, PlacedMap<'b>)> {
        self.baseline()?;
        let all = self.assemble(poses, partial)?;
        let occupied: HashSet<P> = all
            .values()
            .flat_map(|u| u.world.blocks.iter().copied())
            .collect();
        let nav: HashSet<P> = all
            .values()
            .flat_map(|u| u.world.navigation.iter().copied())
            .collect();
        let mut paths = vec![self.access(&all, &nav, "idle", partial)?];
        let mut simultaneous = nav.clone();
        let mut shared = None;
        for activity in &self.b.activities {
            let mut active = nav.clone();
            let mut distinct = HashSet::new();
            for &p in &activity.blocked {
                if !distinct.insert(p) {
                    continue;
                }
                if occupied.contains(&p) || !self.s.grid().air(p) {
                    return Err(Issue::new("ACTIVITY_COLLISION", &[&activity.id], Some(p)));
                }
                if !simultaneous.insert(p) {
                    shared = Some(p)
                }
                active.insert(p);
            }
            paths.push(self.access(&all, &active, &activity.id, partial)?);
        }
        if self.b.activities.len() > 1 && self.b.timing != Timing::Exclusive {
            let together = match shared {
                Some(p) => Err(Issue::new("SIMULTANEOUS_OVERLAP", &[], Some(p))),
                None => self.access(&all, &simultaneous, "parallel", partial),
            };
            match together {
                Ok(r) => paths.push(r),
                Err(mut issue) => {
                    if self.b.timing == Timing::Unknown {
                        issue.code = "UNKNOWN_TIMING"
                    }
                    return Err(issue);
                }
            }
        }
        let seats = all
            .iter()
            .filter(|(_, x)| !x.world.seats.is_empty())
            .map(|(&id, x)| (id.to_owned(), x.world.seats.clone()))
            .collect();
        Ok((
            Report {
                instances: all.len(),
                occupied: occupied.len(),
                seat_markers: all.values().map(|x| x.world.seats.len()).sum(),
                seats,
                paths,
            },
            all,
        ))
    }
}

pub fn audit(s: &Snapshot, c: &Catalog, b: &Brief, plan: &Plan) -> Result<Audit> {
    plan.verify(s, c, b)?;
    let input = Checker::new(s, c, b)?;
    Ok(Audit::from_check(input.check(&plan.placements, false)))
}

pub fn manual(
    s: &Snapshot,
    c: &Catalog,
    b: &Brief,
    placements: Vec<Pose>,
) -> Result<(Plan, Audit)> {
    let plan = Plan::seal(s, c, b, placements, None)?;
    let result = audit(s, c, b, &plan)?;
    Ok((plan, result))
}

pub fn check_revision(
    job: &crate::job::Job,
    s: &Snapshot,
    brief_path: &std::path::Path,
    b: &Brief,
) -> Result<()> {
    let current = job.current()?;
    let latest: Brief = crate::read(brief_path, 8 << 20)
        .and_then(|data| crate::json(&data))
        .map_err(|e| Error::stale(format!("委托已改变或无法读取 {}", e.message)))?;
    if current.base_hash() != s.pair().base_hash()
        || crate::fingerprint(b)? != crate::fingerprint(&latest)?
    {
        return Err(Error::stale("验收期间输入发生变化"));
    }
    Ok(())
}
