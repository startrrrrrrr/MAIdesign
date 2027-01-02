mod common;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn call(dir: &Path, args: &[&str], code: i32) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_mai"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{} / {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = if out.stdout.is_empty() {
        out.stderr
    } else {
        out.stdout
    };
    serde_json::from_slice(&bytes).unwrap()
}
#[test]
fn cli_round_trip_does_not_overwrite() {
    let work = tempfile::tempdir().unwrap();
    let d = work.path();
    let (raw, regions) = common::files(&mut common::regions(), &[], true);
    fs::write(d.join("r.json"), &regions).unwrap();
    fs::write(d.join("b.schem"), &raw).unwrap();
    let first = call(d, &["pair", "--job", "job", "--regions", "r.json"], 2);
    assert_eq!(first["status"], "NEEDS_INPUT");
    let next = call(d, &["pair", "--job", "job", "--building", "b.schem"], 0);
    assert_eq!(next["can_plan"], true);
    let snap = call(d, &["snapshot", "--job", "job"], 0);
    assert_eq!(snap["size"], json!([12, 6, 9]));
    let run_sum: u64 = snap["blocks_yzx_rle"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r[1].as_u64().unwrap())
        .sum();
    assert_eq!(run_sum, 648);
    assert_eq!(snap["standing_yzx_spans"], json!([[108, 108]]));
    let c = call(d, &["catalog", "--model", "sofa"], 0);
    assert_eq!(c["count"], 146);
    let mut brief = json!({"schema":"mai.brief.v2","coupling":common::coupling(),"revision":1,"entry":[0,1,0],"instances":[
        {"id":"a","region":["L","R"],"models":["chair"],"zone":"dining","min_seats":1}
    ]});
    fs::write(d.join("brief.json"), brief.to_string()).unwrap();
    let request = [
        "solve",
        "--brief",
        "brief.json",
        "--job",
        "job",
        "--out",
        "verified.json",
        "--with-matrices",
    ];
    let result = call(d, &request, 0);
    assert_eq!(result["status"], "FEASIBLE");
    assert_eq!(result["trace"]["base_hash"], snap["base_hash"]);
    assert_eq!(result["trace"]["catalog_hash"], c["catalog_hash"]);
    assert_eq!(
        result["matrices"]["network"]["w"].as_array().unwrap().len(),
        14
    );
    assert!(
        !result["matrices"]["spatial"]["entries"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(result["matrices"]["feature_columns"], json!(["通路"]));
    let observed = fs::read(d.join("verified.json")).unwrap();
    let check = [
        "check",
        "--job",
        "job",
        "--brief",
        "brief.json",
        "--plan",
        "verified.json",
    ];
    assert_eq!(call(d, &check, 0)["status"], "FEASIBLE");
    assert_eq!(call(d, &request, 2)["status"], "INVALID_INPUT");
    brief["revision"] = 2.into();
    fs::write(d.join("brief.json"), brief.to_string()).unwrap();
    assert_eq!(call(d, &check, 2)["status"], "STALE_BASE");
    fs::write(d.join("empty.json"), "[]").unwrap();
    let refused = call(
        d,
        &[
            "audit",
            "--job",
            "job",
            "--brief",
            "brief.json",
            "--placements",
            "empty.json",
            "--out",
            "reject.json",
        ],
        1,
    );
    assert_eq!(refused["issue"]["code"], "MISSING_REQUIRED");
    assert!(!d.join("reject.json").exists());
    assert_eq!(fs::read(d.join("b.schem")).unwrap(), raw);
    assert_eq!(fs::read(d.join("r.json")).unwrap(), regions);
    assert_eq!(fs::read(d.join("verified.json")).unwrap(), observed);
    assert!(common::scene(&[]).can_plan());
}
