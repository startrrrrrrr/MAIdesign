mod aesthetic;
mod atlas;
mod base;
mod bedside;
mod codecs;
mod contract;
mod daylight;
mod decor;
mod demo;
mod digest;
mod dot;
mod furniture;
mod geometry;
mod harness;
mod io_guard;
mod layout;
mod library;
mod light;
mod media;
mod nbt;
mod pair;
mod rugs;
mod scenes;
mod schem;
mod scoring;
mod solid;
mod space;
mod style;
mod view;
mod wireframe;

use clap::{Parser, Subcommand};
use contract::{Shell, read_json, validate};
use schem::{Grid, air, solid};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub type P = [i32; 3];
pub type B = [i32; 6];
pub type Res<T> = Result<T, String>;
pub fn inside(b: B, p: P) -> bool {
    (0..3).all(|i| b[i] <= p[i] && p[i] <= b[i + 3])
}

#[derive(Parser)]
#[command(
    name = "MAIdesign",
    version,
    about = "Generate zone-centred interiors and audit the summed lighting field of SVoxel v1 structures."
)]
struct App {
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Dot workflow. Only finish may publish a single reviewed .schem.
    Dot(dot::Job),
    /// Import a matching SVoxel WB building and regions file, in either order.
    Pair(pair::Args),
    /// Search the furniture library or inspect a public native model.
    Library(library::Cli),
    /// Generate an isolated two-storey test input, finish it and verify replay.
    Demo {
        #[arg(long)]
        out: PathBuf,
    },
    /// Inspect a structure, inferred rooms and available anchors without writing.
    Inspect {
        #[arg(long)]
        structure: PathBuf,
        #[arg(long)]
        design: Option<PathBuf>,
    },
    /// Generate only the interior stage.
    Interior {
        #[command(flatten)]
        args: Generate,
    },
    /// Solve lighting against an existing interior stage.
    Lighting {
        #[command(flatten)]
        args: Generate,
        #[arg(long)]
        interior: PathBuf,
    },
    /// Check both patches and produce final.schem in a fresh directory.
    Compose {
        #[command(flatten)]
        args: Generate,
        #[arg(long)]
        interior: PathBuf,
        #[arg(long)]
        lighting: PathBuf,
    },
    /// Generate both stages and compose a new schematic.
    Run {
        #[command(flatten)]
        args: Generate,
    },
    /// Independently reload input and compare a complete run with deterministic replay.
    Verify {
        #[arg(long)]
        structure: PathBuf,
        #[arg(long)]
        result: PathBuf,
    },
}
#[derive(clap::Args)]
struct Generate {
    #[arg(long)]
    structure: PathBuf,
    #[arg(long)]
    design: Option<PathBuf>,
    #[arg(long)]
    out: PathBuf,
}
#[derive(Deserialize, Serialize, Debug)]
#[serde(default, deny_unknown_fields)]
struct Design {
    furniture_preferences: scoring::Config,
    quality: Option<style::Quality>,
    layout_seed: u64,
    immersive_media: bool,
    building_type: String,
    rooms: Vec<layout::RoomSpec>,
    lighting: light::Limits,
}
impl Default for Design {
    fn default() -> Self {
        Self {
            furniture_preferences: scoring::Config::default(),
            quality: None,
            layout_seed: 0,
            immersive_media: true,
            building_type: "residential".into(),
            rooms: vec![],
            lighting: light::Limits::default(),
        }
    }
}
fn config(p: Option<&Path>) -> Res<Design> {
    let d: Design = if let Some(path) = p {
        serde_json::from_value(read_json(path)?).map_err(|e| format!("invalid design: {e}"))?
    } else {
        Design::default()
    };
    d.furniture_preferences.check()?;
    d.lighting.check()?;
    Ok(d)
}
fn fresh(dir: &Path) -> Res<()> {
    if dir.exists()
        && fs::read_dir(dir)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
    {
        return Err(format!(
            "choose an empty output directory: {}",
            dir.display()
        ));
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())
}
fn save(path: &Path, data: &[u8]) -> Res<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(data).map_err(|e| e.to_string())
}
fn save_json(dir: &Path, name: &str, v: &Value) -> Res<()> {
    let mut buf = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    buf.push(b'\n');
    save(&dir.join(name), &buf)
}
fn check_artifact(dir: &Path, name: &str, expected: &Value) -> Res<()> {
    let raw = io_guard::read_file_bounded(&dir.join(name), 128 << 20, name)?;
    let mut replay = serde_json::to_vec_pretty(expected).map_err(|e| e.to_string())?;
    replay.push(b'\n');
    if raw != replay {
        return Err(format!("deterministic replay mismatch {name}"));
    }
    Ok(())
}
fn apply(s: &Shell, patches: &[(&str, &Value)]) -> Res<Grid> {
    let mut g = s.grid.clone();
    let mut writes = BTreeMap::new();
    for &(owner, patch) in patches {
        validate("patch", patch)?;
        if owner == "interior" {
            media::validate(s, patch)?
        }
        if patch["owner"] != owner
            || patch["base_hash"] != s.manifest["base_hash"]
            || patch["build_id"] != s.manifest["build_id"]
            || patch["target_region"] != s.manifest["bounds"]
            || patch["conflict_policy"] != "fail"
            || patch["preconditions"] != s.patch(owner, vec![])["preconditions"]
        {
            return Err(format!("{owner} snapshot or preconditions mismatch"));
        }
        for (index, op) in patch["operations"].as_array().unwrap().iter().enumerate() {
            let p: P = serde_json::from_value(op["position"].clone()).map_err(|e| e.to_string())?;
            let error = |why: &str| format!("{owner}[{index}] @ {p:?} {why}");
            if let Some((other, i)) = writes.insert(p, (owner, index)) {
                return Err(error(&format!("conflict with {other}[{i}]")));
            }
            if !s.writable(p) || !s.clearance(p) || !air(g.get(p)) {
                return Err(error(
                    "protected, opening, occupied or outside reserved space",
                ));
            }
            let fixture = owner == "lighting";
            let kind = if fixture {
                "fixture_mount"
            } else {
                "furniture_zone"
            };
            let expected_op = if fixture {
                "place_fixture"
            } else {
                "place_furniture"
            };
            let anchor = s
                .anchors
                .iter()
                .find(|a| op["anchor_id"] == a.anchor_id && a.kind == kind)
                .ok_or_else(|| error("undeclared anchor"))?;
            if op["kind"] != expected_op
                || op["metadata"]["offset"] != json!(layout::delta(p, anchor.position))
            {
                return Err(error("kind or offset mismatch"));
            }
            let support = [p[0], p[1] + if fixture { 1 } else { -1 }, p[2]];
            let supported = if !fixture
                && op["block"]
                    .as_str()
                    .is_some_and(|b| b.starts_with("immersive_furniture:"))
            {
                true // full model and proxy support was reconstructed above
            } else if fixture {
                inside(g.b, support) && solid(s.grid.get(support))
            } else {
                style::supported(s, &g, p, op)?
            };
            if !supported {
                return Err(error("unsupported"));
            }
            let block = op["block"].as_str().ok_or_else(|| error("missing block"))?;
            if g.mask.contains(&p) && !block.starts_with(media::PROXY) {
                return Err(error("overlapping model volume"));
            }
            if block.starts_with("immersive_furniture:furniture_entity[") && !fixture {
                media::embed(&mut g, p, op)?
            } else if block.len() > 1024
                || !(block.starts_with("minecraft:")
                    || (!fixture && style::known_mod(block))
                    || !fixture && block.starts_with("immersive_furniture:furniture_proxy["))
                || air(block)
            {
                return Err(error("invalid block"));
            }
            g.put(p, block)?;
            if !fixture && aesthetic::is_doll(block) {
                g.entity(p, block.split('[').next().unwrap(), BTreeMap::new())?;
            }
            let id = match block.split('[').next().unwrap() {
                "cobblemon:pc" if block.contains("part=bottom") => Some("cobblemon:pc"),
                "cobblemon:healing_machine" => Some("cobblemon:healing_machine"),
                "minecraft:white_bed" => Some("minecraft:bed"),
                "minecraft:barrel" => Some("minecraft:barrel"),
                "minecraft:furnace" => Some("minecraft:furnace"),
                "minecraft:lectern" => Some("minecraft:lectern"),
                _ => None,
            };
            if let Some(id) = id {
                g.entity(p, id, BTreeMap::new())?
            }
        }
        // Register devices after both halves of any PC have been checked.
        if owner == "interior" {
            for op in patch["operations"].as_array().ok_or("missing operations")? {
                if !aesthetic::primary(op)
                    && let Some(item) = geometry::actual(op)?
                {
                    if item.cells().iter().any(|&v| !style::known_mod(g.get(v))) {
                        return Err(format!("incomplete device at {:?}", item.p));
                    }
                    g.mask.add(geometry::Shape::new(item)?)?;
                }
            }
        }
    }
    Ok(g)
}
enum Mode<'a> {
    Interior,
    Lighting(&'a Path),
    Compose(&'a Path, &'a Path),
    Run,
    Verify,
}
fn finish(input: &Path, d: &Design, out: &Path, mode: Mode) -> Res<Value> {
    finish_shell(&Shell::load(input)?, d, out, mode)
}
fn finish_shell(s: &Shell, d: &Design, out: &Path, mode: Mode) -> Res<Value> {
    let verify = matches!(mode, Mode::Verify);
    if !verify {
        fresh(out)?;
        save_json(out, "design.json", &json!(d))?
    }
    let dir_i = match mode {
        Mode::Run | Mode::Verify => out.join("interior"),
        Mode::Interior => out.to_owned(),
        Mode::Lighting(i) | Mode::Compose(i, _) => i.to_owned(),
    };
    let dir_l = match mode {
        Mode::Run | Mode::Verify => out.join("lighting"),
        Mode::Compose(_, l) => l.to_owned(),
        _ => out.to_owned(),
    };
    let write_i = matches!(mode, Mode::Interior | Mode::Run);
    let write_l = matches!(mode, Mode::Lighting(_) | Mode::Run);
    if matches!(mode, Mode::Run) {
        fresh(&dir_i)?;
        fresh(&dir_l)?
    }
    let rooms = layout::plan(s, &d.building_type, &d.rooms)?;
    let (plan, patch, mut audit) = if let Some(q) = &d.quality {
        if !d.immersive_media || d.lighting.level != 15 {
            return Err(
                "reviewed builds require Immersive Furniture and visible level 15 fixtures".into(),
            );
        }
        furniture::furnish_lit(
            s,
            &rooms,
            &d.building_type,
            d.layout_seed,
            &d.furniture_preferences,
            Some(q),
            &d.lighting,
        )?
    } else {
        if !d.immersive_media {
            return Err(
                "Immersive Furniture is required for every room. Remove the disabled legacy flag."
                    .into(),
            );
        }
        furniture::furnish_lit(
            s,
            &rooms,
            &d.building_type,
            d.layout_seed,
            &d.furniture_preferences,
            None,
            &d.lighting,
        )?
    };
    if d.quality.is_some() {
        audit["style"] = style::intent(&d.building_type)?;
    }
    validate("interior", &plan)?;
    let incoming = if write_i {
        patch.clone()
    } else {
        read_json(&dir_i.join("interior.patch.json"))?
    };
    let grid = apply(s, &[("interior", &incoming)])?;
    if audit["geometry"] != grid.mask.report() {
        return Err("L0 proposed geometry differs from applied master/proxy geometry".into());
    }
    for (name, v) in [
        ("interior_plan.json", &plan),
        ("interior.patch.json", &patch),
        ("interior_audit.json", &audit),
    ] {
        if write_i {
            save_json(&dir_i, name, v)?
        } else {
            check_artifact(&dir_i, name, v)?
        }
    }
    if matches!(mode, Mode::Interior) {
        return Ok(audit);
    }
    let mut limits = d.lighting.clone();
    if d.quality.is_some() {
        limits.neutral = style::neutral(&d.building_type);
    }
    let result = light::solve(s, &grid, &rooms, &limits)?;
    if result.audit["geometry"] != grid.mask.report() {
        return Err("inconsistent lighting geometry".into());
    }
    validate("lighting", &result.plan)?;
    for (name, v) in [
        ("lighting_plan.json", &result.plan),
        ("lighting_audit.json", &result.audit),
        ("illuminance.json", &result.field),
    ] {
        if write_l {
            save_json(&dir_l, name, v)?
        } else {
            check_artifact(&dir_l, name, v)?
        }
    }
    let light_patch = result.patch.ok_or_else(|| {
        let issues=result.audit["violations"].as_array().unwrap();
        let examples=issues.iter().take(3).collect::<Vec<_>>();
        let diagnostic=result.audit["dark_diagnostics"].as_array().and_then(|v|v.first());
        format!("lighting rejected, {} violations. First findings {}. First dark sample and blocking geometry {}. Check glazing, furniture and mount positions.",issues.len(),json!(examples),json!(diagnostic))
    })?;
    let lp = if write_l {
        light_patch.clone()
    } else {
        read_json(&dir_l.join("lighting.patch.json"))?
    };
    let final_grid = apply(s, &[("interior", &incoming), ("lighting", &lp)])?;
    if write_l {
        save_json(&dir_l, "lighting.patch.json", &light_patch)?
    } else {
        check_artifact(&dir_l, "lighting.patch.json", &light_patch)?
    }
    if matches!(mode, Mode::Lighting(_)) {
        return Ok(result.audit);
    }
    if final_grid.mask.report() != grid.mask.report() {
        return Err("geometry changed after composition".into());
    }
    let written = [&incoming, &lp]
        .into_iter()
        .flat_map(|patch| patch["operations"].as_array().unwrap())
        .map(|op| serde_json::from_value::<P>(op["position"].clone()).map_err(|e| e.to_string()))
        .collect::<Res<layout::Cells>>()?;
    if let Some(p) = s
        .grid
        .coords()
        .find(|p| !written.contains(p) && s.grid.get(*p) != final_grid.get(*p))
    {
        return Err(format!("changed block outside verified patch {p:?}"));
    }
    let raw = final_grid.encode()?;
    let mut reread = Grid::load(&raw)?;
    reread.align(s.grid.b)?;
    if reread.encode()? != raw
        || final_grid
            .coords()
            .any(|p| reread.get(p) != final_grid.get(p))
    {
        return Err("final schematic round-trip mismatch".into());
    }
    let replay = apply(s, &[("interior", &patch), ("lighting", &light_patch)])?.encode()?;
    if raw != replay {
        return Err("patch replay mismatch".into());
    }
    let mut manifest = s.meta();
    manifest["schema"] = json!("maidesign.final_manifest.v1");
    manifest["bounds"] = json!(s.grid.b);
    manifest["final_sha256"] = json!(digest::sha256_bytes_hex(&raw));
    manifest["patches"] = json!([patch["patch_id"], light_patch["patch_id"]]);
    let mut report = s.meta();
    report["ok"] = json!(true);
    report["gates"] = json!({"base_hash_match":true,"patch_conflicts":true,"deterministic_replay":true,
        "final_structure_audit":true,"final_interior_audit":audit["ok"],"final_lighting_audit":result.audit["ok"]});
    if s.grid.wb.is_some() {
        // Reaching this point means both patches have replayed exactly,
        // including the full model-coordinate comparison after reloading.
        report["structure_verification"] = json!({
            "source":"svoxel.regions.v1","outside_patch_unchanged":true,
            "checked_coordinates":s.grid.coords().count(),"written":written.len(),
            "round_trip":true,"input_pair":s.manifest["workbench"]["pair_id"]
        });
    }
    report["unassigned_functions"] = audit["unassigned_functions"].clone();
    report["geometry"] = final_grid.mask.report();
    report["gates"]["geometry_consistent"] = json!(true);
    report["rooms"] = json!(rooms.len());
    report["clusters"] = json!(plan["furniture_zones"].as_array().unwrap().len());
    report["daylight"] = result.audit["daylight"].clone();
    report["fixtures"] = result.audit["installed"].clone();
    report["valid_points"] = result.plan["coverage"]["valid_points"].clone();
    report["interior_blocks"] = audit["operations"].clone();
    if let Some(stats) = audit.get("models") {
        report["immersive_models"] = stats.clone();
    }
    if verify {
        if io_guard::read_file_bounded(&out.join("final.schem"), 128 << 20, "final")? != raw {
            return Err("final.schem differs from replay".into());
        }
        check_artifact(out, "final_manifest.json", &manifest)?;
        check_artifact(out, "final_audit.json", &report)?;
    } else {
        save_json(out, "final_manifest.json", &manifest)?;
        save_json(out, "final_audit.json", &report)?;
        save(&out.join("final.schem"), &raw)?;
    }
    Ok(report)
}
fn run() -> Res<Value> {
    match App::parse().command {
        Action::Dot(job) => dot::execute(job),
        Action::Pair(args) => pair::select(args),
        Action::Library(cli) => library::execute(cli),
        Action::Demo { out } => {
            fresh(&out)?;
            let input = out.join("structure");
            let result = out.join("result");
            fresh(&input)?;
            demo::create(&input)?;
            finish(&input, &Design::default(), &result, Mode::Run)?;
            finish(
                &input,
                &config(Some(&result.join("design.json")))?,
                &result,
                Mode::Verify,
            )
        }
        Action::Inspect { structure, design } => {
            let s = Shell::load(&structure)?;
            let d = config(design.as_deref())?;
            let rooms = layout::plan(&s, &d.building_type, &d.rooms)?;
            Ok(
                json!({"ok":true,"structure":s.meta(),"rooms":rooms.iter().map(layout::room_value).collect::<Vec<_>>(),
                "unassigned_functions":layout::missing(&d.building_type,&rooms)?,
                "mounts":s.anchors.iter().filter(|a|a.kind=="fixture_mount").count(),"building_type":d.building_type}),
            )
        }
        Action::Run { args: a } => finish(
            &a.structure,
            &config(a.design.as_deref())?,
            &a.out,
            Mode::Run,
        ),
        Action::Interior { args: a } => finish(
            &a.structure,
            &config(a.design.as_deref())?,
            &a.out,
            Mode::Interior,
        ),
        Action::Lighting { args: a, interior } => finish(
            &a.structure,
            &config(a.design.as_deref())?,
            &a.out,
            Mode::Lighting(&interior),
        ),
        Action::Compose {
            args: a,
            interior,
            lighting,
        } => finish(
            &a.structure,
            &config(a.design.as_deref())?,
            &a.out,
            Mode::Compose(&interior, &lighting),
        ),
        Action::Verify { structure, result } => finish(
            &structure,
            &config(Some(&result.join("design.json")))?,
            &result,
            Mode::Verify,
        ),
    }
}
fn main() {
    #[cfg(all(windows, feature = "viewer"))]
    if std::env::args_os().len() == 1
        && let Ok(exe) = std::env::current_exe()
        && std::process::Command::new(exe.with_file_name("maidesign-viewer.exe"))
            .spawn()
            .is_ok()
    {
        return;
    }
    match run() {
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("{}", json!({"ok":false,"error":e}));
            std::process::exit(2)
        }
    }
}

#[cfg(test)]
mod tests;
