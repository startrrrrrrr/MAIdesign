//! Dot's public delivery gate. Preview generation and visual judgement stay with Dot.
use crate::{
    Design, Mode, Res, Shell, config, digest::sha256_bytes_hex as hash, finish_shell,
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
pub(crate) fn store(p: &Path, v: &Value) -> Res<()> {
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
    let wb = crate::pair::active(job)?;
    let binding = wb.as_ref().map(|v| &v.proof);
    let key = digest(&json!([
        "mc-look-v3",
        brief,
        d.building_type,
        intent,
        binding
    ]));
    let prompt = format!(
        "先画一张 Minecraft 方块尺度的完整建筑外观设计图，展示体量、入口、屋顶、层高、门窗、庭院与主材关系。主要起居、读写和备餐区安排能看见天空的侧窗，进深大时优先双向采光，结合屋檐遮阳和高窗保护卫浴隐私。建筑用途 {}，风格 {}。{}",
        d.building_type, intent, brief
    );
    let prompt = if let Some(wb) = wb {
        format!(
            "仅按已交接的 WB 原稿复核并绘制外观，保留全部结构、洞口和分区。来源 {}，配对 {}。{prompt}",
            wb.files, wb.proof
        )
    } else {
        prompt
    };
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
fn interiors(
    base: &Path,
    s: &Shell,
    d: &Design,
    ext: &Value,
    recipe: &str,
    wire: &Value,
) -> Res<Request> {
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
            prompt:format!("Minecraft 第 {} 层正俯视内饰设计图，依据 {} 清楚表达实际墙线、门窗、楼梯、功能边界、向心组团、使用面、通道与照度分布。保留板块及子板块，依据门窗和动作顺序安排必需品，再量剩余空间选装饰。装饰无需镜像，照度对称独立验收。依照实际可见天空和窗光进深安排书桌与备餐台，不能用玻璃贴图假造采光。标清茶几整毯、床两侧下床毯和门前垫与其各自锚点。厨房含备餐区不设椅子或餐桌，独立餐厅才设餐椅。卧室含学习区禁放任何沙发，直背椅仅配小书桌。无对应功能时留空。风格 {}。",level+1,json!(description),intent),
            checks:vec!["top_down","matches_shell","matches_exterior","public_private","circulation","furniture_and_lighting","rug_anchors","furniture_scenes","daylight_and_shading"]});
    }
    for (i, r) in rooms.iter().enumerate() {
        let groups = r
            .zones
            .iter()
            .map(|z| json!({"id":z.id,"theme":z.kind,"bedside":d.furniture_preferences.resolve(&d.building_type,z).bed_size.map(crate::bedside::Size::brief),"max_decor":crate::decor::quota(&z.kind,z.cells.len(),crate::style::neutral(&d.building_type)),"required_families":crate::scenes::required(&z.kind),"walkable_percent":crate::scenes::bounds(&z.kind),"bounds":z.b,"furniture":crate::furniture::brief(&z.kind),"minimum_raised_details":crate::scenes::minimum(&z.kind,z.cells.len()),"minimum_floor_pieces":if z.kind=="circulation"{0}else{crate::furniture::quotas(z.cells.len()).0}}))
            .collect::<Vec<_>>();
        let cozy = crate::aesthetic::cozy(&d.building_type, &r.kind);
        let plush = d
            .quality
            .as_ref()
            .is_some_and(|q| q.mods.contains("pokeblocks"))
            && crate::aesthetic::doll_room(&d.building_type, &r.kind, &r.zones[0].kind);
        let scene = match r.kind.as_str() {
            "kitchen" => {
                "烹饪区必须有冰箱、水槽、灶台、操作岛台和备餐柜。冰箱前方逐扇留站位。全厨房无座椅、沙发和餐桌。按窗光与取物、清洗、烹饪路径安排冰箱、水槽、炉灶，不套固定坐标。按烹饪和备餐收纳分区，每个操作岛台放低砧板或烘焙组和较高器皿。另用挂勺、挂杯或备餐柜呼应。"
            }
            "bedroom" => {
                "按本组团 bedside 床型布置。单人床只配左侧或右侧一只床头柜。双人床可配一只或两侧各一只，柜位可错开，床头灯无需相同，可一灯配叠书和茶杯。保留抽屉前的通道与两侧下床毯。卧室含学习区禁止单人或多人沙发，书桌配一把正对桌面的直背椅，留出桌前净空。点缀座钟、叠书、相片、折毯和花器。"
            }
            "living" | "lounge" => {
                "沙发只在休憩主组团，在沙发边、矮柜和墙上分层布置相框、书册、茶杯和花器。"
            }
            "bath" => {
                "洗面柜和防滑垫、坐便器、收纳台配一种适合净空的淋浴或浴缸。按门口隐私、墙面、干湿间隔与使用面推导相对位置。多间卫浴分别设计，避免只旋转同一套格局。结合镜面、浴巾、香皂和卷巾。"
            }
            "dining" => {
                "围桌对坐，同一餐桌摆低餐盘配较高茶点、水果或细颈瓶。餐边柜或墙上另配餐具。"
            }
            "study" | "reading" | "work" => {
                "只安排书桌与配套直背椅、书架和文具，保留安静的工作面。"
            }
            _ => "按本组团可用家具清单选物，禁止跨区借家具补面积。",
        };
        let fabric = if cozy && r.kind != "bedroom" {
            "用奶油色软垫、暖木、局部格纹与搭毯呼应，近景安排花器、书册或茶杯。"
        } else if cozy {
            "用暖木与奶油色床品，局部格纹和织物呼应。"
        } else {
            "按用途保持克制，保留操作面和有功能的物品，避免堆放居家装饰。"
        };
        let figures = if plush {
            "按清单目标摆 1 至 3 件普通尺寸 PokeBlocks 玩偶。卧室优先用床头软枕，其余分散到独立的双格陈列矮柜或收纳柜，正面朝向活动区。无安全位置时少放。"
        } else if cozy && matches!(r.kind.as_str(), "living" | "lounge" | "bedroom") {
            "如选择布偶主题，只在稳固柜面摆一件沉浸家具布偶。"
        } else {
            "本板块不放玩偶。"
        };
        let mut checks = vec![
            "rug_anchors",
            "entry_sequence",
            "decor_by_function",
            "furniture_scenes",
            "surface_compositions",
            "zone_essentials",
            "walkable_range",
            "window_and_door_clearance",
            "clear_window_sightlines",
            "each_item_accessible",
            "storage_off_aisles",
            "decor_visible_from_walkway",
            "daylight_and_shading",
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
                "plant_variety",
                "selective_accents",
                "four_layers",
                "three_plant_levels",
                "no_rainbow_flowers",
                "tabletop_free",
                "odd_grouping",
            ]);
        }
        if r.kind == "bedroom" {
            checks.push("desk_chair_pair");
            if r.zones.iter().any(|z| z.kind == "sleep") {
                checks.push("bedside_by_bed_size");
            }
        }
        if r.kind == "kitchen" {
            checks.push("no_kitchen_seating");
            checks.push("fridge_access");
        }
        if r.zones
            .iter()
            .any(|z| crate::scenes::meal(&z.kind).is_some())
        {
            checks.extend(["paired_food_surface", "separate_food_display"]);
        }
        if r.kind == "bath" {
            checks.push("wet_dry_layout");
        }
        if plush {
            checks.push("doll_support");
        }
        let owner = d
            .furniture_preferences
            .owners
            .get(&r.id)
            .map_or("", |p| p.description.as_str());
        checks.push("matches_room_owner");
        checks.push("distinct_room_furniture");
        frames.push(Frame{slot:format!("room-{:03}",i+1),
            prompt:format!("{owner} 先读主人设定，同组桌椅成套，同栋不同房间分别选不同款的桌、椅和床。单独画一张 Minecraft 板块内部人视设计图，房间 {}，组团 {}。家具、地毯、壁饰和小摆件全部采用 Immersive Furniture。体现 {}，保留窗前、中心锚点和使用面。以素净大面衬托局部焦点，展示台面、壁饰、绿植、吊灯和合适的功能设施。普通板块基底、主题、点缀按60/30/10，地沉墙明顶轻。{scene}{fabric}{figures}先定板块与子板块，再排必需品，最后在余位选装饰。按 fit、admission 和承托面调整，不套模板。整段空墙可考虑壁炉或景缸，单格可放乐器或盆栽，空台面按用途选积木、卷巾或文具。柜位、窗帘、台面陈设可错落。挂画优先平视高度，高挂须在高柜上方，吊植让开预留灯位及其下一格。按 space_intent 的窗前净空、入口、通往各门的路线和活动区组织。柜体优先背靠实墙，避开窗和主通道。逐件标明可走到的使用面或接近位置，挂画、花艺和摆件要能从可达站位看到。同一板块最多选一个合适的专题主景，也可留空。鱼缸、壁炉、乐器、玩具等按场景选用，禁止堆齐。高柜旁用中高植株和矮柜形成起伏，相邻房间变换叶形、花器和吊植。每张台面留净至少四成。只按已有家具和门洞铺毯，不补无归属的毯。门垫顺门宽，水槽和设备垫只在正面。推门见焦点，通行绕开视锥，普通组团主件占地30%到45%，遵守各组团可通行面积区间。窗帘与侧滑门只靠真实洞口旁的实墙。书桌和操作面优先侧采光，避免高柜挡窗或电视正对亮窗。高低轮廓、桌面花艺、落地植物和顶面垂藤，桌面至少留40%净空。点缀色两至三处呼应。过渡空间保持通畅。",layout::room_value(r),json!(groups),intent),
            checks});
    }
    if !wire.is_null() {
        for f in frames.iter_mut().filter(|f| f.slot.starts_with("floor-")) {
            f.checks.push("wireframe_matches_shell");
            f.prompt.push_str("核对 SVoxel 1.0.0 线框与实墙、檐口、开口和楼层的对应位置。结合结构验证遮挡、通行和采光。");
        }
    }
    let stamp = digest(&json!([
        "mc-interior-v2",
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
    let layout = layout::plan(s, &d.building_type, &d.rooms)?;
    d.furniture_preferences.check_beds(&layout)?;
    let thresholds = crate::rugs::thresholds(s, &layout, d.quality.as_ref().map(|q| q.entry));
    for r in &layout {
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
        let finishes = crate::aesthetic::finishes(s, r, &d.building_type)?;
        rooms.push(json!({"daylight":crate::daylight::survey(s,r,&layout),"palette":finishes,"room":layout::room_value(r),"free_floor_cells":r.cells,"openings_and_stairs":edges,
            "clusters":r.zones.iter().map(|z|json!({"id":z.id,"theme":z.kind,"space_intent":crate::space::plan(s,z,d.quality.as_ref().map(|q|q.entry)),"furniture_scene":crate::scenes::selection(&d.building_type,r,z,d.quality.as_ref(),&d.furniture_preferences.resolve(&d.building_type,z)),"threshold_mats":thresholds.get(z),"bounds":z.b,"center_xz_twice":layout::center(z.b)})).collect::<Vec<_>>()}));
    }
    Ok(
        json!({"reserved_lamp_clearance":crate::light::reserved(s,&layout,&d.lighting)?,"unavailable_thresholds":thresholds.skipped,"furniture_catalog":crate::media::catalog(),"frame":s.meta(),"rooms":rooms,"client":d.quality,"style":style::intent(&d.building_type)?,"lighting":d.lighting}),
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
fn artifact(path: &Path, raw: &[u8], previous: &Path, check: bool, report: &Value) -> Res<()> {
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
        let journal = previous.with_file_name("pending_delivery.json");
        let pending = json!({"output":path,"sha256":hash(raw),"report_sha256":digest(report)});
        if exists && read_json(&journal).is_ok_and(|saved| saved == pending) && read(path)? == raw {
            return Ok(());
        }
        if exists {
            let prior =
                read_json(previous).map_err(|_| "refusing to overwrite an unrelated file")?;
            if prior["output"] != json!(path) || prior["sha256"] != hash(&read(path)?) {
                return Err("existing schematic was changed or belongs to a different job".into());
            }
        }
        store(&journal, &pending)?;
        atomic(path, raw, exists)?;
    }
    if read(path)? != raw {
        return Err("output readback failed".into());
    }
    Ok(())
}

// Each Dot job samples one seed before the first interior review. It is
// pinned through every later planning, finish and read-only check step.
fn resolve_seed(d: &mut Design, base: &Path, create: bool) -> Res<()> {
    if d.layout_seed != 0 {
        return Ok(());
    }
    let file = base.join("layout_seed.json");
    if create && !file.try_exists().map_err(io)? {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?;
        let seed = crate::scenes::rank(now.as_nanos() as u64, &base.to_string_lossy()).max(1);
        atomic(&file, seed.to_string().as_bytes(), false)?;
    }
    d.layout_seed = read_json(&file)?
        .as_u64()
        .filter(|v| *v != 0)
        .ok_or("invalid saved layout seed")?;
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
        return Err("Dot requires immersive_media=true and immersive_furniture in quality.mods for all rooms".into());
    }
    if matches!(args.phase, Phase::Brief | Phase::Plan) {
        crate::media::preflight()?;
    }
    if args.exterior && args.phase != Phase::Review {
        return Err("--exterior applies to review only".into());
    }
    let rules = crate::harness::location()?;
    crate::harness::enforce(&rules, &d)?;
    if args.phase == Phase::Brief {
        let path = job.join("brief.md");
        let old = read(&path)?;
        let updated = crate::harness::enrich(
            &rules,
            &d.building_type,
            std::str::from_utf8(&old).map_err(|e| e.to_string())?,
        )?;
        if old != updated.as_bytes() {
            if read(&path)? != old {
                return Err("brief.md changed during preparation".into());
            }
            atomic(&path, updated.as_bytes(), true)?;
        }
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
    let wb = crate::pair::active(&job)?;
    let binding = wb
        .as_ref()
        .map(|v| json!({"files":v.files,"proof":v.proof}));
    let paired = wb.is_some();
    let recipe_hash = if let Some(pair) = &binding {
        digest(pair)
    } else {
        hash(&read(&recipe)?)
    };
    let exe = if let Some(exe) = args.svoxel {
        exe
    } else {
        std::env::current_exe()
            .map_err(io)?
            .with_file_name(format!("svoxel{}", std::env::consts::EXE_SUFFIX))
    };
    let frame = if paired {
        crate::wireframe::Input::Plain
    } else {
        crate::wireframe::Input::read(&job)?
    };
    let frame_id = frame.identity();
    let mut identity = json!([ext.stamp, approved, recipe_hash]);
    if !frame_id.is_null() {
        identity.as_array_mut().unwrap().push(frame_id.clone());
    }
    let home = base.join(digest(&identity));
    let structure = home.join("structure");
    let runtime = base.join("svoxel");
    if args.phase == Phase::Shell && !home.exists() {
        let stage = tempfile::tempdir_in(&base).map_err(io)?;
        if let Some(wb) = &wb {
            let rooms = layout::plan(&wb.shell, &d.building_type, &d.rooms)?;
            let entry = d.quality.as_ref().unwrap().entry;
            if !style::stand(&wb.shell.grid, entry) {
                return Err(format!("WB invalid entry {entry:?}"));
            }
            store(
                &stage.path().join("rooms.json"),
                &json!(rooms.iter().map(layout::room_value).collect::<Vec<_>>()),
            )?;
            store(&stage.path().join("stamp.json"), binding.as_ref().unwrap())?;
        } else {
            let effective = frame.prepare(&recipe, stage.path())?;
            let dir = stage.path().join("structure");
            run_svoxel(
                &exe,
                &runtime,
                &["structure", "generate"],
                &effective,
                Some(&dir),
            )?;
            run_svoxel(&exe, &runtime, &["contract", "validate"], &dir, None)?;
            run_svoxel(&exe, &runtime, &["structure", "audit"], &dir, None)?;
            let shell = Shell::load(&dir)?;
            let mut stamp = snapshot(&dir)?;
            if !frame_id.is_null() {
                stamp["wireframe"] = frame.verify(stage.path(), &shell.grid)?;
                fs::remove_file(&effective).map_err(io)?;
            }
            if hash(&read(&recipe)?) != recipe_hash
                || (!paired && crate::wireframe::Input::read(&job)?.identity() != frame_id)
            {
                return Err("recipe or wireframe changed during build".into());
            }
            store(&stage.path().join("stamp.json"), &stamp)?;
        }
        fs::rename(stage.path(), &home).map_err(io)?;
    }
    if !home.is_dir() {
        return Err(
            "recipe, wireframe or exterior changed. Run the shell phase before planning interiors"
                .into(),
        );
    }
    let s = if let Some(wb) = wb {
        wb.shell
    } else {
        Shell::load(&structure)?
    };
    let wire = frame.verify(&home, &s.grid)?;
    let stamped = || -> Res<Value> {
        let current = crate::pair::active(&job)?.map(|v| json!({"files":v.files,"proof":v.proof}));
        if current != binding {
            return Err("WB selection changed".into());
        }
        if let Some(pair) = current {
            return Ok(pair);
        }
        let mut v = snapshot(&structure)?;
        if !wire.is_null() {
            v["wireframe"] = wire.clone();
        }
        Ok(v)
    };
    if stamped()? != read_json(&home.join("stamp.json"))? {
        return Err("structure or wireframe changed outside SVoxel".into());
    }
    let structure_link = binding
        .as_ref()
        .map_or_else(|| json!(structure), |p| p["files"].clone());
    if args.phase == Phase::Shell {
        if paired {
            return Ok(
                json!({"structure":structure_link,"workbench":binding,"frame":s.meta(),"rooms":read_json(&home.join("rooms.json"))?,"next":"Verify WB uses, entry and mods, then plan. Leave design.rooms empty."}),
            );
        }
        return Ok(
            json!({"structure":structure,"frame":s.meta(),"wireframe":wire,"wireframe_directory":if home.join("wireframe").is_dir() {Some(home.join("wireframe"))}else{None},"next":"Read the shell. Complete design.json in manifest coordinates, then run plan."}),
        );
    }
    let source_config = json!(d);
    let mut d = d;
    resolve_seed(&mut d, &base, args.phase == Phase::Plan)?;
    let planned = layout::plan(&s, &d.building_type, &d.rooms)?;
    d.furniture_preferences
        .personalize(&planned, &d.building_type, d.layout_seed)?;
    let design_key = if wire.is_null() {
        recipe_hash.clone()
    } else {
        digest(&json!([recipe_hash, wire]))
    };
    let library =
        crate::library::prepare(&job, &base, &s, &d, &design_key, args.phase == Phase::Plan)?;
    d.furniture_preferences
        .allocate(&planned, &d.building_type, d.layout_seed)?;
    let request_key = digest(&json!([
        design_key,
        library,
        d.furniture_preferences.owners,
        d.furniture_preferences.picks
    ]));
    let mut req = interiors(&art, &s, &d, &approved, &request_key, &wire)?;
    req.context = geometry(&s, &d)?;
    req.context["library"] = library.clone();
    req.context["geometry_policy"] = crate::geometry::policy();
    req.context["community_geometry"] = crate::library::render();
    if !wire.is_null() {
        req.context["wireframe"] = wire.clone();
    }
    req.context["layout_seed"] = json!(d.layout_seed);
    req.context["room_owners"] = json!(d.furniture_preferences.owners);
    req.context["room_model_picks"] = json!(d.furniture_preferences.picks);
    req.context["workbench"] = json!(binding);
    if args.phase == Phase::Plan {
        let mut v = req.save()?;
        store(
            &req.dir.join("room_owners.json"),
            &json!(d.furniture_preferences.owners),
        )?;
        v["structure"] = structure_link;

        return Ok(v);
    }
    if read_json(&req.dir.join("room_owners.json"))? != json!(d.furniture_preferences.owners) {
        return Err("room_owners.json changed, regenerate plan and review".into());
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
    if output.parent() == Some(job.as_path())
        && output
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("SVoxel_curves.schem"))
    {
        return Err("SVoxel_curves.schem is reserved for wireframe input".into());
    }
    if output.starts_with(&base) || output.starts_with(&art) {
        return Err("choose a delivery path outside working files".into());
    }
    if let Some(pair) = &binding {
        if pair["files"]["building"] == json!(output) || pair["files"]["regions"] == json!(output) {
            return Err("WB originals cannot be used as output".into());
        }
    } else {
        run_svoxel(&exe, &runtime, &["contract", "validate"], &structure, None)?;
        run_svoxel(&exe, &runtime, &["structure", "audit"], &structure, None)?;
    }
    let temp = tempfile::tempdir_in(&base).map_err(io)?;
    let result = temp.path().join("result");
    // The staging directory is always temporary. Keep one bounded,
    // non-authoritative explanation of a rejected lighting solution.
    let mut report = finish_shell(&s, &d, &result, Mode::Run).map_err(|why|{
        if args.phase!=Phase::Finish{return why;}
        let Ok(audit)=read_json(&result.join("lighting/lighting_audit.json")) else{return why;};
        if audit["ok"]!=false{return why;}
        let file=base.join("last_lighting_failure.json");
        let record=json!({"schema":"maidesign.lighting_failure.v1","accepted":false,"request":req.stamp,
            "base_hash":audit["base_hash"],"tool_version":env!("CARGO_PKG_VERSION"),"geometry":audit["geometry"],
            "limits":audit["limits"],"gates":audit["gates"],"candidates":audit["candidates"],"fixed_mount_conflicts":audit["fixed_mount_conflicts"],
            "dark_diagnostics":audit["dark_diagnostics"],
            "first_violations":audit["violations"].as_array().map(|v|&v[..v.len().min(64)])});
        match store(&file,&record) {
            Ok(())=>format!("{why} Diagnostics saved to {}",file.display()),
            Err(err)=>format!("{why} Could not save diagnostics: {err}"),
        }
    })?;
    let verified = finish_shell(&s, &d, &result, Mode::Verify)?;
    if verified != report {
        return Err("stage replay changed".into());
    }
    let raw = read(&result.join("final.schem"))?;
    let finish_checks = style::audit(&s, &d, &result, &raw)?;
    let mut latest = vec![];
    let mut fresh = config(Some(&job.join("design.json")))?;
    let source_changed = json!(fresh) != source_config;
    resolve_seed(&mut fresh, &base, false)?;
    if ext.inspect(false, &mut latest)? != approved
        || req.inspect(false, &mut latest)? != reviewed
        || (!paired && recipe_hash != hash(&read(&recipe)?))
        || exterior(&job, &art, &d)?.stamp != ext.stamp
        || source_changed
        || json!(fresh) != json!(d)
        || (!paired && crate::wireframe::Input::read(&job)?.identity() != frame_id)
        || frame.verify(&home, &s.grid)? != wire
        || stamped()? != read_json(&home.join("stamp.json"))?
    {
        return Err("inputs changed during verification".into());
    }
    crate::library::verify(&job, &base, &d, &design_key, &library)?;
    report["library"] = library.clone();
    report["room_owners"] = json!(d.furniture_preferences.owners);
    report["room_model_picks"] = json!(d.furniture_preferences.picks);
    report["community_furniture"] = crate::library::placements(&result)?;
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
    if let Some(pair) = &binding {
        report["workbench"] = pair.clone();
        report["structure_scope"] = json!(
            "validated WB pair and unchanged blocks outside patch, no legacy structure audit"
        );
    } else {
        report["recipe_sha256"] = json!(recipe_hash);
    }
    if !wire.is_null() {
        report["wireframe"] = wire;
    }
    report["layout_seed"] = json!(d.layout_seed);
    // Bind the exact approved files and protected inputs. A comparison can
    // change selection preferences and mounting resources, never the limits.
    let mut policy = json!(d);
    policy["library_policy"] = crate::library::policy_key(&job)?;
    // A change in bed capacity is a different brief, never a styling gain.
    policy["bed_sizes"] = policy["furniture_preferences"]["bed_sizes"].clone();
    for k in ["layout_seed", "furniture_preferences"] {
        policy.as_object_mut().unwrap().remove(k);
    }
    for k in ["mount_pitch", "expand_mounts", "budget"] {
        policy["lighting"].as_object_mut().unwrap().remove(k);
    }
    let proof = |request: &Request| -> Res<Value> {
        let bytes = read(&request.dir.join("review.json"))?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let expected = if request.stamp == ext.stamp {
            &approved
        } else {
            &reviewed
        };
        if value != *expected {
            return Err("review changed before receipt".into());
        }
        Ok(json!({"request_id":request.stamp,"sha256":hash(&bytes)}))
    };
    report["harness"] = json!({"building_type":d.building_type,"policy_sha256":digest(&policy),
        "design_sha256":hash(&read(&job.join("design.json"))?),
        "brief_sha256":hash(&read(&job.join("brief.md"))?),
        "exterior":proof(&ext)?,"interiors":proof(&req)?});
    report["atlas"] = crate::atlas::publish(&s, &d, &result, &base, &report, check)?;
    if check {
        let prior = read_json(&receipt)?;
        if prior != report {
            let key = report
                .as_object()
                .unwrap()
                .keys()
                .find(|k| prior[*k] != report[*k])
                .map(String::as_str)
                .unwrap_or("unexpected field");
            return Err(format!("delivery receipt mismatch: {key}"));
        }
    }
    artifact(&output, &raw, &receipt, check, &report)?;
    if !check {
        store(&receipt, &report)?;
        let journal = base.join("pending_delivery.json");
        if journal.is_file() {
            fs::remove_file(journal).map_err(io)?;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recover_only_a_matching_journal_after_publication() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("sentinel.schem");
        let receipt = dir.path().join("accepted.json");
        let report = json!({"test":"job-a"});
        let raw = b"receipt-interruption-sentinel";
        fs::write(&output, raw).unwrap();
        assert!(artifact(&output, raw, &receipt, false, &report).is_err());
        fs::remove_file(&output).unwrap();
        artifact(&output, raw, &receipt, false, &report).unwrap();
        assert!(artifact(&output, raw, &receipt, false, &json!({"test":"job-b"})).is_err());
        artifact(&output, raw, &receipt, false, &report).unwrap();
        fs::write(&output, b"manual change").unwrap();
        assert!(artifact(&output, raw, &receipt, false, &report).is_err());
        assert_eq!(fs::read(output).unwrap(), b"manual change");
    }
}
