//! Public Immersive Library metadata, immutable private blobs, and plan locks.
use crate::{
    Design, Res, Shell,
    digest::sha256_bytes_hex as hash,
    io_guard::{read_file_bounded, read_gzip_bounded},
    layout,
    media::Asset,
    nbt::{NbtCur, NbtVal as V},
    scenes,
};
use base64::Engine;
use clap::{Args, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
#[path = "library_audit.rs"]
mod audit;
#[path = "studio.rs"]
mod studio;
const ENDPOINT: &str = "https://mca.conczin.net/v3/content/furniture";
const MAX: u64 = 2 << 20;
const INDEX: &str = "67939699d5e3b51989854f235bd08b9a666458f8f84c3ed4817a0374bf77d87b";
type Fields = BTreeMap<String, V>;
#[derive(Args)]
pub struct Cli {
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Check all snapshot IDs in the private cache, with four in-memory rotations.
    Audit {
        #[arg(long)]
        out: PathBuf,
        /// Also scan integer IDs cached after the release snapshot.
        #[arg(long)]
        include_cached: bool,
    },
    /// Inspect a single model as editable local geometry without entering a game job.
    Preview {
        #[arg(long)]
        id: u32,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        offline: bool,
    },
    /// Assemble a private design-only scene. Never produces a game patch.
    Studio {
        #[arg(long)]
        scene: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        offline: bool,
    },
    /// Search the full offline index. --live sends only the search term to the public API.
    Search {
        #[arg(default_value = "")]
        query: String,
        #[arg(long)]
        room: Option<String>,
        #[arg(long)]
        style: Option<String>,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long,conflicts_with_all=["room","style"])]
        live: bool,
    },
    /// Retrieve one model, verify metadata and report placement eligibility.
    Fetch {
        #[arg(long)]
        id: u32,
        #[arg(long)]
        offline: bool,
        #[arg(long, conflicts_with = "offline")]
        refresh: bool,
    },
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Row {
    id: u32,
    version: u32,
    name: String,
    tags: Vec<String>,
    category: String,
    group: String,
    area: String,
    styles: BTreeMap<String, u8>,
    scenes: BTreeMap<String, u8>,
    warmth: u8,
    decor: u8,
    decor_role: String,
    confidence: u8,
}
fn io(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn index() -> Res<Vec<Row>> {
    let file = std::env::current_exe()
        .map_err(io)?
        .with_file_name("library-index.json.gz");
    let b = read_file_bounded(&file, 4 << 20, "public furniture index")?;
    if hash(&b) != INDEX {
        return Err("use matching library-index.json.gz from the complete package".into());
    }
    let rows: Vec<Row> =
        serde_json::from_slice(&read_gzip_bounded(&b, 48 << 20, "furniture metadata")?)
            .map_err(io)?;
    if rows.len() != 20966 || !rows.windows(2).all(|w| w[0].id < w[1].id) {
        return Err("incomplete furniture index".into());
    }
    Ok(rows)
}
fn root() -> Res<PathBuf> {
    let root = std::env::var_os("MAIDESIGN_LIBRARY_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            let apps = exe.parent()?.parent()?;
            if apps.file_name()? != "应用" {
                return None;
            }
            let data = apps.parent()?.join("资料");
            data.join("library-0.9.7.json.gz")
                .is_file()
                .then(|| data.join("private-cache").join("immersive-library"))
        })
        .or_else(|| {
            std::env::var_os(if cfg!(windows) {
                "LOCALAPPDATA"
            } else {
                "XDG_CACHE_HOME"
            })
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|s| PathBuf::from(s).join(".cache")))
            .map(|d| d.join("MAIdesign").join("immersive-library"))
        });
    root.filter(|p| p.is_absolute())
        .ok_or_else(|| "set an absolute MAIDESIGN_LIBRARY_HOME for the private cache".into())
}
fn offline() -> bool {
    ["MAIDESIGN_OFFLINE", "OURANIX_IMMERSIVE_OFFLINE"]
        .iter()
        .any(|k| {
            std::env::var(k)
                .is_ok_and(|s| matches!(s.to_lowercase().as_str(), "1" | "true" | "yes"))
        })
}
fn get(path: &str) -> Res<Value> {
    if offline() {
        return Err("offline mode".into());
    }
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(4)))
        .timeout_global(Some(Duration::from_secs(10)))
        .max_redirects(0)
        .build()
        .into();
    let response = agent
        .get(format!("{ENDPOINT}{path}"))
        .header("Accept", "application/json")
        .header(
            "User-Agent",
            concat!("MAIdesign/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(io)?;
    if !response.status().is_success() {
        return Err(format!("library HTTP {}", response.status()));
    }
    let mut b = vec![];
    response
        .into_body()
        .into_reader()
        .take((3 << 20) + 1)
        .read_to_end(&mut b)
        .map_err(io)?;
    if b.len() > 3 << 20 {
        return Err("oversized library response".into());
    }
    serde_json::from_slice(&b).map_err(io)
}
fn save(p: &Path, raw: &[u8], replace: bool) -> Res<()> {
    let parent = p.parent().ok_or("missing parent")?;
    fs::create_dir_all(parent).map_err(io)?;
    let mut t = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
    t.write_all(raw).map_err(io)?;
    t.as_file().sync_all().map_err(io)?;
    if replace {
        t.persist(p).map_err(io)?;
    } else if let Err(e) = t.persist_noclobber(p)
        && (e.error.kind() != std::io::ErrorKind::AlreadyExists
            || read_file_bounded(p, MAX, "private cache")? != raw)
    {
        return Err(io(e));
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Pin {
    id: u32,
    version: u32,
    title: String,
    sha256: String,
}
fn valid_id(id: u32) -> Res<()> {
    if id == 0 || id > i32::MAX as u32 {
        return Err("invalid furniture ID".into());
    }
    Ok(())
}
pub fn blob(sha: &str) -> Res<PathBuf> {
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid furniture digest".into());
    }
    Ok(root()?.join("objects").join(format!("{sha}.nbt")))
}
fn pin_file(id: u32) -> Res<PathBuf> {
    Ok(root()?.join("ids").join(format!("{id}.json")))
}
fn pin_meta(p: &Pin) -> Res<PathBuf> {
    Ok(blob(&p.sha256)?.with_file_name(format!("{}-{}-{}.json", p.id, p.version, p.sha256)))
}
fn cached_pin(path: &Path) -> Res<Pin> {
    serde_json::from_slice(&read_file_bounded(path, 4096, "model ID record")?).map_err(io)
}
fn fields(bytes: &[u8]) -> Res<Fields> {
    if bytes.len() as u64 > MAX || !bytes.starts_with(&[31, 139]) {
        return Err("expected bounded gzip furniture NBT".into());
    }
    let raw = read_gzip_bounded(bytes, 8 << 20, "community furniture")?;
    let mut f = NbtCur::new(&raw).parse_root()?;
    normalize_header(&mut f);
    Ok(f)
}
fn restore(p: &Pin) -> Res<Fields> {
    valid_id(p.id)?;
    if cached_pin(&pin_meta(p)?)? != *p {
        return Err(format!("identity changed for {}", p.id));
    }
    let bytes = read_file_bounded(&blob(&p.sha256)?, MAX, "pinned furniture")?;
    if hash(&bytes) != p.sha256 {
        return Err(format!("digest mismatch for {}", p.id));
    }
    fields(&bytes)
}
fn obtain(id: u32, local: bool, refresh: bool) -> Res<(Pin, Fields, bool)> {
    valid_id(id)?;
    let path = pin_file(id)?;
    if !refresh && path.try_exists().map_err(io)? {
        let p = cached_pin(&path)?;
        if p.id != id {
            return Err("cache ID mismatch".into());
        }
        let f = restore(&p)?;
        return Ok((p, f, true));
    }
    if local || offline() {
        return Err(format!("offline cache miss for {id}"));
    }
    let v = get(&format!("/{id}"))?;
    let c = &v["content"];
    if c["content_id"].as_u64() != Some(u64::from(id)) {
        return Err("library response ID mismatch".into());
    }
    let title = c["title"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
        .ok_or("invalid library title")?;
    let version = u32::try_from(c["version"].as_u64().ok_or("missing version")?).map_err(io)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(c["data"].as_str().ok_or("missing data")?)
        .map_err(io)?;
    let f = fields(&bytes)?;
    let p = Pin {
        id,
        version,
        title: title.into(),
        sha256: hash(&bytes),
    };
    identity(&p, &f)?;
    save(&blob(&p.sha256)?, &bytes, false)?;
    save(&pin_meta(&p)?, &serde_json::to_vec(&p).map_err(io)?, false)?;
    save(&path, &serde_json::to_vec(&p).map_err(io)?, true)?;
    Ok((p, f, false))
}
fn identity(p: &Pin, f: &Fields) -> Res<i32> {
    let id = integer(f, "ContentID")?;
    if id != -1 && id != p.id as i32 {
        return Err("native ContentID conflicts with library ID".into());
    }
    Ok(id)
}
fn integer(f: &Fields, k: &str) -> Res<i32> {
    match f.get(k) {
        Some(V::Int(v)) => Ok(*v),
        Some(V::Byte(v)) => Ok(i32::from(*v)),
        Some(V::Short(v)) => Ok(i32::from(*v)),
        _ => Err(format!("invalid integer {k}")),
    }
}
fn vector(f: &Fields, k: &str) -> Res<[f64; 3]> {
    let list = f
        .get(k)
        .and_then(V::as_list)
        .filter(|v| v.len() == 3)
        .ok_or_else(|| format!("invalid {k}"))?;
    let mut out = [0.; 3];
    for (v, x) in out.iter_mut().zip(list) {
        *v = x
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or("non-finite point")?;
    }
    Ok(out)
}
fn lookup<'a>(rows: &'a [Row], p: &Pin) -> Option<&'a Row> {
    rows.binary_search_by_key(&p.id, |r| r.id)
        .ok()
        .map(|i| &rows[i])
        .filter(|r| r.version == p.version && r.name == p.title)
}
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
pub fn execute(cli: Cli) -> Res<Value> {
    match cli.action {
        Action::Audit {
            out,
            include_cached,
        } => audit::run(&out, include_cached),
        Action::Preview { id, out, offline } => studio::run(Some(id), None, out, offline),
        Action::Studio {
            scene,
            out,
            offline,
        } => studio::run(None, Some(scene), out, offline),
        Action::Search {
            query,
            room,
            style,
            offset,
            limit,
            live,
        } => {
            if !(1..=100).contains(&limit)
                || offset > 1_000_000
                || query.len() > 160
                || query.chars().any(char::is_control)
            {
                return Err("invalid query, offset or limit".into());
            }
            if live {
                let v = get(&format!(
                    "?order=likes&descending=true&offset={offset}&limit={limit}&q={}",
                    encode(query.trim())
                ))?;
                let rows=v["contents"].as_array().ok_or("missing contents")?.iter().take(limit)
                    .map(|c|json!({"id":c["content_id"],"version":c["version"],"name":c["title"],"tags":c["tags"]})).collect::<Vec<_>>();
                return Ok(json!({"source":"live","items":rows,"has_more":v["has_more"]}));
            }
            let q = query.trim().to_lowercase();
            let mut hits = index()?
                .into_iter()
                .filter(|r| {
                    let txt = format!(
                        "{} {} {} {} {} {}",
                        r.id,
                        r.name,
                        r.category,
                        r.group,
                        r.area,
                        r.tags.join(" ")
                    )
                    .to_lowercase();
                    let term = if let Ok(id) = q.parse::<u32>() {
                        r.id == id
                    } else {
                        q.split_whitespace().all(|word| txt.contains(word))
                    };
                    term && room
                        .as_ref()
                        .is_none_or(|z| r.scenes.contains_key(z) || r.area.contains(z))
                        && style.as_ref().is_none_or(|s| r.styles.contains_key(s))
                })
                .collect::<Vec<_>>();
            hits.sort_by_cached_key(|r| {
                std::cmp::Reverse((
                    style
                        .as_ref()
                        .and_then(|s| r.styles.get(s))
                        .copied()
                        .unwrap_or(0),
                    room.as_ref()
                        .and_then(|s| r.scenes.get(s))
                        .copied()
                        .unwrap_or(0),
                    r.confidence,
                ))
            });
            let total = hits.len();
            let results = hits
                .into_iter()
                .skip(offset)
                .take(limit)
                .map(|r| json!({"cached":pin_file(r.id).is_ok_and(|p|p.is_file()),"record":r}))
                .collect::<Vec<_>>();
            Ok(json!({"source":"snapshot","indexed":20966,"matched":total,"items":results}))
        }
        Action::Fetch {
            id,
            offline,
            refresh,
        } => {
            let (pin, f, hit) = obtain(id, offline, refresh)?;
            let rows = index()?;
            let row = lookup(&rows, &pin);
            let mut v = json!({"record":row,"pin":pin,"cached_before":hit,"file":blob(&pin.sha256)?,
                "native_name":f.get("Name").and_then(V::as_str),"content_id":identity(&pin,&f)?,
                "size":(["SizeX","SizeY","SizeZ"].map(|k|integer(&f,k).ok())),"elements":f.get("Elements").and_then(V::as_list).map(|v|v.len())});
            v["native_summary"] = summary(&f);
            v["required_mods"] = json!(dependency_names(&f).ok());
            v["loaded"] = json!(true);
            v["role_assigned"] = json!(false);
            v["occupancy"] = json!({"policy":"declared_blocks","size":occupied_size(&f).ok()});
            match inspect(&pin, &f, row) {
                Ok(m) => {
                    v["role_assigned"] = json!(true);
                    let why = require_target(&f, &Design::default()).err();
                    v["eligible"] = json!(why.is_none());
                    if let Some(why) = why {
                        v["reason"] = json!(why);
                    };
                    v["render"] = m.render;
                }
                Err(e) => {
                    v["eligible"] = json!(false);
                    v["reason"] = json!(e);
                }
            }
            Ok(v)
        }
    }
}

// Use a known role as an adapter. No online record can supply rules, paths,
// executable commands, layer flags, acceptance scores or device identities.
fn summary(f: &Fields) -> Value {
    let mut kinds = BTreeMap::new();
    let mut materials = BTreeSet::new();
    let mut rotations = BTreeSet::new();
    let mut geometry = vec![];
    if let Some(parts) = f.get("Elements").and_then(V::as_list) {
        for p in parts.iter().take(4096).filter_map(V::as_compound) {
            let typ = p.get("Type").and_then(V::as_str).unwrap_or("unknown");
            *kinds.entry(typ).or_insert(0usize) += 1;
            let src = p
                .get("Material")
                .and_then(V::as_compound)
                .and_then(|m| m.get("Source"))
                .and_then(V::as_str);
            if let Some(s) = src {
                materials.insert(s);
            }
            let rotation = safe_number(p.get("Rotation"), 0.).ok();
            if let Some(r) = rotation {
                rotations.insert(r.to_string());
            }
            if geometry.len() < 512 {
                geometry.push(
                    json!({"type":typ,"from":vector(p,"From").ok(),"to":vector(p,"To").ok(),
                    "axis":p.get("Axis").and_then(V::as_str),"rotation":rotation,"material":src}),
                );
            }
        }
    }
    json!({"parts":kinds,"materials":materials,"rotations":rotations,"raw_parts_first_512":geometry,
        "light":integer(f,"LightLevel").ok(),"inventory":integer(f,"InventorySize").ok(),"units":"1/16 block"})
}
fn classify(title: &str, category: &str) -> Option<&'static str> {
    let s = title.to_lowercase().replace(['_', '-'], " ");
    let has = |words: &[&str]| words.iter().any(|t| s.contains(t));
    if has(&[
        "test ",
        "unfinished",
        "part ",
        "broken",
        "puzzle",
        "组件",
        "半成品",
        "toilet",
        "shower",
        "toaster",
        "weapon",
        "weaponry",
        "toilet paper",
        "headboard",
        "bedside",
        "armour",
        "bench",
        "piano stool",
        "piano chair",
        "desk chair mat",
        "statue",
        " chandelier",
        " lamp",
        "lantern",
        "torch",
        "nightstand",
        "swivel",
        "rocking chair",
        "wheelchair",
        "high chair",
        "tablecloth",
        "chair cover",
    ]) {
        return None;
    }
    Some(
        if has(&[
            "picture frame",
            "painting",
            "wall art",
            "framed photo",
            "挂画",
            "画框",
            "壁画",
            "相框",
        ]) {
            "picture"
        } else if has(&["aquarium", "fish tank", "鱼缸", "水族箱"]) {
            "aquarium"
        } else if has(&["fireplace", "壁炉"]) {
            "hearth"
        } else if has(&["bookcase", "bookshelf", "book shelf", "书柜", "书架"]) {
            "books"
        } else if has(&["armchair", "arm chair", "单人沙发"]) {
            "armchair"
        } else if has(&["sofa", "couch", "沙发"]) {
            "sofa"
        } else if has(&["chair", "餐椅", "木椅", "书桌椅"])
            && !has(&["lounge", "recliner", "沙滩", "休闲"])
        {
            "willow"
        } else if (s.ends_with("single bed") || s.ends_with("twin bed") || s.ends_with("单人床"))
            && !has(&["dog", "cat", "bunk", "pet", "flower"])
        {
            "single_bed"
        } else if (s.ends_with(" bed") || s == "bed" || s.ends_with("双人床"))
            && !has(&["dog", "cat", "bunk", "pet", "flower"])
        {
            "bed"
        } else if has(&[
            "coffee table",
            "table lamp",
            "bottle shelf",
            "shelf",
            "bed",
            "table set",
            "书桌",
            "餐桌",
        ]) {
            return None;
        } else if has(&["upright piano", "electric piano", "立式钢琴", "电钢琴"]) {
            "upright_piano"
        } else if has(&["guitar", "吉他"]) && !has(&["wall", "hanger", "挂"]) {
            "guitar_stand"
        } else if has(&[
            "model train",
            "toy aircraft",
            "toy airplane",
            "wooden toy",
            "玩具飞机",
        ]) {
            "toy_train"
        } else if has(&["soap dispenser", "soap dish", "皂碟", "洗手液"]) {
            "soap_set"
        } else if has(&["rolled towel", "bath salts", "卷巾", "浴盐"]) {
            "linen_rolls"
        } else if has(&["pencil holder", "pencil cup", "pen holder", "笔筒"]) {
            "pencil_cup"
        } else if has(&["herb pot", "potted herb", "香草盆"]) {
            "herb_pots"
        } else if has(&["plush", "teddy bear", "布偶", "玩偶"]) {
            "rag_bear"
        } else if has(&["toy blocks", "wooden blocks toy", "积木"]) {
            "wood_blocks"
        } else if has(&["toy train", "玩具火车"]) {
            "toy_train"
        } else if has(&[
            "soccer ball",
            "football",
            "basketball",
            "皮球",
            "足球",
            "篮球",
        ]) {
            "patch_ball"
        } else if has(&[
            "record player",
            "gramophone",
            "turntable",
            "唱片机",
            "留声机",
        ]) {
            "turntable"
        } else if has(&["radio", "收音机"]) {
            "table_radio"
        } else if has(&["world globe", "earth globe", "地球仪"]) || s == "globe" {
            "globe"
        } else if has(&["sewing kit", "针线篮"]) {
            "sewing_kit"
        } else if has(&["stack of books", "book stack", "pile of books", "叠书"]) {
            "book_stack"
        } else if has(&["chess", "棋盘", "围棋"]) {
            "chess"
        } else if has(&["desk clock", "alarm clock", "闹钟", "座钟"]) {
            "clock"
        } else if has(&["camera", "相机"]) {
            "camera"
        } else if has(&["tea set", "tea tray", "tea cups", "茶具", "茶盘"]) {
            "tray"
        } else if has(&["fruit bowl", "bowl of fruit", "果盘"]) {
            "fruit_bowl"
        } else if has(&["cutting board", "chopping board", "砧板"]) {
            "chop_board"
        } else if has(&["spice jar", "spice set", "调料罐"]) {
            "spice_jars"
        } else if has(&["tea kettle", "teapot", "茶壶"]) {
            "kettle"
        } else if has(&["towel rack", "towel rail", "毛巾架"]) {
            "towels"
        } else if has(&["wall clock", "挂钟"]) {
            "art_print"
        } else if has(&[
            "hanging plant",
            "hanging fern",
            "hanging vines",
            "吊篮",
            "吊盆",
            "吊藤",
        ]) {
            "vine"
        } else if has(&[
            "potted plant",
            "floor plant",
            "houseplant",
            "monstera",
            "rubber tree",
            "落地绿植",
            "龟背竹",
        ]) {
            "plant"
        } else if has(&["bonsai", "盆景"]) {
            "table_bonsai"
        } else if has(&[
            "flower pot",
            "flowers",
            "vase",
            "flowerpot",
            "花盆",
            "花瓶",
            "插花",
        ]) {
            "flowers"
        } else if category == "画作与墙饰" && has(&["picture", "poster", "portrait"]) {
            "picture"
        } else {
            return None;
        },
    )
}

pub struct Model {
    pub asset: Asset,
    pub slot: &'static str,
    pub render: Value,
    pub styles: BTreeMap<String, u8>,
    pub scenes: BTreeMap<String, u8>,
    pub warmth: u8,
    pub explicit: bool,
}
static ACTIVE: OnceLock<BTreeMap<String, Model>> = OnceLock::new();
pub fn entries() -> impl Iterator<Item = (&'static String, &'static Model)> {
    ACTIVE.get().into_iter().flat_map(|v| v.iter())
}
pub fn model(key: &str) -> Option<&'static Model> {
    ACTIVE.get()?.get(key)
}
pub fn base(key: &str) -> &str {
    model(key).map_or(key, |m| m.slot)
}
pub fn priority(key: &str) -> u8 {
    match model(key) {
        Some(m) if m.explicit => 0,
        Some(_) => 1,
        None => 2,
    }
}
pub fn label<'a>(key: &str, local: &'a str) -> &'a str {
    model(key)
        .and_then(|m| m.render["pin"]["title"].as_str())
        .unwrap_or(local)
}
pub fn render() -> Value {
    Value::Object(
        entries()
            .map(|(k, m)| (k.clone(), m.render.clone()))
            .collect(),
    )
}
fn safe_number(v: Option<&V>, default: f64) -> Res<f64> {
    v.map_or(Ok(default), |n| {
        n.as_f64()
            .or_else(|| n.as_i32().map(f64::from))
            .filter(|v| v.is_finite())
            .ok_or_else(|| "bad numeric field".to_string())
    })
}
fn catalog_role(r: &Row) -> Option<&'static str> {
    let name = r.name.to_lowercase().replace(['_', '-'], " ");
    let has = |a: &[&str]| a.iter().any(|s| name.contains(s));
    if has(&[
        "test ",
        "unfinished",
        "part ",
        "broken",
        "cover",
        "puzzle",
        "组件",
        "半成品",
        "toilet paper",
        "headboard",
        "curtain rod",
        "chair mat",
        "piano stool",
        "piano chair",
    ]) {
        return None;
    }
    if r.category == "床"
        && r.tags.iter().any(|t| t == "can_sleep")
        && !has(&["sofa", "bunk", "沙发", "上下铺"])
    {
        return Some("bed");
    }
    if matches!(r.category.as_str(), "桌几" | "书桌")
        && r.group == "桌椅与床榻"
        && has(&["desk", "table", "书桌", "餐桌", "写字台", "长桌"])
        && !has(&[
            "coffee",
            "bedside",
            "nightstand",
            "end table",
            "side table",
            "table lamp",
            "pool table",
            "counter",
            "table set",
            "height",
            "tall",
            "茶几",
            "边桌",
            "床头",
            "工作台",
        ])
    {
        return Some("table");
    }
    if let Some(key) = classify(&r.name, &r.group) {
        // "Chair" is also common in names of actual lounge seats.
        if key == "willow"
            && (r.category == "沙发" || has(&["кресло", "扶手椅", "躺椅", "bergère", "fauteuil"]))
        {
            return Some("armchair");
        }
        return Some(key);
    }
    Some(match r.category.as_str() {
        "冷藏" if has(&["fridge", "refrigerator", "冰箱"]) => "fridge",
        "坐便" if has(&["toilet", "wc", "马桶", "坐便"]) => "wc",
        "洗浴" if has(&["bathtub", "bath tub", "浴缸"]) => "bath_tub",
        "洗浴" if has(&["shower", "淋浴"]) && !has(&["head", "curtain", "door"]) => "shower",
        "水槽与洗面" if has(&["sink", "basin", "水槽", "洗手池"]) => "sink",
        "烹饪" if has(&["oven", "stove", "炉灶", "烤箱"]) && !has(&["microwave", "pizza"]) => {
            "oven"
        }
        "收纳" | "柜与抽屉" if has(&["wardrobe", "closet", "衣柜"]) => "wardrobe",
        "窗帘与遮阳" if has(&["curtain", "drape", "窗帘"]) => "curtain",
        "镜面与梳洗镜" => "mirror",
        "玩偶" => "rag_bear",
        "花卉与绿植" | "花盆与花器" | "植物" if has(&["hanging", "吊", "悬"]) => {
            "vine"
        }
        "花卉与绿植" | "花盆与花器" | "植物" if !has(&["wall", "vine", "grass block"]) => {
            "flowers"
        }
        "乐器" if has(&["piano", "钢琴"]) && !has(&["bench", "seat", "chair"]) => {
            "upright_piano"
        }
        "乐器" if has(&["guitar", "lute", "吉他"]) => "wall_lute",
        "书籍与纸品" if has(&["book", "书"]) && !has(&["shelf", "case", "wall", "stand"]) => {
            "book_stack"
        }
        "挂画与墙饰" | "墙面陈设"
            if has(&[
                "photo",
                "portrait",
                "artwork",
                "poster",
                "canvas",
                "wall decor",
                "挂画",
            ]) =>
        {
            "picture"
        }
        "玩具与模型" if has(&["toy", "玩具"]) => "toy_train",
        "餐厨小品" | "厨房与食物" | "餐具与厨具" | "食物与饮品" if has(&["bottle", "瓶"]) => {
            "bottles"
        }
        "餐厨小品" | "厨房与食物" | "餐具与厨具" | "食物与饮品"
            if has(&["cup", "mug", "coffee", "tea", "杯", "茶"]) =>
        {
            "tea_duo"
        }
        "餐厨小品" | "厨房与食物" | "餐具与厨具" | "食物与饮品"
            if has(&["plate", "bowl", "dish", "盘", "碗"]) =>
        {
            "supper_plate"
        }
        "书写与纸品" if has(&["pen", "pencil", "paper", "笔", "纸"]) => "writing",
        // A localized title need not contain an English keyword. These
        // fallbacks use the signed-off category pair, not any model parts.
        "食物与饮品" | "厨房与食物" | "餐厨小品"
            if matches!(r.group.as_str(), "菜品与饮品" | "糕点与烘焙")
                && !has(&[
                    "barrel", "rack", "shelf", "cabinet", "machine", "stand", "lamp", "light",
                    "crate", "counter", "桶", "架", "柜", "灯",
                ]) =>
        {
            if has(&["drink", "milkshake", "juice", "wine", "饮", "果汁"]) {
                "tea_duo"
            } else if r.group == "糕点与烘焙" {
                "bread_board"
            } else {
                "supper_plate"
            }
        }
        "玩具与模型"
            if r.group == "积木与微缩模型" && !has(&["shelf", "rack", "wall", "lamp", "light"]) =>
        {
            "toy_train"
        }
        "书写与纸品"
            if r.group == "文具与信件" && !has(&["mailbox", "box", "shelf", "wall", "rack"]) =>
        {
            "writing"
        }
        _ => return None,
    })
}
// IF 0.5.0 reads absent SizeX/Y/Z with a default of one. Do not infer
// any part of the occupancy from vertices, poses, textures or animations.
pub(crate) fn normalize_header(f: &mut Fields) {
    for k in ["SizeX", "SizeY", "SizeZ"] {
        f.entry(k.into()).or_insert(V::Int(1));
    }
    f.entry("LightLevel".into()).or_insert(V::Int(0));
}
fn occupied_size(f: &Fields) -> Res<[i32; 3]> {
    let mut dims = [1; 3];
    for (i, k) in ["SizeX", "SizeY", "SizeZ"].iter().enumerate() {
        if f.contains_key(*k) {
            dims[i] = integer(f, k)?
        }
    }
    // FurnitureProxyBlock.OFFSET_X/Y/Z are integer properties 0..=3.
    if dims.iter().any(|v| !(1..=4).contains(v)) {
        return Err(format!("unsupported proxy dimensions {dims:?}"));
    }
    Ok(dims)
}
fn dependency_names(f: &Fields) -> Res<BTreeSet<String>> {
    let Some(raw) = f.get("Dependencies") else {
        return Ok(BTreeSet::new());
    };
    let mut deps = BTreeSet::new();
    for v in raw.as_list().ok_or("malformed dependency list")? {
        let id = v.as_str().ok_or("invalid dependency declaration")?;
        if !matches!(
            id,
            "minecraft" | "vanilla" | "immersive_furniture" | "fabric"
        ) {
            deps.insert(id.to_owned());
        }
    }
    Ok(deps)
}
fn require_target(f: &Fields, d: &Design) -> Res<()> {
    let missing = dependency_names(f)?
        .into_iter()
        .filter(|name| !d.quality.as_ref().is_some_and(|q| q.mods.contains(name)))
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("undeclared target mods: {}", missing.join(", ")))
    }
}
fn role(pin: &Pin, row: Option<&Row>, size: [i32; 3]) -> Res<&'static str> {
    let mut slot = match row {
        Some(r) => catalog_role(r),
        None => classify(&pin.title, ""),
    }
    .ok_or("no verified role adapter for this type")?;
    let tag = |s: &str| row.is_some_and(|r| r.tags.iter().any(|t| t == s));
    if slot == "plant" && size == [1, 1, 1] {
        slot = "flowers";
    }
    if slot == "flowers" && size[1] > 1 {
        slot = "plant";
    }
    if slot == "fridge" && size[0] == 2 {
        slot = "french_fridge";
    }
    if slot == "wc" && size[1] == 1 {
        slot = "compact_wc";
    }
    if matches!(slot, "bed" | "single_bed") {
        slot = match size {
            [2, 1, 4] => "single_bed",
            [3, 1, 4] => "quilt_bed",
            _ => slot,
        }
    }
    if slot == "table" && size != [2, 1, 1] {
        return Err("table needs the two-cell desk or dining support footprint".into());
    }
    if slot == "sofa" && size[0] == 4 {
        slot = "settee";
    }
    if row.is_some_and(|r| {
        r.tags
            .iter()
            .any(|t| t.ends_with("_wool") || t.ends_with("_carpet"))
    }) {
        slot = match slot {
            "willow" => "linen_chair",
            "armchair" => "linen_armchair",
            "sofa" => "linen_sofa",
            "settee" => "linen_settee",
            k => k,
        };
    }
    if crate::decor::accent(slot) {
        let meta = row
            .filter(|r| r.confidence >= 60)
            .ok_or("low_confidence: decoration needs a matching catalog entry rated at least 60")?;
        if !matches!(
            meta.decor_role.as_str(),
            "装饰陈设" | "功能兼装饰" | "装饰待复核"
        ) || !tag("装饰")
        {
            return Err("decor_role_mismatch: inspect in studio".into());
        }
    }
    let reference = crate::media::bundled(slot)?;
    let family = scenes::family(slot);
    if matches!(family, "bed" | "seating" | "sofa" | "armchair" | "settee") {
        if !tag(if family == "bed" {
            "can_sleep"
        } else {
            "can_sit"
        }) {
            return Err("catalog does not confirm required interaction".into());
        }
        if family == "bed" && size != reference.size {
            return Err("bed footprint does not fit sleeping cluster".into());
        }
    }
    match reference.layer.as_str() {
        "tabletop" if size != [1, 1, 1] => return Err("tabletop must fit one support cell".into()),
        "wall" if size[2] != 1 => return Err("wall item needs one cell of depth".into()),
        "ceiling" if size[1] != 1 => return Err("single ceiling mounting layer required".into()),
        "floor" if family == "seating" && (size[0] != 1 || size[2] != 1) => {
            return Err("chair needs one seating cell".into());
        }
        "floor" if slot == "hearth" && (size[0] != 2 || size[2] != 1) => {
            return Err("fireplace wall footprint mismatch".into());
        }
        _ => {}
    }
    Ok(slot)
}
// This is an export for Dot, not an admission predicate. Part fields are
// optional, including native sheets, emitters and future model formats.
fn visual_details(f: &Fields) -> (Vec<Value>, Vec<Value>, BTreeSet<String>) {
    let (mut boxes, mut poses, mut materials) = (vec![], vec![], BTreeSet::new());
    for obj in f
        .get("Elements")
        .and_then(V::as_list)
        .into_iter()
        .flatten()
        .filter_map(V::as_compound)
    {
        let kind = obj.get("Type").and_then(V::as_str);
        if !matches!(kind, Some("element" | "player_pose" | "sprite")) {
            continue;
        }
        let (Ok(a), Ok(b)) = (vector(obj, "From"), vector(obj, "To")) else {
            continue;
        };
        if kind == Some("player_pose") {
            poses.push(json!({"from":a,"to":b}));
            continue;
        }
        let mat = obj.get("Material").and_then(V::as_compound);
        let field = |k: &str| mat.and_then(|m| m.get(k)).and_then(V::as_str);
        let source = field("Source");
        if let Some(s) = source {
            materials.insert(s.to_owned());
        }
        boxes.push(json!({"kind":kind,"from":a,"to":b,"axis":obj.get("Axis").and_then(V::as_str).unwrap_or("y"),
            "rotation":safe_number(obj.get("Rotation"),0.).ok(),"pivot":std::array::from_fn::<_,3,_>(|i|(a[i]+b[i])*0.5),
            "material":source,"color":obj.get("Color").and_then(V::as_i32).unwrap_or(-1),
            "wrap":field("Wrap"),"texture_axis":field("Axis"),"transparency":field("Transparency")}));
    }
    (boxes, poses, materials)
}
fn native_asset(pin: &Pin, f: &Fields, layer: &str) -> Res<Asset> {
    let content = identity(pin, f)?;
    let name = f
        .get("Name")
        .and_then(V::as_str)
        .filter(|v| v.len() <= 512 && !v.chars().any(char::is_control))
        .ok_or("invalid native name")?;
    let size = occupied_size(f)?;
    let light = integer(f, "LightLevel")?;
    if !(0..=15).contains(&light) {
        return Err("invalid block light level".into());
    }
    let bounds = [0, 0, 0, size[0] - 1, size[1] - 1, size[2] - 1];
    Ok(Asset {
        name: name.into(),
        content,
        size,
        bounds,
        height_px: 16 * size[1],
        surface_px2: if layer == "tabletop" {
            (256 * size[0] * size[2]) as u32
        } else {
            0
        },
        light,
        key: pin.sha256.clone(),
        sha256: pin.sha256.clone(),
        layer: layer.to_owned(),
        lift: 8,
        origin: "immersive-library".into(),
        table_on_rug: false,
    })
}
fn inspect(pin: &Pin, f: &Fields, row: Option<&Row>) -> Res<Model> {
    let size = occupied_size(f)?;
    let slot = role(pin, row, size)?;
    let layer = &crate::media::bundled(slot)?.layer;
    let asset = native_asset(pin, f, layer)?;
    let (name, content, light, bounds) = (&asset.name, asset.content, asset.light, asset.bounds);
    let (boxes, poses, materials) = visual_details(f);
    let min = [0; 3];
    let max = size.map(|n| 16 * n);
    let mut styles = row.map(|r| r.styles.clone()).unwrap_or_default();
    let woody = materials
        .iter()
        .any(|m| m.ends_with("_planks") || m.ends_with("_log"));
    let warmth = row.map_or(if woody { 72 } else { 50 }, |r| r.warmth);
    if row.is_none() {
        for s in [
            "warm",
            "country",
            "classic",
            "modern",
            "clean",
            "industrial",
        ] {
            styles.insert(
                s.to_owned(),
                if woody && matches!(s, "warm" | "country") {
                    75
                } else {
                    50
                },
            );
        }
    }
    let render = json!({"pin":pin,"native_name":name,"native_content_id":content,"role":slot,"layer":layer,
        "size":size,"geometry_bounds_px":[min,max],"collision_policy":"reserve_full_proxy_volume","occupancy":"declared_blocks","light_level":light,"required_mods":dependency_names(f)?,"proxy_bounds":bounds,
        "basis":{"pixels_per_block":16,"front":"north","rotation_y_degrees":[0,90,180,270],"sub_offset":[8,8,8]},
        "materials":materials,"player_poses":poses,"boxes":boxes,"styles":styles,"warmth":warmth,
        "scenes":scenes::tags(slot)["preferred"],"category":row.map(|r|&r.category),"group":row.map(|r|&r.group)});
    Ok(Model {
        asset,
        slot,
        render,
        scenes: row.map(|r| r.scenes.clone()).unwrap_or_default(),
        styles,
        warmth,
        explicit: false,
    })
}

// Optional exact game constraints are separate from free studio annotations.
// Only pinned native models which passed inspect() can reach this registry.
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Fixed {
    id: u32,
    room: String,
    position: crate::P,
    yaw: u16,
    #[serde(default)]
    sha256: Option<String>,
}
pub struct Target {
    pub key: &'static str,
    pub p: crate::P,
    pub n: usize,
    pub cells: layout::Cells,
    zone: String,
}
static TARGETS: OnceLock<Vec<Target>> = OnceLock::new();
pub fn targets(z: &layout::Zone) -> impl Iterator<Item = &'static Target> + '_ {
    TARGETS
        .get()
        .into_iter()
        .flatten()
        .filter(|v| v.zone == z.id)
}
fn bind_targets(items: &[Fixed], rooms: &[layout::Room], s: &Shell, d: &Design) -> Res<()> {
    if items.is_empty() {
        return Ok(());
    }
    let mut occupied = layout::Cells::new();
    let mut out = Vec::new();
    for v in items {
        let key = format!("community_{}", v.id);
        let (key, m) = entries()
            .find(|(k, _)| **k == key)
            .ok_or_else(|| format!("missing required ID {}", v.id))?;
        let room = rooms
            .iter()
            .find(|r| r.id == v.room)
            .ok_or_else(|| format!("unknown room {}", v.room))?;
        let n = usize::from(v.yaw / 90);
        let cells = m.asset.volume(v.position, n);
        let why = |msg: &str| format!("fixed ID {} in {} at {:?}: {msg}", v.id, v.room, v.position);
        let z = room
            .zones
            .iter()
            .find(|z| {
                cells
                    .iter()
                    .all(|&p| crate::inside(z.b, p) && z.cells.contains(&[p[0], z.b[1], p[2]]))
            })
            .ok_or_else(|| why("outside a single functional zone"))?;
        let cozy = crate::aesthetic::cozy(&d.building_type, &room.kind);
        let plush = d
            .quality
            .as_ref()
            .is_some_and(|q| q.mods.contains("pokeblocks"))
            && crate::aesthetic::doll_room(&d.building_type, &room.kind, &z.kind);
        if scenes::family(key) == "bed"
            && d.furniture_preferences
                .explicit_bed_size(z)
                .is_some_and(|size| Some(size) != crate::bedside::Size::of(key))
        {
            return Err(why("fixed bed conflicts with bed_sizes"));
        }
        if !scenes::allows(&room.kind, &z.kind, key)
            || (cozy && matches!(m.slot, "armchair" | "sofa" | "bed"))
            || (!cozy && matches!(m.slot, "linen_chair" | "linen_armchair" | "linen_sofa"))
            || !scenes::eligible_feature(key, cozy, plush)
            || (scenes::feature(key).is_some() && room.zones[0].id != z.id)
            || (m.asset.layer == "floor" && v.position[1] != z.b[1])
        {
            return Err(why("scene, layer or feature conflict"));
        }
        let intent = crate::space::Intent::derive(s, z, d.quality.as_ref().map(|q| q.entry));
        if !intent.cabinet_ok(crate::space::Piece::new(key, v.position, n), &s.grid) {
            return Err(why("unsupported storage or door route conflict"));
        }
        for &p in &cells {
            if !s.writable(p)
                || !s.clearance(p)
                || !occupied.insert(p)
                || intent.windows.contains(&p)
                || crate::style::beside_door(s, p)
            {
                return Err(why(
                    "fixed placement conflicts with shell, window or another fixed model",
                ));
            }
        }
        out.push(Target {
            key,
            p: v.position,
            n,
            cells,
            zone: z.id.clone(),
        });
    }
    out.sort_by_key(|t| t.p[1]);
    TARGETS
        .set(out)
        .map_err(|_| "targets already bound".to_string())
}
fn require_pins(items: &[Fixed], lock: &Lock) -> Res<()> {
    for item in items {
        let pin = lock.pins.iter().find(|p| p.id == item.id).ok_or_else(|| {
            let skipped = lock.skipped.iter().find(|r| r["id"] == item.id);
            format!(
                "required ID {} unavailable: {}",
                item.id,
                skipped
                    .and_then(|r| r["reason"].as_str())
                    .unwrap_or("not pinned")
            )
        })?;
        if item.sha256.as_ref().is_some_and(|s| s != &pin.sha256) {
            return Err(format!("required revision mismatch for ID {}", item.id));
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(default, deny_unknown_fields)]
struct Policy {
    fixed: Vec<Fixed>,
    mode: String,
    ids: Vec<u32>,
    max_downloads: usize,
    max_candidates: usize,
    revision: u32,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            fixed: vec![],
            mode: "auto".into(),
            ids: vec![],
            max_downloads: 6,
            max_candidates: 24,
            revision: 0,
        }
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Lock {
    context: String,
    pins: Vec<Pin>,
    skipped: Vec<Value>,
}
fn policy(job: &Path) -> Res<Policy> {
    let path = job.join("library.json");
    let mut p: Policy = if path.try_exists().map_err(io)? {
        serde_json::from_slice(&read_file_bounded(&path, 16384, "library policy")?).map_err(io)?
    } else {
        Policy::default()
    };
    if p.fixed.len() > 64 {
        return Err("too many fixed placements".into());
    }
    let mut forced = Vec::new();
    for v in &p.fixed {
        valid_id(v.id)?;
        if v.room.trim().is_empty()
            || !matches!(v.yaw, 0 | 90 | 180 | 270)
            || v.position.iter().any(|n| n.unsigned_abs() > 30_000_000)
        {
            return Err("invalid fixed room, position or yaw (0/90/180/270)".into());
        }
        if !forced.contains(&v.id) {
            forced.push(v.id);
        }
    }
    if p.ids.iter().collect::<BTreeSet<_>>().len() != p.ids.len() {
        return Err("duplicate library id".into());
    }
    p.ids.retain(|id| !forced.contains(id));
    forced.append(&mut p.ids);
    p.ids = forced;
    if !matches!(p.mode.as_str(), "auto" | "offline" | "bundled" | "ids")
        || p.max_downloads > 16
        || !(1..=32).contains(&p.max_candidates)
        || p.ids.len() > p.max_candidates
        || p.ids.iter().collect::<BTreeSet<_>>().len() != p.ids.len()
        || (p.mode == "bundled" && !p.ids.is_empty())
        || (p.mode == "ids" && p.ids.is_empty())
    {
        return Err("invalid library mode, duplicate IDs or limits".into());
    }
    for &id in &p.ids {
        valid_id(id)?;
    }
    Ok(p)
}
pub fn policy_key(job: &Path) -> Res<Value> {
    Ok(json!(policy(job)?))
}
fn context(job: &Path, d: &Design, design_key: &str) -> Res<String> {
    Ok(hash(
        &serde_json::to_vec(&json!([
            env!("CARGO_PKG_VERSION"),
            INDEX,
            d,
            design_key,
            policy(job)?
        ]))
        .map_err(io)?,
    ))
}
fn available(slot: &str, rooms: &[layout::Room], d: &Design) -> bool {
    rooms.iter().any(|r| {
        r.zones.iter().any(|z| {
            let warm = crate::aesthetic::cozy(&d.building_type, &r.kind);
            let plush = d
                .quality
                .as_ref()
                .is_some_and(|q| q.mods.contains("pokeblocks"))
                && crate::aesthetic::doll_room(&d.building_type, &r.kind, &z.kind);
            scenes::allows(&r.kind, &z.kind, slot)
                && crate::decor::tier(&z.kind, slot, crate::style::neutral(&d.building_type))
                    != "forbidden"
                && scenes::prefers(&z.kind, slot)
                && scenes::eligible_feature(slot, warm, plush)
                && (scenes::feature(slot).is_none() || r.zones[0].id == z.id)
                && match slot {
                    "armchair" | "sofa" | "bed" => !warm,
                    "linen_chair" | "linen_sofa" | "linen_armchair" | "quilt_bed" => warm,
                    _ => true,
                }
        })
    })
}
fn shortlist(rows: &[Row], rooms: &[layout::Room], d: &Design, p: &Policy) -> Res<Vec<u32>> {
    let mut order = p.ids.clone();
    if p.mode == "ids" {
        return Ok(order);
    }
    let ids = root()?.join("ids");
    let mut scored = vec![];
    let mut roles = BTreeMap::new();
    let zones = rooms
        .iter()
        .flat_map(|r| r.zones.iter())
        .map(|z| {
            let c = d.furniture_preferences.resolve(&d.building_type, z);
            (z.kind.as_str(), c.style_name().to_string())
        })
        .collect::<BTreeSet<_>>();
    for row in rows {
        if p.ids.contains(&row.id) || row.confidence == 0 {
            continue;
        }
        let Some(slot) = catalog_role(row) else {
            continue;
        };
        if row.confidence < 60 && crate::decor::accent(slot) {
            continue;
        }
        // Textiles and the final size may refine the role after download.
        // Do not prune the upholstered or compact variants before that.
        let variants: &[&str] = match slot {
            "sofa" => &["sofa", "linen_sofa", "settee", "linen_settee"],
            "armchair" => &["armchair", "linen_armchair"],
            "willow" => &["willow", "linen_chair"],
            "plant" | "flowers" => &["plant", "flowers"],
            "bed" | "single_bed" => &["bed", "quilt_bed", "single_bed"],
            _ => std::slice::from_ref(&slot),
        };
        let Some(slot) = variants
            .iter()
            .copied()
            .find(|&s| *roles.entry(s).or_insert_with(|| available(s, rooms, d)))
        else {
            continue;
        };
        let cached = ids.join(format!("{}.json", row.id)).is_file();
        let jitter = scenes::rank(d.layout_seed, &row.id.to_string()) % 55;
        let score = zones
            .iter()
            .filter(|(theme, _)| scenes::prefers(theme, slot))
            .map(|(theme, style)| {
                3 * u64::from(row.styles.get(style).copied().unwrap_or(45))
                    + u64::from(row.scenes.get(*theme).copied().unwrap_or(45))
                    + u64::from(row.decor) / 3
                    + if row.decor_role == "装饰陈设" {
                        18
                    } else {
                        0
                    }
                    + u64::from(row.confidence) / 3
                    + jitter
            })
            .max()
            .unwrap_or(0);
        scored.push((!cached, std::cmp::Reverse(score), row.id, slot));
    }
    scored.sort();
    // Reserve a real alternative for each room before general accents fill
    // the lock. Cached model headers refine size and interaction requirements.
    let mut inspected = BTreeMap::<u32, Option<&str>>::new();
    let mut chosen = order.iter().copied().collect::<BTreeSet<_>>();
    for room in rooms {
        let mut needs = BTreeSet::new();
        for z in &room.zones {
            let pref = d.furniture_preferences.resolve(&d.building_type, z);
            for &(family, _) in scenes::required(&z.kind) {
                if !matches!(family, "bed" | "table" | "seating") || !needs.insert(family) {
                    continue;
                }
                let target = if family == "bed" {
                    match pref.bed_size {
                        Some(crate::bedside::Size::Single) => "single_bed",
                        _ if crate::aesthetic::cozy(&d.building_type, &room.kind) => "quilt_bed",
                        _ => "bed",
                    }
                } else {
                    family
                };
                let mut candidates = scored
                    .iter()
                    .filter(|(_, _, id, slot)| {
                        !chosen.contains(id) && scenes::family(slot) == family
                    })
                    .collect::<Vec<_>>();
                candidates.sort_by_cached_key(|&&(uncached, _, id, _)| {
                    let row = &rows[rows.binary_search_by_key(&id, |r| r.id).unwrap()];
                    let usage = match (family, z.kind.as_str(), row.category.as_str()) {
                        ("seating", _, "椅凳") => 0,
                        ("seating", _, _) => 1,
                        ("table", "dining" | "conference", "书桌") => 2,
                        ("table", "study" | "reading", "桌几") => 1,
                        _ => 0,
                    };
                    (
                        uncached,
                        usage,
                        std::cmp::Reverse(row.styles.get(pref.style_name()).copied().unwrap_or(45)),
                        scenes::rank(d.layout_seed ^ u64::from(id), &room.id),
                    )
                });
                for &(uncached, _, id, _) in candidates.into_iter().take(128) {
                    if !uncached {
                        let slot = inspected.entry(id).or_insert_with(|| {
                            let (pin, f, _) = obtain(id, true, false).ok()?;
                            let row = lookup(rows, &pin)?;
                            require_target(&f, d).ok()?;
                            role(&pin, Some(row), occupied_size(&f).ok()?).ok()
                        });
                        let Some(k) = *slot else { continue };
                        if !(k == target || (family == "seating" && scenes::family(k) == family))
                            || !available(k, std::slice::from_ref(room), d)
                        {
                            continue;
                        }
                    }
                    chosen.insert(id);
                    order.push(id);
                    break;
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut rest = vec![];
    for (_, _, id, slot) in scored {
        if chosen.contains(&id) {
            continue;
        }
        if seen.insert(slot) {
            order.push(id);
        } else {
            rest.push(id);
        }
    }
    order.extend(rest);
    Ok(order)
}
fn select(
    p: &Policy,
    rows: &[Row],
    rooms: &[layout::Room],
    d: &Design,
    context: String,
) -> Res<Lock> {
    let mut lock = Lock {
        context,
        pins: vec![],
        skipped: vec![],
    };
    if p.mode == "bundled" {
        return Ok(lock);
    }
    let mut left = if p.mode == "offline" || offline() {
        0
    } else {
        p.max_downloads
    };
    let mut attempts = 0;
    let pins_dir = root()?.join("ids");
    let mut failures = 0;
    let started = std::time::Instant::now();
    let mut hashes = BTreeSet::new();
    for id in shortlist(rows, rooms, d, p)? {
        if lock.pins.len() >= p.max_candidates || attempts >= 64 {
            break;
        }
        let explicit = p.ids.contains(&id);
        let cached = pins_dir.join(format!("{id}.json")).is_file();
        if !cached && (left == 0 || started.elapsed() >= Duration::from_secs(24)) {
            if explicit {
                lock.skipped
                    .push(json!({"id":id,"reason":"offline or fetch budget reached"}));
            }
            continue;
        }
        attempts += 1;
        if !cached {
            left -= 1;
        }
        let result = obtain(id, cached, false).and_then(|(pin, fields, _)| {
            let row = lookup(rows, &pin);
            if !explicit && row.is_none() {
                return Err("changed public title or version".into());
            }
            require_target(&fields, d)?;
            let m = inspect(&pin, &fields, row)?;
            if !available(m.slot, rooms, d) {
                return Err("no suitable zone in this job".into());
            }
            if !hashes.insert(pin.sha256.clone()) {
                return Err("duplicate model content".into());
            }
            Ok(pin)
        });
        match result {
            Ok(pin) => lock.pins.push(pin),
            Err(e) => {
                if !cached && !pin_file(id)?.is_file() {
                    failures += 1;
                    if failures >= 2 || e.contains("429") {
                        left = 0;
                    }
                }
                lock.skipped
                    .push(json!({"id":id,"reason":e.chars().take(220).collect::<String>()}));
            }
        }
    }
    Ok(lock)
}
fn limit_preview(render: &mut Value, limit: usize) -> Res<()> {
    if serde_json::to_vec(render).map_err(io)?.len() > limit {
        let record = render.as_object_mut().ok_or("missing preview metadata")?;
        for name in ["boxes", "materials", "player_poses"] {
            record.insert(name.to_string(), json!([]));
        }
        record.insert("detail_source".into(), json!("pinned_nbt"));
    }
    Ok(())
}
pub fn prepare(
    job: &Path,
    base: &Path,
    s: &Shell,
    d: &Design,
    design_key: &str,
    create: bool,
) -> Res<Value> {
    let p = policy(job)?;
    let key = context(job, d, design_key)?;
    let path = base.join("library").join(format!("{key}.json"));
    let rows = if p.mode == "bundled" {
        vec![]
    } else {
        index()?
    };
    let rooms = layout::plan(s, &d.building_type, &d.rooms)?;
    if create && !path.try_exists().map_err(io)? {
        let lock = select(&p, &rows, &rooms, d, key.clone())?;
        require_pins(&p.fixed, &lock)?;
        save(&path, &serde_json::to_vec_pretty(&lock).map_err(io)?, false)?;
    }
    let raw = read_file_bounded(&path, 256 << 10, "missing library lock; repeat plan")?;
    let lock: Lock = serde_json::from_slice(&raw).map_err(io)?;
    if lock.context != key
        || lock.pins.len() > p.max_candidates
        || lock.skipped.len() > 64
        || (p.mode == "bundled" && !lock.pins.is_empty())
    {
        return Err("invalid library lock".into());
    }
    require_pins(&p.fixed, &lock)?;
    let mut active = BTreeMap::new();
    let mut seen = BTreeSet::new();
    // Cap only the handoff. The original NBT and the underlying lock are
    // never reduced or rejected because a preview has too many vertices.
    let per_preview = ((5 << 20) - 4096) / lock.pins.len().max(1);
    for pin in &lock.pins {
        let explicit = p.ids.contains(&pin.id);
        let row = lookup(&rows, pin);
        if (!explicit && (p.mode == "ids" || row.is_none())) || !seen.insert(pin.sha256.clone()) {
            return Err("unexpected or duplicate model pin".into());
        }
        let fields = restore(pin)?;
        require_target(&fields, d)?;
        let mut m = inspect(pin, &fields, row)?;
        if !available(m.slot, &rooms, d) {
            return Err("inapplicable library model".into());
        }
        m.explicit = explicit;
        limit_preview(&mut m.render, per_preview)?;
        if active.insert(format!("community_{}", pin.id), m).is_some() {
            return Err("duplicate community ID".into());
        }
    }
    if !active.is_empty() {
        ACTIVE
            .set(active)
            .map_err(|_| "library already bound to a job")?;
    }
    bind_targets(&p.fixed, &rooms, s, d)?;
    Ok(
        json!({"context":key,"lock_sha256":hash(&raw),"fixed":p.fixed,"mode":p.mode,"indexed":rows.len(),"pins":lock.pins,"skipped":lock.skipped}),
    )
}
pub fn verify(job: &Path, base: &Path, d: &Design, design_key: &str, receipt: &Value) -> Res<()> {
    let key = context(job, d, design_key)?;
    let raw = read_file_bounded(
        &base.join("library").join(format!("{key}.json")),
        256 << 10,
        "library lock",
    )?;
    if receipt["context"] != key || receipt["lock_sha256"] != hash(&raw) {
        return Err("selection changed after review".into());
    }
    let lock: Lock = serde_json::from_slice(&raw).map_err(io)?;
    for pin in &lock.pins {
        restore(pin)?;
    }
    Ok(())
}
// Dot can reconstruct each final transform from one copy of its actual geometry.
pub fn placements(result: &Path) -> Res<Value> {
    let patch = crate::read_json(&result.join("interior/interior.patch.json"))?;
    let mut used = BTreeSet::new();
    let mut placed = vec![];
    let mut effective = BTreeMap::new();
    for op in patch["operations"]
        .as_array()
        .ok_or("missing patch operations")?
    {
        if !crate::aesthetic::primary(op) {
            continue;
        }
        let key = crate::aesthetic::key(op);
        if let Some(m) = model(key) {
            used.insert(key);
            let meta = &op["metadata"];
            let material_key =
                hash(&serde_json::to_vec(&json!([key, meta["palette"]])).map_err(io)?);
            if let std::collections::btree_map::Entry::Vacant(entry) =
                effective.entry(material_key.clone())
            {
                let applied = crate::aesthetic::recolor(m.asset.fields()?, &meta["palette"])?;
                let materials = applied
                    .get("Elements")
                    .and_then(V::as_list)
                    .into_iter()
                    .flatten()
                    .filter_map(V::as_compound)
                    .filter(|p| {
                        matches!(
                            p.get("Type").and_then(V::as_str),
                            Some("element" | "sprite")
                        ) && vector(p, "From").is_ok()
                            && vector(p, "To").is_ok()
                    })
                    .map(|p| {
                        p.get("Material")
                            .and_then(V::as_compound)
                            .and_then(|m| m.get("Source"))
                            .and_then(V::as_str)
                            .map(str::to_owned)
                    })
                    .collect::<Vec<_>>();
                entry.insert(materials);
            }
            placed.push(json!({"key":key,"box_materials_key":material_key,"pin":m.render["pin"],"position":op["position"],"rotation_degrees":meta["rotation_degrees"],
                "zone":meta["zone"],"room":meta["room"],"role":meta["role"],"palette":meta["palette"]}));
        }
    }
    for t in TARGETS.get().into_iter().flatten() {
        if !placed.iter().any(|p| {
            p["key"] == t.key
                && p["position"] == json!(t.p)
                && p["rotation_degrees"] == t.n * 90
                && p["zone"] == t.zone
        }) {
            return Err(format!(
                "missing fixed {} at {:?} in {}",
                t.key, t.p, t.zone
            ));
        }
    }
    Ok(json!({"used":used,"placements":placed,"box_materials":effective}))
}

#[cfg(test)]
mod tests {
    use super::*;
    // Run explicitly, in its own process, with the packaged index next to
    // the test binary. This exercises the catalog without building a scene.
    #[test]
    #[ignore = "requires the complete offline library and a fresh process"]
    fn two_owner_catalog_matching() {
        let rows = index().unwrap();
        let rooms = ["A", "B"]
            .into_iter()
            .map(|id| layout::Room {
                id: id.into(),
                kind: "bedroom".into(),
                level: 0,
                b: [0, 1, 0, 9, 4, 19],
                cells: Default::default(),
                zones: ["sleep", "study"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, kind)| {
                        let z = 10 * i as i32;
                        layout::Zone {
                            id: format!("{id}.{i}"),
                            kind: kind.into(),
                            b: [0, 1, z, 9, 4, z + 9],
                            cells: (0..10)
                                .flat_map(|x| (z..z + 10).map(move |a| [x, 1, a]))
                                .collect(),
                        }
                    })
                    .collect(),
            })
            .collect::<Vec<_>>();
        let mut d = Design {
            layout_seed: 44,
            furniture_preferences: serde_json::from_value(
                json!({"by_room":{"A":{"style":"country"},"B":{"style":"classic"}}}),
            )
            .unwrap(),
            ..Design::default()
        };
        d.furniture_preferences
            .personalize(&rooms, "residential", 44)
            .unwrap();
        let policy = Policy {
            mode: "offline".into(),
            ..Policy::default()
        };
        let lock = select(&policy, &rows, &rooms, &d, String::new()).unwrap();
        let active = lock
            .pins
            .iter()
            .map(|p| {
                (
                    format!("community_{}", p.id),
                    inspect(p, &restore(p).unwrap(), lookup(&rows, p)).unwrap(),
                )
            })
            .collect();
        assert!(ACTIVE.set(active).is_ok());
        let prefs = &mut d.furniture_preferences;
        prefs.allocate(&rooms, "residential", 44).unwrap();
        eprintln!("picks: {:?}", prefs.picks);
        for family in ["bed", "table", "seating"] {
            let a = prefs.picks["A"][family];
            let b = prefs.picks["B"][family];
            assert_ne!(a, b);
            assert!(model(a).is_some() || model(b).is_some());
            assert!(
                prefs
                    .resolve("residential", &rooms[1].zones[1])
                    .other_rooms
                    .contains(&a)
            );
        }
    }

    #[test]
    fn never_turn_queries_into_paths() {
        assert!(valid_id(0).is_err());
        assert!(valid_id(u32::MAX).is_err());
        assert!(blob("../other").is_err());
        assert!(blob(&"/".repeat(64)).is_err());
        assert_eq!(encode("a/b?x&y"), "a%2Fb%3Fx%26y");
        assert!(fields(b"not a native model").is_err());
    }
    #[test]
    fn known_names_only_suggest_roles() {
        assert_eq!(classify("Simple Oak Chair", ""), Some("willow"));
        assert_eq!(classify("Wooden Picture Frame", ""), Some("picture"));
        assert_eq!(classify("Chair cover", ""), None);
        assert_eq!(classify("Unknown 001", ""), None);
        let pin = Pin {
            id: 59886,
            version: 0,
            title: "Wooden Picture Frame".into(),
            sha256: "0".repeat(64),
        };
        let mut f = Fields::from([("ContentID".into(), V::Int(40644))]);
        assert!(identity(&pin, &f).is_err());
        f.insert("ContentID".into(), V::Int(-1));
        assert_eq!(identity(&pin, &f), Ok(-1));
        assert!(inspect(&pin, &f, None).is_err());
    }
    #[test]
    fn lounge_chair_cannot_be_a_bedroom_desk_seat() {
        let (_, mut row, _) = sample();
        row.category = "沙发".into();
        row.name = "Chair Кресло".into();
        let k = catalog_role(&row).unwrap();
        assert!(!scenes::task_chair(k));
        assert!(!scenes::allows("bedroom", "study", k));
    }
    fn sample() -> (Pin, Row, Fields) {
        let pin = Pin {
            id: 1,
            version: 1,
            title: "Upright Piano".into(),
            sha256: "0".repeat(64),
        };
        let row = Row {
            id: 1,
            version: 1,
            name: pin.title.clone(),
            tags: vec!["装饰".into()],
            category: "乐器".into(),
            group: "乐器与琴架".into(),
            area: String::new(),
            styles: BTreeMap::new(),
            scenes: BTreeMap::new(),
            warmth: 60,
            decor: 75,
            confidence: 81,
            decor_role: "装饰陈设".into(),
        };
        let f = Fields::from([
            ("ContentID".into(), V::Int(-1)),
            ("Name".into(), V::String(pin.title.clone())),
            ("LightLevel".into(), V::Int(9)),
            ("SizeX".into(), V::Int(3)),
            ("SizeY".into(), V::Int(2)),
            ("SizeZ".into(), V::Int(1)),
        ]);
        (pin, row, f)
    }
    #[test]
    fn missing_or_opaque_parts_leave_native_payload_and_occupancy_intact() {
        let (pin, row, mut f) = sample();
        for opaque in [None, Some(V::String("extension".into()))] {
            if let Some(value) = opaque {
                f.insert("Elements".into(), value);
            }
            let model = inspect(&pin, &f, Some(&row)).unwrap();
            assert_eq!(model.asset.volume([0; 3], 1).len(), 6);
            assert_eq!(crate::aesthetic::recolor(f.clone(), &json!({})).unwrap(), f);
            assert_eq!(model.render["boxes"], json!([]));
        }
    }
    #[test]
    fn any_internal_shape_has_identical_declared_occupancy() {
        let (pin, row, mut f) = sample();
        let vec3 = |x, y, z| V::List(5, vec![V::Float(x), V::Float(y), V::Float(z)]);
        for (kind, angle, count) in [
            ("element", 22.5, 1),
            ("player_pose", 135., 1),
            ("sprite", 13., 513),
            ("particle_emitter", -35., 1),
            ("sound_emitter", -270., 1),
            ("future_type", 1., 1),
            ("element", 0., 0),
        ] {
            let part = V::Compound(Fields::from([
                ("Type".into(), V::String(kind.into())),
                ("From".into(), vec3(-2., 1., 3.)),
                ("To".into(), vec3(50., 1., 3.)),
                ("Rotation".into(), V::Float(angle)),
                ("Emission".into(), V::Byte(5)),
            ]));
            f.insert("Elements".into(), V::List(10, vec![part; count]));
            let m = inspect(&pin, &f, Some(&row)).unwrap();
            assert_eq!(m.asset.size, [3, 2, 1]);
            for n in 0..4 {
                let p = [4, 1, 5];
                let blocks = m.asset.blocks(p, n);
                let cells = m.asset.volume(p, n);
                assert!(blocks[0].1.contains("light=9]"));
                assert_eq!(cells.len(), 6);
                assert_eq!(cells, blocks.iter().map(|b| b.0).collect());
                let x: BTreeSet<_> = cells.iter().map(|p| p[0]).collect();
                let z: BTreeSet<_> = cells.iter().map(|p| p[2]).collect();
                assert_eq!((x.len(), z.len()), if n % 2 == 0 { (3, 1) } else { (1, 3) });
            }
        }
    }
    #[test]
    fn localized_dishes_use_catalog_context_and_require_a_table() {
        let (mut p, mut r, _) = sample();
        p.title = "Alitas 🍗".into();
        r.name = p.title.clone();
        r.category = "食物与饮品".into();
        r.group = "菜品与饮品".into();
        let slot = role(&p, Some(&r), [1, 1, 1]).unwrap();
        assert_eq!(slot, "supper_plate");
        assert!(scenes::supports(slot, "table"));
        assert!(!scenes::allows("bedroom", "sleep", slot));
        assert!(role(&p, Some(&r), [2, 1, 1]).is_err());
        r.name = "Wine Barrel".into();
        assert!(catalog_role(&r).is_none());
    }
    #[test]
    fn header_limits_follow_native_proxy_properties() {
        let (pin, _, mut f) = sample();
        for k in ["SizeX", "SizeY", "SizeZ"] {
            f.insert(k.into(), V::Int(4));
        }
        let a = native_asset(&pin, &f, "floor").unwrap();
        assert_eq!(a.blocks([0; 3], 1).len(), 64);
        for n in [0, -1, 5, i32::MAX] {
            f.insert("SizeX".into(), V::Int(n));
            assert!(occupied_size(&f).is_err())
        }
        f.remove("SizeX");
        normalize_header(&mut f);
        assert_eq!(occupied_size(&f).unwrap(), [1, 4, 4]);
    }
    #[test]
    fn preview_budget_keeps_the_pin_and_never_trims_the_model() {
        let (pin, _, _) = sample();
        let mut v = json!({"pin":pin,"boxes":vec![0;2000],"role":"upright_piano"});
        limit_preview(&mut v, 500).unwrap();
        assert_eq!(v["pin"], json!(pin));
        assert_eq!(v["detail_source"], "pinned_nbt");
        assert_eq!(v["boxes"], json!([]));
    }
    #[test]
    fn dependency_is_a_target_check_not_a_shape_veto() {
        let (pin, row, mut f) = sample();
        f.insert(
            "Dependencies".into(),
            V::List(8, vec![V::String("example".into())]),
        );
        assert!(inspect(&pin, &f, Some(&row)).is_ok());
        let mut d = Design::default();
        assert!(require_target(&f, &d).is_err());
        d.quality = Some(crate::style::Quality {
            entry: [0; 3],
            mods: BTreeSet::from(["example".to_owned()]),
        });
        assert!(require_target(&f, &d).is_ok());
    }
}
