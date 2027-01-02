//! Rule equilibrium and conditional probability calculations.
pub mod activation;
pub mod features;
pub mod joint;
use crate::{
    Result,
    audit::Report,
    brief::{Brief, Pose},
    ensure, label,
    rules::PlacedMap,
    space::Snapshot,
};
use activation::{Demand, Solution, Values};
use features::Term;
use joint::KernelStats;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Exact,
    G,
}
fn one() -> f64 {
    1.
}
fn pool_size() -> usize {
    1
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub method: Method,
    pub demand: Demand,
    pub terms: Vec<Term>,
    #[serde(default = "one")]
    pub temperature: f64,
    #[serde(default = "pool_size")]
    pub pool: usize,
    #[serde(default)]
    pub presence_prior: Values,
    /// Partition whose exact poses index rows of the spatial kernel.
    #[serde(default)]
    pub left: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Decision {
    #[serde(skip)]
    pub matrices: Option<Box<Matrices>>,
    pub candidates: usize,
    pub rule_states: Values,
    pub variants: BTreeMap<String, Values>,
    pub expected_features: Values,
    pub chosen_state: String,
    pub chosen_features: Values,
    pub chosen_layout_mass: f64,
    pub rule_kernel: KernelStats,
    pub spatial_kernel: KernelStats,
}
#[derive(Clone, Debug, Serialize)]
pub struct Matrices {
    pub network: activation::Network,
    pub feature_columns: Vec<String>,
    pub coefficients: Vec<Vec<f64>>,
    pub rules: joint::Joint,
    pub rule_rows: Vec<String>,
    pub model_columns: Vec<BTreeMap<String, String>>,
    pub conditional_state: String,
    pub spatial: joint::Joint,
    pub left_rows: Vec<Vec<Pose>>,
    pub right_columns: Vec<Vec<Pose>>,
    pub selected: [usize; 2],
}
fn pose_keys(map: BTreeMap<Vec<&Pose>, usize>) -> Vec<Vec<Pose>> {
    let mut keys = vec![vec![]; map.len()];
    for (poses, i) in map {
        keys[i] = poses.into_iter().cloned().collect()
    }
    keys
}
pub struct Candidate {
    pub poses: Vec<Pose>,
    pub evidence: Vec<f64>,
}
pub struct Coupling<'a> {
    config: &'a Config,
    pub solution: Solution,
    coefficients: Vec<Vec<f64>>,
    left: BTreeSet<String>,
    items: Vec<String>,
    pub sizes: BTreeMap<String, usize>,
}
impl<'a> Coupling<'a> {
    pub fn compile(s: &Snapshot, b: &'a Brief) -> Result<Self> {
        ensure(!b.instances.is_empty(), "委托没有实例")?;
        let config = &b.coupling;
        let solution = config.demand.solve()?;
        ensure(
            config.temperature.is_finite() && config.temperature > 0. && config.pool > 0,
            "温度和候选池大小必须为正",
        )?;
        ensure(
            config.method == Method::G || config.pool == 1,
            "精确枚举不使用 G 多起点参数",
        )?;
        ensure(!config.terms.is_empty(), "缺少耦合矩阵的特征列")?;
        let mut ids = BTreeSet::new();
        for f in &config.terms {
            ensure(
                label(&f.id)
                    && ids.insert(&f.id)
                    && f.bias.is_finite()
                    && f.weights.values().all(|w| w.is_finite()),
                "特征列 ID 重复、为空或参数无效",
            )?;
            ensure(
                f.weights.keys().all(|k| {
                    solution.states[0].activation.contains_key(k) || solution.fixed.contains_key(k)
                }),
                format!("{} 引用未知的规则节点", f.id),
            )?;
            f.feature.validate(b, s)?;
        }
        for (id, &p) in &config.presence_prior {
            ensure(
                p > 0. && p < 1. && b.instances.iter().any(|x| x.id == *id && !x.mandatory()),
                "存在先验只用于未锁定的可选件，概率应在 (0,1) 内",
            )?;
        }
        let left: BTreeSet<_> = if config.left.is_empty() {
            if let Some(g) = b
                .groups
                .first()
                .filter(|g| g.members.len() < b.instances.len())
            {
                g.members.iter().cloned().collect()
            } else {
                BTreeSet::from([b.instances[0].id.clone()])
            }
        } else {
            let l: BTreeSet<_> = config.left.iter().cloned().collect();
            ensure(
                l.len() == config.left.len()
                    && l.iter().all(|k| b.instances.iter().any(|i| i.id == *k)),
                "联合矩阵行分区引用错误",
            )?;
            l
        };
        let coefficients = solution
            .states
            .iter()
            .map(|state| {
                config
                    .terms
                    .iter()
                    .map(|f| {
                        f.bias
                            + f.weights
                                .iter()
                                .map(|(k, w)| {
                                    w * state
                                        .activation
                                        .get(k)
                                        .unwrap_or_else(|| &solution.fixed[k])
                                })
                                .sum::<f64>()
                    })
                    .collect()
            })
            .collect();
        Ok(Self {
            config,
            solution,
            coefficients,
            left,
            items: b.instances.iter().map(|i| i.id.clone()).collect(),
            sizes: BTreeMap::new(),
        })
    }
    pub fn observe(&self, s: &Snapshot, all: &PlacedMap<'_>, report: Option<&Report>) -> Vec<f64> {
        self.config
            .terms
            .iter()
            .map(|f| f.feature.value(s, all, report))
            .collect()
    }
    fn features(&self, values: &[f64]) -> Values {
        self.config
            .terms
            .iter()
            .zip(values)
            .map(|(f, &x)| (f.id.clone(), x))
            .collect()
    }
    /// Build one joint measure. Marginalize over coordinates before choosing a rule
    /// state. Pass B(variant | rule) down to the full spatial support, keeping
    /// optional absence, variant, and position in the same joint draw.
    pub fn choose(
        &self,
        candidates: &[Candidate],
        units: [f64; 4],
        temperature: f64,
        full: bool,
    ) -> Result<(usize, Decision)> {
        ensure(!candidates.is_empty(), "没有候选")?;
        let n = candidates.len();
        let mut specs = BTreeMap::new();
        let mut spec_idx = vec![];
        let mut log_base = vec![];
        for q in candidates {
            let models: BTreeMap<_, _> = q.poses.iter().map(|p| (&p.id, &p.model)).collect();
            let log_prior = self
                .config
                .presence_prior
                .iter()
                .map(|(id, &p)| {
                    if models.contains_key(id) {
                        p.ln() - (self.sizes[id] as f64).ln()
                    } else {
                        (-p).ln_1p()
                    }
                })
                .sum::<f64>();
            log_base.push(log_prior);
            let count = specs.len();
            spec_idx.push(*specs.entry(models).or_insert(count));
        }
        let mut logits = vec![];
        for (state, coeffs) in self.solution.states.iter().zip(&self.coefficients) {
            for (q, base) in candidates.iter().zip(&log_base) {
                let score: f64 = coeffs.iter().zip(&q.evidence).map(|(a, b)| a * b).sum();
                logits.push(
                    state.prior.ln() + base + score / (temperature * self.config.temperature),
                );
            }
        }
        let p = joint::normalize(&logits)?;
        let edges: Vec<_> = p
            .iter()
            .enumerate()
            .map(|(i, &v)| (i / n, spec_idx[i % n], v))
            .collect();
        let num = &self.config.demand.numerics;
        let upper = joint::solve(self.solution.states.len(), specs.len(), &edges, num)?;
        let chosen = joint::sample(upper.rows.iter().copied(), units[0]);
        let mut conditional = vec![(0., 0.); specs.len()];
        for e in upper.entries.iter().filter(|e| e.row == chosen) {
            conditional[e.col] = (e.col_given_row, e.mass);
        }
        let mut left = BTreeMap::new();
        let mut right = BTreeMap::new();
        let mut cells = Vec::new();
        let mut locations = BTreeMap::new();
        for (k, c) in candidates.iter().enumerate() {
            let q = p[chosen * n + k];
            if q == 0. {
                continue;
            }
            let (given_rule, variant_mass) = conditional[spec_idx[k]];
            let w = given_rule * (q / variant_mass);
            let (mut a, mut b): (Vec<_>, Vec<_>) =
                c.poses.iter().partition(|o| self.left.contains(&o.id));
            a.sort_unstable();
            b.sort_unstable();
            let (i, j) = (left.len(), right.len());
            let row = *left.entry(a).or_insert(i);
            let col = *right.entry(b).or_insert(j);
            ensure(
                locations.insert((row, col), k).is_none(),
                "候选包含重复布局",
            )?;
            cells.push((row, col, w));
        }
        let lower = joint::solve(left.len(), right.len(), &cells, num)?;
        let pose = lower.draw(units[2], units[3]);
        let k = locations[&(pose.row, pose.col)];
        let state_mass = self
            .solution
            .states
            .iter()
            .zip(&upper.rows)
            .map(|(s, &x)| (s.id.clone(), x.min(1.)))
            .collect();
        let mut variants: BTreeMap<String, Values> = BTreeMap::new();
        let mut expected = vec![0.; self.config.terms.len()];
        let mass = |i: usize| p.iter().skip(i).step_by(n).sum::<f64>();
        if full {
            for (j, c) in candidates.iter().enumerate() {
                let prob = mass(j);
                for (v, x) in expected.iter_mut().zip(&c.evidence) {
                    *v += prob * x
                }
                let present: BTreeMap<_, _> = c.poses.iter().map(|x| (&x.id, &x.model)).collect();
                for id in &self.items {
                    let model = present.get(id).map_or("<absent>", |m| m.as_str());
                    *variants
                        .entry(id.clone())
                        .or_default()
                        .entry(model.into())
                        .or_default() += prob;
                }
            }
        }
        for distribution in variants.values_mut() {
            let total: f64 = distribution.values().sum();
            for p in distribution.values_mut() {
                *p /= total
            }
        }
        let chosen_state = self.solution.states[chosen].id.clone();
        let selected = [pose.row, pose.col];
        let mut decision = Decision {
            candidates: n,
            rule_states: state_mass,
            variants,
            matrices: None,
            expected_features: if full {
                self.features(&expected)
            } else {
                Values::new()
            },
            chosen_state: chosen_state.clone(),
            chosen_features: self.features(&candidates[k].evidence),
            chosen_layout_mass: mass(k).min(1.),
            rule_kernel: upper.stats.clone(),
            spatial_kernel: lower.stats.clone(),
        };
        if full {
            let mut columns = vec![BTreeMap::new(); specs.len()];
            for (spec, i) in specs {
                columns[i] = spec
                    .into_iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            }
            decision.matrices = Some(Box::new(Matrices {
                network: self.config.demand.network.expand()?,
                feature_columns: self.config.terms.iter().map(|f| f.id.clone()).collect(),
                coefficients: self.coefficients.clone(),
                rules: upper,
                rule_rows: self.solution.states.iter().map(|s| s.id.clone()).collect(),
                model_columns: columns,
                conditional_state: chosen_state,
                spatial: lower,
                left_rows: pose_keys(left),
                right_columns: pose_keys(right),
                selected,
            }))
        }
        Ok((k, decision))
    }
}
