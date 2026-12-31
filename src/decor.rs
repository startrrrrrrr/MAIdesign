//! Size is a placement envelope, never a replacement for L0 parts or support.
use crate::{P, aesthetic, geometry::Piece, layout::distance, media, scenes};
use serde_json::{Value, json};

pub fn scale(key: &str) -> Option<&'static str> {
    if key == "doll" {
        return Some("small");
    }
    let m = media::get(key).ok()?;
    let [w, h, d] = m.size;
    match m.layer.as_str() {
        "tabletop" => Some("small"),
        "wall" if !matches!(scenes::family(key), "door" | "curtain") => Some("wall"),
        "ceiling" => Some("hanging"),
        "floor" if crate::scoring::decorative(key) => {
            Some(if w * d >= 2 && (w * h * d >= 4 || m.height_px >= 24) {
                "large"
            } else {
                "medium"
            })
        }
        "wall" if crate::scoring::decorative(key) => Some("opening"),
        "rug" if crate::scoring::decorative(key) => Some("textile"),
        _ => None,
    }
}
pub fn profile(key: &str) -> Value {
    let Some(class) = scale(key) else {
        return Value::Null;
    };
    let Ok(m) = media::get(key) else {
        return json!({"scale":class,"layer":"tabletop","reserved_cells":1,"support_fraction":1.0});
    };
    let [w, h, d] = m.size;
    json!({"scale":class,"layer":m.layer,"size":m.size,"reserved_cells":w*h*d,
        "footprint_cells":w*d,"height_px":m.height_px,
        "support_fraction":(m.layer=="tabletop").then(||aesthetic::table_fraction(key))})
}

// Compare named anchors, not a template ID or a random seed. Twice the plan
// centre preserves half-cells on even widths. Distances ignore yaw and mirrors.
pub type Signature = [i64; 3];
pub fn anchors(theme: &str) -> Option<[&'static str; 3]> {
    Some(match theme {
        "wash" => ["sink", "shower", "wc"],
        "cooking" => ["sink", "oven", "fridge"],
        "sleep" => ["bed", "nightstand", "wardrobe"],
        "media" => ["coffee", "sofa", "tv"],
        "prep" => ["island", "larder", "sideboard"],
        "laundry" => ["sink", "wash_unit", "basket"],
        _ => return None,
    })
}
pub fn signature(theme: &str, items: &[(&str, P, usize)]) -> Option<Signature> {
    let [a, b, c] = anchors(theme)?.map(|family| {
        let &(key, p, n) = items.iter().find(|i| scenes::family(i.0) == family)?;
        let m = Piece::new(key, p, n);
        let [w, _, d] = m.size();
        let other = m.at(w - 1, 0, d - 1);
        Some([p[0] + other[0], 0, p[2] + other[2]])
    });
    let (a, b, c) = (a?, b?, c?);
    Some([distance(a, b), distance(b, c), distance(c, a)])
}
pub fn prior_uses(history: &std::collections::BTreeMap<&str, usize>, key: &str) -> usize {
    history.get(key).copied().unwrap_or(0)
}
pub fn accent(key: &str) -> bool {
    if key == "doll" {
        return true;
    }
    if matches!(scenes::family(key), "door" | "curtain") {
        return false;
    }
    media::get(key).is_ok_and(|m| matches!(m.layer.as_str(), "tabletop" | "wall" | "ceiling"))
        || scenes::feature(key).is_some()
        || matches!(
            scenes::family(key),
            "plant" | "blankets" | "market_crate" | "floor_basket" | "record_rack"
        )
}

pub fn tier(theme: &str, key: &str, restrained: bool) -> &'static str {
    let k = crate::library::base(key);
    let family = scenes::family(k);
    let core = scenes::prefers(theme, k);
    let quiet = restrained || matches!(theme, "training" | "equipment");
    if quiet
        && (matches!(
            scenes::feature(k),
            Some("play" | "plush" | "craft" | "fireplace")
        ) || matches!(
            k,
            "doll"
                | "bloom_dish"
                | "bud_vase"
                | "gingham_curtain"
                | "blankets"
                | "keepsakes"
                | "market_crate"
                | "postcard_line"
                | "rag_bear"
                | "clock"
        ))
    {
        return "forbidden";
    }
    if theme == "circulation"
        && !matches!(
            family,
            "door" | "curtain" | "key_board" | "picture" | "pin_board"
        )
        && !matches!(k, "welcome" | "double_welcome" | "art_print")
    {
        return "forbidden";
    }
    if !accent(k) {
        return if core { "core" } else { "neutral" };
    }
    if theme == "circulation" {
        return if matches!(k, "key_board" | "picture" | "art_print" | "pin_board") {
            "core"
        } else {
            "forbidden"
        };
    }
    if matches!(theme, "cooking" | "prep")
        && family == "flowers"
        && !matches!(k, "herb_pots" | "mint_bowl" | "chive_crock")
    {
        return "forbidden";
    }
    if matches!(family, "plant" | "flowers" | "vine") {
        return "neutral";
    }
    if matches!(
        theme,
        "wash" | "laundry" | "cooking" | "prep" | "equipment" | "training"
    ) && !core
    {
        return "forbidden";
    }
    if core {
        "core"
    } else if matches!(k, "art_print" | "picture" | "shelf") {
        "neutral"
    } else {
        "forbidden"
    }
}

pub fn carrier(theme: &str, key: &str, base: &str) -> bool {
    if !scenes::supports(key, base) {
        return false;
    }
    let k = crate::library::base(key);
    if let Some(rule) = scenes::meal(theme)
        && crate::library::base(base) == rule.base
    {
        return rule.low.contains(&k) || rule.high.contains(&k);
    }
    match scenes::family(base) {
        "table" if theme != "conference" => matches!(
            k,
            "book_stack" | "pencil_cup" | "writing" | "mail_tray" | "terrarium" | "table_bonsai"
        ),
        "nightstand" => {
            matches!(k, "flowers" | "book_stack" | "clock")
                && media::get(key).is_ok_and(|m| m.size == [1, 1, 1])
        }
        _ => true,
    }
}
pub fn table_check(
    width: usize,
    used: f64,
    key: &str,
    heights: &[i32],
) -> Result<(), &'static str> {
    if used + aesthetic::table_fraction(key) > 0.60 * width as f64 {
        return Err("table_free_limit");
    }
    if let Ok(m) = media::get(key)
        && heights.iter().any(|h| (*h - m.height_px).abs() < 3)
    {
        return Err("table_height_gap");
    }
    Ok(())
}
pub fn elevated(
    piece: Piece<'_>,
    floor: i32,
    reserved: &crate::layout::Cells,
    below: impl Fn(P) -> bool,
) -> Result<(), &'static str> {
    if !matches!(piece.layer(), "wall" | "ceiling") {
        return Ok(());
    }
    let cells = piece.cells();
    if piece.layer() == "ceiling" && !cells.is_disjoint(reserved) {
        return Err("lamp_mount_reserved");
    }
    if piece.layer() == "wall"
        && !matches!(scenes::family(piece.key), "curtain" | "door")
        && (!(floor + 1..=floor + 2).contains(&piece.p[1])
            || cells.iter().any(|&[x, y, z]| {
                y >= floor + 2 && !cells.contains(&[x, floor + 1, z]) && !below([x, floor + 1, z])
            }))
    {
        return Err("light_shadow_pocket");
    }
    Ok(())
}
pub fn quota(theme: &str, area: usize, quiet: bool) -> usize {
    let floor = scenes::minimum(theme, area);
    if theme == "circulation" {
        return floor + area.div_ceil(48);
    }
    // Leave capacity for the mandatory plant tiers, supported dolls and
    // independent food display even in a compact room.
    floor
        + if quiet {
            3 + area.div_ceil(42)
        } else {
            6 + area.div_ceil(24)
        }
}
pub fn feature_ok(key: &str, existing: bool, primary: bool) -> bool {
    scenes::feature(key).is_none() || (!existing && primary)
}
pub fn cluster(centers: &mut Vec<P>, p: P) -> usize {
    let nearest = centers
        .iter()
        .enumerate()
        .min_by_key(|(_, q)| distance(**q, p));
    if let Some((i, &q)) = nearest
        && (centers.len() >= 3 || distance(q, p) < 9)
    {
        return i + 1;
    }
    centers.push(p);
    centers.len()
}
pub fn report(
    theme: &str,
    items: &[(&str, P, usize)],
    ratings: &[Value],
    quiet: bool,
    area: usize,
) -> Value {
    let mut centers = vec![];
    let details = ratings
        .iter()
        .filter_map(|r| {
            let k = r["key"].as_str()?;
            if !accent(k) {
                return None;
            }
            let p: P = serde_json::from_value(r["position"].clone()).ok()?;
            let carrier = items
                .iter()
                .find(|&&(key, origin, n)| {
                    (media::tabletop(key) || crate::bedside::pillow_support(key))
                        && Piece::new(key, origin, n)
                            .cells()
                            .contains(&media::plus(p, [0, -1, 0]))
                })
                .map(|&(key, pos, _)| json!({"key":key,"position":pos}));
            let fit = profile(k);
            Some(
                json!({"key":k,"model":r["model"],"position":p,"layer":fit["layer"],
            "role":r["role"],"fit":fit,"carrier":carrier,"tier":tier(theme,k,quiet),
            "score_breakdown":r["rating"],"accent_cluster":cluster(&mut centers,p)}),
            )
        })
        .collect::<Vec<_>>();
    json!({"anchors":anchors(theme),"pair_distance_squared_x4":signature(theme,items),
        "accepted_decor":details,"accent_centers":centers,"max_decor":quota(theme,area,quiet)})
}

pub fn validate(
    z: &crate::layout::Zone,
    items: &[(&str, P, usize)],
    ratings: &[Value],
    reserved: &crate::layout::Cells,
    quiet: bool,
) -> crate::Res<()> {
    let mut feature = false;
    let mut walls = vec![];
    for &(key, p, n) in items {
        if !feature_ok(key, feature, true) {
            return Err("feature_cap".into());
        }
        feature |= scenes::feature(key).is_some();
        let piece = Piece::new(key, p, n);
        elevated(piece, z.b[1], reserved, |below| {
            items.iter().any(|&(k, v, t)| {
                let other = Piece::new(k, v, t);
                other.layer() == "floor" && other.size()[1] >= 2 && other.cells().contains(&below)
            })
        })
        .map_err(|code| format!("{code}: {key} at {p:?}"))?;
        if piece.layer() == "wall" && accent(key) {
            if walls.iter().any(|&v| distance(v, p) < 9) {
                return Err(format!("wall_spacing: {key} at {p:?}"));
            }
            walls.push(p);
        }
        if media::tabletop(key) {
            let surface = piece.cells();
            let mut total = 0.;
            let mut heights = vec![];
            let mut positions = vec![];
            for &(k, pos, _) in items.iter().filter(|i| {
                surface.contains(&media::plus(i.1, [0, -1, 0]))
                    && media::get(i.0).is_ok_and(|m| m.layer == "tabletop")
            }) {
                if !carrier(&z.kind, k, key) {
                    return Err(format!("carrier_mismatch: {k} on {key}"));
                }
                if scenes::meal(&z.kind).is_none()
                    && positions.iter().any(|&v| distance(v, pos) <= 1)
                {
                    return Err(format!("carrier_spacing: {k} at {pos:?}"));
                }
                table_check(surface.len(), total, k, &heights)
                    .map_err(|code| format!("{code}: {k} on {key} at {p:?}"))?;
                total += aesthetic::table_fraction(k);
                heights.push(media::get(k)?.height_px);
                positions.push(pos);
            }
        }
    }
    let count = ratings
        .iter()
        .filter(|r| r["key"].as_str().is_some_and(accent))
        .count();
    if count > quota(&z.kind, z.cells.len(), quiet) {
        return Err("restraint_stop: decor quota exceeded".into());
    }
    Ok(())
}

/// Summarize by room while preserving the original zone of each decision.
/// Rejections are counts of attempted placements, not of distinct models.
pub fn by_room(groups: &[Value]) -> Value {
    let mut rooms = std::collections::BTreeMap::<String, Value>::new();
    for g in groups {
        let r = rooms
            .entry(g["room"].as_str().unwrap_or_default().to_owned())
            .or_insert_with(|| json!({"accepted_decor":[],"rejection_reasons":{}}));
        let plan = if g.get("scene").is_some() {
            &g["scene"]
        } else {
            g
        };
        if let Some(items) = plan["arrangement"]["accepted_decor"].as_array() {
            for item in items {
                let mut entry = item.clone();
                entry["zone"] = g["zone"].clone();
                r["accepted_decor"].as_array_mut().unwrap().push(entry)
            }
        }
        if let Some(map) = g["rejection_reasons"].as_object() {
            for (reason, count) in map {
                let cell = &mut r["rejection_reasons"][reason];
                *cell =
                    json!(cell.as_u64().unwrap_or_default() + count.as_u64().unwrap_or_default())
            }
        }
    }
    json!(rooms)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn named_relationships_ignore_rotation_and_translation() {
        let kit = [
            ("basin", [2, 0, 4], 0),
            ("bath_tub", [0, 0, 0], 1),
            ("wc", [5, 0, 2], 3),
        ];
        let reference = signature("wash", &kit).unwrap();
        for n in 0..4 {
            let mut moved =
                kit.map(|(k, p, d)| (k, media::plus([20, 8, 16], media::rot(p, n)), (d + n) % 4));
            assert_eq!(signature("wash", &moved), Some(reference));
            moved[2].1[0] += 3;
            assert_ne!(signature("wash", &moved), Some(reference));
        }
        assert_eq!(signature("wash", &kit[..2]), None);
    }
    #[test]
    fn size_and_mount_are_independent_of_theme() {
        for k in ["hearth", "aquarium", "upright_piano"] {
            assert_eq!(scale(k), Some("large"));
        }
        for k in ["doll", "wood_blocks", "rag_bear", "spice_jars"] {
            assert_eq!(scale(k), Some("small"));
        }
        assert_eq!(scale("guitar_stand"), Some("medium"));
        assert_eq!(scale("wall_lute"), Some("wall"));
        assert_eq!(scale("fridge"), None);
        assert_eq!(profile("hearth")["reserved_cells"], 4);
        assert!(profile("wood_blocks")["support_fraction"].as_f64().unwrap() < 0.6);
    }
}
