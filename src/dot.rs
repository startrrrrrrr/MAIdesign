//! Dot's public delivery gate. Preview generation and visual judgement stay with Dot.
use crate::{
    Design, Mode, Res, Shell, config, digest::sha256_bytes_hex as hash, finish,
    io_guard::read_file_bounded, layout, read_json, style,
};
use clap::{Args, ValueEnum};
use image::{GenericImageView, ImageReader};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum Phase {
    Brief,
    Shell,
    Plan,
    Review,
    Finish,
    Check,
}
#[derive(Args)]
pub struct Job {
    #[arg(value_enum)]
    pub phase: Phase,
    #[arg(long)]
    pub job: PathBuf,
    #[arg(long)]
    pub out: Option<PathBuf>,
    #[arg(long)]
    pub svoxel: Option<PathBuf>,
    /// Refresh the exterior review template even if this job already has an approval.
    #[arg(long)]
    pub exterior: bool,
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}
fn digest(v: &Value) -> String {
    hash(&serde_json::to_vec(v).expect("JSON value"))
}
fn read(p: &Path) -> Res<Vec<u8>> {
    read_file_bounded(p, 128 << 20, &p.display().to_string())
}
fn atomic(p: &Path, bytes: &[u8], replace: bool) -> Res<()> {
    let parent = p.parent().ok_or("missing output parent")?;
    fs::create_dir_all(parent).map_err(io)?;
    let mut t = NamedTempFile::new_in(parent).map_err(io)?;
    t.write_all(bytes).map_err(io)?;
    t.as_file().sync_all().map_err(io)?;
    if replace {
        t.persist(p)
    } else {
        t.persist_noclobber(p)
    }
    .map_err(|e| e.to_string())?;
    Ok(())
}
fn store(p: &Path, v: &Value) -> Res<()> {
    atomic(
        p,
        &serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?,
        true,
    )
}
fn run_svoxel(
    exe: &Path,
    data: &Path,
    args: &[&str],
    input: &Path,
    output: Option<&Path>,
) -> Res<()> {
    let mut cmd = Command::new(exe);
    cmd.env("SVOXEL_NO_AUTO_MC_JAR", "1")
        .env("SVOXEL_DATA_DIR", data)
        .args(args)
        .arg(input);
    if let Some(dir) = output {
        cmd.arg("--out").arg(dir).arg("--no-gpu");
    }
    let result = cmd
        .arg("--json")
        .output()
        .map_err(|e| format!("SVoxel {}: {e}", exe.display()))?;
    let parsed = serde_json::from_slice::<Value>(&result.stdout).unwrap_or(Value::Null);
    if !result.status.success() || parsed["ok"] != true {
        let text = format!(
            "{} {}",
            String::from_utf8_lossy(&result.stderr),
            String::from_utf8_lossy(&result.stdout)
        );
        return Err(format!(
            "SVoxel {} failed: {}",
            args.join(" "),
            text.chars().take(1800).collect::<String>()
        ));
    }
    Ok(())
}

struct Frame {
    slot: String,
    prompt: String,
    checks: Vec<&'static str>,
}
struct Request {
    frames: Vec<Frame>,
    dir: PathBuf,
    stamp: String,
    context: Value,
}
impl Request {
    fn new(base: &Path, stamp: String, frames: Vec<Frame>) -> Self {
        let stamp = digest(&json!([
            stamp,
            frames
                .iter()
                .map(|f| json!([f.slot, f.prompt, f.checks]))
                .collect::<Vec<_>>()
        ]));
        Self {
            frames,
            dir: base.join(&stamp),
            stamp,
            context: Value::Null,
        }
    }
    fn descriptor(&self) -> Value {
        let mut entries = vec![];
        for frame in &self.frames {
            entries.push(json!({"slot":frame.slot,"file":format!("{}.png",frame.slot),"prompt":frame.prompt,"review_checks":frame.checks}))
        }
        json!({"id":self.stamp,"directory":self.dir,"required":entries,"review":"review.json","floor_and_room_geometry":self.context})
    }
    fn save(&self) -> Res<Value> {
        let v = self.descriptor();
        store(&self.dir.join("requests.json"), &v)?;
        Ok(v)
    }
    fn inspect(&self, draft: bool, seen: &mut Vec<(String, Vec<u8>)>) -> Res<Value> {
        let saved = read_json(&self.dir.join("requests.json")).map_err(|_| {
            format!(
                "missing drawing request {}. Run brief or plan first",
                self.dir.display()
            )
        })?;
        if saved["id"] != self.stamp
            || saved["required"] != self.descriptor()["required"]
            || saved["floor_and_room_geometry"] != self.context
        {
            return Err("drawing request changed. Refresh brief or plan".into());
        }
        let mut reviews = vec![];
        let mut errors = vec![];
        for f in &self.frames {
            let path = self.dir.join(format!("{}.png", f.slot));
            let (sha, thumb) = match image_id(&path) {
                Ok(t) => t,
                Err(e) => {
                    errors.push(format!("{}: {e}", f.slot));
                    continue;
                }
            };
            for (prev, data) in seen.iter() {
                let diff = thumb
                    .iter()
                    .zip(data)
                    .map(|(a, b)| a.abs_diff(*b) as u64)
                    .sum::<u64>();
                if diff < thumb.len() as u64 {
                    errors.push(format!("duplicate views {} / {}", prev, f.slot))
                }
            }
            seen.push((f.slot.clone(), thumb));
            let checks = f
                .checks
                .iter()
                .map(|&k| (k.into(), Value::Bool(false)))
                .collect::<serde_json::Map<_, _>>();
            let mut item = json!({"slot":f.slot,"sha256":sha,"checks":checks,"observations":""});
            if f.checks.contains(&"color_area") {
                item["color_grid"] = json!(vec![".........."; 10]);
            }
            reviews.push(item);
        }
        if !errors.is_empty() {
            return Err(format!(
                "view gate {}: {}",
                self.dir.display(),
                errors.join(" | ")
            ));
        }
        let template = json!({"request_id":self.stamp,"views":reviews});
        if draft {
            let path = self.dir.join("review.template.json");
            store(&path, &template)?;
            return Ok(
                json!({"draft":path,"next":"Visually review each image, record specific observations, save as review.json. Do not auto-approve."}),
            );
        }
        if read_json(&self.dir.join("review.template.json"))? != template {
            return Err("images changed. Run review again and visually recheck each image".into());
        }
        let doc = read_json(&self.dir.join("review.json"))?;
        let rows = doc["views"]
            .as_array()
            .ok_or("missing visual review rows")?;
        if doc["request_id"] != self.stamp || rows.len() != reviews.len() {
            return Err("outdated or incomplete review".into());
        }
        let mut notes = std::collections::BTreeSet::new();
        for r in &reviews {
            let row = rows
                .iter()
                .find(|q| q["slot"] == r["slot"])
                .ok_or_else(|| format!("missing review for {}", r["slot"]))?;
            if r.get("color_grid").is_some() {
                crate::aesthetic::review_grid(row)?;
            }
            let note = row["observations"].as_str().unwrap_or("").trim();
            if row["sha256"] != r["sha256"]
                || note.is_empty()
                || !notes.insert(note)
                || r["checks"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .any(|k| row["checks"][k] != true)
            {
                return Err(format!(
                    "{} image changed, missing distinct observations or visual check failed",
                    r["slot"]
                ));
            }
        }
        Ok(doc)
    }
}
fn image_id(p: &Path) -> Res<(String, Vec<u8>)> {
    let bytes = read_file_bounded(p, 40 << 20, &p.display().to_string())?;
    let mut reader = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(io)?;
    if reader.format() != Some(image::ImageFormat::Png) {
        return Err("submit one PNG per slot".into());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let im = reader
        .decode()
        .map_err(|e| format!("image decode failed {e}"))?;
    let (w, h) = im.dimensions();
    if w < 512 || h < 512 {
        return Err("use at least 512 pixels on each side for visual review".into());
    }
    let sample = im
        .resize_exact(48, 48, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let mut rgb = Vec::new();
    for px in sample.pixels() {
        for c in &px.0[..3] {
            rgb.push((u16::from(*c) * u16::from(px.0[3]) / 255) as u8)
        }
    }
    if rgb.as_chunks::<3>().0.iter().all(|c| c == &rgb[..3]) {
        return Err("blank or transparent image".into());
    }
    Ok((hash(&bytes), rgb))
}
fn exterior(job: &Path, base: &Path, d: &Design) -> Res<Request> {
    let brief = String::from_utf8(read(&job.join("brief.md"))?).map_err(|e| e.to_string())?;
    if brief.trim().is_empty() {
        return Err("brief.md is empty".into());
    }
    let intent = style::intent(&d.building_type)?;
    let key = digest(&json!(["mc-look-v1", brief, d.building_type, intent]));
    let prompt = format!(
        "先画一张 Minecraft 方块尺度的完整建筑外观设计图，展示体量、入口、屋顶、层高、门窗、庭院与主材关系。建筑用途 {}，风格 {}。{}",
        d.building_type, intent, brief
    );
    Ok(Request::new(
        base,
        key,
        vec![Frame {
            slot: "exterior".into(),
            prompt,
            checks: vec![
                "minecraft_scale",
                "whole_building",
                "entrance_windows_roof",
                "type_and_palette",
            ],
        }],
    ))
}
fn interiors(base: &Path, s: &Shell, d: &Design, ext: &Value, recipe: &str) -> Res<Request> {
    let rooms = layout::plan(s, &d.building_type, &d.rooms)?;
    let missing = layout::missing(&d.building_type, &rooms)?;
    if !missing.is_empty() {
        return Err(format!("unassigned building functions: {missing:?}"));
    }
    let intent = style::intent(&d.building_type)?;
    if rooms.iter().any(|r| r.level > 0) {
        for r in &rooms {
            if (r.kind == "bedroom" && r.level == 0)
                || (r.level > 0 && matches!(r.kind.as_str(), "living" | "reception"))
            {
                return Err(format!(
                    "{} conflicts with public/private floor assignment",
                    r.id
                ));
            }
        }
    }
    let mut frames = vec![];
    for level in rooms
        .iter()
        .map(|r| r.level)
        .collect::<std::collections::BTreeSet<_>>()
    {
        let description = rooms
            .iter()
            .filter(|r| r.level == level)
            .map(layout::room_value)
            .collect::<Vec<_>>();
        frames.push(Frame{slot:format!("floor-{:02}",level+1),
            prompt:format!("Minecraft 第 {} 层正俯视内饰设计图，依据 {} 清楚表达实际墙线、门窗、楼梯、功能边界、向心组团、使用面、通道与对称灯位。风格 {}。",level+1,json!(description),intent),
            checks:vec!["top_down","matches_shell","matches_exterior","public_private","circulation","furniture_and_lighting"]});
    }
    for (i, r) in rooms.iter().enumerate() {
        let groups = r
            .zones
            .iter()
            .map(|z| json!({"theme":z.kind,"bounds":z.b,"furniture":crate::furniture::brief(&z.kind),"minimum_floor_pieces":if z.kind=="circulation"{0}else{crate::furniture::quotas(z.cells.len()).0}}))
            .collect::<Vec<_>>();
        let mut checks = vec![
            "room_identity",
            "matches_shell",
            "anchor_and_space",
            "quiet_surfaces",
            "layered_detail",
            "immersive_only",
            "no_dead_space",
            "mod_functions",
            "warmth_and_materials",
            "doorway_focus",
            "clear_view_cone",
        ];
        if r.kind != "passage" {
            checks.extend([
                "color_area",
                "two_woods_max",
                "accent_echoes",
                "high_mid_low",
                "four_layers",
                "three_plant_levels",
                "no_rainbow_flowers",
                "tabletop_free",
                "odd_grouping",
                "doll_support",
            ]);
        }
        frames.push(Frame{slot:format!("room-{:03}",i+1),
            prompt:format!("单独画一张 Minecraft 板块内部人视设计图，房间 {}，组团 {}。家具、地毯、壁饰和小摆件全部采用 Immersive Furniture。体现 {}，保留窗前、中心锚点和使用面。以素净大面衬托局部焦点，展示台面、壁饰、绿植、吊灯和合适的功能设施。普通板块基底、主题、点缀按60/30/10，地沉墙明顶轻。地毯向心围合，推门见焦点，通行绕开视锥，主件占地30%到45%。高低轮廓、桌面花艺、落地植物和顶面垂藤，桌面至少留40%净空。点缀色两至三处呼应。过渡空间保持通畅。",layout::room_value(r),json!(groups),intent),
            checks});
    }
    let stamp = digest(&json!([
        "mc-interior-v1",
        s.manifest["base_hash"],
        recipe,
        ext,
        d,
        env!("CARGO_PKG_VERSION")
    ]));
    Ok(Request::new(base, stamp, frames))
}

// Export only measured geometry for the illustrator. No furniture is placed here.
fn geometry(s: &Shell, d: &Design) -> Res<Value> {
    let mut rooms = vec![];
    for r in layout::plan(s, &d.building_type, &d.rooms)? {
        let [x, y, z, u, top, w] = r.b;
        let mut edges = std::collections::BTreeMap::new();
        for j in y..=top {
            for i in x - 1..=u + 1 {
                for k in z - 1..=w + 1 {
                    let p = [i, j, k];
                    let block = s.grid.get(p);
                    if ["glass", "_door[", "_stairs[", "trapdoor["]
                        .iter()
                        .any(|t| block.contains(t))
                    {
                        edges.entry(block).or_insert_with(Vec::new).push(p);
                    }
                }
            }
        }
        let finishes = crate::aesthetic::finishes(s, &r, &d.building_type)?;
        rooms.push(json!({"palette":finishes,"room":layout::room_value(&r),"free_floor_cells":r.cells,"openings_and_stairs":edges,
            "clusters":r.zones.iter().map(|z|json!({"id":z.id,"theme":z.kind,"bounds":z.b,"center_xz_twice":layout::center(z.b)})).collect::<Vec<_>>()}));
    }
    Ok(
        json!({"furniture_catalog":crate::media::catalog(),"frame":s.meta(),"rooms":rooms,"client":d.quality,"style":style::intent(&d.building_type)?,"lighting":d.lighting}),
    )
}

fn snapshot(dir: &Path) -> Res<Value> {
    let mut id = json!({});
    for f in [
        "structure.schem",
        "structure_manifest.json",
        "structure_audit.json",
    ] {
        id[f] = json!(hash(&read(&dir.join(f))?))
    }
    Ok(id)
}
fn artifact(path: &Path, raw: &[u8], previous: &Path, check: bool) -> Res<()> {
    if path.extension().and_then(|v| v.to_str()) != Some("schem") {
        return Err("output must be one .schem".into());
    }
    if path.is_symlink() {
        return Err("cannot publish to a symbolic link".into());
    }
    if check {
        if read(path)? != raw {
            return Err("delivered schematic differs from verified replay".into());
        }
    } else {
        let exists = path.try_exists().map_err(io)?;
        if exists {
            let prior =
                read_json(previous).map_err(|_| "refusing to overwrite an unrelated file")?;
            if prior["output"] != json!(path) || prior["sha256"] != hash(&read(path)?) {
                return Err("existing schematic was changed or belongs to a different job".into());
            }
        }
        atomic(path, raw, exists)?;
    }
    if read(path)? != raw {
        return Err("output readback failed".into());
    }
    Ok(())
}

pub fn execute(args: Job) -> Res<Value> {
    let job = args.job.canonicalize().map_err(io)?;
    let base = job.join(".maidesign");
    fs::create_dir_all(&base).map_err(io)?;
    let d = config(Some(&job.join("design.json")))?;
    if d.quality.is_none() {
        return Err("design.json needs quality.entry (standing coordinate) and quality.mods (confirmed mod namespaces)".into());
    }
    if !d.immersive_media
        || !d
            .quality
            .as_ref()
            .unwrap()
            .mods
            .contains("immersive_furniture")
    {
        return Err("0.3 requires immersive_media=true and immersive_furniture in quality.mods for all rooms".into());
    }
    if matches!(args.phase, Phase::Brief | Phase::Plan) {
        crate::media::preflight()?;
    }
    if args.exterior && args.phase != Phase::Review {
        return Err("--exterior applies to review only".into());
    }
    let art = job.join("views");
    let ext = exterior(&job, &art, &d)?;
    if args.phase == Phase::Brief {
        return ext.save();
    }
    let mut seen = vec![];
    if args.phase == Phase::Review && (args.exterior || !ext.dir.join("review.json").is_file()) {
        return ext.inspect(true, &mut seen);
    }
    let approved = ext.inspect(false, &mut seen)?;
    let recipe = job.join("recipe.json");
    let recipe_hash = hash(&read(&recipe)?);
    let exe = if let Some(exe) = args.svoxel {
        exe
    } else {
        std::env::current_exe()
            .map_err(io)?
            .with_file_name(format!("svoxel{}", std::env::consts::EXE_SUFFIX))
    };
    let identity = json!([ext.stamp, approved, recipe_hash]);
    let home = base.join(digest(&identity));
    let structure = home.join("structure");
    let runtime = base.join("svoxel");
    if args.phase == Phase::Shell && !home.exists() {
        if read_json(&recipe)?["schema"] != "svoxel.recipe.v1" {
            return Err("expected svoxel.recipe.v1".into());
        }
        let stage = tempfile::tempdir_in(&base).map_err(io)?;
        let dir = stage.path().join("structure");
        run_svoxel(
            &exe,
            &runtime,
            &["structure", "generate"],
            &recipe,
            Some(&dir),
        )?;
        run_svoxel(&exe, &runtime, &["contract", "validate"], &dir, None)?;
        run_svoxel(&exe, &runtime, &["structure", "audit"], &dir, None)?;
        Shell::load(&dir)?;
        if hash(&read(&recipe)?) != recipe_hash {
            return Err("recipe changed during build".into());
        }
        store(&stage.path().join("stamp.json"), &snapshot(&dir)?)?;
        fs::rename(stage.path(), &home).map_err(io)?;
    }
    if !home.is_dir() {
        return Err(
            "recipe or exterior changed. Run the shell phase before planning interiors".into(),
        );
    }
    if snapshot(&structure)? != read_json(&home.join("stamp.json"))? {
        return Err("structure changed outside SVoxel".into());
    }
    let s = Shell::load(&structure)?;
    if args.phase == Phase::Shell {
        return Ok(
            json!({"structure":structure,"frame":s.meta(),"next":"Read the shell. Complete design.json in manifest coordinates, then run plan."}),
        );
    }
    let mut req = interiors(&art, &s, &d, &approved, &recipe_hash)?;
    req.context = geometry(&s, &d)?;
    if args.phase == Phase::Plan {
        let mut v = req.save()?;
        v["structure"] = json!(structure);

        return Ok(v);
    }
    if args.phase == Phase::Review {
        return req.inspect(true, &mut seen);
    }
    let reviewed = req.inspect(false, &mut seen)?;
    let output =
        std::path::absolute(args.out.ok_or("--out FILE.schem is required")?).map_err(io)?;
    if output.extension().and_then(|v| v.to_str()) != Some("schem") {
        return Err("choose one .schem file".into());
    }
    let parent = output.parent().ok_or("missing output directory")?;
    if args.phase == Phase::Finish {
        fs::create_dir_all(parent).map_err(io)?;
    }
    let output = parent
        .canonicalize()
        .map_err(io)?
        .join(output.file_name().ok_or("missing file name")?);
    if output.starts_with(&base) || output.starts_with(&art) {
        return Err("choose a delivery path outside working files".into());
    }
    run_svoxel(&exe, &runtime, &["contract", "validate"], &structure, None)?;
    run_svoxel(&exe, &runtime, &["structure", "audit"], &structure, None)?;
    let temp = tempfile::tempdir_in(&base).map_err(io)?;
    let result = temp.path().join("result");
    let mut report = finish(&structure, &d, &result, Mode::Run)?;
    let verified = finish(&structure, &d, &result, Mode::Verify)?;
    if verified != report {
        return Err("stage replay changed".into());
    }
    let raw = read(&result.join("final.schem"))?;
    let finish_checks = style::audit(&s, &d, &result, &raw)?;
    let mut latest = vec![];
    if ext.inspect(false, &mut latest)? != approved
        || req.inspect(false, &mut latest)? != reviewed
        || recipe_hash != hash(&read(&recipe)?)
        || exterior(&job, &art, &d)?.stamp != ext.stamp
        || json!(config(Some(&job.join("design.json")))?) != json!(d)
        || snapshot(&structure)? != read_json(&home.join("stamp.json"))?
    {
        return Err("inputs changed during verification".into());
    }
    let receipt = base.join("accepted.json");
    let check = args.phase == Phase::Check;
    report["tool_version"] = json!(env!("CARGO_PKG_VERSION"));
    report["acceptance"] = finish_checks;
    report["acceptance"]["visual_area_samples"] = json!(
        reviewed["views"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r.get("color_grid").is_some())
            .map(crate::aesthetic::review_grid)
            .collect::<Res<Vec<_>>>()?
    );
    report["views"] = json!({"exterior":digest(&approved),"interiors":digest(&reviewed),"required":seen.len(),"reviewer":"Dot"});
    report["output"] = json!(output);
    report["sha256"] = json!(hash(&raw));
    report["recipe_sha256"] = json!(recipe_hash);
    if check {
        let prior = read_json(&receipt)?;
        for k in [
            "tool_version",
            "base_hash",
            "views",
            "output",
            "sha256",
            "recipe_sha256",
        ] {
            if prior[k] != report[k] {
                return Err(format!("delivery receipt mismatch: {k}"));
            }
        }
    }
    artifact(&output, &raw, &receipt, check)?;
    if !check {
        store(&receipt, &report)?
    }
    Ok(report)
}
