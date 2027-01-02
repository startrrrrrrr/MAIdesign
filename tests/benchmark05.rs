//! Handoff research/finite/input.txt floor mask, research/coupled/kernel.json reference values.
//! Build the support from scratch using the production parser and the real table and chair.
mod common;
use maidesign::{
    audit::audit,
    brief::Brief,
    catalog::Catalog,
    pair::Pair,
    solver::{Budget, solve},
    space::Snapshot,
};
use serde_json::json;

#[test]
#[ignore = "74,064 layouts, use cargo test --release --test benchmark05 -- --ignored"]
fn reproduce_single_chair_kernel() {
    let mask = [
        ".......#####.",
        ".......RRRRR.",
        "...........R#",
        ".##........R#",
        ".##........R#",
        ".##........R#",
        ".###........#",
        ".##..........",
        ".##..........",
        ".RR..........",
        ".....RR......",
    ];
    let mut r = common::regions();
    r.size = [13, 4, 11];
    r.levels[0].regions[0].cells.clear();
    r.levels[0].boundaries.clear();
    let mut wall = vec![];
    let mut protected = vec![];
    for (z, line) in mask.iter().enumerate() {
        for (x, b) in line.bytes().enumerate() {
            let (x, z) = (x as i32, z as i32);
            r.levels[0].regions[0].cells.push([x, z]);
            match b {
                b'#' => wall.extend([[x, 1, z], [x, 2, z]]),
                b'R' => protected.push([x, 1, z]),
                _ => {}
            }
        }
    }
    let (schem, doc) = common::files(&mut r, &wall, true);
    let s = Snapshot::new(Pair::parse(&schem, &doc, false).unwrap());
    let c = Catalog::load().unwrap();
    let b:Brief=serde_json::from_value(json!({
        "schema":"mai.brief.v3","revision":1,"entry":[6,1,10],"targets":protected,"protected":protected,
        "instances":[
            {"id":"table","region":["L","R"],"zone":"dining","models":["table"],"allowed_facings":[0,1]},
            {"id":"chair","region":["L","R"],"zone":"dining","models":["chair"],"required":false}
        ],
        "coupling":{"method":"exact","presence_prior":{"chair":0.2},
        "demand":{"network":{"fixed":["dining"],"layers":[{"id":"group","nodes":["pair"]}],"w":[[1.0],[0.0]]},
          "fixed":{"dining":1.0},"starts":[{"id":"beta8","initial":{"pair":1.0}}]},
        "terms":[{"id":"A","feature":{"kind":"adjacent","a":"chair","b":"table"},"weights":{"pair":4.0}},
                 {"id":"F","feature":{"kind":"relation","test":{"id":"toward","kind":"faces","from":"chair","to":"table"}},"weights":{"pair":4.0}}]}
    })).unwrap();
    let result = solve(&s, &c, &b, 66, Budget::default()).unwrap();
    assert_eq!(result.status, "FEASIBLE");
    assert!(
        audit(&s, &c, &b, result.plan.as_ref().unwrap())
            .unwrap()
            .passed()
    );
    let d = result.trace.posterior.unwrap();
    let kernels = d.matrices.as_ref().unwrap();
    let m = &kernels.spatial;
    let p = d.variants["chair"]["chair"];
    let aligned = d.expected_features["F"];
    let col = kernels
        .right_columns
        .iter()
        .position(|q| {
            q.first()
                .is_some_and(|p| p.at == [7, 1, 2] && p.facing == 1)
        })
        .unwrap();
    let reverse: f64 = m
        .entries
        .iter()
        .filter(|e| e.col == col)
        .filter(|e| {
            let table = &kernels.left_rows[e.row][0];
            c.get("table")
                .unwrap()
                .map(table.at, table.facing)
                .blocks
                .contains(&[8, 1, 2])
        })
        .map(|e| e.row_given_col)
        .sum();
    eprintln!(
        "05: {:?}, exists={p}, aligned_given_exists={}, aligned={aligned}, reverse={reverse}",
        m.stats,
        aligned / p
    );
    assert_eq!(
        (m.stats.rows, m.stats.cols, m.stats.support),
        (176, 429, 74064)
    );
    for (actual, reference) in [
        (p, 0.9040120946601041),
        (aligned / p, 0.9244094422867626),
        (aligned, 0.8356773162452349),
        (reverse, 0.9236829300165924),
    ] {
        assert!((actual - reference).abs() < 1e-9, "{actual} vs {reference}");
    }
    assert!(common::scene(&[]).can_plan());
    assert!(common::coupling().is_object());
}
