//! Single placement policy for design requests, composition and final inspection.
use crate::{
    P, Res, aesthetic,
    layout::{self, Room, Zone},
    media::{self, plus, rot},
    schem::Grid,
    style,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    label: String,
    zones: Vec<String>,
    #[serde(default)]
    only: Vec<String>,
    #[serde(default)]
    family: Option<String>,
    #[serde(default)]
    on: Vec<String>,
    #[serde(default)]
    feature: Option<String>,
}
static RULES: LazyLock<BTreeMap<String, Rule>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("scenes.json")).expect("bundled furniture scenes")
});

// A family describes a job, zones rank the candidates. Only explicit
// exclusions, room topology and physical requirements can veto a placement.
pub fn family(key: &str) -> &str {
    RULES
        .get(crate::library::base(key))
        .and_then(|r| r.family.as_deref())
        .unwrap_or(crate::library::base(key))
}
// Small floor props obstruct movement but never count toward the 30% minimum.
pub fn substantial(key: &str) -> bool {
    !matches!(key, "market_crate" | "floor_basket")
}
pub fn feature(key: &str) -> Option<&'static str> {
    RULES.get(crate::library::base(key))?.feature.as_deref()
}
pub fn eligible_feature(key: &str, warm: bool, plush: bool) -> bool {
    match feature(key) {
        Some("play") => warm,
        Some("plush") => warm && !plush,
        _ => true,
    }
}
pub fn hearth_wall(g: &Grid, p: P, n: usize) -> bool {
    (0..2).all(|x| (0..2).all(|y| style::wall(g, plus(p, rot([x, y, 1], n)))))
}

pub struct Setting {
    pub base: &'static str,
    pub low: &'static [&'static str],
    pub high: &'static [&'static str],
}
pub fn meal(theme: &str) -> Option<Setting> {
    match theme {
        "dining" => Some(Setting {
            base: "table",
            low: &["rice_setting", "toast_setting", "supper_plate"],
            high: &["tea_duo", "fruit_bowl", "water_set", "bud_vase"],
        }),
        "cooking" | "prep" => Some(Setting {
            base: "island",
            low: &["chop_board", "baking_set", "bread_board"],
            high: &[
                "utensil_pot",
                "herb_pots",
                "chive_crock",
                "mint_bowl",
                "spice_jars",
                "kettle",
                "bottles",
            ],
        }),
        _ => None,
    }
}
impl Setting {
    pub fn fits(&self, a: &str, b: &str) -> bool {
        self.low.contains(&crate::library::base(a))
            && self.high.contains(&crate::library::base(b))
            && supports(a, self.base)
            && supports(b, self.base)
            && media::get(a).is_ok_and(|low| {
                media::get(b).is_ok_and(|high| high.height_px >= low.height_px + 3)
            })
            && aesthetic::table_fraction(a) + aesthetic::table_fraction(b) <= 1.20
    }
}
// Recompute from validated native keys and rotations. Wall pieces or a second
// sideboard never satisfy the composition on the actual dining/prep surface.
pub fn meal_audit(theme: &str, items: &[(&str, P, usize)]) -> Res<Vec<Value>> {
    let Some(rule) = meal(theme) else {
        return Ok(vec![]);
    };
    let mut result = vec![];
    for &(base, p, n) in items
        .iter()
        .filter(|i| crate::library::base(i.0) == rule.base)
    {
        let at = |x| {
            items
                .iter()
                .find(|i| i.1 == plus(p, rot([x, 1, 0], n)))
                .map(|i| i.0)
                .unwrap_or("")
        };
        let (a, b) = (at(0), at(1));
        if !(rule.fits(a, b) || rule.fits(b, a)) {
            return Err(format!(
                "{theme}: {base} at {p:?} requires complementary low and high settings, found {a:?} and {b:?}"
            ));
        }
        result.push(json!({"base":base,"position":p,"models":[a,b],"heights_px":[media::get(a)?.height_px,media::get(b)?.height_px],
            "free_fraction":1.0-(aesthetic::table_fraction(a)+aesthetic::table_fraction(b))/2.0}));
    }
    if result.is_empty()
        || !items.iter().any(|(k, spot, _)| {
            matches!(
                crate::library::base(k),
                "cup_shelf" | "mug_rail" | "kitchen_rail" | "spice_wall" | "tea_towels"
            ) || (matches!(
                crate::library::base(k),
                "water_set"
                    | "kettle"
                    | "fruit_bowl"
                    | "spice_jars"
                    | "utensil_pot"
                    | "tray"
                    | "bottles"
                    | "herb_pots"
                    | "tea_duo"
            ) && items.iter().any(|(base, p, n)| {
                family(base) == "sideboard"
                    && media::get(base).is_ok_and(|m| {
                        m.volume(*p, *n)
                            .iter()
                            .any(|&cell| *spot == plus(cell, [0, 1, 0]))
                    })
            }))
        })
    {
        return Err(format!(
            "{theme}: missing main setting or an independent food display on a wall or sideboard"
        ));
    }
    Ok(result)
}

pub fn tags(key: &str) -> Value {
    let r = &RULES[crate::library::base(key)];
    json!({"fit":crate::decor::profile(key),"profile":crate::scoring::profile(key),"feature":r.feature,"label":r.label,"family":family(key),"preferred":r.zones,"restricted_to":r.only,"supports":r.on})
}
pub fn allows(room: &str, theme: &str, key: &str) -> bool {
    layout::themes(room).is_ok_and(|(a, b)| theme == a || theme == b)
        && RULES
            .get(crate::library::base(key))
            .is_some_and(|rule| rule.only.is_empty() || rule.only.iter().any(|v| v == theme))
        && (theme != "circulation"
            || matches!(key, "welcome" | "double_welcome" | "vine")
            || media::get(key).is_ok_and(|a| a.layer == "wall"))
}
pub fn prefers(theme: &str, key: &str) -> bool {
    RULES
        .get(crate::library::base(key))
        .is_some_and(|rule| rule.zones.iter().any(|v| v == theme))
}
pub fn supports(key: &str, base: &str) -> bool {
    RULES
        .get(crate::library::base(key))
        .is_some_and(|rule| rule.on.iter().any(|v| v == base || v == family(base)))
}
pub fn models() -> impl Iterator<Item = &'static str> {
    RULES
        .keys()
        .chain(crate::library::entries().map(|(k, _)| k))
        .map(String::as_str)
        .filter(|k| !matches!(*k, "doll" | "pc" | "healer"))
}
pub fn required(theme: &str) -> &'static [(&'static str, usize)] {
    match theme {
        "cooking" => &[
            ("fridge", 1),
            ("sink", 1),
            ("oven", 1),
            ("island", 1),
            ("sideboard", 1),
        ],
        "prep" => &[("island", 1), ("larder", 1), ("sideboard", 1)],
        "media" => &[("sofa", 1), ("coffee", 1), ("tv", 1)],
        "conversation" => &[("lounge_seat", 2), ("coffee", 1)],
        "sleep" => &[("bed", 1), ("nightstand", 1), ("wardrobe", 1)],
        "wash" => &[("sink", 1), ("shower", 1), ("wc", 1), ("endtable", 1)],
        "laundry" => &[
            ("sink", 1),
            ("wash_unit", 1),
            ("basket", 1),
            ("sideboard", 1),
        ],
        "training" => &[("kit_rack", 1), ("sideboard", 1)],
        "equipment" => &[("kit_rack", 1), ("sideboard", 1), ("endtable", 1)],
        "dining" | "conference" => &[("table", 1), ("seating", 2)],
        "study" | "reading" | "presentation" => &[("table", 1), ("seating", 1), ("books", 1)],
        "care" | "counter" => &[("island", 1), ("seating", 1), ("sideboard", 1)],
        "circulation" => &[("wayfinding", 1)],
        _ => &[("unsupported_theme", 1)],
    }
}
pub fn missing<'a>(theme: &str, keys: impl Iterator<Item = &'a str>) -> Vec<&'static str> {
    let mut counts = BTreeMap::new();
    for key in keys {
        let kind = family(key);
        *counts.entry(kind).or_insert(0usize) += 1;
        if matches!(kind, "sofa" | "settee") {
            *counts.entry("lounge_seat").or_default() += 1
        }
        if matches!(
            crate::library::base(key),
            "key_board" | "welcome" | "double_welcome" | "picture" | "art_print" | "pin_board"
        ) || kind == "door"
        {
            *counts.entry("wayfinding").or_default() += 1
        }
    }
    required(theme)
        .iter()
        .filter_map(|&(k, n)| (counts.get(k).copied().unwrap_or(0) < n).then_some(k))
        .collect()
}
// Both limits include their endpoints. Use integers even at fractions
// of a cell. Rugs remain walkable and cannot buy extra floor coverage.
pub fn bounds(theme: &str) -> [usize; 2] {
    match theme {
        "media" | "conversation" | "sleep" => [55, 66],
        "cooking" | "prep" | "laundry" => [58, 69],
        "wash" => [55, 68],
        "dining" | "study" | "reading" | "conference" | "presentation" => [57, 68],
        "training" | "equipment" | "counter" | "care" => [60, 70],
        "circulation" => [88, 100],
        _ => [55, 70],
    }
}
pub fn in_range(theme: &str, free: usize, total: usize) -> bool {
    let [lo, hi] = bounds(theme);
    total > 0 && (total * lo..=total * hi).contains(&(100 * free))
}
pub fn rank(seed: u64, key: &str) -> u64 {
    // Reproducible variation on Windows and Linux, independent of map order.
    let mut v = seed;
    for c in key.bytes() {
        v = (v ^ u64::from(c)).wrapping_mul(1099511628211)
    }
    v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
    v ^ (v >> 31)
}
pub fn registry(keys: impl Iterator<Item = &'static String>) -> Res<()> {
    let active = keys
        .map(String::as_str)
        .chain(["pc", "healer", "doll"])
        .collect::<BTreeSet<_>>();
    if active != RULES.keys().map(String::as_str).collect() {
        return Err("Furniture scene registry and native catalog differ".into());
    }
    crate::scoring::registry(&active)
}
pub fn minimum(theme: &str, area: usize) -> usize {
    let base = area.div_ceil(55);
    match theme {
        "circulation" => 1,
        "cooking" | "prep" | "dining" => base.max(match area {
            0..=48 => 4,
            49..=80 => 5,
            81..=120 => 6,
            _ => 7,
        }),
        "media" | "conversation" | "sleep" => base.max(match area {
            0..=48 => 2,
            49..=80 => 3,
            81..=120 => 4,
            _ => 5,
        }),
        _ => base,
    }
}
pub fn doll_target(area: usize) -> usize {
    match area {
        0..=48 => 1,
        49..=99 => 2,
        _ => 3,
    }
}
pub fn selection(
    typ: &str,
    r: &Room,
    z: &Zone,
    q: Option<&style::Quality>,
    scoring: &crate::scoring::Context,
) -> Value {
    let has = |name: &str| q.is_some_and(|v| v.mods.contains(name));
    let plush = has("pokeblocks") && aesthetic::doll_room(typ, &r.kind, &z.kind);
    let warm = aesthetic::cozy(typ, &r.kind);
    let mut choices = RULES
        .iter().chain(crate::library::entries().map(|(k,m)|(k,&RULES[m.slot])))
        .filter(|(k, _)| {
            !scoring.other_rooms.contains(k.as_str()) && (family(k)!="bed" || crate::bedside::Size::of(k)==scoring.bed_size)
                && allows(&r.kind, &z.kind, k) && crate::decor::tier(&z.kind,k,scoring.restrained)!="forbidden" && eligible_feature(k,warm,plush) && (feature(k).is_none() || z.id==r.zones[0].id)
                && !(z.kind == "sleep"
                    && (r.zones.len() > 1 || z.cells.len() < 56)
                    && (task_chair(k) || crate::library::base(k) == "table"))
                && match crate::library::base(k) {
                    "doll" => plush,
                    "pc" => {
                        has("cobblemon")
                            && (style::home(typ)
                                || matches!(
                                    typ,
                                    "research"
                                        | "研究所"
                                        | "pokecenter"
                                        | "宝可梦中心"
                                        | "public"
                                        | "公共服务"
                                ))
                    }
                    "healer" => has("cobblemon") && style::service(typ),
                    "linen_chair" | "linen_armchair" | "linen_sofa" | "linen_settee"
                    | "quilt_bed" => warm,
                    "armchair" | "sofa" | "settee" | "bed" => !warm,
                    "chair" | "reed" | "willow" => !warm || crate::library::model(k).is_some(),
                    _ => true,
                }
        })
        .map(|(k, v)| {
            json!({"key":k,"rating":scoring.rate(z,k,0),"name":crate::library::label(k,&v.label),"feature":v.feature,"admission":crate::decor::tier(&z.kind,k,scoring.restrained),"decorative":crate::scoring::decorative(k),"fit":crate::decor::profile(k),"height_px":media::get(k).ok().map(|m|m.height_px),"family":family(k),"preferred":prefers(&z.kind,k),"allowed_supports":models()
            .filter(|base|crate::decor::carrier(&z.kind,k,base)&&allows(&r.kind,&z.kind,base)).collect::<Vec<_>>() })
        })
        .collect::<Vec<_>>();
    choices.sort_by_key(|v| std::cmp::Reverse(v["rating"]["score_100"].as_u64()));
    let variants = if plush {
        scoring.dolls(z).into_iter().map(|k|json!({"model":k,"profile":crate::scoring::profile(k),"rating":scoring.rate(z,k,0)})).collect::<Vec<_>>()
    } else {
        vec![]
    };
    json!({"selection_order":["room_owner","zone","required_families","free_space","decor"],"max_decor":crate::decor::quota(&z.kind,z.cells.len(),scoring.restrained),"scoring":scoring,"bedside":scoring.bed_size.map(crate::bedside::Size::brief),"doll_choices":variants,"choices":choices,"required_families":required(&z.kind),"walkable_percent":bounds(&z.kind),"minimum_raised_details":minimum(&z.kind,z.cells.len()),
        "doll_target":if plush {doll_target(z.cells.len())} else {0},
        "desk_and_chair_only":r.kind=="bedroom","no_seating":r.kind=="kitchen"})
}

pub fn desk_chair_matches(desk: P, dir: usize, chair: P, facing: usize) -> bool {
    facing == (dir + 2) % 4
        && [0, 1]
            .into_iter()
            .any(|x| plus(desk, rot([x, 0, -2], dir)) == chair)
}
pub fn task_chair(key: &str) -> bool {
    family(key) == "seating"
}

// Derive the model from the verified entity or mod block, never from its role.
pub fn audit(
    room: &Room,
    z: &Zone,
    ops: &[Value],
    grid: &Grid,
    reserved: &layout::Cells,
    scoring: &crate::scoring::Context,
) -> Res<Value> {
    let mut ratings = vec![];
    let mut seen = BTreeMap::<&str, usize>::new();
    let mut desks = vec![];
    let mut seats = vec![];
    let mut decor = BTreeMap::<String, usize>::new();
    let mut actual = Vec::new();
    let mut fallback = BTreeSet::new();
    let mut fixtures = Vec::new();
    let mut native = Vec::new();
    for op in ops.iter().filter(|o| o["metadata"]["zone"] == z.id) {
        let p = aesthetic::position(op)?;
        let block = grid.get(p);
        let key = if aesthetic::primary(op) {
            let (asset, n) = media::model(op)?;
            let key = aesthetic::key(op);
            native.push((key, p, n));
            if crate::library::base(key) == "hearth" && !hearth_wall(grid, p, n) {
                return Err(format!("{}: unsupported hearth at {p:?}", z.id));
            }
            if matches!(
                family(key),
                "shower" | "wc" | "sink" | "fridge" | "door" | "curtain"
            ) {
                fixtures.push(json!({"key":key,"position":p,"facing":media::DIR[n]}));
            }
            if family(key) == "fridge"
                && (0..asset.size[0]).any(|x| {
                    let front = plus(p, rot([x, 0, -1], n));
                    !z.cells.contains(&front) || !style::stand(grid, front)
                })
            {
                return Err(format!("{}: blocked refrigerator at {p:?}", z.id));
            }
            if crate::library::base(key) == "table" {
                desks.push((p, n));
            }
            if task_chair(key) {
                seats.push((p, n));
            }
            if matches!(asset.layer.as_str(), "tabletop" | "wall")
                && !matches!(family(key), "door" | "curtain")
            {
                *decor.entry(key.to_owned()).or_default() += 1;
            }
            key
        } else if aesthetic::is_doll(block) {
            "doll"
        } else if block.starts_with("cobblemon:pc[") && !block.contains("part=top") {
            "pc"
        } else if block.starts_with("cobblemon:healing_machine[") {
            "healer"
        } else {
            continue;
        };
        if !allows(&room.kind, &z.kind, key)
            || crate::decor::tier(&z.kind, key, scoring.restrained) == "forbidden"
        {
            return Err(format!(
                "{}: {key} at {p:?} is outside its allowed room or function ({}/{})",
                z.id, room.kind, z.kind
            ));
        }
        let scored = if key == "doll" {
            let choice = block.split('[').next().ok_or("no doll id")?;
            if !scoring.dolls(z).contains(&choice) {
                return Err(format!("Unsupported doll {choice}"));
            }
            choice
        } else {
            key
        };
        let prior = seen.entry(scored).or_default();
        ratings.push(
            json!({"key":key,"model":scored,"position":p,"role":op["metadata"]["role"],"rating":scoring.rate(z,scored,*prior)}),
        );
        *prior += 1;
        if crate::library::base(key) == "upright_piano" {
            let (_, dir) = media::model(op)?;
            if *prior > 1
                || (0..3).any(|x| {
                    let front = plus(p, rot([x, 0, -1], dir));
                    !z.cells.contains(&front) || !style::stand(grid, front)
                })
            {
                return Err(format!(
                    "{}: duplicated piano or blocked keyboard at {p:?}",
                    z.id
                ));
            }
        }
        actual.push(key);
        if !prefers(&z.kind, key) {
            fallback.insert(key);
        }
    }
    crate::decor::validate(z, &native, &ratings, reserved, scoring.restrained)
        .map_err(|e| format!("{}: {e}", z.id))?;
    let missing = missing(&z.kind, actual.iter().copied());
    if !missing.is_empty() {
        return Err(format!("{}: missing essential families {missing:?}", z.id));
    }
    let bedside =
        crate::bedside::audit(&native, scoring.bed_size).map_err(|e| format!("{}: {e}", z.id))?;
    let paired = if room.kind == "bedroom" {
        let dedicated = z.kind == "study";
        if desks.len() != seats.len()
            || desks.len() > 1
            || (dedicated && desks.is_empty())
            || (!dedicated && room.zones.len() > 1 && !desks.is_empty())
        {
            return Err(format!(
                "{}: bedroom desk and chair must form a single pair",
                z.id
            ));
        }
        if let (Some(&(p, n)), Some(&(chair, dir))) = (desks.first(), seats.first()) {
            if !desk_chair_matches(p, n, chair, dir)
                || !style::stand(grid, plus(chair, rot([0, 0, -1], dir)))
            {
                return Err(format!("{}: bedroom chair must face its usable desk", z.id));
            }
            Some(json!({"desk":p,"chair":chair}))
        } else {
            None
        }
    } else {
        None
    };
    let meals = meal_audit(&z.kind, &native)?;
    let min = minimum(&z.kind, z.cells.len());
    if !decor
        .keys()
        .any(|key| !matches!(family(key), "door" | "curtain"))
        || decor.values().sum::<usize>() < min
        || (min >= 3 && decor.len() < 2)
    {
        return Err(format!(
            "{}: need {min} raised details and varied models, found {decor:?}",
            z.id
        ));
    }
    Ok(
        json!({"ratings":ratings,"scoring":scoring,"room_type":room.kind,"theme":z.kind,"required_families":required(&z.kind),"fixtures":fixtures,"off_preference":fallback,"checked":actual.len(),"desk_pair":paired,"bedside":bedside,
        "arrangement":crate::decor::report(&z.kind,&native,&ratings,scoring.restrained,z.cells.len()),"meal_compositions":meals,"raised_detail_models":decor,"minimum_raised_details":min}),
    )
}
