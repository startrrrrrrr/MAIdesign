//! Closed-form probabilities on two usable anchors with actual chair geometry.
mod common;
use maidesign::{
    audit::audit,
    brief::Brief,
    catalog::Catalog,
    coupling::{Method, activation::Demand},
    solver::{Budget, solve},
};
use serde_json::json;
use std::sync::OnceLock;

fn catalog() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| Catalog::load().unwrap())
}
fn close(x: f64, y: f64) {
    assert!((x - y).abs() < 2e-13, "{x:.16} vs {y:.16}")
}
fn task(ids: &[&str]) -> Brief {
    let mut b:Brief=serde_json::from_value(json!({
        "schema":"mai.brief.v3","revision":1,"entry":[0,1,0],
        "instances":ids.iter().map(|id|json!({"id":id,"models":["chair"],"zone":"dining",
            "region":["L","R"],"required":false,"allowed_facings":[0]})).collect::<Vec<_>>(),
        "coupling":{"demand":{"network":{"fixed":[],"layers":[{"id":"item","nodes":["x"]}],"w":[[0]]},"starts":[{"id":"base"}]}}
    })).unwrap();
    b.protected = (0..12)
        .flat_map(|x| (0..9).map(move |z| [x, 1, z]))
        .filter(|p| ![[3, 1, 3], [4, 1, 3]].contains(p))
        .collect();
    b
}

#[test]
fn prior_is_shared_across_every_pose_and_absence_is_one_state() {
    let s = common::scene(&[]);
    let mut b = task(&["q"]);
    b.coupling.presence_prior.insert("q".into(), 0.2);
    for (models, dirs) in [(1, 1), (1, 4), (2, 4)] {
        if models == 2 {
            b.instances[0].models.push("linen_chair".into())
        }
        b.instances[0].allowed_facings = (0..dirs).collect();
        let out = solve(&s, catalog(), &b, 123, Budget::default()).unwrap();
        let p = out.trace.posterior.unwrap();
        let n = 2 * models * u64::from(dirs);
        assert_eq!(p.support, n + 1);
        close(p.log_z, 0.);
        close(p.presence["q"], 0.2);
        close(p.variants["q"]["<absent>"], 0.8);
        close(p.variants["q"]["chair"], 0.2 / models as f64);
        close(p.counts[1], 0.2);
        close(p.model_counts["chair"][1], 0.2 / models as f64);
        for state in &p.coordinates["q"] {
            close(state.probability, 0.2 / n as f64)
        }
    }
}

#[test]
fn eliminated_chair_changes_the_projected_mass_and_is_sampled_conditionally() {
    let s = common::scene(&[]);
    let mut b = task(&["a", "b", "c"]);
    for id in ["a", "b", "c"] {
        b.coupling.presence_prior.insert(id.into(), 2. / 3.);
    }
    b.coupling.left = vec!["a".into()];
    b.coupling.right = vec!["b".into()];
    b.coupling.terms = serde_json::from_value(json!([{
        "id":"pair", "bias":4_f64.ln(),"feature":{"kind":"product","factors":[
            {"kind":"present","item":"a"},{"kind":"present","item":"c"}]}
    }]))
    .unwrap();
    // Each assignment has base weight 1/27. The two a+c placements weigh
    // four times as much. Total mass = (1 + 6 + 2 + 2 + 8) / 27.
    let mut together = 0;
    for seed in 0..128 {
        let out = solve(&s, catalog(), &b, seed, Budget::default()).unwrap();
        let p = out.trace.posterior.unwrap();
        assert_eq!(p.support, 13);
        assert_eq!(p.projection.marginalized, ["c"]);
        close(p.log_z.exp(), 19. / 27.);
        close(p.presence["a"], 12. / 19.);
        close(p.presence["b"], 6. / 19.);
        close(p.presence["c"], 12. / 19.);
        close(p.expected_features["pair"], 8. / 19.);
        close(p.counts[0], 1. / 19.);
        close(p.counts[1], 6. / 19.);
        close(p.counts[2], 12. / 19.);
        close(p.counts[3], 0.);
        close(p.coordinates["c"][0].probability, 6. / 19.);
        let m = p.matrices.unwrap();
        assert_eq!(m.spatial.entries.len(), 7);
        for e in &m.spatial.entries {
            let mass = match (m.left_rows[e.row].len(), m.right_columns[e.col].len()) {
                (0, 0) => 3.,
                (1, 0) => 5.,
                (0, 1) => 2.,
                (1, 1) => 1.,
                _ => unreachable!(),
            };
            close(e.mass, mass / 19.);
            close(e.mass, e.col_given_row * m.spatial.rows[e.row]);
            close(e.mass, e.row_given_col * m.spatial.cols[e.col]);
        }
        let plan = out.plan.unwrap();
        assert!(audit(&s, catalog(), &b, &plan).unwrap().passed());
        let [r, c] = m.selected;
        let chosen: Vec<_> = plan
            .placements
            .iter()
            .filter(|q| q.id != "c")
            .cloned()
            .collect();
        assert_eq!(
            chosen,
            [m.left_rows[r].clone(), m.right_columns[c].clone()].concat()
        );
        together += usize::from(plan.omitted == ["b"]);
    }
    assert!(together > 25 && together < 85, "a+c draws = {together}");
}

#[test]
fn zero_weight_differs_from_hard_infeasibility_and_no_pose_is_invented() {
    let s = common::scene(&[]);
    let mut b = task(&["q"]);
    b.protected.extend([[3, 1, 3], [4, 1, 3]]);
    b.coupling.presence_prior.insert("q".into(), 1.);
    let zero = solve(&s, catalog(), &b, 6, Budget::default()).unwrap();
    assert_eq!(zero.status, "ZERO_MASS");
    assert_eq!(zero.trace.counters.hard_feasible, 1);
    assert!(zero.trace.posterior.is_none() && zero.plan.is_none());
    b.coupling.presence_prior.insert("q".into(), 0.6);
    let only = solve(&s, catalog(), &b, 6, Budget::default()).unwrap();
    assert_eq!(only.plan.unwrap().omitted, ["q"]);
    let p = only.trace.posterior.unwrap();
    close(p.log_z.exp(), 0.4);
    close(p.presence["q"], 0.);
    b.coupling.presence_prior.clear();
    b.instances[0].required = true;
    let empty = solve(&s, catalog(), &b, 6, Budget::default()).unwrap();
    assert_eq!(empty.status, "INFEASIBLE");
}

#[test]
fn unspecified_basin_masses_are_not_imputed_or_reweighted_by_layouts() {
    let s = common::scene(&[]);
    let mut b = task(&["q"]);
    let d:Demand=serde_json::from_value(json!({
        "network":{"fixed":["request"],"layers":[{"id":"group","nodes":["x"]}],"w":[[1],[0]]},
        "starts":[{"id":"A","initial":{"x":0.0}},{"id":"B","initial":{"x":0.6}},{"id":"C","initial":{"x":0.6}}]
    })).unwrap();
    let a = d.solve().unwrap();
    assert_eq!(a.unspecified, ["request"]);
    assert_eq!(a.basins.len(), 2);
    assert_eq!(a.basins[1].starts, ["B", "C"]);
    assert!(a.basins.iter().all(|u| u.probability.is_none()));
    b.coupling.demand = d;
    let run = |b: &Brief| solve(&s, catalog(), b, 12, Budget::default());
    assert_eq!(run(&b).unwrap_err().status, "NEEDS_INPUT");
    b.coupling.state = Some("C".into());
    let explicit = run(&b).unwrap();
    assert_eq!(explicit.trace.condition.state, "C");
    close(explicit.trace.posterior.unwrap().presence["q"], 2. / 3.);
    b.coupling.state = None;
    b.coupling.demand.starts[0].prior = Some(1.);
    assert!(run(&b).is_err());
    b.coupling.demand.starts[1].prior = Some(2.);
    b.coupling.demand.starts[2].prior = Some(1.);
    let before = run(&b).unwrap();
    b.coupling.terms = serde_json::from_value(json!([{"id":"weight","weights":{"x":10},
        "feature":{"kind":"present","item":"q"}}]))
    .unwrap();
    let after = run(&b).unwrap();
    assert_eq!(before.trace.condition.state, after.trace.condition.state);
    assert_eq!(after.trace.equilibrium.basins[0].probability, Some(0.25));
    assert_eq!(after.trace.equilibrium.basins[1].probability, Some(0.75));
}

#[test]
fn frozen_templates_keep_relative_geometry_only_during_finite_moves() {
    let s = common::scene(&[]);
    let mut b = task(&["a", "b"]);
    for item in &mut b.instances {
        item.required = true;
        item.allowed_facings.clear()
    }
    b.groups = serde_json::from_value(json!([{"id":"seats","members":["a","b"],
        "shape":[{"id":"a","at":[0,0,0],"model":"chair","facing":0},
                 {"id":"b","at":[1,0,0],"model":"chair","facing":0}]}]))
    .unwrap();
    let run = |b: &Brief| solve(&s, catalog(), b, 6, Budget::default()).unwrap();
    let exact = run(&b);
    assert_eq!(exact.trace.posterior.unwrap().support, 32);
    b.coupling.method = Method::Metropolis;
    let finite = run(&b);
    let walk = finite.trace.walk.unwrap();
    assert_eq!(walk.frozen, ["seats"]);
    assert!(walk.released.is_empty());
    assert!(walk.accepted > 0);
    assert!(finite.trace.posterior.is_none());
    assert_eq!(finite.trace.distribution, "NOT_COMPUTED");
    let q = finite.plan.unwrap().placements;
    assert_eq!(q[0].facing, q[1].facing);
    b.coupling.method = Method::Exact;
    b.groups[0].lock_shape = true;
    assert_eq!(run(&b).trace.posterior.unwrap().support, 2);
}
#[test]
fn interrupted_walk_only_reports_verified_geometry_and_rejects_old_inputs() {
    let s = common::scene(&[]);
    let mut b = task(&["a"]);
    b.coupling.method = Method::Metropolis;
    let out = solve(
        &s,
        catalog(),
        &b,
        42,
        Budget {
            check_budget: Some(1),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(out.status, "FEASIBLE");
    assert!(out.trace.walk.unwrap().interrupted);
    assert!(out.trace.posterior.is_none());
    assert!(out.audit.unwrap().passed());
    let mut config = common::coupling();
    config["method"] = json!("g");
    assert!(serde_json::from_value::<maidesign::coupling::Config>(config.clone()).is_err());
    config["method"] = json!("exact");
    config["pool"] = json!(8);
    assert!(serde_json::from_value::<maidesign::coupling::Config>(config).is_err());
}

#[test]
fn two_room_sets_keep_cross_room_interaction_and_member_identity() {
    use maidesign::{pair::Pair, space::Snapshot};
    let mut r = common::regions();
    let level = &mut r.levels[0];
    level.boundaries.clear();
    let mut east = level.regions[0].clone();
    east.id = "east".into();
    east.cells.retain(|p| p[0] >= 6);
    level.regions[0].cells.retain(|p| p[0] < 6);
    level.regions.push(east);
    let (schem, meta) = common::files(&mut r, &[], true);
    let s = Snapshot::new(Pair::parse(&schem, &meta, false).unwrap());
    let mut b = task(&["a", "b", "c", "d"]);
    b.protected.clear();
    for (k, i) in b.instances.iter_mut().enumerate() {
        i.required = true;
        i.lock.at = Some([2 + (k as i32) * 2, 1, 4]);
        i.allowed_facings = vec![0, 1];
        if k > 1 {
            i.region[1] = "east".into()
        }
    }
    b.groups = serde_json::from_value(json!([
        {"id":"west-pair","members":["a","b"]},{"id":"east-pair","members":["c","d"]}
    ]))
    .unwrap();
    b.coupling.terms = serde_json::from_value(json!([{
        "id":"cross","bias":5_f64.ln(),"feature":{"kind":"product","factors":[
            {"kind":"facing","item":"a","direction":0},
            {"kind":"facing","item":"c","direction":1}]}
    }]))
    .unwrap();
    let out = solve(&s, catalog(), &b, 70, Budget::default()).unwrap();
    assert_eq!(out.trace.rooms.len(), 2);
    assert_eq!(out.trace.rooms[0].groups["west-pair"], ["a", "b"]);
    let p = out.trace.posterior.unwrap();
    assert_eq!(p.support, 16);
    close(p.log_z.exp(), 32.);
    assert_eq!(p.projection.left, ["a", "b"]);
    assert_eq!(p.projection.right, ["c", "d"]);
    assert!(p.projection.marginalized.is_empty());
    let k = p.matrices.unwrap();
    assert_eq!((k.spatial.stats.rows, k.spatial.stats.cols), (4, 4));
    let [r, c] = k.selected;
    let state = out.trace.selected.unwrap();
    close(
        state.probability.unwrap(),
        k.spatial
            .entries
            .iter()
            .find(|e| e.row == r && e.col == c)
            .unwrap()
            .mass,
    );
    close(p.coordinates["a"][0].probability, 0.75);
    close(p.coordinates["c"][1].probability, 0.75);
    close(p.coordinates["d"][1].probability, 0.5);
    close(p.expected_features["cross"], 20. / 32.);
}
