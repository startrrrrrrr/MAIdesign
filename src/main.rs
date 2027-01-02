use clap::{Args, Parser, Subcommand};
use maidesign::{
    Error, Result,
    audit::{self, Audit},
    brief::{Brief, Plan},
    catalog::Catalog,
    job::Job,
    json, read,
    space::Snapshot,
};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};
use tempfile::NamedTempFile;

#[derive(Parser)]
#[command(version, about = "MAI 家具布局与独立验收")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}
#[derive(Args)]
struct Request {
    /// 作业目录
    #[arg(long)]
    job: PathBuf,
    /// 包含耦合规则的 mai.brief.v3 委托
    #[arg(long)]
    brief: PathBuf,
    /// 验收成功时新建计划文件，不覆盖已有文件
    #[arg(long)]
    out: Option<PathBuf>,
}
#[derive(Subcommand)]
enum Command {
    /// 单独求解跨层需求激活矩阵 W
    Activate {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// 选择同一稿的 SVoxel 双文件，可分两次选择，或撤回待选项
    Pair {
        #[arg(long)]
        job: PathBuf,
        #[arg(long)]
        building: Option<PathBuf>,
        #[arg(long)]
        regions: Option<PathBuf>,
        #[arg(long)]
        cancel: bool,
        #[arg(long)]
        confirm_legacy: bool,
    },
    /// 重新校验原件，读取空间快照
    Snapshot {
        #[arg(long)]
        job: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// 查看家具测量契约，可用 --model 查询单件
    Catalog {
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// 独立验收手写坐标或已绑定的计划
    #[command(visible_alias = "check")]
    Audit {
        #[command(flatten)]
        req: Request,
        #[arg(
            long,
            required_unless_present = "placements",
            conflicts_with = "placements"
        )]
        plan: Option<PathBuf>,
        #[arg(long)]
        placements: Option<PathBuf>,
    },
    /// 先求解需求与联合概率，再独立验收
    Solve {
        #[command(flatten)]
        req: Request,
        #[arg(long, default_value_t = 0)]
        seed: u64,
        #[arg(long, default_value_t = 250_000)]
        budget: u64,
        #[arg(long, default_value_t = 100)]
        rounds: u32,
        /// 完整布局检查次数上限，独立终审不受此限
        #[arg(long)]
        check_budget: Option<u64>,
        #[arg(long)]
        timeout_ms: Option<u64>,
        /// 精确模式附带 M、双向条件核、边际分布和索引
        #[arg(long)]
        with_matrices: bool,
    },
}
fn emit(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let mut f = NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut f, value)?;
    writeln!(f)?;
    f.as_file().sync_all()?;
    f.persist_noclobber(path)
        .map_err(|e| Error::input(format!("无法新建 {} {e}", path.display())))?;
    Ok(())
}
fn data(out: Option<PathBuf>, v: Value) -> Result<Value> {
    if let Some(out) = out {
        emit(&out, &v)?;
        Ok(json!({"status":"SAVED","file":out}))
    } else {
        Ok(v)
    }
}
struct Context {
    job: Job,
    snapshot: Snapshot,
    catalog: Catalog,
    brief: Brief,
}
impl Context {
    fn open(req: &Request) -> Result<Self> {
        let job = Job::open(&req.job)?;
        let snapshot = Snapshot::new(job.current()?);
        let brief = json(&read(&req.brief, 8 << 20)?)?;
        Ok(Self {
            job,
            snapshot,
            catalog: Catalog::load()?,
            brief,
        })
    }
    fn finish(&self, req: &Request, plan: &Plan, result: &Audit) -> Result<Value> {
        let mut answer = serde_json::to_value(result)?;
        if result.passed() {
            audit::check_revision(&self.job, &self.snapshot, &req.brief, &self.brief)?;
            if let Some(path) = &req.out {
                emit(path, plan)?;
                answer["file"] = json!(path);
            } else {
                answer["plan"] = json!(plan)
            }
        }
        Ok(answer)
    }
}
fn run(cmd: Command) -> Result<Value> {
    match cmd {
        Command::Activate { input, out } => {
            let d: maidesign::coupling::activation::Demand = json(&read(&input, 8 << 20)?)?;
            data(out, serde_json::to_value(d.solve()?)?)
        }
        Command::Pair {
            job,
            building,
            regions,
            cancel,
            confirm_legacy,
        } => {
            let mut op = Job::open(&job)?;
            let pair = op.select(
                building.as_deref(),
                regions.as_deref(),
                cancel,
                confirm_legacy,
            )?;
            Ok(Snapshot::new(pair).summary())
        }
        Command::Snapshot { job, out } => {
            let op = Job::open(&job)?;
            let s = Snapshot::new(op.current()?);
            data(out, s.describe())
        }
        Command::Catalog { model, out } => {
            let catalog = Catalog::load()?;
            let models = match model {
                Some(key) => json!(catalog.get(&key)?),
                None => json!(catalog.models()),
            };
            data(
                out,
                json!({"schema":"mai.models.v1","catalog_hash":catalog.hash(),"count":catalog.models().len(),"models":models}),
            )
        }
        Command::Solve {
            req,
            seed,
            budget,
            rounds,
            check_budget,
            timeout_ms,
            with_matrices,
        } => {
            let ctx = Context::open(&req)?;
            if with_matrices && ctx.brief.coupling.method != maidesign::coupling::Method::Exact {
                return Err(Error::input(
                    "--with-matrices 只适用于完整求和的 exact 模式",
                ));
            }
            let limit = maidesign::solver::Budget {
                work: budget,
                rounds,
                check_budget,
                timeout_ms,
            };
            let solved =
                maidesign::solver::solve(&ctx.snapshot, &ctx.catalog, &ctx.brief, seed, limit)?;
            if let (Some(plan), Some(check)) = (&solved.plan, solved.audit.as_ref()) {
                let mut result = ctx.finish(&req, plan, check)?;
                if with_matrices {
                    result["matrices"] = serde_json::to_value(
                        solved
                            .trace
                            .posterior
                            .as_ref()
                            .and_then(|d| d.matrices.as_ref()),
                    )?;
                }
                result["trace"] = json!(solved.trace);
                Ok(result)
            } else {
                Ok(serde_json::to_value(solved)?)
            }
        }
        Command::Audit {
            req,
            plan,
            placements,
        } => {
            let ctx = Context::open(&req)?;
            let (s, c, b) = (&ctx.snapshot, &ctx.catalog, &ctx.brief);
            let p = if let Some(file) = plan {
                json(&read(&file, 16 << 20)?)?
            } else {
                let file = placements.ok_or_else(|| Error::need("需要计划或坐标"))?;
                Plan::seal(s, c, b, json(&read(&file, 16 << 20)?)?, None)?
            };
            ctx.finish(&req, &p, &audit::audit(s, c, b, &p)?)
        }
    }
}
fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(v) => {
            let failed = matches!(
                v["status"].as_str(),
                Some(
                    "REJECTED"
                        | "NEEDS_INPUT"
                        | "INVALID_INPUT"
                        | "BUDGET_EXHAUSTED"
                        | "INFEASIBLE"
                        | "ZERO_MASS"
                        | "STALE_BASE"
                )
            );
            if serde_json::to_writer_pretty(std::io::stdout().lock(), &v).is_err() {
                return ExitCode::FAILURE;
            }
            let _ = writeln!(std::io::stdout());
            if failed {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("{}", serde_json::to_string(&e).unwrap());
            if e.status == "BUDGET_EXHAUSTED" {
                ExitCode::FAILURE
            } else {
                ExitCode::from(2)
            }
        }
    }
}
