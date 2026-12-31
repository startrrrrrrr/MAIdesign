//! Draw panels from the audited shell and both verified patches. The atlas is
//! disposable job evidence, never part of the delivered schematic.
use crate::{
    Design, P, Res, Shell, aesthetic,
    digest::sha256_bytes_hex as hash,
    io_guard::read_file_bounded,
    layout::{self, Room},
    media, read_json, scenes, schem,
};
use image::{ImageFormat, Rgb, RgbImage};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    io::Cursor,
    path::Path,
};

type Colour = [u8; 3];
const PAPER: Colour = [249, 247, 240];
const INK: Colour = [46, 65, 69];
const FLOOR: Colour = [234, 225, 207];
const WINDOW: Colour = [108, 185, 199];
const DOOR: Colour = [194, 121, 75];
const STAIR: Colour = [139, 147, 136];
const RUG: Colour = [206, 153, 139];
const WOOD: Colour = [148, 96, 64];
const SOFT: Colour = [163, 101, 119];
const SERVICE: Colour = [50, 125, 124];
const LEAF: Colour = [75, 126, 77];
const LIGHT: Colour = [255, 195, 58];
const TRIM: Colour = [94, 88, 141];

fn draw(im: &mut RgbImage, x: u32, y: u32, w: u32, h: u32, c: Colour) {
    for j in y..(y + h).min(im.height()) {
        for i in x..(x + w).min(im.width()) {
            im.put_pixel(i, j, Rgb(c))
        }
    }
}
fn number(im: &mut RgbImage, x: u32, y: u32, n: usize, k: u32) {
    let digits = [
        0x7b6f, 0x2492, 0x73e7, 0x73cf, 0x5bc9, 0x79cf, 0x79ef, 0x7249, 0x7bef, 0x7bcf,
    ];
    let s = n.to_string();
    draw(im, x, y, (s.len() as u32 * 4 + 1) * k, 7 * k, INK);
    for (j, d) in s.bytes().enumerate() {
        for i in 0..15 {
            if digits[(d - b'0') as usize] & (1 << (14 - i)) != 0 {
                draw(
                    im,
                    x + (1 + j as u32 * 4 + i % 3) * k,
                    y + (1 + i / 3) * k,
                    k,
                    k,
                    PAPER,
                );
            }
        }
    }
}
fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn png(im: &RgbImage) -> Res<Vec<u8>> {
    let mut data = Cursor::new(Vec::new());
    im.write_to(&mut data, ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(data.into_inner())
}

struct Sheet {
    x: i32,
    z: i32,
    step: u32,
    im: RgbImage,
}
impl Sheet {
    fn new(s: &Shell, y: i32, rooms: &[&Room]) -> Res<Self> {
        let [a, _, b, c, _, d] = s.grid.b;
        let w = (c - a + 1) as u32;
        let h = (d - b + 1) as u32;
        let step = (1920 / (w.max(h) + 2)).clamp(4, 48);
        if (w.max(h) + 2) > 4096 / step {
            return Err("atlas exceeds 4096 pixels per side".into());
        }
        let mut sheet = Self {
            x: a - 1,
            z: b - 1,
            step,
            im: RgbImage::from_pixel((w + 2) * step, (h + 2) * step, Rgb(PAPER)),
        };
        let inside = rooms
            .iter()
            .flat_map(|r| r.cells.iter().copied())
            .collect::<BTreeSet<_>>();
        for z in b..=d {
            for x in a..=c {
                let [base, low, high] = [-1, 0, 1].map(|dy| s.grid.get([x, y + dy, z]));
                let at = [x, y, z];
                let c = if crate::rugs::door(s, at) || high.contains("_door[") {
                    DOOR
                } else if [low, high].iter().any(|v| v.contains("glass")) {
                    WINDOW
                } else if [base, low].iter().any(|v| v.contains("_stairs[")) {
                    STAIR
                } else if schem::solid(low) || schem::solid(high) {
                    INK
                } else if inside.contains(&at) {
                    FLOOR
                } else if schem::solid(base) {
                    [237, 236, 228]
                } else {
                    continue;
                };
                let (u, v) = sheet.at(at);
                draw(&mut sheet.im, u, v, step - 1, step - 1, c);
                if c == STAIR {
                    for j in 1..=3 {
                        draw(&mut sheet.im, u, v + j * step / 4, step - 1, 1, PAPER)
                    }
                }
            }
        }
        Ok(sheet)
    }
    fn at(&self, [x, _, z]: P) -> (u32, u32) {
        (
            ((x - self.x) as u32) * self.step,
            ((z - self.z) as u32) * self.step,
        )
    }
    fn detail(&mut self, p: P, c: Colour, slot: u32) {
        let (x, y) = self.at(p);
        let t = self.step;
        let w = (t / 3).max(2);
        let x = x + if slot == 0 { t - w } else { 0 };
        let y = y + if slot == 1 { t - w } else { 0 };
        draw(&mut self.im, x, y, w, w, INK);
        draw(&mut self.im, x + 1, y + 1, w - 1, w - 1, c);
    }
    fn furniture(
        &mut self,
        op: &Value,
        labels: &mut BTreeMap<(i32, i32), BTreeSet<String>>,
    ) -> Res<()> {
        let p = aesthetic::position(op)?;
        let block = op["block"].as_str().ok_or("missing plan block")?;
        let mut label = |p: P, name: &str| {
            labels
                .entry((p[0], p[2]))
                .or_default()
                .insert(name.to_owned());
        };
        if !aesthetic::primary(op) {
            if block.starts_with("cobblemon:") && !block.contains("part=top") {
                let (x, y) = self.at(p);
                draw(&mut self.im, x, y, self.step - 1, self.step - 1, SERVICE);
                label(
                    p,
                    if block.starts_with("cobblemon:pc[") {
                        "电脑"
                    } else {
                        "治疗仪"
                    },
                );
            } else if aesthetic::is_doll(block) {
                self.detail(p, SOFT, 1);
                label(p, "玩偶");
            }
            return Ok(());
        }
        let key = aesthetic::key(op);
        let (a, n) = media::model(op)?;
        let c = match scenes::family(key) {
            "seating" | "armchair" | "sofa" | "settee" | "bed" => SOFT,
            "shower" | "wc" | "wash_unit" | "sink" | "fridge" | "oven" | "kit_rack" => SERVICE,
            "plant" | "vine" => LEAF,
            _ => WOOD,
        };
        let name = scenes::tags(key)["label"]
            .as_str()
            .unwrap_or(key)
            .to_owned();
        for cell in a.volume(p, n).into_iter().filter(|v| v[1] == p[1]) {
            label(cell, &name);
            match a.layer.as_str() {
                "ceiling" => self.detail(cell, LEAF, 2),
                "tabletop" | "wall" => self.detail(cell, TRIM, 1),
                _ => {
                    let (x, y) = self.at(cell);
                    let t = self.step;
                    let soft = a.soft(p, n, cell);
                    draw(&mut self.im, x, y, t - 1, t - 1, if soft { RUG } else { c });
                    if !soft && t >= 10 {
                        let (i, j, w, h) = match n {
                            0 => (2, 1, t - 5, 2),
                            1 => (t - 4, 2, 2, t - 5),
                            2 => (2, t - 4, t - 5, 2),
                            _ => (1, 2, 2, t - 5),
                        };
                        draw(&mut self.im, x + i, y + j, w, h, [233, 211, 175]);
                    }
                }
            }
        }
        Ok(())
    }
}

fn heat(f: f64) -> Colour {
    if f < 0.000001 {
        [59, 76, 99]
    } else if f < 0.02 {
        [74, 118, 143]
    } else if f < 0.05 {
        [91, 166, 158]
    } else if f < 0.10 {
        [182, 204, 139]
    } else if f < 0.20 {
        [249, 204, 99]
    } else {
        [230, 139, 62]
    }
}
fn theme(s: &str) -> &str {
    match s {
        "media" => "客厅视听",
        "conversation" => "会客",
        "reading" => "阅读",
        "sleep" => "卧室",
        "study" => "书桌",
        "cooking" => "厨房",
        "prep" => "备餐",
        "dining" => "用餐",
        "wash" => "卫浴",
        "laundry" => "洗衣",
        "counter" => "服务台",
        "care" => "治疗",
        "equipment" => "器械",
        "training" => "训练",
        "conference" => "会议",
        "presentation" => "展示",
        "circulation" => "通道",
        _ => s,
    }
}

// Reuse the final audit. No independent path or sightline calculation in
// the HTML atlas or Windows viewer. Elevated items share clickable cells.
fn access_index(report: &Value, zones: &BTreeSet<&str>, html: &mut String) -> Res<Vec<Value>> {
    let mut picks = vec![];
    html.push_str("<details><summary>逐件通路与视线　坐标按 X、Y、Z 排列</summary><ol>");
    for z in report["acceptance"]["space"]["zones"]
        .as_array()
        .ok_or("missing space audit")?
    {
        if !zones.contains(z["zone"].as_str().ok_or("missing zone")?) {
            continue;
        }
        let views = z["L1"]["visible_decor"]
            .as_array()
            .ok_or("missing observations")?;
        for item in z["L1"]["use_points"]
            .as_array()
            .ok_or("missing use points")?
        {
            let key = item["key"].as_str().ok_or("missing model")?;
            let p: P = serde_json::from_value(item["master"].clone()).map_err(|e| e.to_string())?;
            let n = media::DIR
                .iter()
                .position(|&dir| item["front"] == dir)
                .ok_or("missing orientation")?;
            let cells = match media::get(key) {
                Ok(a) => a
                    .volume(p, n)
                    .iter()
                    .map(|v| [v[0], v[2]])
                    .collect::<BTreeSet<_>>(),
                Err(_) => BTreeSet::from([[p[0], p[2]]]),
            };
            let tags = scenes::tags(key);
            let label = tags["label"].as_str().unwrap_or(key);
            let view = views
                .iter()
                .find(|v| v["master"] == item["master"])
                .map(|v| &v["view"]);
            let mut detail = format!(
                "{}　入口 {} 步　绿点 站位 {}",
                label, item["steps_from_entry"], item["stand"]
            );
            if let Some(kind) = item["cabinet_backing"].as_u64() {
                detail.push_str(
                    ["　整背靠墙", "　部分靠墙", "　侧靠墙", "　背离墙一格"]
                        .get(kind as usize)
                        .ok_or("invalid backing")?,
                );
            }
            if let Some(v) = view {
                write!(
                    detail,
                    "　橙点 视点 {}　可见 {}/{}",
                    v["stand"], v["visible"], v["samples"]
                )
                .unwrap();
            }
            let plain = detail.replace("绿点 ", "").replace("橙点 ", "");
            write!(
                html,
                "<li><b>{}</b>　主格 {}　{}</li>",
                esc(z["zone"].as_str().unwrap_or("")),
                item["master"],
                esc(&plain)
            )
            .unwrap();
            picks.push(json!({"cells":cells,"stand":item["stand"],"view":view.map(|v|&v["stand"]),"detail":detail}));
        }
    }
    html.push_str("</ol></details>");
    Ok(picks)
}

pub fn publish(
    s: &Shell,
    d: &Design,
    result: &Path,
    base: &Path,
    report: &Value,
    check: bool,
) -> Res<Value> {
    let layout = layout::plan(s, &d.building_type, &d.rooms)?;
    let field = read_json(&result.join("lighting/illuminance.json"))?;
    let mut sky = BTreeMap::new();
    for sample in field["sky_samples"]
        .as_array()
        .ok_or("missing daylight samples")?
    {
        let (x, y, z, a, b, night, day): (i32, i32, i32, f64, f64, f64, f64) =
            serde_json::from_value(sample.clone()).map_err(|e| e.to_string())?;
        sky.insert([x, y, z], (a, b, night, day));
    }
    let interior = read_json(&result.join("interior/interior.patch.json"))?;
    let lighting = read_json(&result.join("lighting/lighting.patch.json"))?;
    let zones = report["acceptance"]["zones"]
        .as_array()
        .ok_or("no audited rooms")?;
    let ops = interior["operations"]
        .as_array()
        .ok_or("no furniture patch")?;
    let fixtures = lighting["operations"]
        .as_array()
        .ok_or("no lighting patch")?;
    let stamp = report["sha256"].as_str().ok_or("missing final digest")?;
    let mut floors = vec![];
    let mut files = BTreeMap::new();
    let mut html = String::from(
        r#"<!doctype html><html lang="zh"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>MAIdesign · 楼层图册</title>
<style>body{background:#f9f7f0;color:#2e4145;font:16px/1.6 system-ui;margin:4vw auto;width:min(94vw,1280px)}h1{letter-spacing:.04em}h2{border-top:2px solid;padding-top:1em}section{display:flex;flex-wrap:wrap;gap:2%}figure{margin:0;flex:1 1 440px}img{width:100%}b,a{color:#326e68}small{overflow-wrap:anywhere}i{display:inline-block;width:12px;height:12px;margin:0 4px 0 14px}details{margin:1em 0}summary{cursor:pointer}</style>
<h1>MAIdesign　楼层图册</h1><p>北 ↑　每格 1 方块　点击查看原图　格内浅线标出家具正面</p>"#,
    );
    for (c, name) in [
        (INK, "墙体"),
        (WINDOW, "窗"),
        (DOOR, "门"),
        (STAIR, "楼梯"),
        (WOOD, "家具"),
        (SOFT, "软包"),
        (SERVICE, "设备"),
        (RUG, "地毯"),
        (LEAF, "绿植"),
        (TRIM, "挂饰和台面"),
        (LIGHT, "灯位"),
    ] {
        let [r, g, b] = c;
        write!(html, "<i style='background:rgb({r},{g},{b})'></i>{name}").unwrap();
    }
    html.push_str("<p>采光图显示首个参考面上的透窗天空占比。灰白格为参考面被占用或无测点。图中数值为相对量。</p>");
    for (f, name) in [
        (0., "无"),
        (0.01, "低于 2%"),
        (0.03, "2–5%"),
        (0.07, "5–10%"),
        (0.12, "10–20%"),
        (0.25, "20% 以上"),
    ] {
        let [r, g, b] = heat(f);
        write!(html, "<i style='background:rgb({r},{g},{b})'></i>{name}").unwrap();
    }
    for level in layout.iter().map(|r| r.level).collect::<BTreeSet<_>>() {
        let rooms = layout
            .iter()
            .filter(|r| r.level == level)
            .collect::<Vec<_>>();
        let y = rooms[0].b[1];
        let floor = level + 1;
        let mut sheet = Sheet::new(s, y, &rooms)?;
        let mut notes = vec![];
        let mut ids = BTreeSet::new();
        let mut markers = vec![];
        let mut labels = BTreeMap::<(i32, i32), BTreeSet<String>>::new();
        let mut lines = String::new();
        for z in rooms.iter().flat_map(|r| &r.zones) {
            ids.insert(z.id.as_str());
            let stats = zones
                .iter()
                .find(|r| r["zone"] == z.id)
                .ok_or("missing zone audit")?;
            let i = notes.len() + 1;
            let note = format!(
                "{i}  {}   {} 件   留白 {:.1}%",
                theme(&z.kind),
                stats["floor_pieces"],
                stats["walkable_percent"]
                    .as_f64()
                    .ok_or("missing walkability")?
            );
            write!(
                lines,
                "<br><b>{}</b>　{}　{}",
                esc(&note),
                esc(&z.id),
                esc(&stats["floor_models"]
                    .as_array()
                    .ok_or("missing models")?
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|k| scenes::tags(k)["label"].as_str().unwrap_or(k).to_string())
                    .collect::<Vec<_>>()
                    .join("、"))
            )
            .unwrap();
            notes.push(note);
            // Outline open-plan boundaries too, even when two rooms
            // share a floor without any separating blocks.
            let t = sheet.step;
            for &p in &z.cells {
                let (x, z0) = sheet.at(p);
                for (side, v) in layout::neighbors(p).iter().enumerate() {
                    if !z.cells.contains(v) {
                        let (u, w, dx, dz) = match side {
                            0 => (x, z0, 1, t),
                            1 => (x + t - 1, z0, 1, t),
                            2 => (x, z0, t, 1),
                            _ => (x, z0 + t - 1, t, 1),
                        };
                        draw(&mut sheet.im, u, w, dx, dz, [107, 132, 123]);
                    }
                }
            }
            let first = z
                .cells
                .iter()
                .min_by_key(|p| (p[2], p[0]))
                .ok_or("empty zone")?;
            markers.push((sheet.at(*first), i));
        }
        let mut images = vec![];
        let reference = y + d.lighting.heights[0] - 1;
        let mut daylight = vec![];
        let mut sun_notes = vec![];
        let mut sun_lines = String::new();
        let bare = sheet.im.clone();
        for (i, z) in rooms.iter().flat_map(|r| &r.zones).enumerate() {
            let rec = report["daylight"]["planes"]
                .as_array()
                .ok_or("missing daylight report")?
                .iter()
                .find(|a| a["area"] == z.id && a["y"] == reference)
                .ok_or("missing zone sky plane")?;
            let retained = rec["retained"]
                .as_f64()
                .map(|v| format!("{:.0}%", v * 100.))
                .unwrap_or_else(|| "无窗光".to_string());
            let reach = rec["useful_fraction"]
                .as_f64()
                .ok_or("missing sky fraction")?
                * 100.;
            let note = format!(
                "{}  {}   {}   {:.0}%",
                i + 1,
                theme(&z.kind),
                retained,
                reach
            );
            write!(
                sun_lines,
                "<br>{}. {}　采光保留 {}　达到分区采光目标的面积 {:.1}%　白天合计 {:.2}–{:.2}",
                i + 1,
                esc(theme(&z.kind)),
                retained,
                reach,
                rec["day_min"].as_f64().unwrap_or_default(),
                rec["day_max"].as_f64().unwrap_or_default()
            )
            .unwrap();
            sun_notes.push(note);
        }
        write!(
            html,
            "<h2>{floor}F　<small>Y = {y}　起点 X {} / Z {}</small></h2><section>",
            sheet.x + 1,
            sheet.z + 1
        )
        .unwrap();
        for (kind, title) in [
            ("structure", "结构图"),
            ("plan", "家具与灯位平面图"),
            ("daylight", "窗户采光图"),
        ] {
            if kind == "plan" {
                let belongs = |op: &&Value| {
                    op["metadata"]["zone"]
                        .as_str()
                        .is_some_and(|z| ids.contains(z))
                };
                let mut items = ops.iter().filter(belongs).collect::<Vec<_>>();
                items.sort_by_key(|v| match v["metadata"]["layer"].as_str() {
                    Some("rug") => 0,
                    Some("floor") => 1,
                    _ => 2,
                });
                for op in items {
                    sheet.furniture(op, &mut labels)?
                }
                for op in fixtures.iter().filter(belongs) {
                    let p = aesthetic::position(op)?;
                    sheet.detail(p, LIGHT, 0);
                    labels
                        .entry((p[0], p[2]))
                        .or_default()
                        .insert("灯".to_owned());
                }
            }
            if kind == "daylight" {
                sheet.im = bare.clone();
                let t = sheet.step;
                for &[x, _, z] in rooms.iter().flat_map(|r| &r.cells) {
                    let p = [x, reference, z];
                    let (u, v) = sheet.at(p);
                    let (colour, label) = if let Some(&(a, b, night, day)) = sky.get(&p) {
                        (
                            heat(b),
                            format!(
                                "Y {reference}   窗光 {:.1}% → {:.1}%   夜间 {:.2}   白天 {:.2}",
                                a * 100.,
                                b * 100.,
                                night,
                                day
                            ),
                        )
                    } else {
                        ([222, 224, 218], format!("Y {reference}   此处没有有效测点"))
                    };
                    draw(&mut sheet.im, u + 1, v + 1, t - 2, t - 2, colour);
                    daylight.push((x, z, label));
                }
            }
            for &((x, z), n) in &markers {
                number(&mut sheet.im, x, z, n, (sheet.step / 14).max(1));
            }
            let name = format!("floor-{floor:02}-{kind}.png");
            let bytes = png(&sheet.im)?;
            images.push(json!({"file":name,"sha256":hash(&bytes)}));
            write!(html,"<figure><b>{title}</b><a href='{name}'><img src='{name}' alt='{floor}F {title}'></a></figure>").unwrap();
            files.insert(name, bytes);
        }
        html.push_str("</section>");
        for r in &rooms {
            if let Some(description) = report["room_owners"][&r.id]["description"].as_str() {
                write!(html, "<p><b>{}</b>　{}</p>", esc(&r.id), esc(description)).unwrap();
            }
        }
        html.push_str(&lines);
        html.push_str("<p><b>窗光与白天合计</b>");
        html.push_str(&sun_lines);
        html.push_str("</p>");
        html.push_str("<details><summary>家具及灯位坐标（X, Z）</summary>");
        let mut positions = vec![];
        for ((x, z), names) in labels {
            let description = names.into_iter().collect::<Vec<_>>().join(" · ");
            write!(html, "<br>{x}, {z}　{}", esc(&description)).unwrap();
            positions.push(json!([x, z, description]));
        }
        html.push_str("</details>");
        let picks = access_index(report, &ids, &mut html)?;
        floors.push(json!({"level":floor,"picks":picks,"y":y,"notes":notes,"daylight":daylight,"sun_notes":sun_notes,"images":images,"origin":[sheet.x,sheet.z],"step":sheet.step,"positions":positions}));
    }
    if floors.is_empty() {
        return Err("empty floor atlas".into());
    }
    write!(
        html,
        "<hr><small>MAIdesign {}　SHA-256　{stamp}</small></html>",
        env!("CARGO_PKG_VERSION")
    )
    .unwrap();
    let index = hash(html.as_bytes());
    files.insert("index.html".into(), html.into_bytes());
    let folder = format!(
        "atlas-{}",
        &hash(&serde_json::to_vec(&json!([index, floors])).map_err(|e| e.to_string())?)[..20]
    );
    let dest = base.join(&folder);
    let err = |e: std::io::Error| e.to_string();
    if dest.is_symlink() {
        return Err("unsafe atlas directory".into());
    }
    if !check && !dest.try_exists().map_err(err)? {
        let temp = tempfile::tempdir_in(base).map_err(err)?;
        for (k, data) in &files {
            fs::write(temp.path().join(k), data).map_err(err)?;
        }
        fs::rename(temp.path(), &dest).map_err(err)?;
    }
    for (k, data) in &files {
        let p = dest.join(k);
        if p.is_symlink() || read_file_bounded(&p, 128 << 20, k)? != *data {
            return Err(format!("changed audit sheet {k}"));
        }
    }
    Ok(json!({"folder":folder,"index_sha256":index,"floors":floors}))
}
