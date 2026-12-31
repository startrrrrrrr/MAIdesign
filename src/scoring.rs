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
    by_room: BTreeMap<String, Preference>,
    #[serde(skip)]
    pub owners: BTreeMap<String, Portrait>,
    #[serde(skip)]
    pub picks: BTreeMap<String, BTreeMap<String, &'static str>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    bed_sizes: BTreeMap<String, crate::bedside::Size>,
    default: Preference,
    by_theme: BTreeMap<String, Preference>,
}
#[derive(Debug, Clone, Serialize)]
pub struct Portrait {
    pub description: String,
    pub style: String,
    pub interest: String,
    pub warmth: u8,
}
impl Config {
    // Resolve once before the catalog is ranked. Stable room order avoids
    // changing a room's taste when a placement search backtracks.
    pub fn personalize(&mut self, rooms: &[crate::layout::Room], typ: &str, seed: u64) -> Res<()> {
        for key in self.by_room.keys() {
            if !rooms.iter().any(|r| &r.id == key) {
                return Err(format!("furniture_preferences.by_room: unknown room {key}"));
            }
        }
        self.owners.clear();
        let mut uses = BTreeMap::new();
        let mut sorted = rooms.iter().collect::<Vec<_>>();
        sorted.sort_by_key(|r| &r.id);
        for room in sorted {
            let kind = room.kind.as_str();
            let n = uses.entry(kind).or_insert(0usize);
            let index = (scenes::rank(seed, kind) as usize).wrapping_add(*n);
            *n += 1;
            let gentle = style::home(typ)
                || matches!(
                    typ,
                    "homestay" | "民宿" | "hotel" | "酒店" | "cafe" | "咖啡馆"
                );
            let interests: &[(&str, &str)] = match kind {
                "kitchen" | "dining" => &[
                    ("cooking", "细心，习惯按做饭次序收纳，常用碗盘靠近操作面"),
                    (
                        "greenery",
                        "喜欢照料香草，习惯让窗前保持通透，只在台角留一小盆绿植",
                    ),
                    (
                        "dining",
                        "喜欢邀朋友吃饭，把餐具成组收好，桌面留出分享菜肴的地方",
                    ),
                ],
                "bath" => &[
                    (
                        "grooming",
                        "讲究整洁，常用洗漱用品集中摆在镜旁，水槽两侧留空",
                    ),
                    (
                        "textile",
                        "喜欢柔软织物，把卷巾和换洗用品放在干区顺手的位置",
                    ),
                    ("greenery", "喜欢自然光，习惯用一小簇绿叶柔化洗手台的边角"),
                ],
                "passage" => &[("entry", "做事利落，进门先收好随身物品，保留通畅的转身空间")],
                "study" | "reading" | "work" => &[
                    (
                        "reading",
                        "喜欢深入阅读，书和纸笔放在惯用手一侧，保留整块书写面",
                    ),
                    (
                        "craft",
                        "喜欢手作，工作中习惯把材料分类放在桌侧，作品留在视线前方",
                    ),
                    (
                        "art",
                        "观察细致，喜欢画画，用一张小画和一本画册回应桌面的色彩",
                    ),
                ],
                "care" | "reception" | "training" | "meeting" => &[
                    (
                        "service",
                        "重视秩序，常用资料集中在服务台侧边，正面留给来访者",
                    ),
                    (
                        "display",
                        "习惯把重点展品放在清楚可见的位置，保持通道和操作面干净",
                    ),
                ],
                _ if !gentle => &[
                    ("work", "专注务实，常用物品触手可及，装饰以简洁的线条为主"),
                    ("art", "偏爱安静的环境，只用一处低对比挂画作视线落点"),
                ],
                _ => &[
                    (
                        "reading",
                        "安静慢热，睡前喜欢读书，把书和柔光小灯放在顺手的一侧",
                    ),
                    (
                        "music",
                        "热爱音乐，习惯把乐器放在可取用的墙边，留出一块安静的练习角",
                    ),
                    (
                        "greenery",
                        "喜欢养花，早晨会照看窗边的植物，偏爱浅木与柔软织物",
                    ),
                    (
                        "play",
                        "爱收集小模型，愿意把喜欢的玩偶或积木留在视线能到达的搁板上",
                    ),
                    (
                        "art",
                        "喜欢旅行写生，习惯把小幅画作和纪念品分散在两个相互呼应的位置",
                    ),
                    (
                        "aquarium",
                        "性格沉静，喜欢观察水景，倾向把一个安静的景缸留给视线最好的位置",
                    ),
                ],
            };
            let (interest, phrase) = interests[index % interests.len()];
            let styles = if matches!(typ, "courtyard" | "古风院落") {
                [("classic", 78), ("country", 75), ("classic", 73)]
            } else if gentle {
                [("warm", 87), ("country", 80), ("classic", 76)]
            } else if matches!(typ, "gym" | "道馆") {
                [("industrial", 45), ("modern", 49), ("industrial", 53)]
            } else {
                [("clean", 50), ("modern", 56), ("clean", 46)]
            };
            let (sty, heat) = styles[index % styles.len()];
            let p = self.by_room.get(&room.id);
            let style = p
                .and_then(|v| v.style.as_deref())
                .or(self.default.style.as_deref())
                .filter(|s| *s != "auto")
                .unwrap_or(sty);
            let warmth = p
                .and_then(|v| v.warmth)
                .or(self.default.warmth)
                .unwrap_or(heat);
            // A user-stated purpose also belongs in the portrait. Keep it
            // consistent with the ranked choices and with the Dot brief.
            let preferred = p
                .and_then(|v| v.purpose.as_deref())
                .or(self.default.purpose.as_deref())
                .filter(|s| *s != "auto");
            let interest = preferred.unwrap_or(interest);
            let phrase = if let Some(pref) = preferred {
                interests
                    .iter()
                    .find(|(k, _)| *k == pref)
                    .map(|(_, v)| (*v).to_owned())
                    .unwrap_or_else(|| {
                        format!("重视实用和秩序，喜欢围绕 {pref} 安排日常物品，保留清晰的活动面")
                    })
            } else {
                phrase.to_owned()
            };
            let subject = if gentle {
                "房间主人"
            } else {
                "这里的常用者"
            };
            let theme = match style {
                "warm" => "温暖居家",
                "classic" => "古典",
                "clean" => "清爽简洁",
                "country" => "田园",
                "modern" => "现代",
                "industrial" => "工业",
                s => s,
            };
            self.owners.insert(room.id.clone(), Portrait {
                description: format!("{subject}{phrase}。家具以{theme}风格为主，个人陈设放在不妨碍日常活动的位置。"),
                interest:interest.to_string(), style:style.into(), warmth,
            });
        }
        Ok(())
    }
    // Allocate the scarce sizes and explicit pins before flexible rooms.
    // A later room can displace an earlier pick only if the earlier room
    // also has a legal replacement.
    pub fn allocate(&mut self, rooms: &[crate::layout::Room], typ: &str, seed: u64) -> Res<()> {
        type Need = (String, String, Vec<&'static str>);
        fn assign(
            i: usize,
            needs: &[Need],
            chosen: &mut BTreeMap<&'static str, usize>,
            visited: &mut BTreeSet<&'static str>,
        ) -> bool {
            for &k in &needs[i].2 {
                if !visited.insert(k) {
                    continue;
                }
                if let Some(j) = chosen.get(k).copied()
                    && !assign(j, needs, chosen, visited)
                {
                    continue;
                }
                chosen.insert(k, i);
                return true;
            }
            false
        }
        self.picks.clear();
        let mut needs = Vec::<Need>::new();
        for r in rooms {
            let warm = crate::aesthetic::cozy(typ, &r.kind);
            let mut seen = BTreeSet::new();
            for z in &r.zones {
                let prefs = self.resolve(typ, z);
                for &(family, _) in scenes::required(&z.kind) {
                    if !matches!(family, "bed" | "table" | "seating") || !seen.insert(family) {
                        continue;
                    }
                    let fixed = r
                        .zones
                        .iter()
                        .flat_map(crate::library::targets)
                        .find(|t| scenes::family(t.key) == family);
                    let mut pool = scenes::models()
                        .filter(|&k| {
                            if scenes::family(k) != family
                                || !scenes::allows(&r.kind, &z.kind, k)
                                || fixed.is_some_and(|t| t.key != k)
                            {
                                return false;
                            }
                            match crate::library::base(k) {
                                "single_bed" => {
                                    prefs.bed_size == Some(crate::bedside::Size::Single)
                                }
                                "bed" | "quilt_bed" => {
                                    prefs.bed_size == Some(crate::bedside::Size::Double)
                                        && (crate::library::base(k) == "quilt_bed") == warm
                                }
                                "linen_chair" => warm,
                                "willow" | "reed" | "chair" => {
                                    !warm || crate::library::model(k).is_some()
                                }
                                _ => true,
                            }
                        })
                        .collect::<Vec<_>>();
                    pool.sort_by_cached_key(|&k| {
                        let score = prefs.rate(z, k, 0).score_100;
                        (
                            crate::library::priority(k) != 0,
                            std::cmp::Reverse(
                                score
                                    + if crate::library::model(k).is_some() {
                                        900
                                    } else {
                                        0
                                    },
                            ),
                            scenes::rank(scenes::rank(seed, &r.id), k),
                        )
                    });
                    needs.push((r.id.clone(), family.into(), pool));
                }
            }
        }
        needs.sort_by_key(|v| v.2.len());
        let mut chosen = BTreeMap::new();
        for (i, (id, kind, pool)) in needs.iter().enumerate() {
            if !assign(i, &needs, &mut chosen, &mut BTreeSet::new()) {
                return Err(format!(
                    "房间 {id} 的 {kind} 缺少不重复且适用的款式，当前匹配 {} 款。请检查 library.json 的候选限额、指定 ID、床型和目标模组。",
                    pool.len()
                ));
            }
        }
        for (k, i) in chosen {
            self.picks
                .entry(needs[i].0.clone())
                .or_default()
                .insert(needs[i].1.clone(), k);
        }
        Ok(())
    }
    pub fn check(&self) -> Res<()> {
        for k in self.by_theme.keys() {
            if !scenes::prefers(k, "welcome") {
                return Err(format!("unknown furniture theme {k}"));
            }
        }
        for p in self
            .by_theme
            .values()
            .chain(self.by_room.values())
            .chain([&self.default])
        {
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
        let room = z.id.rsplit_once('.').map_or(z.id.as_str(), |v| v.0);
        let personal = self.by_room.get(room);
        let portrait = self.owners.get(room);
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
        let choice = personal
            .and_then(|p| p.style.as_ref())
            .filter(|s| *s != "auto")
            .or(choice);
        let purpose = personal
            .and_then(|p| p.purpose.as_ref())
            .filter(|s| *s != "auto")
            .or(purpose);
        let weights = over.weights.apply(base.weights.apply(Weights::default()));
        Context {
            other_rooms: self
                .picks
                .iter()
                .filter(|(id, _)| id.as_str() != room)
                .flat_map(|(_, v)| v.values().copied())
                .collect(),
            preferred: self.picks.get(room).cloned().unwrap_or_default(),
            interest: portrait.map(|p| p.interest.clone()),
            bed_size: self.bed_size(z),
            restrained: crate::style::neutral(typ),
            cafe: matches!(typ, "cafe" | "咖啡馆"),
            style: choice
                .cloned()
                .or_else(|| portrait.map(|p| p.style.clone()))
                .unwrap_or_else(|| sty.into()),
            purpose: purpose.cloned(),
            warmth: personal
                .and_then(|p| p.warmth)
                .or(over.warmth)
                .or(base.warmth)
                .or_else(|| portrait.map(|p| p.warmth))
                .unwrap_or(heat),
            weights: personal.map_or(weights, |p| p.weights.apply(weights)),
        }
    }
}
#[derive(Clone, Serialize)]
pub struct Context {
    #[serde(skip)]
    pub other_rooms: BTreeSet<&'static str>,
    pub preferred: BTreeMap<String, &'static str>,
    interest: Option<String>,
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
                .or(self.interest.as_ref())
                .is_some_and(|job| {
                    ALL.get(crate::library::base(key))
                        .is_some_and(|m| m.uses.get(job) == Some(&100))
                })
    }
    pub fn rate(&self, z: &Zone, key: &str, prior: usize) -> Rating {
        let p = ALL
            .get(crate::library::base(key))
            .unwrap_or_else(|| &DOLLS[key]);
        let online = crate::library::model(key);
        let base_scene = p.scenes.get(&z.kind).copied().unwrap_or(15);
        // Keep signed-off role suitability and the individual catalog
        // evidence distinct. Sparse tags count only as a soft preference.
        let scene = online.map_or(base_scene, |m| {
            let evidence = m.scenes.get(&z.kind).copied().unwrap_or(45);
            ((u16::from(base_scene) + u16::from(evidence)) / 2) as u8
        });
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
        let purpose = if self.purpose.is_none()
            && decor > 0
            && let Some(interest) = &self.interest
        {
            ((u16::from(purpose) * 2 + u16::from(*p.uses.get(interest).unwrap_or(&0))) / 3) as u8
        } else {
            purpose
        };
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
