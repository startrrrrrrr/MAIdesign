//! Optional validation against an unmodified SVoxel WB installation.
use maidesign::{P, job::Job, pair::Pair, space::Snapshot};
use serde_json::Value;
use std::{collections::HashSet, env, fs, path::PathBuf};

fn sample() -> (PathBuf, PathBuf) {
    let p = PathBuf::from(env::var_os("MAI_WB_EXAMPLE").expect("请设置 MAI_WB_EXAMPLE"));
    (p.join("building.schem"), p.join("building.regions.json"))
}
#[test]
#[ignore = "requires SVoxel 1.4.0 examples/workbench"]
fn wb_binding_and_walk() {
    let (a, b) = sample();
    let raw = fs::read(a).unwrap();
    let text = fs::read(b).unwrap();
    let pair = Pair::parse(&raw, &text, false).unwrap();
    assert_eq!(
        pair.proof().regions_sha256,
        "80a50be623f9e27e20773df36136889442a6d2b7f538aa8d86f5a2db76f6d2ce"
    );
    assert_eq!(pair.grid().index([1, 0, 9]), Some(272));
    assert_eq!(pair.grid().index([1, 1, 9]), Some(866));
    assert_eq!(pair.grid().index([1, 2, 9]), Some(1460));
    assert_eq!(pair.grid().point(866), [1, 1, 9]);
    assert_eq!(
        pair.grid().block([1, 0, 9]),
        Some("minecraft:light_gray_concrete")
    );
    let s = Snapshot::new(pair);
    assert!(s.can_plan());
    assert_eq!(s.summary()["non_air"], 2264);
    assert_eq!(s.summary()["region_count"], 8);
    let visit = |blocked: &HashSet<P>| s.route([1, 1, 9], blocked);
    let free = visit(&HashSet::new());
    assert_eq!(free[&[18, 7, 12]], 30);
    let blocked = visit(
        &(3..=5)
            .flat_map(|x| (6..=8).map(move |y| [x, y, 4]))
            .collect(),
    );
    let study = s.room(&["二层".into(), "study".into()]).unwrap();
    assert_eq!(study.columns.len(), 77);
    for &[x, z] in &study.columns {
        assert!(free.contains_key(&[x, 7, z]));
        assert!(!blocked.contains_key(&[x, 7, z]));
    }
    let decode = |bytes: &[u8], doc: &[u8]| Pair::parse(bytes, doc, false).err().unwrap().message;
    let mut edited = raw.clone();
    edited.push(1);
    assert!(decode(&edited, &text).contains("schematic_sha256"));
    let obj: Value = serde_json::from_slice(&text).unwrap();
    for (pointer, expected) in [
        ("/revision", "pair_id"),
        ("/schematic_offset/0", "offset"),
        ("/levels/1/regions/0/function", "regions_sha256"),
    ] {
        let mut copy = obj.clone();
        let item = copy.pointer_mut(pointer).unwrap();
        *item = if item.is_i64() {
            0.into()
        } else {
            "wrong".into()
        };
        assert!(decode(&raw, &serde_json::to_vec(&copy).unwrap()).contains(expected));
    }
    let mut shifted = obj.clone();
    let region = shifted
        .pointer_mut("/levels/0/regions/0")
        .unwrap()
        .as_object_mut()
        .unwrap();
    let id = region.shift_remove("id").unwrap();
    region.insert("id".into(), id);
    let changed = Pair::parse(&raw, &serde_json::to_vec_pretty(&shifted).unwrap(), false).unwrap();
    assert_eq!(
        changed.proof().regions_sha256,
        s.pair().proof().regions_sha256
    );
    assert_ne!(changed.base_hash(), s.pair().base_hash());
}

#[test]
#[ignore = "requires SVoxel 1.4.0 examples/workbench"]
fn wb_selection_is_transactional() {
    let (a, b) = sample();
    let dir = tempfile::tempdir().unwrap();
    let mut job = Job::open(dir.path()).unwrap();
    assert!(Job::open(dir.path()).is_err());
    assert_eq!(
        job.select(None, Some(&b), false, false)
            .err()
            .unwrap()
            .status,
        "NEEDS_INPUT"
    );
    let first = job.select(Some(&a), None, false, false).unwrap();
    let path = dir.path().join("copy.json");
    fs::write(&path, b"{}").unwrap();
    assert!(job.select(Some(&a), Some(&path), false, false).is_err());
    drop(job);
    let mut job = Job::open(dir.path()).unwrap();
    assert!(job.current().is_err());
    assert_eq!(
        job.select(None, None, true, false).unwrap().base_hash(),
        first.base_hash()
    );
    fs::copy(&b, &path).unwrap();
    assert!(job.select(Some(&a), None, false, false).is_err());
    assert_eq!(
        job.select(None, Some(&path), false, false)
            .unwrap()
            .base_hash(),
        first.base_hash()
    );
    fs::write(&path, b"{}").unwrap();
    assert_eq!(job.current().err().unwrap().status, "STALE_BASE");
}

#[test]
#[ignore = "requires SVoxel 1.4.0 examples/workbench, run in release mode"]
fn house_twenty_seed_sweep() {
    use maidesign::{
        audit::audit,
        brief::Brief,
        catalog::Catalog,
        json,
        solver::{Budget, solve},
    };
    let (a, b) = sample();
    let s =
        Snapshot::new(Pair::parse(&fs::read(a).unwrap(), &fs::read(b).unwrap(), false).unwrap());
    let c = Catalog::load().unwrap();
    let mut brief: Brief = json(include_bytes!("../examples/house/house20.json")).unwrap();
    for strict in [false, true] {
        brief.strict = strict;
        let (mut isolated, mut accepted) = (0, 0);
        for seed in 0..256 {
            let out = solve(&s, &c, &brief, seed, Budget::default()).unwrap();
            assert_eq!(
                out.status, "FEASIBLE",
                "seed {seed}, strict {strict}, trace {:?}",
                out.trace
            );
            let p = out.plan.unwrap();
            assert_eq!(p.placements.len(), 20);
            let reloaded = json(&serde_json::to_vec(&p).unwrap()).unwrap();
            let report = audit(&s, &c, &brief, &reloaded).unwrap().report.unwrap();
            assert_eq!(report.instances, 20);
            assert_eq!(report.seat_markers, 7);
            assert_eq!(report.paths[0].targets.len(), 2);
            let n = report.paths[0].isolated;
            if strict {
                assert_eq!(n, 0)
            }
            isolated += usize::from(n > 0);
            assert!(out.trace.posterior.is_none());
            assert_eq!(out.trace.distribution, "NOT_COMPUTED");
            let walk = out.trace.walk.unwrap();
            assert_eq!(walk.rounds, 100);
            accepted += walk.accepted;
        }
        assert!(accepted > 0);
        println!("strict={strict} passed=256 isolated_layouts={isolated} accepted={accepted}");
    }
}

#[test]
#[ignore = "requires SVoxel 1.4.0 examples/workbench"]
fn conditional_distribution_changes_without_reweighting_the_basins() {
    use maidesign::{
        audit::audit,
        brief::Brief,
        catalog::Catalog,
        json,
        solver::{Budget, solve},
    };
    let (a, b) = sample();
    let s =
        Snapshot::new(Pair::parse(&fs::read(a).unwrap(), &fs::read(b).unwrap(), false).unwrap());
    let c = Catalog::load().unwrap();
    let original: Brief = json(include_bytes!("../examples/house/coupled.json")).unwrap();
    let run = |b: &Brief| {
        let out = solve(&s, &c, b, 66, Budget::default()).unwrap();
        let plan = out.plan.as_ref().unwrap();
        assert!(audit(&s, &c, b, plan).unwrap().passed());
        let back = out
            .trace
            .posterior
            .as_ref()
            .unwrap()
            .matrices
            .as_ref()
            .unwrap();
        let [r, col] = back.selected;
        let mut replay = back.left_rows[r].clone();
        replay.extend_from_slice(&back.right_columns[col]);
        let mut actual = plan.placements.clone();
        replay.sort();
        actual.sort();
        assert_eq!(replay, actual);
        out
    };
    let base = run(&original);
    let a = base.trace.posterior.as_ref().unwrap();
    let mut lower = original.clone();
    lower
        .coupling
        .demand
        .fixed
        .insert("日常用餐".to_owned(), 0.);
    let changed = run(&lower);
    let b = changed.trace.posterior.as_ref().unwrap();
    assert_eq!((a.support, b.support), (1204, 1204));
    assert!(a.variants["guest"]["chair"] > b.variants["guest"]["chair"] + 0.25);
    assert_eq!(base.trace.condition.state, "A");
    assert_eq!(changed.trace.condition.state, "A");
    assert!((a.presence["guest"] - 0.993245736405626).abs() < 1e-12);
    assert!((b.presence["guest"] - 0.155827864146528).abs() < 1e-12);
    assert_eq!(
        audit(&s, &c, &lower, base.plan.as_ref().unwrap())
            .unwrap_err()
            .status,
        "STALE_BASE"
    );
    let mut mask = original.clone();
    mask.protected = (-2i32..=2)
        .flat_map(|x| {
            (-2i32..=2)
                .filter(move |z| x.abs() + z.abs() == 2)
                .map(move |z| [18 + x, 1, 4 + z])
        })
        .collect();
    let narrowed = run(&mask);
    let d = narrowed.trace.posterior.as_ref().unwrap();
    assert_eq!(
        narrowed.trace.equilibrium.fixed,
        base.trace.equilibrium.fixed
    );
    assert_eq!(
        narrowed.trace.equilibrium.states[0].activation,
        base.trace.equilibrium.states[0].activation
    );
    assert_eq!(narrowed.trace.condition.state, base.trace.condition.state);
    assert_eq!(base.trace.equilibrium.basins[0].probability, Some(0.25));
    assert_eq!(narrowed.trace.equilibrium.basins[0].probability, Some(0.25));
    assert!(d.support < a.support);
    assert!((d.presence["guest"] - a.presence["guest"]).abs() > 1e-5);
    eprintln!(
        "P(guest|A) dining=1 / dining=0 / masked: {:.12} {:.12} {:.12}",
        a.presence["guest"], b.presence["guest"], d.presence["guest"]
    );
    let cut = solve(
        &s,
        &c,
        &original,
        66,
        Budget {
            check_budget: Some(50),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(cut.status, "BUDGET_EXHAUSTED");
    assert!(cut.plan.is_none() && cut.trace.posterior.is_none());
}
