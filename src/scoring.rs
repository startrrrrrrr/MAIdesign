//! The same soft preferences rank design candidates and real placements.
//! Mandatory families, physical fit and the scene policy are checked separately.
use crate::{Res, layout::Zone, media, scenes, style};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

type Scores = BTreeMap<String, u8>;
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    styles: Scores,
    uses: Scores,
    scenes: Scores,
    warmth: u8,
    tags: Vec<String>,
    confidence: u8,
}
static ALL: LazyLock<BTreeMap<String, Profile>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("profiles.json")).expect("bundled furniture profiles")
});
static DOLLS: LazyLock<BTreeMap<String, Profile>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("doll_profiles.json")).expect("bundled variant profiles")
});
const STYLES: [&str; 6] = [
    "warm",
    "country",
    "classic",
    "modern",
    "clean",
    "industrial",
];
pub fn decorative(key: &str) -> bool {
    ALL.get(crate::library::base(key))
        .is_some_and(|p| p.uses.get("decor").is_some_and(|&v| v > 0))
}
pub fn profile(key: &str) -> Value {
    let mut profile = json!(
        ALL.get(crate::library::base(key))
            .unwrap_or_else(|| &DOLLS[key])
    );
    if let Some(m) = crate::library::model(key) {
        profile["styles"] = json!(m.styles);
        profile["warmth"] = json!(m.warmth);
    }
    profile
}
pub fn registry(keys: &BTreeSet<&str>) -> Res<()> {
    if &ALL.keys().map(String::as_str).collect::<BTreeSet<_>>() != keys {
        return Err("Unscored furniture in registry".into());
    }
    let species =
        ["pokedoll", "companion", "third_doll"].map(|r| crate::aesthetic::doll("residential", r));
    if DOLLS.len() != species.len() || !species.iter().all(|k| DOLLS.contains_key(*k)) {
        return Err("incomplete doll profiles".into());
    }
    for (key, p) in ALL.iter().chain(DOLLS.iter()) {
        let group = if DOLLS.contains_key(key) {
            "doll"
        } else {
            key.as_str()
        };
        let tag = p.tags.iter().any(|v| v == "装饰");
        if p.uses.is_empty()
            || p.scenes.is_empty()
            || p.warmth > 100
            || p.confidence != 100
            || p.styles.len() != STYLES.len()
            || !STYLES.iter().all(|k| p.styles.contains_key(*k))
            || p.styles
                .values()
                .chain(p.uses.values())
                .chain(p.scenes.values())
                .any(|&x| x > 100)
            || tag != (p.uses.get("decor").copied().unwrap_or(0) > 0)
            || p.scenes.keys().any(|theme| !scenes::prefers(theme, group))
        {
            return Err(format!("Invalid scoring profile {key}"));
        }
    }
    Ok(())
}
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Weights {
    style: u16,
    purpose: u16,
    scene: u16,
    decor: u16,
    warmth: u16,
    fit: u16,
    variety: u16,
}
impl Default for Weights {
    fn default() -> Self {
        Self {
            style: 20,
            purpose: 24,
            scene: 22,
            decor: 10,
            warmth: 8,
            fit: 9,
            variety: 7,
        }
    }
}
impl Weights {
    fn values(self) -> [u16; 7] {
        [
            self.style,
            self.purpose,
            self.scene,
            self.decor,
            self.warmth,
            self.fit,
            self.variety,
        ]
    }
}
#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct WeightOverrides {
    style: Option<u16>,
    purpose: Option<u16>,
    scene: Option<u16>,
    decor: Option<u16>,
    warmth: Option<u16>,
    fit: Option<u16>,
    variety: Option<u16>,
}
impl WeightOverrides {
    fn apply(&self, base: Weights) -> Weights {
        Weights {
            style: self.style.unwrap_or(base.style),
            purpose: self.purpose.unwrap_or(base.purpose),
            scene: self.scene.unwrap_or(base.scene),
            decor: self.decor.unwrap_or(base.decor),
            warmth: self.warmth.unwrap_or(base.warmth),
            fit: self.fit.unwrap_or(base.fit),
            variety: self.variety.unwrap_or(base.variety),
        }
    }
}
#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preference {
    style: Option<String>,
    purpose: Option<String>,
    warmth: Option<u8>,
    weights: WeightOverrides,
}
#[derive(Default, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    bed_sizes: BTreeMap<String, crate::bedside::Size>,
    default: Preference,
    by_theme: BTreeMap<String, Preference>,
}
impl Config {
    pub fn check(&self) -> Res<()> {
        for k in self.by_theme.keys() {
            if !scenes::prefers(k, "welcome") {
                return Err(format!("unknown furniture theme {k}"));
            }
        }
        for p in self.by_theme.values().chain([&self.default]) {
            if let Some(x) = p.style.as_deref()
                && x != "auto"
                && !STYLES.contains(&x)
            {
                return Err(format!("unknown furniture style {x}"));
            }
            if let Some(x) = p.purpose.as_deref()
                && x != "auto"
                && !ALL.values().any(|v| v.uses.contains_key(x))
            {
                return Err(format!("unknown furniture purpose {x}"));
            }
            let weights = p
                .weights
                .apply(self.default.weights.apply(Weights::default()))
                .values();
            if p.warmth.is_some_and(|x| x > 100)
                || weights.iter().all(|&w| w == 0)
                || weights.iter().any(|&w| w > 1000)
            {
                return Err("furniture preferences need warmth 0..100 and weights 0..1000 with a positive sum".into());
            }
        }
        Ok(())
    }
    pub fn check_beds(&self, rooms: &[crate::layout::Room]) -> Res<()> {
        for key in self.bed_sizes.keys() {
            if key != "*"
                && !rooms
                    .iter()
                    .flat_map(|r| &r.zones)
                    .any(|z| z.kind == "sleep" && z.id == *key)
            {
                return Err(format!("bed_sizes: {key} is not a sleep zone"));
            }
        }
        Ok(())
    }
    pub fn explicit_bed_size(&self, z: &Zone) -> Option<crate::bedside::Size> {
        self.bed_sizes
            .get(&z.id)
            .or_else(|| self.bed_sizes.get("*"))
            .copied()
    }
    fn bed_size(&self, z: &Zone) -> Option<crate::bedside::Size> {
        (z.kind == "sleep").then(|| {
            self.explicit_bed_size(z)
                .unwrap_or_else(|| crate::bedside::Size::automatic(z))
        })
    }
    pub fn resolve(&self, typ: &str, z: &Zone) -> Context {
        let base = &self.default;
        let over = self.by_theme.get(&z.kind).unwrap_or(base);
        let (sty, heat) = match typ {
            "courtyard" | "古风院落" => ("classic", 74),
            "homestay" | "民宿" | "cafe" | "咖啡馆" => ("country", 83),
            "pokecenter" | "宝可梦中心" | "research" | "研究所" => ("clean", 46),
            "gym" | "道馆" => ("industrial", 48),
            "shop" | "商店" => ("modern", 63),
            t if style::neutral(t) => ("modern", 53),
            _ => ("warm", 84),
        };
        let choice = over
            .style
            .as_ref()
            .or(base.style.as_ref())
            .filter(|v| *v != "auto");
        let purpose = over
            .purpose
            .as_ref()
            .or(base.purpose.as_ref())
            .filter(|v| *v != "auto");
        Context {
            bed_size: self.bed_size(z),
            restrained: crate::style::neutral(typ),
            cafe: matches!(typ, "cafe" | "咖啡馆"),
            style: choice.cloned().unwrap_or_else(|| sty.into()),
            purpose: purpose.cloned(),
            warmth: over.warmth.or(base.warmth).unwrap_or(heat),
            weights: over.weights.apply(base.weights.apply(Weights::default())),
        }
    }
}
#[derive(Clone, Serialize)]
pub struct Context {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bed_size: Option<crate::bedside::Size>,
    #[serde(skip)]
    cafe: bool,
    pub restrained: bool,
    style: String,
    purpose: Option<String>,
    warmth: u8,
    weights: Weights,
}
#[derive(Debug, Serialize)]
pub struct Rating {
    pub score_100: u32, // score in hundredths of a point, platform-independent
    style: u8,
    purpose: u8,
    scene: u8,
    decor: u8,
    warmth: u8,
    fit: u8,
    variety: u8,
    prior_count: usize,
}
fn jobs(theme: &str) -> &'static [&'static str] {
    match theme {
        "conversation" => &["social", "rest", "music", "display", "play"],
        "media" => &["media", "rest", "social", "display"],
        "sleep" => &["sleep", "textile", "storage", "grooming"],
        "study" | "reading" => &["reading", "work", "storage"],
        "cooking" | "prep" => &["cooking", "cooling", "storage"],
        "dining" => &["dining", "seating", "social"],
        "wash" => &["wash", "grooming", "textile"],
        "laundry" => &["laundry", "wash", "storage"],
        "care" | "counter" => &["service", "work", "display"],
        "conference" | "presentation" => &["work", "seating", "media"],
        "training" | "equipment" => &["training", "storage"],
        _ => &["entry", "art", "greenery"],
    }
}
impl Context {
    pub fn style_name(&self) -> &str {
        &self.style
    }
    pub fn dolls(&self, z: &Zone) -> [&'static str; 3] {
        let typ = if self.cafe { "cafe" } else { "residential" };
        let mut keys =
            ["pokedoll", "companion", "third_doll"].map(|role| crate::aesthetic::doll(typ, role));
        keys.sort_by_key(|k| std::cmp::Reverse(self.rate(z, k, 0).score_100));
        keys
    }
    pub fn resolved_key<'a>(&self, z: &Zone, key: &'a str, role: &str) -> &'a str {
        if key != "doll" {
            return key;
        }
        let i = match role {
            "companion" => 1,
            "third_doll" => 2,
            _ => 0,
        };
        self.dolls(z)[i]
    }
    pub fn requested(&self, key: &str) -> bool {
        self.weights.purpose > 0
            && self
                .purpose
                .as_ref()
                .is_some_and(|job| ALL[crate::library::base(key)].uses.get(job) == Some(&100))
    }
    pub fn rate(&self, z: &Zone, key: &str, prior: usize) -> Rating {
        let p = ALL
            .get(crate::library::base(key))
            .unwrap_or_else(|| &DOLLS[key]);
        let scene = p.scenes.get(&z.kind).copied().unwrap_or(15);
        let purpose = if let Some(target) = &self.purpose {
            p.uses.get(target).copied().unwrap_or(0)
        } else {
            jobs(&z.kind)
                .iter()
                .filter_map(|k| p.uses.get(*k).copied())
                .max()
                .unwrap_or(if scene >= 70 { 70 } else { 20 })
        };
        let decor = p.uses.get("decor").copied().unwrap_or(0);
        let online = crate::library::model(key);
        let warmth = 100 - online.map_or(p.warmth, |m| m.warmth).abs_diff(self.warmth);
        let style = online
            .and_then(|m| m.styles.get(&self.style))
            .copied()
            .unwrap_or(p.styles[&self.style]);
        let area = z.cells.len().max(1);
        let fit = media::get(key).map_or(100, |a| {
            if a.layer != "floor" {
                return 100;
            }
            let footprint = (a.size[0] * a.size[2]) as usize;
            let target = (area / 36).clamp(1, 4);
            (100usize.saturating_sub(footprint.abs_diff(target) * 11)).max(15) as u8
        });
        let variety = match prior {
            0 => 100,
            1 => 38,
            2 => 12,
            _ => 0,
        };
        let w = self.weights.values();
        let total: u32 = w.iter().map(|&n| u32::from(n)).sum();
        let sum: u32 = w
            .into_iter()
            .zip([style, purpose, scene, decor, warmth, fit, variety])
            .map(|(weight, v)| u32::from(weight) * u32::from(v))
            .sum();
        Rating {
            score_100: (100 * sum + total / 2) / total.max(1),
            style,
            purpose,
            scene,
            decor,
            warmth,
            fit,
            variety,
            prior_count: prior,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn music_and_repetition() {
        let z = Zone {
            id: "a".into(),
            kind: "conversation".into(),
            b: [0; 6],
            cells: Default::default(),
        };
        let cfg: Config = serde_json::from_value(
            json!({"by_theme":{"conversation":{"purpose":"music","weights":{"purpose":90}}}}),
        )
        .unwrap();
        cfg.check().unwrap();
        let c = cfg.resolve("residential", &z);
        assert!(c.rate(&z, "upright_piano", 0).score_100 > c.rate(&z, "plant", 0).score_100);
        assert!(c.rate(&z, "plant", 0).score_100 > c.rate(&z, "plant", 1).score_100);
    }
    #[test]
    fn theme_weight_inherits_other_dimensions() {
        let cfg:Config=serde_json::from_value(json!({"default":{"weights":{"style":38}},"by_theme":{"media":{"weights":{"decor":46}}}})).unwrap();
        cfg.check().unwrap();
        let z = Zone {
            id: "b".into(),
            kind: "media".into(),
            b: [0; 6],
            cells: Default::default(),
        };
        let c = cfg.resolve("民宿", &z);
        assert_eq!(c.weights.values(), [38, 24, 22, 46, 8, 9, 7]);
        assert_eq!(c.style, "country");
    }
    #[test]
    fn catalog_and_limits() {
        let keys = scenes::models().chain(["pc", "healer", "doll"]).collect();
        registry(&keys).unwrap();
        let p = &ALL["upright_piano"];
        assert_eq!(p.uses["music"], 100);
        assert!(p.uses["decor"] > 0 && !ALL["wc"].uses.contains_key("decor"));
        assert!(!scenes::allows("kitchen", "cooking", "upright_piano"));
        for bad in [
            json!({"default":{"purpose":"spurious"}}),
            json!({"by_theme":{"xyz":{}}}),
            json!({"default":{"warmth":120}}),
            json!({"default":{"weights":{"style":0,"scene":0,"purpose":0,"warmth":0,"fit":0,"variety":0,"decor":0}}}),
        ] {
            assert!(
                serde_json::from_value::<Config>(bad)
                    .unwrap()
                    .check()
                    .is_err()
            );
        }
    }
}
