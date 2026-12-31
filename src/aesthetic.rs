//! Production art direction. Screen-area samples are supplied by the image
//! reviewer. Model materials, support area and visibility are checked separately.
use crate::{
    P, Res, Shell,
    layout::{self, Cells, Room, Zone},
    media::{self, plus, rot},
    nbt::NbtVal as V,
    schem::{Grid, solid},
    style,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub fn palette(typ: &str) -> Value {
    let (base, theme, accent, green) = match typ {
        "gym" | "道馆" => (
            "light_gray_concrete",
            "gray_concrete",
            "orange_terracotta",
            "green_terracotta",
        ),
        "courtyard" | "古风院落" => (
            "smooth_sandstone",
            "brown_terracotta",
            "red_terracotta",
            "green_terracotta",
        ),
        "public" | "公共服务" | "office" | "办公" => (
            "light_gray_terracotta",
            "gray_terracotta",
            "blue_terracotta",
            "green_terracotta",
        ),
        t if style::neutral(t) => (
            "light_gray_concrete",
            "white_terracotta",
            "cyan_terracotta",
            "green_terracotta",
        ),
        "cafe" | "咖啡馆" | "shop" | "商店" => (
            "smooth_sandstone",
            "brown_terracotta",
            "orange_terracotta",
            "green_terracotta",
        ),
        _ => (
            "smooth_sandstone",
            "white_terracotta",
            "yellow_terracotta",
            "green_terracotta",
        ),
    };
    json!({"base":base,"theme":theme,"accent":accent,"foliage":green,"target_percent":[60,30,10],
        "fixture":if style::neutral(typ){"neutral"}else{"warm"},"coverage":[0.30,0.45],"table_free_min":0.40})
}

fn wood(id: &str) -> Option<&'static str> {
    let s = id.split('[').next()?.split(':').next_back()?;
    [
        "dark_oak", "pale_oak", "spruce", "birch", "mangrove", "cherry", "jungle", "acacia",
        "warped", "crimson", "bamboo", "oak",
    ]
    .into_iter()
    .find(|w| {
        s == *w || s.starts_with(&format!("{w}_")) || s.starts_with(&format!("stripped_{w}_"))
    })
}
fn cool(w: &str) -> bool {
    matches!(w, "warped" | "pale_oak")
}
fn value_level(id: &str) -> Option<u8> {
    let id = id.split('[').next()?;
    if let Some(w) = wood(id) {
        return Some(match w {
            "dark_oak" | "warped" => 1,
            "spruce" | "mangrove" | "crimson" => 2,
            "birch" | "pale_oak" => 4,
            _ => 3,
        });
    }
    [
        (
            1,
            &["black_", "deepslate", "dark_oak", "blackstone", "basalt"][..],
        ),
        (
            2,
            &[
                "spruce",
                "gray_concrete",
                "brown_",
                "mangrove",
                "mud_bricks",
                "tuff",
            ],
        ),
        (
            3,
            &[
                "oak_",
                "terracotta",
                "bricks",
                "andesite",
                "stone",
                "planks",
            ],
        ),
        (
            4,
            &["birch", "sandstone", "calcite", "light_gray", "bone_block"],
        ),
        (5, &["white_concrete", "snow_block", "quartz", "white_wool"]),
    ]
    .into_iter()
    .rev()
    .find_map(|(v, keys)| {
        keys.iter()
            .any(|k| {
                id.contains(k)
                    && !(*k == "oak_" && id.contains("dark_oak"))
                    && !(*k == "stone" && (id.contains("blackstone") || id.contains("basalt")))
            })
            .then_some(v)
    })
}
pub fn finishes(s: &Shell, r: &Room, typ: &str) -> Res<Value> {
    let mut scheme = palette(typ);
    scheme["soft_furnishings"] = json!(cozy(typ, &r.kind));
    let mut woods = BTreeSet::new();
    let mut sample = [(0usize, 0usize); 3];
    let mut walls = 0;
    let mut white = 0;
    let mut noise = 0;
    let mut total = 0;
    let mut seen = BTreeSet::new();
    for &p in &r.cells {
        for (layer, v) in std::iter::once((0, plus(p, [0, -1, 0])))
            .chain(std::iter::once((2, [p[0], r.b[4] + 1, p[2]])))
            .chain(
                layout::neighbors(p)
                    .into_iter()
                    .filter(|n| !r.cells.contains(n))
                    .flat_map(|n| (p[1]..=r.b[4]).map(move |y| (1, [n[0], y, n[2]]))),
            )
        {
            if !seen.insert(v) {
                continue;
            }
            let b = s.grid.get(v);
            if !solid(b) || b.contains("glass") {
                continue;
            }
            if let Some(w) = wood(b) {
                woods.insert(w);
            }
            if layer == 1 {
                walls += 1;
                if ["white_concrete", "snow_block", "white_wool", "quartz_block"]
                    .iter()
                    .any(|k| b.contains(k))
                {
                    white += 1
                }
            }
            total += 1;
            if [
                "glazed",
                "mosaic",
                "chiseled",
                "ore",
                "mossy",
                "cobblestone",
                "magma",
                "sculk",
            ]
            .iter()
            .any(|k| b.contains(k))
            {
                noise += 1;
            }
            if let Some(l) = value_level(b) {
                sample[layer].0 += usize::from(l);
                sample[layer].1 += 1;
            }
        }
    }
    let warm = !style::neutral(typ);
    if woods.len() > 2 || woods.iter().any(|w| cool(w)) && (warm || woods.iter().any(|w| !cool(w)))
    {
        return Err(format!(
            "{}: conflicting timber systems {woods:?}. Revise the SVoxel shell",
            r.id
        ));
    }
    if r.kind != "passage" && ((warm && walls > 0 && white * 4 > walls) || noise * 5 > total) {
        return Err(format!(
            "{}: overly bright walls or noisy base materials",
            r.id
        ));
    }
    let levels = sample.map(|(sum, n)| {
        if n == 0 {
            None
        } else {
            Some(sum as f64 / n as f64)
        }
    });
    if r.kind != "passage"
        && levels
            .windows(2)
            .any(|p| matches!((p[0],p[1]),(Some(a),Some(b)) if a>b+0.01))
    {
        return Err(format!(
            "{}: darken floor or lighten walls and ceiling {levels:?}",
            r.id
        ));
    }
    let choices = if woods.iter().any(|w| cool(w)) {
        ["warped", "warped"]
    } else if warm {
        ["oak", "spruce"]
    } else {
        ["birch", "oak"]
    };
    for w in choices {
        if woods.len() < 2 {
            woods.insert(w);
        }
    }
    let mut woods = woods.into_iter().collect::<Vec<_>>();
    woods.sort_by_key(|s| std::cmp::Reverse(value_level(&format!("{s}_planks")).unwrap_or(3)));
    if woods.len() == 1 {
        woods.push(woods[0]);
    }
    scheme["woods"] = json!(woods);
    scheme["shell_values_floor_wall_ceiling"] = json!(levels);
    scheme["white_wall_fraction"] = json!(white as f64 / walls.max(1) as f64);
    scheme["busy_surface_fraction"] = json!(noise as f64 / total.max(1) as f64);
    Ok(scheme)
}
pub fn recolor(mut fields: BTreeMap<String, V>, scheme: &Value) -> Res<BTreeMap<String, V>> {
    let read = |v: &Value| {
        v.as_str()
            .map(str::to_owned)
            .ok_or_else(|| "missing room palette".to_string())
    };
    let warm = scheme["fixture"] == "warm";
    let Some(V::List(_, parts)) = fields.get_mut("Elements") else {
        // No editable surface list. Preserve opaque native values.
        // Placement only depends on the declared cells.
        return Ok(fields);
    };
    for part in parts {
        let V::Compound(element) = part else { continue };
        let Some(V::Compound(material)) = element.get_mut("Material") else {
            continue;
        };
        let Some(V::String(source)) = material.get_mut("Source") else {
            continue;
        };
        let id = source.trim_start_matches("minecraft:");
        let out = if let Some(w) = wood(id) {
            let w = read(&scheme["woods"][usize::from(w != "oak")])?;
            format!("{w}_planks")
        } else {
            match id {
                "white_wool" if scheme["soft_furnishings"] == true => continue,
                "brown_wool" if !warm => "light_gray_wool".into(),
                "white_wool" | "smooth_sandstone" | "white_concrete" | "smooth_quartz" if warm => {
                    read(&scheme["base"])?
                }
                "cyan_terracotta"
                | "orange_terracotta"
                | "yellow_terracotta"
                | "pink_wool"
                | "red_terracotta"
                | "gold_block"
                | "light_blue_concrete" => read(&scheme["accent"])?,
                "green_wool" => "green_concrete".to_string(),
                "moss_block" => "moss_block".to_string(),
                "green_terracotta" | "lime_terracotta" => read(&scheme["foliage"])?,
                "terracotta" | "brown_terracotta" | "light_blue_terracotta" => {
                    read(&scheme["theme"])?
                }
                _ => continue,
            }
        };
        *source = format!("minecraft:{out}");
    }
    Ok(fields)
}

// One mark at the centre of every 10x10 visual sample cell, on the approved
// room view. This is a semantic sample, not a histogram of raw block IDs.
pub fn review_grid(row: &Value) -> Res<Value> {
    let grid = row["color_grid"]
        .as_array()
        .ok_or("missing 10x10 color_grid")?;
    if grid.len() != 10 {
        return Err("color_grid needs 10 rows".into());
    }
    let mut totals = [0usize; 3];
    let mut accents = Cells::new();
    for (z, line) in grid.iter().enumerate() {
        let line = line.as_str().unwrap_or("");
        if line.len() != 10 {
            return Err("each color_grid row needs ten B/T/A cells".into());
        }
        for (x, c) in line.bytes().enumerate() {
            let i = match c {
                b'B' => 0,
                b'T' => 1,
                b'A' => {
                    accents.insert([x as i32, 0, z as i32]);
                    2
                }
                _ => return Err("only B/T/A are valid".into()),
            };
            totals[i] += 1
        }
    }
    let mut groups = vec![];
    while !accents.is_empty() {
        let one = layout::connected(&accents);
        let n = one.len() as f64;
        groups.push([
            one.iter().map(|p| p[0]).sum::<i32>() as f64 / n,
            0.,
            one.iter().map(|p| p[2]).sum::<i32>() as f64 / n,
        ]);
        accents.retain(|p| !one.contains(p));
    }
    if totals != [60, 30, 10]
        || !(2..=3).contains(&groups.len())
        || groups.iter().enumerate().any(|(i, &a)| {
            groups[i + 1..]
                .iter()
                .any(|&b| (a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2) < 9. - 1e-12)
        })
    {
        return Err(format!(
            "{}: visual ratios {totals:?}, accent centres {groups:?}. Require 60/30/10 and 2–3 separated accents",
            row["slot"]
        ));
    }
    Ok(json!({"slot":row["slot"],"percent":totals,"accent_centres":groups}))
}
pub fn doll(typ: &str, role: &str) -> &'static str {
    if role == "third_doll" {
        return "pokeblocks:pokedoll_mareep";
    }
    if (role == "companion") ^ matches!(typ, "cafe" | "咖啡馆") {
        "pokeblocks:pokedoll_rowlet"
    } else {
        "pokeblocks:pokedoll_eevee"
    }
}
pub fn is_doll(block: &str) -> bool {
    matches!(
        block.split('[').next(),
        Some(
            "pokeblocks:pokedoll_mareep"
                | "pokeblocks:pokedoll_cubchoo"
                | "pokeblocks:pokedoll_rowlet"
                | "pokeblocks:pokedoll_eevee"
        )
    )
}
use crate::rugs::portals;
pub fn visible(s: &Shell, z: &Zone, entry: P, focus: P, volume: &crate::geometry::Scene) -> bool {
    let gates = portals(s, z, entry);
    let Some(&eye) = gates.iter().min_by_key(|&&p| layout::distance(p, entry)) else {
        return true;
    };
    let from = crate::geometry::eye(eye);
    let to = crate::geometry::eye(focus);
    let mut clear = true;
    // Traverse the entire eye-height segment, retaining the focal group
    // exception. Rounding a single X/Z sample per step misses thin parts.
    crate::geometry::segment(
        [eye[0], eye[1] + 1, eye[2]],
        [focus[0], eye[1] + 1, focus[2]],
        |p| {
            clear = layout::distance([p[0], focus[1], p[2]], focus) <= 2
                || (!volume.blocked(p, from, to) && !solid(s.grid.get(p)));
            clear
        },
    );
    clear
}
pub fn cone(z: &Zone, focus: P, n: usize) -> Cells {
    if !matches!(z.kind.as_str(), "media" | "conversation") {
        return Cells::new();
    }
    z.cells
        .iter()
        .copied()
        .filter(|p| {
            let [x, _, k] = rot(layout::delta(*p, focus), (4 - n) % 4);
            (-2..=1).contains(&k) && x.abs() <= if k < 0 { 2 } else { 1 }
        })
        .collect()
}
pub fn transit(s: &Shell, z: &Zone, entry: P, focus: P, n: usize, walk: &Cells) -> bool {
    let gates = portals(s, z, entry);
    if !gates.is_subset(walk) {
        return false;
    }
    let cone = cone(z, focus, n);
    if gates.len() < 2 || cone.is_empty() {
        return true;
    }
    let routes: Cells = walk.difference(&cone).copied().collect();
    let Some(&start) = gates.first() else {
        return true;
    };
    if !routes.contains(&start) {
        return false;
    }
    let mut seen = Cells::from([start]);
    let mut queue = vec![start];
    while let Some(p) = queue.pop() {
        for v in layout::neighbors(p) {
            if routes.contains(&v) && seen.insert(v) {
                queue.push(v)
            }
        }
    }
    gates.is_subset(&seen)
}
pub fn from_grid(g: &Grid, p: P) -> bool {
    solid(g.get(plus(p, [0, 1, 0])))
}
pub fn table_fraction(key: &str) -> f64 {
    let measured = media::get(key)
        .ok()
        .filter(|m| m.surface_px2 > 0)
        .map_or(1.0, |m| f64::from(m.surface_px2) / 256.);
    measured.max(match crate::library::base(key) {
        "flowers" | "soap_set" | "linen_rolls" => 0.32,
        "camera" | "terrarium" | "chess" => 0.48,
        "kettle" | "spice_jars" | "mail_tray" | "water_set" => 0.58,
        "keepsakes" | "book_stack" | "clock" | "herb_pots" | "fruit_bowl" => 0.48,
        "pencil_cup" => 0.40,
        "bread_board" => 0.66,
        "bottles" | "writing" | "tray" => 0.66,
        "doll" => 1.,
        _ => measured,
    })
}
pub fn ceiling(g: &Grid, p: P) -> bool {
    crate::inside(g.b, plus(p, [0, 1, 0])) && from_grid(g, p)
}
pub fn position(op: &Value) -> Res<P> {
    serde_json::from_value(op["position"].clone()).map_err(|e| e.to_string())
}
pub fn key(op: &Value) -> &str {
    op["metadata"]["model"]["key"].as_str().unwrap_or("")
}
pub fn primary(op: &Value) -> bool {
    op["block"]
        .as_str()
        .is_some_and(|s| s.starts_with(media::MAIN))
}

pub fn cozy(typ: &str, room: &str) -> bool {
    matches!(
        typ,
        "residential" | "住宅" | "homestay" | "民宿" | "hotel" | "酒店" | "cafe" | "咖啡馆"
    ) && matches!(
        room,
        "living" | "lounge" | "bedroom" | "dining" | "reception"
    )
}
pub fn doll_room(typ: &str, room: &str, theme: &str) -> bool {
    cozy(typ, room)
        && matches!(
            (room, theme),
            ("bedroom", "sleep") | ("living", "media") | ("lounge", "conversation")
        )
}
pub fn pillow(p: P, n: usize) -> P {
    plus(p, rot([0, 1, 2], n))
}
pub fn stepped(profile: &[(P, i32)]) -> bool {
    profile.iter().any(|&(p, h)| {
        h > 32
            && profile.iter().any(|&(m, mid)| {
                (17..=32).contains(&mid)
                    && h - mid >= 4
                    && layout::distance(p, m) <= 25
                    && profile
                        .iter()
                        .any(|&(l, lo)| lo <= 16 && mid - lo >= 4 && layout::distance(p, l) <= 25)
            })
    })
}
pub fn perimeter(z: &Zone, p: P) -> bool {
    (p[0] - z.b[0])
        .min(z.b[3] - p[0])
        .min(p[2] - z.b[2])
        .min(z.b[5] - p[2])
        <= 1
}
fn item_face(op: &Value) -> Res<usize> {
    op["metadata"]["rotation_degrees"]
        .as_u64()
        .filter(|n| *n <= 270 && *n % 90 == 0)
        .map(|n| n as usize / 90)
        .ok_or("invalid item direction".into())
}
pub fn audit_room(
    s: &Shell,
    r: &Room,
    design: &crate::Design,
    q: &style::Quality,
    ops: &[Value],
    plans: &[Value],
    g: &Grid,
) -> Res<Value> {
    let typ = design.building_type.as_str();
    let scheme = finishes(s, r, typ)?;
    let mut masters = vec![];
    let mut desks = BTreeMap::new();
    let mut free = BTreeMap::<P, f64>::new();
    let mut layers = BTreeSet::new();
    let mut values = BTreeSet::new();
    let mut greenery = BTreeSet::new();
    let mut green_models = BTreeSet::new();
    let mut edge_heights = vec![];
    let mut feature = None;
    let mut props = vec![];
    let mut devices = vec![];
    let mut rugs = vec![];
    let mut plants = vec![];
    let mut dolls = 0;
    let mut pillows = BTreeMap::new();
    let mut pillow_dolls = 0;
    let mut doll_positions = Cells::new();
    let mut upholstered = 0;
    for op in ops.iter().filter(|o| o["metadata"]["room"] == r.id) {
        let m = &op["metadata"];
        if m["palette"] != scheme {
            return Err(format!("{} changed furniture palette", r.id));
        }
        let b = op["block"].as_str().ok_or("missing block")?;
        let p = position(op)?;
        if is_doll(b) {
            props.push((op, "doll"));
            continue;
        }
        if b.starts_with("cobblemon:") && !b.contains("part=top") {
            devices.push(p)
        }
        if !primary(op) {
            continue;
        }
        let (asset, n) = media::model(op)?;
        let k = key(op);
        masters.push(k);
        if crate::bedside::pillow_support(k) {
            pillows.insert(pillow(p, n), (&m["zone"], n));
        }
        if crate::library::base(k) == "single_bed" {
            upholstered += 1;
        } else if matches!(
            crate::library::base(k),
            "linen_sofa" | "linen_armchair" | "linen_settee" | "quilt_bed" | "linen_chair"
        ) {
            upholstered += 1;
            if !cozy(typ, &r.kind) {
                return Err(format!("{} wrong soft furnishing profile", r.id));
            }
        }
        if cozy(typ, &r.kind)
            && matches!(
                crate::library::base(k),
                "sofa" | "armchair" | "settee" | "bed"
            )
        {
            return Err(format!("{} missing soft furnishing variant", r.id));
        }
        layers.insert(asset.layer.as_str());
        if asset.layer == "tabletop" {
            props.push((op, k))
        }
        if asset.table_on_rug {
            layers.insert("rug");
        }
        if asset.layer == "rug" {
            rugs.extend(asset.volume(p, n));
        }
        let family = crate::scenes::family(k);
        if crate::scenes::feature(k).is_some()
            && (feature.replace(k).is_some()
                || m["zone"] != r.zones[0].id
                || !crate::scenes::eligible_feature(
                    k,
                    cozy(typ, &r.kind),
                    q.mods.contains("pokeblocks") && doll_room(typ, &r.kind, &r.zones[0].kind),
                ))
        {
            return Err(format!(
                "{} duplicated or incompatible focal decoration {k}",
                r.id
            ));
        }
        if matches!(family, "plant" | "flowers" | "vine") {
            greenery.insert(family);
            green_models.insert(k);
        }
        if family == "plant" {
            plants.push(p);
        }
        if asset.layer == "floor"
            && r.zones.iter().any(|z| {
                m["zone"] == z.id
                    && asset
                        .volume(p, n)
                        .iter()
                        .any(|&v| !asset.soft(p, n, v) && perimeter(z, v))
            })
        {
            values.insert(((asset.height_px + 15) / 16).min(3));
            edge_heights.push((p, asset.height_px));
        }
        if media::tabletop(k) {
            let space = (asset.size[0] * asset.size[2]) as f64;
            free.insert(p, 1.);
            for cell in asset.volume(p, n) {
                desks.insert(cell, (p, space, &m["zone"], k));
            }
        }
        if family == "vine" && !ceiling(&s.grid, p) {
            return Err("unsupported climbing foliage".into());
        }
    }
    for (op, key) in props {
        let p = position(op)?;
        let room_zone = r
            .zones
            .iter()
            .find(|z| op["metadata"]["zone"] == z.id)
            .ok_or("unknown tabletop zone")?;
        if key == "doll" {
            let zone = room_zone;
            if !q.mods.contains("pokeblocks") || !doll_room(typ, &r.kind, &zone.kind) {
                return Err(format!("{} doll outside a residential rest area", r.id));
            }
            let role = op["metadata"]["role"].as_str().ok_or("missing doll role")?;
            let index = match role {
                "pillow_doll" | "pokedoll" => 0,
                "companion" => 1,
                "third_doll" => 2,
                _ => return Err(format!("{} invalid doll role", r.id)),
            };
            if index != doll_positions.len()
                || index >= crate::scenes::doll_target(zone.cells.len())
                || doll_positions.iter().any(|&v| layout::distance(p, v) < 9)
            {
                return Err(format!("{} crowded or misplaced doll", r.id));
            }
            doll_positions.insert(p);
            if let Some(&(id, n)) = pillows.get(&p) {
                if *id != op["metadata"]["zone"]
                    || op["metadata"]["role"] != "pillow_doll"
                    || item_face(op)? != n
                    || g.get(p)
                        != format!(
                            "{}[facing={}]",
                            design
                                .furniture_preferences
                                .resolve(typ, room_zone)
                                .resolved_key(
                                    room_zone,
                                    "doll",
                                    op["metadata"]["role"].as_str().ok_or("missing doll role")?
                                ),
                            media::DIR[n]
                        )
                {
                    return Err(format!(
                        "{} wrong pillow support or direction at {p:?}",
                        r.id
                    ));
                }
                dolls += 1;
                pillow_dolls += 1;
                continue;
            }
        }
        let (anchor, width, id, support) = *desks
            .get(&plus(p, [0, -1, 0]))
            .ok_or_else(|| format!("{} prop lacks tabletop at {p:?}", r.id))?;
        if !crate::scenes::supports(key, support) {
            return Err(format!("{} cannot place {key} on {support}", r.id));
        }
        if *id != op["metadata"]["zone"] {
            return Err("cross-room tabletop".into());
        }
        let clean = free.get_mut(&anchor).unwrap();
        *clean -= table_fraction(key) / width;
        if *clean < 0.4 {
            return Err(format!("{} leaves less than 40% free at {anchor:?}", r.id));
        }
        if key == "doll" {
            dolls += 1;
            let focus: P = serde_json::from_value(op["metadata"]["focal"].clone())
                .map_err(|e| e.to_string())?;
            let n = item_face(op)?;
            let expected = format!(
                "{}[facing={}]",
                design
                    .furniture_preferences
                    .resolve(typ, room_zone)
                    .resolved_key(
                        room_zone,
                        "doll",
                        op["metadata"]["role"].as_str().ok_or("missing doll role")?
                    ),
                media::DIR[n]
            );
            if op["metadata"]["role"] == "pillow_doll"
                || g.get(p) != expected
                || layout::distance(plus(p, rot([0, 0, -1], n)), focus)
                    >= layout::distance(p, focus)
            {
                return Err(format!("{} misplaced or misoriented doll", r.id));
            }
        }
    }
    for p in devices {
        if !plants.iter().any(|&v| layout::distance(p, v) <= 5)
            || !rugs.iter().any(|&v| layout::distance(p, v) <= 9)
        {
            return Err(format!(
                "{} missing floral and textile boundary around service at {p:?}",
                r.id
            ));
        }
    }
    let need = q.mods.contains("pokeblocks") && doll_room(typ, &r.kind, &r.zones[0].kind);
    if dolls > 3 || need && dolls == 0 {
        return Err(format!("{} needs 1–3 supported PokeBlocks accents", r.id));
    }
    if cozy(typ, &r.kind)
        && matches!(r.kind.as_str(), "living" | "lounge" | "bedroom")
        && upholstered == 0
    {
        return Err(format!("{} missing upholstered anchor", r.id));
    }
    let mut sight = vec![];
    if r.kind != "passage" {
        if !["floor", "tabletop", "wall", "ceiling"]
            .iter()
            .all(|l| layers.contains(l))
            || greenery.len() != 3
            || values.len() != 3
            || !stepped(&edge_heights)
        {
            return Err(format!(
                "{} incomplete room layers {layers:?}, greenery {greenery:?}, edge profile {values:?}",
                r.id
            ));
        }
        for z in &r.zones {
            let record = plans
                .iter()
                .find(|x| x["zone_id"] == z.id)
                .ok_or("missing cluster")?;
            let focal =
                serde_json::from_value(record["focal"].clone()).map_err(|e| e.to_string())?;
            let turn = record["orientation"].as_u64().ok_or("missing axis")? as usize;
            let walking: Cells = z
                .cells
                .iter()
                .copied()
                .filter(|&p| style::stand(g, p))
                .collect();
            let gates = portals(s, z, q.entry);
            if !visible(s, z, q.entry, focal, &g.mask)
                || !transit(s, z, q.entry, focal, turn, &walking)
            {
                return Err(format!(
                    "{} obstructed entry sightline or crossing in the seating cone",
                    z.id
                ));
            }
            let view = crate::view::profile(s, z, q.entry, focal, &walking, &g.mask);
            if record["entry_view"] != json!(view) {
                return Err(format!("{} changed entry route or sight distances", z.id));
            }
            let preference = view.as_ref().map(|v| v.preference(cozy(typ, &r.kind)));
            sight.push(json!({"zone":z.id,"entry_view":view,"view_preference":preference,"portal_cells":gates,"focus":focal,"protected_cone_cells":cone(z,focal,turn).len(),"open_plan_review":gates.is_empty()}));
        }
    }
    Ok(
        json!({"room":r.id,"scheme":scheme,"layers":layers,"edge_heights_px":edge_heights,"feature":feature,"greenery_models":green_models,"edge_height_classes":values,"greenery":greenery,
        "dolls":dolls,"doll_positions":doll_positions,"doll_target":if need {crate::scenes::doll_target(r.zones[0].cells.len())}else{0},"on_pillow":pillow_dolls,"upholstered":upholstered,"tabletop_min_free":free.values().copied().fold(1.,f64::min),
        "sightlines":sight,"model_count":masters.len()}),
    )
}
