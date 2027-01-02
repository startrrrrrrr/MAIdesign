//! Sparse positive support of M. Forbidden rows/columns are absent from the
//! iteration. A maps column probabilities to rows, B maps rows to columns.
use super::activation::Numerics;
use crate::{Error, Result, ensure};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct KernelStats {
    pub rows: usize,
    pub cols: usize,
    pub support: usize,
    pub components: usize,
    pub iterations: u32,
    pub converged: bool,
    pub residual: f64,
    pub marginal_tv: f64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub row: usize,
    pub col: usize,
    pub mass: f64,
    pub row_given_col: f64,
    pub col_given_row: f64,
}
#[derive(Clone, Debug, Serialize)]
pub struct Joint {
    pub stats: KernelStats,
    pub rows: Vec<f64>,
    pub cols: Vec<f64>,
    pub entries: Vec<Entry>,
    pub iterate_rows: Vec<f64>,
    pub iterate_cols: Vec<f64>,
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i]
    }
    i
}
fn tv(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f64>() * 0.5
}
pub fn normalize(log_weights: &[f64]) -> Result<Vec<f64>> {
    ensure(
        log_weights.iter().all(|v| v.is_finite()),
        "联合对数权重非有限数",
    )?;
    let max = log_weights
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    if !max.is_finite() {
        return Err(Error::new("EMPTY_SUPPORT", "没有正概率的联合状态"));
    }
    let mut p: Vec<_> = log_weights.iter().map(|v| (v - max).exp()).collect();
    let sum: f64 = p.iter().sum();
    for v in &mut p {
        *v /= sum
    }
    Ok(p)
}
/// The inputs may include parallel edges. Collapse them before normalizing
/// the conditional kernels, keeping sparse zero rows and columns as zeros.
pub fn solve(
    rows: usize,
    cols: usize,
    edges: &[(usize, usize, f64)],
    num: &Numerics,
) -> Result<Joint> {
    num.validate()?;
    let mut cells = std::collections::BTreeMap::new();
    for &(r, c, x) in edges {
        ensure(
            r < rows && c < cols && x >= 0. && x.is_finite(),
            "联合状态索引或质量无效",
        )?;
        if x > 0. {
            *cells.entry((r, c)).or_insert(0.) += x
        }
    }
    let z: f64 = cells.values().sum();
    if z == 0. {
        return Err(Error::new("EMPTY_SUPPORT", "联合分布质量为零"));
    }
    ensure(z.is_finite(), "联合质量溢出")?;
    let mut left = vec![0.; rows];
    let mut right = vec![0.; cols];
    let mut parent: Vec<_> = (0..rows + cols).collect();
    for (&(r, c), &x) in &cells {
        left[r] += x / z;
        right[c] += x / z;
        let a = find(&mut parent, r);
        let b = find(&mut parent, c + rows);
        if a != b {
            parent[a] = b
        }
    }
    let mut entries = Vec::with_capacity(cells.len());
    for ((row, col), x) in cells {
        let mass = x / z;
        ensure(mass > 0., "联合质量超出可表达范围")?;
        entries.push(Entry {
            row,
            col,
            mass,
            row_given_col: mass / right[col],
            col_given_row: mass / left[row],
        })
    }
    // Transfer no mass across disconnected components. Their specified
    // masses come from M, not from a global uniform initialization.
    let mut totals = vec![(0., 0usize, 0usize); parent.len()];
    for (i, &x) in left.iter().enumerate() {
        if x > 0. {
            let t = &mut totals[find(&mut parent, i)];
            t.0 += x;
            t.1 += 1
        }
    }
    for (j, &x) in right.iter().enumerate() {
        if x > 0. {
            totals[find(&mut parent, rows + j)].2 += 1
        }
    }
    let components = totals.iter().filter(|t| t.1 > 0).count();
    let mut u = left.clone();
    let mut v = right.clone();
    for (i, x) in u.iter_mut().enumerate() {
        if *x > 0. {
            let t = totals[find(&mut parent, i)];
            *x = t.0 / t.1 as f64
        }
    }
    for (j, x) in v.iter_mut().enumerate() {
        if *x > 0. {
            let t = totals[find(&mut parent, rows + j)];
            *x = t.0 / t.2 as f64
        }
    }
    let mut av = vec![0.; rows];
    let mut bu = vec![0.; cols];
    for iterations in 0..=num.iterations {
        av.fill(0.);
        bu.fill(0.);
        for e in &entries {
            av[e.row] += e.row_given_col * v[e.col];
            bu[e.col] += e.col_given_row * u[e.row];
        }
        let residual = tv(&av, &u).max(tv(&bu, &v));
        let marginal_tv = tv(&u, &left).max(tv(&v, &right));
        let converged = residual.max(marginal_tv) <= num.tolerance;
        if converged || iterations == num.iterations {
            return Ok(Joint {
                stats: KernelStats {
                    rows,
                    cols,
                    support: entries.len(),
                    components,
                    iterations,
                    converged,
                    residual,
                    marginal_tv,
                },
                // Validate the synchronous dynamics but sample from the known
                // analytic marginals. Never introduce the iteration's tolerance into M.
                rows: left,
                cols: right,
                iterate_rows: u,
                iterate_cols: v,
                entries,
            });
        }
        for (x, y) in u.iter_mut().zip(&av) {
            *x += num.damping * (y - *x)
        }
        for (x, y) in v.iter_mut().zip(&bu) {
            *x += num.damping * (y - *x)
        }
    }
    unreachable!()
}

pub fn sample(weights: impl Iterator<Item = f64>, unit: f64) -> usize {
    let mut p = unit;
    let mut last = None;
    for (i, w) in weights.enumerate() {
        if w <= 0. {
            continue;
        }
        last = Some(i);
        if p < w {
            return i;
        }
        p -= w;
    }
    last.expect("sampling a positive conditional distribution")
}
impl Joint {
    /// A joint draw must retain the condition on the selected row.
    pub fn draw(&self, u: f64, v: f64) -> &Entry {
        let r = sample(self.rows.iter().copied(), u);
        let i = sample(
            self.entries
                .iter()
                .map(|e| if e.row == r { e.col_given_row } else { 0. }),
            v,
        );
        &self.entries[i]
    }
}
