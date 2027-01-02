//! A rule state is chosen before conditioning on space. Each layout has one
//! unnormalized measure H * pi * exp(F/T), shared by both computation methods.
pub mod activation;
pub mod features;
pub mod joint;
use crate::{
    Error, Result,
    audit::Report,
    brief::{Brief, Pose},
    ensure, label,
    rules::PlacedMap,
    space::Snapshot,
};
use activation::{Demand, Solution, Values};
use features::Term;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    #[default]
    Exact,
    Metropolis,
}
fn one() -> f64 {
    1.
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub method: Method,
    pub demand: Demand,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub terms: Vec<Term>,
    #[serde(default = "one")]
    pub temperature: f64,
    #[serde(default)]
    pub presence_prior: Values,
    #[serde(default)]
    pub left: Vec<String>,
    #[serde(default)]
    pub right: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Projection {
    pub left: Vec<String>,
    pub right: Vec<String>,
    pub marginalized: Vec<String>,
}
impl Projection {
    fn compile(b: &Brief) -> Result<Self> {
        let cfg = &b.coupling;
        let ids: Vec<_> = b.instances.iter().map(|i| i.id.clone()).collect();
        let mut left = cfg.left.clone();
        if left.is_empty() {
            if let Some(g) = b.groups.first().filter(|g| g.members.len() < ids.len()) {
                left = g.members.clone();
            } else {
                left.push(ids[0].clone());
            }
        }
        let mut right = cfg.right.clone();
        if right.is_empty() {
            if let Some(g) = b
                .groups
                .iter()
                .find(|g| g.members.iter().all(|k| !left.contains(k)))
            {
                right = g.members.clone();
            } else if let Some(id) = ids.iter().find(|id| !left.contains(id)) {
                right.push(id.clone());
            }
        }
        let mut used = BTreeSet::new();
        ensure(
            left.iter()
                .chain(&right)
                .all(|k| ids.contains(k) && used.insert(k)),
            "M 的两侧必须是已声明且互不重叠的实例",
        )?;
        let marginalized = ids.into_iter().filter(|k| !used.contains(k)).collect();
        Ok(Self {
            left,
            right,
            marginalized,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Condition {
    pub state: String,
    pub selection: &'static str,
    pub coefficients: Values,
    pub temperature: f64,
}
pub struct Coupling<'a> {
    pub config: &'a Config,
    pub condition: Condition,
    pub projection: Projection,
    coefficients: Vec<f64>,
    pub sizes: BTreeMap<String, usize>,
}
impl<'a> Coupling<'a> {
    pub fn compile(s: &Snapshot, b: &'a Brief, solution: &Solution, unit: f64) -> Result<Self> {
        ensure(!b.instances.is_empty(), "委托没有实例")?;
        let config = &b.coupling;
        ensure(
            config.temperature.is_finite() && config.temperature > 0.,
            "温度必须为正",
        )?;
        let projection = Projection::compile(b)?;
        let mut ids = BTreeSet::new();
        for t in &config.terms {
            ensure(
                label(&t.id)
                    && ids.insert(&t.id)
                    && t.bias.is_finite()
                    && t.weights.values().all(|w| w.is_finite()),
                "特征列 ID 重复、为空或参数无效",
            )?;
            ensure(
                t.weights.keys().all(|k| {
                    solution.states[0].activation.contains_key(k) || solution.fixed.contains_key(k)
                }),
                format!("{} 引用未知的规则节点", t.id),
            )?;
            t.feature.validate(b, s)?;
        }
        for (id, p) in &config.presence_prior {
            ensure(
                (0.0..=1.0).contains(p)
                    && b.instances.iter().any(|i| i.id == *id && !i.mandatory()),
                "在场总先验只用于未锁定的可选件，取值为 [0,1]",
            )?;
        }
        let (state, selection) = if let Some(id) = &config.state {
            (
                solution
                    .states
                    .iter()
                    .find(|q| q.id == *id)
                    .ok_or_else(|| Error::input(format!("未声明的规则初值 {id}")))?,
                "explicit",
            )
        } else if solution.states[0].initial_probability.is_some() {
            let k = joint::sample(
                solution
                    .states
                    .iter()
                    .map(|x| x.initial_probability.unwrap()),
                unit,
            );
            (&solution.states[k], "initial_distribution")
        } else if solution.basins.len() == 1 {
            (&solution.states[0], "unique")
        } else {
            return Err(Error::need(
                "多个平衡点没有初值分布，请指定 coupling.state，或为所有 starts 提供 prior",
            ));
        };
        let coefficients: Vec<f64> = config
            .terms
            .iter()
            .map(|t| {
                t.bias
                    + t.weights
                        .iter()
                        .map(|(k, w)| {
                            w * state
                                .activation
                                .get(k)
                                .unwrap_or_else(|| &solution.fixed[k])
                        })
                        .sum::<f64>()
            })
            .collect();
        ensure(coefficients.iter().all(|v| v.is_finite()), "规则系数溢出")?;
        let condition = Condition {
            state: state.id.clone(),
            selection,
            temperature: config.temperature,
            coefficients: config
                .terms
                .iter()
                .zip(&coefficients)
                .map(|(t, &v)| (t.id.clone(), v))
                .collect(),
        };
        Ok(Self {
            config,
            condition,
            projection,
            coefficients,
            sizes: BTreeMap::new(),
        })
    }
    pub fn observe(&self, s: &Snapshot, all: &PlacedMap<'_>, report: &Report) -> Vec<f64> {
        self.config
            .terms
            .iter()
            .map(|f| f.feature.value(s, all, report))
            .collect()
    }
    pub fn features(&self, values: &[f64]) -> Values {
        self.config
            .terms
            .iter()
            .zip(values)
            .map(|(f, &x)| (f.id.clone(), x))
            .collect()
    }
    pub fn energy(&self, evidence: &[f64]) -> Result<f64> {
        let scaled = self
            .coefficients
            .iter()
            .zip(evidence)
            .map(|(a, b)| a * b)
            .sum::<f64>()
            / self.config.temperature;
        ensure(scaled.is_finite(), "F/T 溢出")?;
        Ok(scaled)
    }
    pub fn log_prior(&self, poses: &[Pose]) -> f64 {
        self.config
            .presence_prior
            .iter()
            .map(|(id, p)| {
                if poses.iter().any(|v| v.id == *id) {
                    p.ln() - (self.sizes[id] as f64).ln()
                } else {
                    (-p).ln_1p()
                }
            })
            .sum()
    }
}
