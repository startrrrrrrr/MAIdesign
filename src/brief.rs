//! Explicit user requirements and the versioned hand-off between planning and audit.
use crate::{
    Error, P, Result,
    catalog::{Catalog, Layer},
    ensure, fingerprint, label,
    space::{RegionId, Snapshot},
    valid_point,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const RULES: &str = "mai.rules.v2";
fn yes() -> bool {
    true
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Brief {
    pub schema: String,
    pub revision: u64,
    pub entry: P,
    #[serde(default)]
    pub targets: Vec<P>,
    #[serde(default)]
    pub protected: Vec<P>,
    #[serde(default)]
    pub strict: bool,
    pub instances: Vec<Instance>,
    pub coupling: crate::coupling::Config,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default, rename = "hard_relations")]
    pub relations: Vec<Relation>,
    #[serde(default)]
    pub activities: Vec<Activity>,
    #[serde(default)]
    pub timing: Timing,
}
#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Timing {
    #[default]
    Unknown,
    Exclusive,
    Parallel,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    pub id: String,
    pub blocked: Vec<P>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    pub id: String,
    pub region: RegionId,
    pub zone: String,
    pub models: Vec<String>,
    #[serde(default)]
    pub allowed_facings: Vec<u8>,
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(default)]
    pub lock: Lock,
    #[serde(default)]
    pub support: Option<String>,
    #[serde(default)]
    pub min_seats: usize,
    /// Additional mandatory access and empty cells, local to the anchor and facing.
    #[serde(default)]
    pub approach: Vec<P>,
    #[serde(default)]
    pub clearance: Vec<P>,
}
#[derive(Default, Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub at: Option<P>,
    #[serde(default)]
    pub facing: Option<u8>,
}
impl Instance {
    pub fn mandatory(&self) -> bool {
        self.required || self.lock != Lock::default()
    }
    pub fn permits(&self, p: &Pose) -> bool {
        self.models.contains(&p.model)
            && (self.allowed_facings.is_empty() || self.allowed_facings.contains(&p.facing))
            && self.lock.model.as_ref().is_none_or(|id| *id == p.model)
            && self.lock.at.is_none_or(|v| v == p.at)
            && self.lock.facing.is_none_or(|r| r == p.facing)
    }
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: String,
    pub members: Vec<String>,
    /// A preferred shape in any shared coordinate frame. Translation and rotation are free.
    #[serde(default)]
    pub shape: Vec<Pose>,
    #[serde(default = "yes")]
    pub allow_rearrange: bool,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
pub enum Relation {
    Faces {
        id: String,
        from: String,
        to: String,
    },
    Near {
        id: String,
        a: String,
        b: String,
        max: u32,
    },
    Opposed {
        id: String,
        a: String,
        b: String,
        min_gap: u32,
        max_gap: u32,
    },
    Between {
        id: String,
        item: String,
        a: String,
        b: String,
        min_distance: u32,
    },
}
impl Relation {
    pub fn refs(&self) -> (&str, Vec<&str>) {
        match self {
            Self::Faces { id, from, to } => (id, vec![from, to]),
            Self::Near { id, a, b, .. } | Self::Opposed { id, a, b, .. } => (id, vec![a, b]),
            Self::Between { id, item, a, b, .. } => (id, vec![item, a, b]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pose {
    pub id: String,
    pub model: String,
    pub at: P,
    pub facing: u8,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub schema: String,
    pub rules: String,
    pub base_hash: String,
    pub catalog_hash: String,
    pub brief_hash: String,
    pub revision: u64,
    pub seed: Option<u64>,
    pub placements: Vec<Pose>,
    pub omitted: Vec<String>,
}
impl Plan {
    pub fn seal(
        s: &Snapshot,
        c: &Catalog,
        b: &Brief,
        placements: Vec<Pose>,
        seed: Option<u64>,
    ) -> Result<Self> {
        let placed: HashSet<_> = placements.iter().map(|x| &x.id).collect();
        let omitted = b
            .instances
            .iter()
            .filter(|i| !i.mandatory() && !placed.contains(&i.id))
            .map(|i| i.id.clone())
            .collect();
        Ok(Self {
            schema: "mai.plan.v2".into(),
            rules: RULES.into(),
            base_hash: s.pair().base_hash().into(),
            catalog_hash: c.hash().into(),
            brief_hash: b.hash()?,
            revision: b.revision,
            seed,
            placements,
            omitted,
        })
    }
    pub fn verify(&self, s: &Snapshot, c: &Catalog, b: &Brief) -> Result<()> {
        ensure(self.schema == "mai.plan.v2", "不支持的计划格式")?;
        if self.rules != RULES
            || self.base_hash != s.pair().base_hash()
            || self.catalog_hash != c.hash()
            || self.revision != b.revision
            || self.brief_hash != b.hash()?
        {
            return Err(Error::stale(
                "计划和当前建筑、模型、规则、委托或锁版本不一致",
            ));
        }
        let placed: HashSet<_> = self.placements.iter().map(|x| &x.id).collect();
        let mut expected: Vec<_> = b
            .instances
            .iter()
            .filter(|i| !i.mandatory() && !placed.contains(&i.id))
            .map(|i| i.id.clone())
            .collect();
        let mut omitted = self.omitted.clone();
        expected.sort();
        omitted.sort();
        ensure(omitted == expected, "可选件缺席清单不匹配")
    }
}
impl Brief {
    pub fn hash(&self) -> Result<String> {
        fingerprint(&(self, self.coupling.demand.network.expand()?))
    }
    pub fn validate(&self, s: &Snapshot, c: &Catalog) -> Result<()> {
        s.require_ready()?;
        ensure(
            self.schema == "mai.brief.v2",
            "需要含需求矩阵的 mai.brief.v2",
        )?;
        ensure(!self.instances.is_empty(), "委托没有实例")?;
        let inside = |p: &P| s.grid().index(*p).is_some();
        ensure(
            inside(&self.entry) && self.targets.iter().chain(&self.protected).all(inside),
            "入口、目标或保护格越界",
        )?;
        let mut names = HashSet::new();
        for a in &self.activities {
            ensure(
                label(&a.id)
                    && !matches!(a.id.as_str(), "idle" | "parallel")
                    && names.insert(&a.id)
                    && a.blocked.iter().all(inside),
                "使用场景名称无效、重复或越界",
            )?;
        }
        let mut ids = BTreeMap::new();
        for ins in &self.instances {
            ensure(
                label(&ins.id) && ids.insert(ins.id.as_str(), ins).is_none(),
                "实例标识无效或重复",
            )?;
            ensure(
                s.room(&ins.region).is_some(),
                format!("{} 分区引用无效", ins.id),
            )?;
            ensure(
                !ins.models.is_empty()
                    && ins.models.iter().collect::<HashSet<_>>().len() == ins.models.len(),
                "缺少或重复规格",
            )?;
            ensure(
                c.models().values().any(|m| m.zones.contains(&ins.zone)),
                format!("{} 未知用途 {}", ins.id, ins.zone),
            )?;
            ensure(
                ins.allowed_facings.iter().all(|v| *v < 4)
                    && ins.allowed_facings.iter().collect::<HashSet<_>>().len()
                        == ins.allowed_facings.len(),
                "允许的朝向重复或超界",
            )?;
            for k in &ins.models {
                let model = c.get(k)?;
                ensure(
                    (model.layer == Layer::Tabletop) == ins.support.is_some(),
                    format!("{} 台面件必须指定 support，其他层不能指定", ins.id),
                )?;
            }
            ensure(
                ins.lock
                    .model
                    .as_ref()
                    .is_none_or(|v| ins.models.contains(v))
                    && ins.lock.at.as_ref().is_none_or(inside)
                    && ins.lock.facing.is_none_or(|r| r < 4),
                format!("{} 锁无效", ins.id),
            )?;
            ensure(
                ins.approach
                    .iter()
                    .chain(&ins.clearance)
                    .all(|p| valid_point(*p)),
                "相对坐标越界",
            )?;
        }
        for ins in &self.instances {
            if let Some(k) = &ins.support {
                let parent = ids
                    .get(k.as_str())
                    .ok_or_else(|| Error::input(format!("{} 支撑件不存在", ins.id)))?;
                ensure(
                    parent.support.is_none()
                        && parent.region == ins.region
                        && ins
                            .models
                            .iter()
                            .any(|m| parent.models.iter().any(|a| c.models()[m].on.contains(a))),
                    format!("{} 承托类型不兼容或引用成环", ins.id),
                )?;
            }
        }
        let mut owners = HashSet::new();
        let mut group_ids = HashSet::new();
        for g in &self.groups {
            ensure(
                label(&g.id)
                    && group_ids.insert(&g.id)
                    && !g.members.is_empty()
                    && g.members
                        .iter()
                        .all(|k| ids.contains_key(k.as_str()) && owners.insert(k)),
                "套组重复、空组或成员归属冲突",
            )?;
            ensure(
                g.allow_rearrange || !g.shape.is_empty(),
                "禁止重排时须声明固定的组形",
            )?;
            if !g.shape.is_empty() {
                let mut seen = HashSet::new();
                ensure(
                    g.members.len() == g.shape.len()
                        && g.shape.iter().all(|v| {
                            g.members.contains(&v.id)
                                && seen.insert(&v.id)
                                && ids[v.id.as_str()].models.contains(&v.model)
                                && v.facing < 4
                                && valid_point(v.at)
                        }),
                    "套组原形必须完整且模型合法",
                )?;
            }
        }
        for ins in &self.instances {
            if !owners.contains(&ins.id) {
                ensure(
                    !group_ids.contains(&format!("@{}", ins.id)),
                    "套组名与自动单件套组重名",
                )?;
            }
        }
        let mut rules = HashSet::new();
        for relation in &self.relations {
            let (id, refs) = relation.refs();
            ensure(
                label(id)
                    && rules.insert(id)
                    && refs.iter().collect::<HashSet<_>>().len() == refs.len()
                    && refs.iter().all(|k| ids.contains_key(k)),
                "关系标识或引用无效",
            )?;
            if let Relation::Opposed {
                min_gap, max_gap, ..
            } = relation
            {
                ensure(min_gap <= max_gap, "间距上下界相反")?
            }
        }
        Ok(())
    }
}
