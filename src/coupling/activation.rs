//! Chapters 10–12. Rows send signed influences to columns. All layers use
//! the same old vector in a step, including edges in the reverse direction.
use crate::{Error, Result, ensure, label};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub type Values = BTreeMap<String, f64>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: String,
    pub nodes: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    pub fixed: Vec<String>,
    pub layers: Vec<Layer>,
    /// Source order = fixed then flattened layers. Target order = flattened layers.
    pub w: Vec<Vec<f64>>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Matrix {
    Preset(String),
    Custom(Network),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub id: String,
    #[serde(default = "one")]
    pub prior: f64,
    #[serde(default)]
    pub initial: Values,
}
fn one() -> f64 {
    1.0
}
fn default_damping() -> f64 {
    0.8
}
fn tolerance() -> f64 {
    1e-10
}
fn limit() -> u32 {
    20_000
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Numerics {
    pub damping: f64,
    pub tolerance: f64,
    pub iterations: u32,
}
impl Default for Numerics {
    fn default() -> Self {
        Self {
            damping: default_damping(),
            tolerance: tolerance(),
            iterations: limit(),
        }
    }
}
impl Numerics {
    pub fn validate(&self) -> Result<()> {
        ensure(
            self.damping > 0.
                && self.damping < 1.
                && self.tolerance > 0.
                && self.tolerance < 1.
                && self.iterations > 0,
            "同步阻尼和误差阈值必须在 (0,1) 内，迭代次数必须为正数",
        )
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Demand {
    pub network: Matrix,
    pub fixed: Values,
    pub starts: Vec<Start>,
    #[serde(default)]
    pub numerics: Numerics,
}
#[derive(Debug, Clone, Serialize)]
pub struct Equilibrium {
    pub id: String,
    pub prior: f64,
    pub activation: Values,
    pub iterations: u32,
    pub residual: f64,
    pub fixed_point_error: f64,
    pub undriven: Vec<String>,
}
#[derive(Debug, Clone, Serialize)]
pub struct Solution {
    pub matrix_hash: String,
    pub layers: Vec<Layer>,
    pub fixed: Values,
    pub states: Vec<Equilibrium>,
}
impl Matrix {
    pub fn expand(&self) -> Result<Network> {
        match self {
            Self::Preset(name) if name == "furn.v1" => {
                crate::json(include_bytes!("../../models/furn.json"))
            }
            Self::Preset(name) => Err(Error::input(format!("未知需求矩阵 {name}"))),
            Self::Custom(net) => Ok(net.clone()),
        }
    }
}
impl Demand {
    pub fn solve(&self) -> Result<Solution> {
        self.numerics.validate()?;
        let network = self.network.expand()?;
        let mut layer_ids = BTreeSet::new();
        ensure(
            network
                .layers
                .iter()
                .all(|l| label(&l.id) && layer_ids.insert(&l.id) && !l.nodes.is_empty()),
            "层标识重复或为空",
        )?;
        let free: Vec<_> = network
            .layers
            .iter()
            .flat_map(|l| l.nodes.iter().cloned())
            .collect();
        let mut names = BTreeSet::new();
        let m = network.fixed.len();
        let n = free.len();
        ensure(
            n > 0
                && network
                    .fixed
                    .iter()
                    .chain(&free)
                    .all(|k| label(k) && names.insert(k)),
            "矩阵节点标识为空或重复",
        )?;
        ensure(
            network.w.len() == m + n
                && network.w.iter().enumerate().all(|(i, row)| {
                    row.len() == n
                        && row
                            .iter()
                            .enumerate()
                            .all(|(j, w)| w.abs() <= 1. && (i != m + j || *w == 0.))
                }),
            "W 形状应为 (固定源数+自由源数)×自由目标数，权重在 [-1,1] 内，自作用为零",
        )?;
        let unit = |x: &f64| (0.0..=1.0).contains(x);
        ensure(
            self.fixed.len() == m
                && network
                    .fixed
                    .iter()
                    .all(|name| self.fixed.get(name).is_some_and(unit)),
            "必须逐项给出固定需求，值域为 [0,1]",
        )?;
        let mut ids = BTreeSet::new();
        let total: f64 = self.starts.iter().map(|s| s.prior).sum();
        ensure(
            total.is_finite()
                && total > 0.
                && self.starts.iter().all(|s| {
                    label(&s.id)
                        && ids.insert(&s.id)
                        && s.prior >= 0.
                        && s.initial.iter().all(|(k, v)| free.contains(k) && unit(v))
                }),
            "需求初值、先验或状态标识无效",
        )?;
        let mut targets = vec![Vec::new(); n];
        let mut base = vec![(0., 0.); n];
        for (i, row) in network.w.iter().enumerate() {
            for (j, &w) in row.iter().enumerate() {
                if w == 0. {
                    continue;
                }
                if i < m {
                    let v = self.fixed[&network.fixed[i]];
                    if w > 0. {
                        base[j].0 += w * v
                    } else {
                        base[j].1 -= w * v
                    }
                } else {
                    targets[j].push((i - m, w))
                }
            }
        }
        let mut states = vec![];
        for start in &self.starts {
            if start.prior == 0. {
                continue;
            }
            let mut x: Vec<f64> = free
                .iter()
                .map(|k| start.initial.get(k).copied().unwrap_or(0.5))
                .collect();
            let mut next = x.clone();
            for step in 0..=self.numerics.iterations {
                let mut undriven = vec![];
                let mut residual = 0.0_f64;
                let mut gap = 0.0_f64;
                for (j, sources) in targets.iter().enumerate() {
                    let (mut p, mut neg) = base[j];
                    for &(i, w) in sources {
                        if w > 0. {
                            p += w * x[i]
                        } else {
                            neg -= w * x[i]
                        }
                    }
                    let dx = if p + neg == 0. {
                        undriven.push(free[j].clone());
                        0.
                    } else {
                        p / (p + neg) - x[j]
                    };
                    residual = residual.max(((1. - x[j]) * p - x[j] * neg).abs());
                    gap = gap.max(dx.abs());
                    next[j] = x[j] + self.numerics.damping * dx;
                }
                if residual.max(gap) <= self.numerics.tolerance {
                    states.push(Equilibrium {
                        id: start.id.clone(),
                        prior: start.prior / total,
                        activation: free.iter().cloned().zip(x).collect(),
                        iterations: step,
                        residual,
                        fixed_point_error: gap,
                        undriven,
                    });
                    break;
                }
                if step == self.numerics.iterations {
                    return Err(Error::new(
                        "BUDGET_EXHAUSTED",
                        format!(
                            "W 状态 {} 在 {step} 步内未收敛，方程残差 {residual:e}，固定点误差 {gap:e}",
                            start.id
                        ),
                    ));
                }
                std::mem::swap(&mut x, &mut next);
            }
        }
        Ok(Solution {
            matrix_hash: crate::fingerprint(&network)?,
            layers: network.layers,
            fixed: self.fixed.clone(),
            states,
        })
    }
}
