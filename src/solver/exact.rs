//! Full finite sum at one fixed x. A projection cell keeps the mass of *all*
//! extensions and, if needed, one conditional draw of the eliminated variables.
use super::{Engine, Measurement, Pose, Search, Shuffle};
use crate::{
    coupling::{
        Projection,
        activation::{Network, Values},
        joint,
    },
    ensure,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Serialize)]
pub struct PoseMass {
    pub pose: Pose,
    pub probability: f64,
}
#[derive(Debug, Serialize)]
pub struct Distribution {
    pub support: u64,
    pub log_z: f64,
    pub presence: Values,
    pub variants: BTreeMap<String, Values>,
    pub coordinates: BTreeMap<String, Vec<PoseMass>>,
    pub counts: Vec<f64>,
    pub model_counts: BTreeMap<String, Vec<f64>>,
    pub expected_features: Values,
    pub projection: Projection,
    pub spatial_kernel: joint::KernelStats,
    #[serde(skip)]
    pub matrices: Option<Box<Matrices>>,
}
#[derive(Debug, Serialize)]
pub struct Matrices {
    pub network: Network,
    pub feature_columns: Vec<String>,
    pub projection: Projection,
    pub spatial: joint::Joint,
    pub left_rows: Vec<Vec<Pose>>,
    pub right_columns: Vec<Vec<Pose>>,
    pub selected: [usize; 2],
}

// A running log-sum-exp with compensated addition at the current scale.
// The returned fraction is the replacement probability in a weighted stream.
#[derive(Default)]
struct Mass {
    peak: f64,
    sum: f64,
    correction: f64,
}
impl Mass {
    fn add(&mut self, log: f64) -> f64 {
        if self.sum == 0. || log > self.peak {
            let scale = if self.sum == 0. {
                0.
            } else {
                (self.peak - log).exp()
            };
            self.sum *= scale;
            self.correction *= scale;
            self.peak = log;
        }
        let w = (log - self.peak).exp();
        let x = w - self.correction;
        let sum = self.sum + x;
        self.correction = (sum - self.sum) - x;
        self.sum = sum;
        w / sum
    }
    fn fraction(&self, total: &Mass) -> f64 {
        if self.sum == 0. {
            return 0.;
        }
        (self.sum / total.sum * (self.peak - total.peak).exp()).min(1.)
    }
}
#[derive(Default)]
struct Cell {
    mass: Mass,
    extension: Vec<Pose>,
}
#[derive(Default)]
struct Axis {
    keys: BTreeMap<Vec<Pose>, usize>,
}
impl Axis {
    fn index(&mut self, items: &[String], q: &BTreeMap<&str, &Pose>) -> usize {
        let key = items
            .iter()
            .filter_map(|i| q.get(i.as_str()).copied().cloned())
            .collect();
        let n = self.keys.len();
        *self.keys.entry(key).or_insert(n)
    }
    fn poses(self) -> Vec<Vec<Pose>> {
        let mut poses = vec![vec![]; self.keys.len()];
        for (key, i) in self.keys {
            poses[i] = key
        }
        poses
    }
}

#[derive(Default)]
struct Variable {
    present: Mass,
    variants: BTreeMap<String, Mass>,
    coordinates: BTreeMap<Pose, Mass>,
}
struct Sum {
    total: Mass,
    lowest_log_mass: f64,
    support: u64,
    counts: Vec<Mass>,
    model_counts: BTreeMap<String, Vec<Mass>>,
    variables: BTreeMap<String, Variable>,
    expectations: Vec<f64>,
    rows: Axis,
    cols: Axis,
    cells: BTreeMap<(usize, usize), Cell>,
}
impl Sum {
    fn new(engine: &Engine) -> Self {
        let b = engine.check.b;
        let mut variables = BTreeMap::new();
        let mut model_counts: BTreeMap<String, Vec<Mass>> = BTreeMap::new();
        for item in &b.instances {
            let mut var = Variable::default();
            if !item.mandatory() {
                var.variants.insert("<absent>".into(), Mass::default());
            }
            for m in &item.models {
                var.variants.insert(m.clone(), Mass::default());
                let counts = model_counts
                    .entry(m.clone())
                    .or_insert_with(|| vec![Mass::default()]);
                counts.push(Mass::default());
            }
            variables.insert(item.id.clone(), var);
        }
        Self {
            total: Mass::default(),
            lowest_log_mass: f64::INFINITY,
            support: 0,
            counts: (0..=b.instances.len()).map(|_| Mass::default()).collect(),
            variables,
            model_counts,
            expectations: vec![0.; b.coupling.terms.len()],
            rows: Axis::default(),
            cols: Axis::default(),
            cells: BTreeMap::new(),
        }
    }
    fn add(&mut self, poses: &[Pose], m: Measurement, axes: &Projection, rng: &mut Shuffle) {
        let log = m.log_mass;
        self.lowest_log_mass = self.lowest_log_mass.min(log);
        let alpha = self.total.add(log);
        self.support += 1;
        self.counts[poses.len()].add(log);
        for (model, counts) in &mut self.model_counts {
            counts[poses.iter().filter(|p| p.model == *model).count()].add(log);
        }
        for (mean, x) in self.expectations.iter_mut().zip(m.features) {
            *mean += alpha * (x - *mean);
        }
        let q: BTreeMap<_, _> = poses.iter().map(|p| (p.id.as_str(), p)).collect();
        for (id, v) in &mut self.variables {
            let model = if let Some(&p) = q.get(id.as_str()) {
                v.present.add(log);
                v.coordinates.entry(p.clone()).or_default().add(log);
                p.model.as_str()
            } else {
                "<absent>"
            };
            v.variants.get_mut(model).unwrap().add(log);
        }
        let i = self.rows.index(&axes.left, &q);
        let j = self.cols.index(&axes.right, &q);
        let cell = self.cells.entry((i, j)).or_default();
        let replace = cell.mass.add(log);
        if !axes.marginalized.is_empty() && rng.unit() < replace {
            cell.extension = axes
                .marginalized
                .iter()
                .filter_map(|k| q.get(k.as_str()).copied().cloned())
                .collect();
        }
    }
    fn finish(mut self, engine: &mut Engine) -> Search<Vec<Pose>> {
        if self.support == 0 {
            return Err(engine.empty());
        }
        let z = &self.total;
        let log_z = z.peak + z.sum.ln();
        ensure(log_z.is_finite(), "log Z 超出数值范围")?;
        ensure(
            (self.lowest_log_mass - z.peak).exp() / z.sum > 0.,
            "正质量布局概率下溢，请检查温度与权重的数值范围",
        )?;
        let left_rows = self.rows.poses();
        let right_columns = self.cols.poses();
        let mut edges = Vec::with_capacity(self.cells.len());
        for (&(i, j), cell) in &self.cells {
            let p = cell.mass.fraction(z);
            ensure(p > 0., "联合概率下溢，无法保留完整正质量支撑")?;
            edges.push((i, j, p));
        }
        let demand = &engine.model.config.demand;
        let spatial = joint::solve(
            left_rows.len(),
            right_columns.len(),
            &edges,
            &demand.numerics,
        )?;
        let pair = spatial.draw(engine.rng.unit(), engine.rng.unit());
        let (i, j) = (pair.row, pair.col);
        let mut picked = left_rows[i].clone();
        picked.extend_from_slice(&right_columns[j]);
        picked.append(&mut self.cells.get_mut(&(i, j)).unwrap().extension);
        let mut presence = Values::new();
        let mut variants = BTreeMap::new();
        let mut coordinates = BTreeMap::new();
        for (id, v) in self.variables {
            presence.insert(id.clone(), v.present.fraction(z));
            variants.insert(
                id.clone(),
                v.variants
                    .into_iter()
                    .map(|(k, w)| (k, w.fraction(z)))
                    .collect(),
            );
            coordinates.insert(
                id,
                v.coordinates
                    .into_iter()
                    .map(|(pose, w)| PoseMass {
                        pose,
                        probability: w.fraction(z),
                    })
                    .collect(),
            );
        }
        let dist = |v: Vec<Mass>| v.iter().map(|w| w.fraction(z)).collect::<Vec<_>>();
        let projection = engine.model.projection.clone();
        engine.log.posterior = Some(Distribution {
            support: self.support,
            log_z,
            presence,
            variants,
            coordinates,
            counts: dist(self.counts),
            model_counts: self
                .model_counts
                .into_iter()
                .map(|(k, v)| (k, dist(v)))
                .collect(),
            expected_features: engine.model.features(&self.expectations),
            spatial_kernel: spatial.stats.clone(),
            projection: projection.clone(),
            matrices: Some(Box::new(Matrices {
                network: demand.network.expand()?,
                feature_columns: engine
                    .model
                    .config
                    .terms
                    .iter()
                    .map(|term| term.id.clone())
                    .collect(),
                projection,
                spatial,
                left_rows,
                right_columns,
                selected: [i, j],
            })),
        });
        engine.log.distribution = "EXACT";
        Ok(picked)
    }
}

impl Engine<'_> {
    pub(super) fn exact(&mut self) -> Search<Vec<Pose>> {
        let mut items: Vec<_> = self.check.b.instances.iter().collect();
        items.sort_by_key(|i| {
            (
                i.support.is_some(),
                !i.mandatory(),
                self.domains[&i.id].len(),
            )
        });
        let mut sum = Sum::new(self);
        let n = items.len();
        let mut next = vec![0; n];
        let mut prefix = Vec::with_capacity(n);
        let mut lengths = vec![0; n];
        let mut level = 0;
        loop {
            prefix.truncate(lengths[level]);
            let item = items[level];
            let size = self.domains[&item.id].len() + usize::from(!item.mandatory());
            if next[level] == size {
                if level == 0 {
                    break;
                }
                next[level] = 0;
                level -= 1;
                continue;
            }
            self.tick()?;
            let state = next[level];
            next[level] += 1;
            if let Some(p) = self.pose(&item.id, state) {
                prefix.push(p)
            }
            if level + 1 == n {
                if let Some(m) = self.measure(&prefix)? {
                    sum.add(&prefix, m, &self.model.projection, &mut self.rng)
                }
            } else if let Err(issue) = self.check.assemble(&prefix, true) {
                self.fail(issue);
            } else {
                level += 1;
                lengths[level] = prefix.len();
            }
        }
        sum.finish(self)
    }
}
