use maidesign::{
    coupling::{
        activation::{Demand, Numerics},
        joint,
    },
    json,
};
#[test]
fn six_rules_fixed_source_and_backward_influence() {
    let mut q: Demand = json(include_bytes!("../examples/activation.json")).unwrap();
    let answer = q.solve().unwrap();
    let x = &answer.states[0];
    assert_eq!(answer.fixed["多人用餐"], 1.);
    for (name, value) in [
        ("多人活动空间", 0.895402),
        ("连续通道", 0.860170),
        ("多椅围桌", 0.881845),
        ("优先大桌", 0.584519),
        ("优先小桌", 0.293881),
    ] {
        assert!((x.activation[name] - value).abs() < 1e-6, "{x:?}");
    }
    let mut net = q.network.expand().unwrap();
    net.w[4][0] = 0.;
    q.network = maidesign::coupling::activation::Matrix::Custom(net);
    let changed = q.solve().unwrap();
    assert!(
        (changed.states[0].activation["多人活动空间"] - x.activation["多人活动空间"]).abs() > 0.01
    );
    q.numerics.iterations = 1;
    assert_eq!(q.solve().unwrap_err().status, "BUDGET_EXHAUSTED");
}
#[test]
fn four_attractors_from_distinct_starts() {
    let q: Demand = json(include_bytes!("../examples/demand.json")).unwrap();
    let report = q.solve().unwrap();
    let names = [
        "大餐桌",
        "多人沙发",
        "连续留白",
        "小餐桌",
        "贴墙收纳",
        "通道保留",
    ];
    let expected = [
        [0.550630, 0.106435, 0.103821, 0.232878, 0.670238, 0.699423],
        [0.113192, 0.523587, 0.115033, 0.539675, 0.657286, 0.697430],
        [0.109282, 0.113622, 0.537275, 0.555188, 0.775557, 0.810312],
        [0.205203, 0.235491, 0.230194, 0.430156, 0.709353, 0.750298],
    ];
    assert_eq!(report.states.len(), 4);
    for (s, values) in report.states.iter().zip(expected) {
        eprintln!(
            "{} iterations={} residual={} big={} small={}",
            s.id, s.iterations, s.residual, s.activation["大餐桌"], s.activation["小餐桌"]
        );
        assert!(s.residual <= 1e-10);
        for (k, v) in names.iter().zip(values) {
            assert!((s.activation[*k] - v).abs() < 1e-6, "{s:?}")
        }
    }
}
#[test]
fn two_way_kernel_masks_empty_states_and_conditions_sampling() {
    let m = joint::solve(
        4,
        4,
        &[(0, 1, 3.), (0, 2, 1.), (1, 2, 1.), (2, 0, 5.), (3, 3, 0.)],
        &Numerics::default(),
    )
    .unwrap();
    assert_eq!(m.stats.components, 2);
    assert!(m.stats.iterations > 0);
    for (v, exp) in m.rows.iter().zip([0.4, 0.1, 0.5, 0.]) {
        assert!((v - exp).abs() < 1e-9)
    }
    for (v, exp) in m.cols.iter().zip([0.5, 0.3, 0.2, 0.]) {
        assert!((v - exp).abs() < 1e-9)
    }
    for i in 0..100 {
        let e = m.draw((i as f64 + 0.5) / 100., 0.45);
        assert!(matches!((e.row, e.col), (0, 1) | (1, 2) | (2, 0)))
    }
    assert_eq!(
        joint::solve(1, 1, &[], &Numerics::default())
            .unwrap_err()
            .status,
        "EMPTY_SUPPORT"
    );
    assert_eq!(joint::normalize(&[1000., 1000.]).unwrap(), [0.5, 0.5]);
    let early = joint::solve(
        2,
        2,
        &[(0, 0, 1.), (1, 0, 1.), (0, 1, 1.)],
        &Numerics {
            iterations: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!early.stats.converged);
    assert_eq!(early.stats.iterations, 1);
    assert!((early.rows[0] - 2. / 3.).abs() < 1e-14);
    assert!((early.iterate_rows[0] - 0.7).abs() < 1e-14);
    assert_eq!(early.iterate_rows, early.iterate_cols);
}
