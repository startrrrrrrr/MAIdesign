use maidesign::{
    audit::{audit, manual},
    brief::{Activity, Brief, Pose, Timing},
    catalog::Catalog,
    json,
    pair::Pair,
    space::Snapshot,
};
use std::{env, fs, path::PathBuf};

#[test]
#[ignore = "requires SVoxel 1.4.0 examples/workbench"]
fn hand_written_plan_verified_without_search() {
    let p = env::var_os("MAI_WB_EXAMPLE").expect("请设置 MAI_WB_EXAMPLE");
    let path = PathBuf::from(p);
    let s = Snapshot::new(
        Pair::parse(
            &fs::read(path.join("building.schem")).unwrap(),
            &fs::read(path.join("building.regions.json")).unwrap(),
            false,
        )
        .unwrap(),
    );
    let c = Catalog::load().unwrap();
    let b: Brief = json(include_bytes!("../examples/house/brief.json")).unwrap();
    let good: Vec<Pose> = json(include_bytes!("../examples/house/manual.json")).unwrap();
    let (p, a) = manual(&s, &c, &b, good.clone()).unwrap();
    assert!(a.passed(), "{a:?}");
    assert_eq!(a.report.unwrap().instances, 6);
    let reject = |x: Vec<Pose>, code: &str| {
        let (_, a) = manual(&s, &c, &b, x).unwrap();
        assert_eq!(a.issue.as_ref().map(|r| r.code), Some(code), "{a:?}");
    };
    let mut x = good.clone();
    x.pop();
    reject(x, "MISSING_REQUIRED");
    let mut x = good.clone();
    x[3].at[0] = 20;
    reject(x, "WRONG_SUPPORT");
    let mut x = good.clone();
    x[4].at[0] -= 1;
    reject(x, "LOCK_OR_MODEL");
    let mut x = good.clone();
    x[1].at[0] = 18;
    reject(x, "OVERLAP");
    let mut x = good.clone();
    x[1].at[2] = 5;
    reject(x, "PROTECTED");
    let mut x = good.clone();
    x[1].facing = 0;
    reject(x, "RELATION");
    let mut x = good.clone();
    x[0].at[0] = i32::MAX;
    reject(x, "OUTSIDE");
    let mut x = good.clone();
    x[0].facing = 4;
    reject(x, "LOCK_OR_MODEL");
    let mut x = good.clone();
    x.push(x[1].clone());
    reject(x, "DUPLICATE_INSTANCE");
    let mut edit = b.clone();
    edit.instances[0].lock.facing = Some(0);
    assert_eq!(audit(&s, &c, &edit, &p).unwrap_err().status, "STALE_BASE");
    edit = b.clone();
    edit.targets.push([18, 1, 4]);
    let cutoff = manual(&s, &c, &edit, good.clone())
        .unwrap()
        .1
        .issue
        .unwrap();
    assert_eq!(cutoff.code, "TARGET_UNREACHABLE");
    assert_eq!(cutoff.blocked_at, Some([18, 1, 4]));
    assert_eq!(cutoff.subjects, ["dining"]);
    edit = b.clone();
    edit.instances[1].min_seats = 2;
    assert_eq!(
        manual(&s, &c, &edit, good.clone())
            .unwrap()
            .1
            .issue
            .unwrap()
            .code,
        "SEAT_CAPACITY"
    );
    edit = b.clone();
    edit.activities = vec![
        Activity {
            id: "a".into(),
            blocked: vec![[15, 1, 4]],
        },
        Activity {
            id: "b".into(),
            blocked: vec![[15, 1, 4]],
        },
    ];
    assert_eq!(
        manual(&s, &c, &edit, good.clone()).unwrap().1.status,
        "NEEDS_INPUT"
    );
    edit.timing = Timing::Exclusive;
    assert!(manual(&s, &c, &edit, good.clone()).unwrap().1.passed());
    edit.timing = Timing::Parallel;
    assert_eq!(
        manual(&s, &c, &edit, good).unwrap().1.issue.unwrap().code,
        "SIMULTANEOUS_OVERLAP"
    );
    assert!(audit(&s, &c, &b, &p).unwrap().passed());
}
