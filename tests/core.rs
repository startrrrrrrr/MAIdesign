mod common;
use common::{files, regions, scene};
use maidesign::{
    audit::{audit, manual},
    brief::{Brief, Lock, Pose},
    catalog::Catalog,
    job::Job,
    pair::{Pair, Status},
    solver::{Budget, solve},
    space::Snapshot,
};
use serde_json::{Value, json};
use std::{fs, sync::OnceLock};
fn catalog() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| Catalog::load().unwrap())
}
fn brief(items: Value) -> Brief {
    serde_json::from_value(json!({"schema":"mai.brief.v2","coupling":common::coupling(),"revision":1,"entry":[0,1,0],"targets":[[11,1,8]],"instances":items})).unwrap()
}
fn instance(id: &str, model: &str, zone: &str) -> Value {
    json!({"id":id,"models":[model],"region":["L","R"],"zone":zone})
}
fn pose(id: &str, model: &str, at: [i32; 3], facing: u8) -> Pose {
    Pose {
        id: id.into(),
        model: model.into(),
        at,
        facing,
    }
}

#[test]
fn pending_legacy_review_and_void() {
    let mut r = regions();
    let (blob, doc) = files(&mut r, &[], false);
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("other-name.bin");
    let b = dir.path().join("floor.txt");
    fs::write(&a, &blob).unwrap();
    fs::write(&b, &doc).unwrap();
    let mut job = Job::open(dir.path()).unwrap();
    assert_eq!(
        job.select(Some(&a), Some(&b), false, false)
            .err()
            .unwrap()
            .status,
        "NEEDS_INPUT"
    );
    assert!(job.current().is_err());
    let confirmed = job.select(None, None, false, true).unwrap();
    assert!(confirmed.proof().legacy_confirmed);
    assert!(Snapshot::new(confirmed).can_plan());
    r.status = Status::NeedsReview;
    let (a, b) = files(&mut r, &[], true);
    assert!(!Snapshot::new(Pair::parse(&a, &b, false).unwrap()).can_plan());
    r.status = Status::Ready;
    r.levels[0].void_cells = vec![[4, 3]];
    let (a, b) = files(&mut r, &[], true);
    assert!(Pair::parse(&a, &b, false).is_err());
    r.levels[0].regions[0].cells.retain(|p| *p != [4, 3]);
    let (a, b) = files(&mut r, &[], true);
    let s = Snapshot::new(Pair::parse(&a, &b, false).unwrap());
    let room = s.room(&["L".into(), "R".into()]).unwrap();
    assert!(!room.columns.contains(&[4, 3]));
    assert!(room.columns.contains(&[3, 4]));
    r.levels[0].boundaries[0].openings.push([2, 1, 4]);
    let (a, b) = files(&mut r, &[[2, 1, 4]], true);
    assert!(Pair::parse(&a, &b, false).is_err());
    r.levels.clear();
    r.status = Status::Unassigned;
    let (a, b) = files(&mut r, &[], true);
    assert!(!Snapshot::new(Pair::parse(&a, &b, false).unwrap()).can_plan());
}

#[test]
fn floor_wall_ceiling_equipment_and_stale_inputs() {
    let s = scene(&[[3, 1, 5], [4, 1, 5]]);
    let b = brief(json!([
        instance("w", "picture", "study"),
        instance("c", "fern_basket", "media"),
        instance("d", "cobblemon:pc", "study")
    ]));
    let mut items = vec![
        pose("w", "picture", [3, 1, 4], 0),
        pose("c", "fern_basket", [3, 4, 3], 2),
        pose("d", "cobblemon:pc", [9, 1, 4], 0),
    ];
    let (plan, check) = manual(&s, catalog(), &b, items.clone()).unwrap();
    assert!(check.passed(), "{check:?}");
    assert_eq!(
        audit(&scene(&[]), catalog(), &b, &plan).unwrap_err().status,
        "STALE_BASE"
    );
    items[0].facing = 2;
    assert_eq!(
        manual(&s, catalog(), &b, items.clone())
            .unwrap()
            .1
            .issue
            .unwrap()
            .code,
        "NO_SUPPORT"
    );
    items[0].facing = 0;
    items[1].at[1] = 3;
    assert_eq!(
        manual(&s, catalog(), &b, items.clone())
            .unwrap()
            .1
            .issue
            .unwrap()
            .code,
        "NO_SUPPORT"
    );
    items[1].at[1] = 4;
    let mut invalid = b.clone();
    invalid.instances[0].region[1] = "other".into();
    assert!(manual(&s, catalog(), &invalid, items).is_err());
}

#[test]
fn exhaustive_scan_and_interruption() {
    let s = scene(&[]);
    let mut b = brief(json!([
        instance("a", "table", "dining"),
        instance("b", "chair", "dining")
    ]));
    b.instances[1].lock = Lock {
        at: Some([5, 1, 5]),
        facing: Some(1),
        model: None,
    };
    b.groups = serde_json::from_value(json!([{"id":"set","members":["a","b"],
        "shape":[pose("a","table",[0,0,0],0),pose("b","chair",[-1,0,0],1)]}]))
    .unwrap();
    let mut chosen = None;
    for seed in 0..20 {
        let r = solve(&s, catalog(), &b, seed, Budget::default()).unwrap();
        assert_eq!(r.status, "FEASIBLE");
        assert_eq!(r.trace.counters.thaws, 0);
        if r.trace.counters.scans == 1 {
            chosen = Some((seed, r));
            break;
        }
    }
    let (seed, r) = chosen.unwrap();
    assert!(
        r.trace
            .events
            .iter()
            .any(|e| e.kind == "SCAN_HIT" && e.tried > 16)
    );
    let pose = &r.plan.as_ref().unwrap().placements[0];
    assert_eq!(pose.at, [6, 1, 5]);
    let again = solve(&s, catalog(), &b, seed, Budget::default()).unwrap();
    assert_eq!(
        serde_json::to_vec(&r).unwrap(),
        serde_json::to_vec(&again).unwrap()
    );
    let budget = Budget {
        work: r.trace.counters.work - 1,
        ..Default::default()
    };
    let stopped = solve(&s, catalog(), &b, seed, budget).unwrap();
    assert_eq!(stopped.status, "BUDGET_EXHAUSTED");
    assert!(stopped.plan.is_none());
    assert_eq!(stopped.trace.counters.thaws, 0);
    assert_eq!(
        stopped.trace.events.last().unwrap().kind,
        "SCAN_INTERRUPTED"
    );
}

#[test]
fn size_change_only_after_proof_and_only_when_authorized() {
    let s = scene(&[]);
    let mut b = brief(json!([instance("a", "armchair", "media")]));
    b.instances[0].models.push("cloud".into());
    b.protected = (0..12)
        .flat_map(|x| (0..9).map(move |z| [x, 1, z]))
        .filter(|p| *p != [3, 1, 4])
        .collect();
    b.groups = serde_json::from_value(
        json!([{"id":"set","members":["a"],"shape":[pose("a","armchair",[0,0,0],0)]}]),
    )
    .unwrap();
    let ok = solve(&s, catalog(), &b, 9, Budget::default()).unwrap();
    assert_eq!(ok.status, "FEASIBLE");
    assert_eq!(ok.trace.events[0].kind, "NO_RIGID_POSE");
    assert_eq!(ok.trace.events[1].kind, "REFROZEN");
    let choices = ok.plan.unwrap().placements;
    assert_eq!(choices[0].model, "cloud");
    b.groups[0].allow_rearrange = false;
    let rigid = solve(&s, catalog(), &b, 9, Budget::default()).unwrap();
    assert!(rigid.plan.is_none());
    assert_eq!(rigid.trace.counters.thaws, 0);
    assert_eq!(
        manual(&s, catalog(), &b, choices)
            .unwrap()
            .1
            .issue
            .unwrap()
            .code,
        "FROZEN_SHAPE"
    );
    b.groups[0].allow_rearrange = true;
    b.instances[0].lock.model = Some("armchair".into());
    let locked = solve(&s, catalog(), &b, 9, Budget::default()).unwrap();
    assert_eq!(locked.status, "INFEASIBLE");
    assert_eq!(locked.trace.events[0].kind, "EMPTY_STATIC_DOMAIN");
    assert!(locked.plan.is_none());
}

#[test]
fn lounge_geometry_and_wrong_direction() {
    let s = scene(&[]);
    let mut b = brief(json!([
        instance("a", "sofa", "media"),
        instance("b", "sofa", "media"),
        instance("c", "coffee_compact", "media")
    ]));
    b.relations = serde_json::from_value(json!([
        {"kind":"opposed","id":"gap","a":"a","b":"b","min_gap":4,"max_gap":5},
        {"kind":"between","id":"tea","item":"c","a":"a","b":"b","min_distance":2}
    ]))
    .unwrap();
    let mut poses = vec![
        pose("a", "sofa", [6, 1, 1], 2),
        pose("b", "sofa", [4, 1, 7], 0),
        pose("c", "coffee_compact", [4, 1, 3], 0),
    ];
    let (_, result) = manual(&s, catalog(), &b, poses.clone()).unwrap();
    assert!(result.passed(), "{result:?}");
    poses[0].facing = 0;
    assert_eq!(
        manual(&s, catalog(), &b, poses)
            .unwrap()
            .1
            .issue
            .unwrap()
            .code,
        "RELATION"
    );
}

#[test]
fn fourth_round_moves_blocker_after_atomic_rollback() {
    let s = scene(&[]);
    let mut b = brief(json!([
        instance("mat", "welcome", "media"),
        instance("seat", "chair", "dining")
    ]));
    b.instances[0].lock.facing = Some(0);
    b.instances[1].lock.at = Some([3, 1, 3]);
    b.protected = (0..12)
        .flat_map(|x| (0..9).map(move |z| [x, 1, z]))
        .filter(|p| ![[3, 1, 3], [8, 1, 5]].contains(p))
        .collect();
    let mut covered = false;
    for seed in 0..32 {
        let answer = solve(&s, catalog(), &b, seed, Budget::default()).unwrap();
        assert_eq!(answer.status, "FEASIBLE", "{answer:?}");
        if answer.trace.counters.moves != 0 {
            assert_eq!(answer.trace.counters.round, 4);
            assert!(answer.trace.counters.rollbacks > 0);
            assert!(
                answer
                    .trace
                    .events
                    .iter()
                    .any(|u| u.kind == "REPAIR_ROLLED_BACK")
            );
            let p = answer.plan.unwrap();
            assert_eq!(p.placements.len(), 2);
            assert_eq!(p.placements[0].at, [8, 1, 5]);
            assert_eq!(p.placements[1].at, [3, 1, 3]);
            assert!(audit(&s, catalog(), &b, &p).unwrap().passed());
            covered = true;
            break;
        }
    }
    assert!(covered);
    b.instances[0].lock.at = Some([3, 1, 3]);
    let blocked = solve(
        &s,
        catalog(),
        &b,
        1,
        Budget {
            rounds: 5,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(blocked.status, "BUDGET_EXHAUSTED");
    assert!(blocked.plan.is_none());
    assert!(blocked.trace.counters.rollbacks > 0);
    assert!(
        blocked
            .trace
            .events
            .iter()
            .any(|e| e.kind == "MOVE_ROLLED_BACK")
    );
}

#[test]
fn optional_absence_and_physical_reachability() {
    let s = scene(&[]);
    let mut b = brief(json!([
        instance("a", "chair", "dining"),
        instance("b", "chair", "dining")
    ]));
    b.targets = vec![[4, 1, 4]];
    let items = vec![
        pose("a", "chair", [10, 1, 8], 0),
        pose("b", "chair", [11, 1, 7], 3),
    ];
    let (_, ok) = manual(&s, catalog(), &b, items.clone()).unwrap();
    assert_eq!(ok.report.unwrap().paths[0].isolated, 1);
    b.strict = true;
    let (_, err) = manual(&s, catalog(), &b, items).unwrap();
    assert_eq!(err.issue.unwrap().code, "ISOLATED_SPACE");
    b.instances[1].required = false;
    b.protected = (0..12)
        .flat_map(|x| (0..9).map(move |z| [x, 1, z]))
        .filter(|p| *p != [2, 1, 2])
        .collect();
    let result = solve(&s, catalog(), &b, 0, Budget::default()).unwrap();
    let mut plan = result.plan.unwrap();
    assert_eq!(plan.omitted, vec!["b"]);
    plan.omitted.clear();
    assert!(audit(&s, catalog(), &b, &plan).is_err());
    let mut unreachable = b.clone();
    unreachable.targets = vec![[0, 4, 0]];
    let invalid = solve(&s, catalog(), &unreachable, 0, Budget::default()).unwrap();
    assert_eq!(invalid.status, "INVALID_INPUT");
    assert_eq!(invalid.trace.last_conflict.unwrap().code, "BASE_TARGET");
}

#[test]
fn support_is_real_geometry_even_if_parent_occurs_later() {
    let s = scene(&[]);
    let mut cake = instance("cake", "tea_duo", "dining");
    cake["support"] = "desk".into();
    let b = brief(json!([cake, instance("desk", "table", "dining")]));
    let outcome = solve(&s, catalog(), &b, 66, Budget::default()).unwrap();
    assert_eq!(outcome.status, "FEASIBLE", "{outcome:?}");
    let mut p = outcome.plan.unwrap();
    let valid = audit(&s, catalog(), &b, &p).unwrap();
    assert!(valid.passed());
    p.placements[0].at[1] += 1;
    assert_eq!(
        audit(&s, catalog(), &b, &p).unwrap().issue.unwrap().code,
        "WRONG_SUPPORT"
    );
}

#[test]
fn malformed_inputs_are_rejected_before_search() {
    let s = scene(&[]);
    let mut b = brief(json!([instance("a", "chair", "dining")]));
    let timed = solve(
        &s,
        catalog(),
        &b,
        42,
        Budget {
            timeout_ms: Some(0),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(timed.status, "BUDGET_EXHAUSTED");
    assert_eq!(timed.trace.counters.thaws, 0);
    b.groups =
        serde_json::from_value(json!([{"id":"one","members":["a"]},{"id":"two","members":["a"]}]))
            .unwrap();
    assert!(solve(&s, catalog(), &b, 42, Budget::default()).is_err());
    b.groups.clear();
    b.instances[0].lock.model = Some("cloud".into());
    assert!(solve(&s, catalog(), &b, 42, Budget::default()).is_err());
    b.instances[0].lock.model = None;
    b.instances[0].min_seats = 2;
    assert_eq!(
        solve(&s, catalog(), &b, 42, Budget::default())
            .unwrap()
            .status,
        "INFEASIBLE"
    );
}

#[test]
fn hundred_furnishings_thirty_groups() {
    let mut r = regions();
    r.size = [52, 6, 33];
    r.levels[0].regions[0].cells = (0..52).flat_map(|x| (0..33).map(move |z| [x, z])).collect();
    let (a, b) = files(&mut r, &[], true);
    let s = Snapshot::new(Pair::parse(&a, &b, false).unwrap());
    let template: Brief =
        serde_json::from_str(include_str!("../examples/house/house20.json")).unwrap();
    let mut b = brief(json!([]));
    b.strict = true;
    b.targets = vec![[51, 1, 32], [0, 1, 32], [51, 1, 0]];
    for n in 0..10 {
        let rename = |id: &str| format!("{n}.{id}");
        for mut group in template
            .groups
            .iter()
            .filter(|g| matches!(g.id.as_str(), "meal" | "lounge" | "bedside"))
            .cloned()
        {
            group.id = rename(&group.id);
            for id in &mut group.members {
                let mut item = template
                    .instances
                    .iter()
                    .find(|item| item.id == *id)
                    .unwrap()
                    .clone();
                *id = rename(id);
                item.id = id.clone();
                item.region = ["L".into(), "R".into()];
                item.support = item.support.map(|k| rename(&k));
                b.instances.push(item);
            }
            for p in &mut group.shape {
                p.id = rename(&p.id)
            }
            b.groups.push(group);
        }
        // This stress test explicitly requires all five relationships.
        for rule in template
            .coupling
            .terms
            .iter()
            .filter_map(|term| match &term.feature {
                maidesign::coupling::features::Feature::Relation { test } => Some(test),
                _ => None,
            })
        {
            if rule.refs().0 == "read_at_desk" {
                continue;
            }
            let mut v = serde_json::to_value(rule).unwrap();
            for (k, t) in v.as_object_mut().unwrap() {
                if k != "kind"
                    && let Some(id) = t.as_str()
                {
                    *t = rename(id).into()
                }
            }
            b.relations.push(serde_json::from_value(v).unwrap());
        }
    }
    assert_eq!(
        (b.instances.len(), b.groups.len(), b.relations.len()),
        (100, 30, 50)
    );
    let answer = solve(&s, catalog(), &b, 66, Budget::default()).unwrap();
    eprintln!("100 items in 30 groups: {:?}", answer.trace.counters);
    let p = answer.plan.expect("complete plan");
    assert!(answer.trace.counters.domain_reuses >= 90);
    let replay = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
    let report = audit(&s, catalog(), &b, &replay).unwrap().report.unwrap();
    assert_eq!(
        (
            report.instances,
            report.seat_markers,
            report.paths[0].isolated
        ),
        (100, 60, 0)
    );
}

#[test]
fn last_pose_and_independent_candidate_budget() {
    let s = scene(&[]);
    let mut b = brief(json!([
        instance("a", "table", "dining"),
        instance("b", "chair", "dining")
    ]));
    b.instances[0].lock.facing = Some(0);
    b.instances[1].lock = Lock {
        at: Some([5, 1, 5]),
        facing: Some(1),
        model: None,
    };
    b.protected = (0..12)
        .flat_map(|x| (0..9).map(move |z| [x, 1, z]))
        .filter(|&[x, _, z]| !(1..11).contains(&x) || !(4..6).contains(&z))
        .collect();
    b.groups = serde_json::from_value(json!([{"id":"set","members":["a","b"],
        "shape":[pose("a","table",[0,0,0],0),pose("b","chair",[-1,0,0],1)]}]))
    .unwrap();
    let seed = (0..256)
        .find(|&seed| {
            let answer = solve(&s, catalog(), &b, seed, Budget::default()).unwrap();
            let hit = &answer.trace.events[0];
            assert_eq!(hit.total, 18);
            assert_eq!(answer.status, "FEASIBLE");
            hit.kind == "SCAN_HIT" && hit.tried == 18
        })
        .unwrap();
    let limited = solve(
        &s,
        catalog(),
        &b,
        seed,
        Budget {
            check_budget: Some(17),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(limited.status, "BUDGET_EXHAUSTED");
    assert_eq!(limited.trace.counters.thaws, 0);
    assert_eq!(limited.trace.events[0].kind, "SCAN_INTERRUPTED");
    assert_eq!(limited.trace.events[0].tried, 17);
    assert!(limited.plan.is_none());
}

#[test]
fn strict_checks_the_final_pocket_even_if_the_first_move_cuts_it_off() {
    let mut r = regions();
    r.size = [4, 6, 1];
    r.levels[0].regions[0].cells = vec![[0, 0], [1, 0], [2, 0], [3, 0]];
    r.levels[0].boundaries.clear();
    let (a, b) = files(&mut r, &[], true);
    let s = Snapshot::new(Pair::parse(&a, &b, false).unwrap());
    let mut b = brief(json!([
        instance("near", "floor_basket", "sleep"),
        instance("far", "floor_basket", "sleep")
    ]));
    b.strict = true;
    b.targets = vec![[1, 1, 0]];
    b.instances[0].lock.at = Some([2, 1, 0]);
    b.instances[0].lock.facing = Some(0);
    b.instances[1].lock.at = Some([3, 1, 0]);
    let out = solve(&s, catalog(), &b, 66, Budget::default()).unwrap();
    assert_eq!(out.trace.events[0].group, "@near");
    assert_eq!(out.trace.events[0].total, 1);
    assert_eq!(out.trace.counters.thaws, 0);
    let mut plan = out.plan.unwrap();
    let report = audit(&s, catalog(), &b, &plan).unwrap().report.unwrap();
    assert_eq!((report.instances, report.paths[0].isolated), (2, 0));
    b.instances.pop();
    plan.placements.retain(|q| q.id == "near");
    let check = manual(&s, catalog(), &b, plan.placements).unwrap().1;
    assert_eq!(check.issue.unwrap().code, "ISOLATED_SPACE");
}

#[test]
fn optional_target_cannot_cancel_an_active_relation() {
    let s = scene(&[]);
    let mut b = brief(json!([
        instance("guest", "chair", "dining"),
        instance("desk", "table", "dining")
    ]));
    b.instances[1].required = false;
    b.relations =
        serde_json::from_value(json!([{"id":"meal","kind":"faces","from":"guest","to":"desk"}]))
            .unwrap();
    let one = pose("guest", "chair", [1, 1, 1], 1);
    let (_, verdict) = manual(&s, catalog(), &b, vec![one.clone()]).unwrap();
    assert_eq!(verdict.issue.unwrap().code, "MISSING_RELATION_TARGET");
    let (mut plan, ok) = manual(
        &s,
        catalog(),
        &b,
        vec![one, pose("desk", "table", [2, 1, 1], 0)],
    )
    .unwrap();
    assert!(ok.passed());
    plan.rules.push('x');
    assert_eq!(
        audit(&s, catalog(), &b, &plan).unwrap_err().status,
        "STALE_BASE"
    );
    plan.rules.pop();
    plan.catalog_hash.clear();
    assert_eq!(
        audit(&s, catalog(), &b, &plan).unwrap_err().status,
        "STALE_BASE"
    );
}

#[test]
fn pair_and_brief_changes_abort_the_final_write() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let (raw, doc) = files(&mut regions(), &[], true);
    fs::write(d.join("b"), raw).unwrap();
    fs::write(d.join("r"), doc).unwrap();
    let mut op = Job::open(d).unwrap();
    let s = Snapshot::new(
        op.select(Some(&d.join("b")), Some(&d.join("r")), false, false)
            .unwrap(),
    );
    let b = brief(json!([instance("w", "welcome", "media")]));
    let f = d.join("brief.json");
    fs::write(&f, serde_json::to_vec(&b).unwrap()).unwrap();
    maidesign::audit::check_revision(&op, &s, &f, &b).unwrap();
    fs::write(&f, b"{}").unwrap();
    assert_eq!(
        maidesign::audit::check_revision(&op, &s, &f, &b)
            .unwrap_err()
            .status,
        "STALE_BASE"
    );
    fs::write(d.join("mai-pair.json"), b"{}").unwrap();
    assert_eq!(op.current().err().unwrap().status, "STALE_BASE");
}

#[test]
fn probability_rules_drive_g_without_becoming_a_hard_mask() {
    let s = scene(&[]);
    let mut b = brief(json!([instance("chair", "chair", "dining")]));
    b.instances[0].lock.at = Some([4, 1, 4]);
    b.coupling=serde_json::from_value(json!({
        "method":"g","pool":3,
        "demand":{"network":{"fixed":["request"],"layers":[{"id":"group","nodes":["style"]},{"id":"pose","nodes":["face"]}],
            "w":[[1,0],[0,1],[0,0]]},"fixed":{"request":1},"starts":[{"id":"case","initial":{"style":0,"face":0}}]},
        "terms":[{"id":"north","feature":{"kind":"facing","item":"chair","direction":0},"weights":{"face":60},"bias":-30}]
    })).unwrap();
    let run = |b: &Brief| solve(&s, catalog(), b, 88, Budget::default()).unwrap();
    let on = run(&b);
    let north = on.plan.unwrap().placements;
    assert_eq!(north[0].facing, 0);
    assert!(
        on.trace
            .decisions
            .iter()
            .any(|d| d.probabilities.spatial_kernel.support == 4)
    );
    b.coupling.demand.fixed.insert("request".into(), 0.);
    let off = run(&b);
    assert_ne!(off.plan.unwrap().placements[0].facing, 0);
    assert_eq!(off.trace.equilibrium.states[0].undriven, ["style", "face"]);
    assert!(manual(&s, catalog(), &b, north).unwrap().1.passed());
    b.coupling.terms[0].weights.insert("unknown".into(), 1.);
    assert!(solve(&s, catalog(), &b, 88, Budget::default()).is_err());
}
