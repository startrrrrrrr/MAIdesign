//! Only pair selection mutates a job. A pending swap suspends every layout operation.
use crate::{
    Error, Result, ensure, hash, json,
    pair::{JSON_LIMIT, Pair},
    read, schematic,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Source {
    path: PathBuf,
    sha256: String,
}
impl Source {
    fn from_path(path: &Path, max: usize) -> Result<Self> {
        let path = path.canonicalize()?;
        let sha256 = hash(&read(&path, max)?);
        Ok(Self { path, sha256 })
    }
    fn load(&self, max: usize) -> Result<Vec<u8>> {
        let bytes = read(&self.path, max).map_err(|e| Error::stale(e.message))?;
        if hash(&bytes) != self.sha256 {
            return Err(Error::stale(format!(
                "原文件已改变 {}",
                self.path.display()
            )));
        }
        Ok(bytes)
    }
}
#[derive(Default, Serialize, Deserialize, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
struct Selection {
    building: Option<Source>,
    regions: Option<Source>,
    #[serde(default)]
    legacy: bool,
}
impl Selection {
    fn open(&self) -> Result<Pair> {
        let (Some(a), Some(b)) = (&self.building, &self.regions) else {
            return Err(Error::need("请选择同一稿的两个文件"));
        };
        Pair::parse(
            &a.load(schematic::LIMIT)?,
            &b.load(JSON_LIMIT)?,
            self.legacy,
        )
    }
}
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct State {
    schema: String,
    confirmed: Option<Selection>,
    pending: Option<Selection>,
}

pub struct Job {
    path: PathBuf,
    state: State,
    _lock: File,
}
impl Job {
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(".mai.lock"))?;
        lock.try_lock()
            .map_err(|_| Error::stale("作业正在被其他进程使用"))?;
        let path = dir.join("mai-pair.json");
        let state = if path.try_exists()? {
            let s: State = json(&read(&path, 1 << 20)?)?;
            ensure(s.schema == "mai.pair.v1", "作业版本不支持")?;
            s
        } else {
            State {
                schema: "mai.pair.v1".into(),
                confirmed: None,
                pending: None,
            }
        };
        Ok(Self {
            path,
            state,
            _lock: lock,
        })
    }
    pub fn current(&self) -> Result<Pair> {
        if self.state.pending.is_some() {
            return Err(Error::need("有待确认的双文件，请补选或撤回"));
        }
        let selection = self
            .state
            .confirmed
            .as_ref()
            .ok_or_else(|| Error::need("还没有确认建筑"))?;
        let current: State = read(&self.path, 1 << 20)
            .and_then(|bytes| json(&bytes))
            .map_err(|e| Error::stale(format!("作业状态无法读取 {}", e.message)))?;
        if current != self.state {
            return Err(Error::stale("作业配对状态已更改"));
        }
        selection.open()
    }
    pub fn select(
        &mut self,
        building: Option<&Path>,
        regions: Option<&Path>,
        cancel: bool,
        confirm_legacy: bool,
    ) -> Result<Pair> {
        if cancel {
            ensure(
                building.is_none() && regions.is_none() && !confirm_legacy,
                "撤回和选择不能同时执行",
            )?;
            self.state.pending = None;
            self.save()?;
            return self.current();
        }
        if building.is_none() && regions.is_none() && !confirm_legacy {
            return self.current();
        }
        // Reset only the selected sides. A missing/invalid replacement must not re-enable the old scene.
        let mut next = self.state.pending.take().unwrap_or_default();
        if building.is_some() {
            next.building = None
        }
        if regions.is_some() {
            next.regions = None
        }
        next.legacy = false;
        self.state.pending = Some(next.clone());
        self.save()?;
        if let Some(path) = building {
            next.building = Some(Source::from_path(path, schematic::LIMIT)?)
        }
        if let Some(path) = regions {
            next.regions = Some(Source::from_path(path, JSON_LIMIT)?)
        }
        self.state.pending = Some(next.clone());
        self.save()?;
        next.legacy = confirm_legacy;
        let pair = next.open()?;
        if !pair.proof.reverse_bound && !confirm_legacy {
            return Err(Error::need(
                "旧稿缺少反向绑定，核实来源后用 --confirm-legacy 确认",
            ));
        }
        self.state.confirmed = Some(next);
        self.state.pending = None;
        self.save()?;
        Ok(pair)
    }
    fn save(&self) -> Result<()> {
        let mut temp = NamedTempFile::new_in(self.path.parent().unwrap())?;
        temp.write_all(&serde_json::to_vec_pretty(&self.state)?)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path)
            .map_err(|e| Error::input(e.to_string()))?;
        Ok(())
    }
}
