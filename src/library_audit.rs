//! An offline snapshot audit. Do not open a job, produce a game patch or
//! write a schematic. Every index row gets a record, before any role filter.
use super::*;
use crate::{media, schem::Grid};

fn check_grid(
    grid: Grid,
    at: crate::P,
    blocks: &[(crate::P, String)],
    payload: &Fields,
    lift: i32,
) -> Res<()> {
    let copy = Grid::load(&grid.encode()?)?;
    let entities = copy.furniture_entities()?;
    let data = entities.get(&at).ok_or("missing furniture master")?;
    if entities.len() != 1
        || data.get("Furniture").and_then(V::as_compound) != Some(payload)
        || integer(data, "SubOffsetX")? != 8
        || integer(data, "SubOffsetY")? != lift
        || integer(data, "SubOffsetZ")? != 8
        || blocks.iter().any(|(p, b)| copy.get(*p) != *b)
    {
        return Err("payload, offset or proxy mismatch".into());
    }
    Ok(())
}

// All rows use the real block generator, entity encoder and reader. Only
// approved models go through the placement registry and recolouring path.
fn probe(m: &Asset, key: Option<&str>) -> Res<()> {
    let fields = m.fields()?;
    let at = [5, 1, 5];
    let palette = json!({"fixture":"warm","woods":["oak","spruce"],"base":"smooth_sandstone","theme":"brown_terracotta","accent":"orange_terracotta","foliage":"green_terracotta"});
    let expected = if key.is_some() {
        crate::aesthetic::recolor(fields, &palette)?
    } else {
        fields
    };
    for n in 0..4 {
        let mut g = Grid::empty([0, 0, 0, 10, 6, 10]);
        let blocks = m.blocks(at, n);
        let occupied = m.volume(at, n);
        if blocks.len() != m.size.iter().product::<i32>() as usize
            || occupied != blocks.iter().map(|b| b.0).collect()
        {
            return Err(format!("turn {n}: occupancy mismatch"));
        }
        if let Some(k) = key {
            media::embed(
                &mut g,
                at,
                &json!({"position":at,"block":blocks[0].1,"metadata":{
                "model":m.stamp(k),"layer":m.layer,"rotation_degrees":90*n,"palette":palette}}),
            )?;
            if occupied
                .iter()
                .any(|&p| g.mask.owner(p).is_none_or(|s| s.p != at || s.n != n))
            {
                return Err(format!("turn {n}: incorrect ownership"));
            }
        } else {
            media::write_entity(&mut g, at, m.lift, expected.clone())?;
        }
        for (p, b) in &blocks {
            g.put(*p, b)?
        }
        check_grid(g, at, &blocks, &expected, m.lift).map_err(|e| format!("turn {n}: {e}"))?;
    }
    Ok(())
}
fn contexts(slot: &str) -> Res<Vec<String>> {
    let mut result = vec![];
    for ty in [
        "residential",
        "courtyard",
        "homestay",
        "hotel",
        "shop",
        "pokecenter",
        "research",
        "gym",
        "public",
        "office",
        "cafe",
    ] {
        let d = Design {
            building_type: ty.into(),
            ..Default::default()
        };
        for kind in layout::missing(ty, &[])? {
            let (a, b) = layout::themes(kind)?;
            let zones = [a, b]
                .into_iter()
                .enumerate()
                .map(|(i, t)| layout::Zone {
                    id: i.to_string(),
                    kind: t.into(),
                    b: [0; 6],
                    cells: Default::default(),
                })
                .collect();
            let room = layout::Room {
                id: kind.into(),
                kind: kind.into(),
                b: [0; 6],
                cells: Default::default(),
                level: 0,
                zones,
            };
            if available(slot, &[room], &d) {
                result.push(format!("{ty}/{kind}"));
            }
        }
    }
    Ok(result)
}
fn audit_row(id: u32, source: Option<&Row>, active: &mut BTreeMap<String, Model>) -> Res<Value> {
    let (p, f, _) = obtain(id, true, false)?;
    let row = source.filter(|r| r.name == p.title && r.version == p.version);
    let mut v = json!({"id":id,"pin":p,"matched":row.is_some(),"loaded":true,"eligible":false,
        "required_mods":dependency_names(&f).ok(),"size":occupied_size(&f).ok(),"light":integer(&f,"LightLevel").ok()});
    match studio::geometry(&p, &f, row, &BTreeSet::new()) {
        Ok(g) => {
            v["studio_parts"] = json!(g["boxes"].as_array().map(Vec::len));
            v["approximate"] = g["approximations"].clone();
            v["skipped"] = g["skipped_parts"].clone();
            v["texture_namespaces"] = g["undeclared_namespaces"].clone();
        }
        Err(e) => v["studio_error"] = json!(e),
    }
    let raw = native_asset(&p, &f, "unassigned").and_then(|a| probe(&a, None));
    v["raw_turns"] = json!(if raw.is_ok() { 4 } else { 0 });
    if let Err(e) = raw {
        v["raw_error"] = json!(e);
    }
    match inspect(&p, &f, row) {
        Ok(mut model) => {
            v["slot"] = json!(model.slot);
            v["layer"] = json!(model.asset.layer);
            v["contexts"] = json!(contexts(model.slot)?);
            if let Err(e) = require_target(&f, &Design::default()) {
                v["reason"] = json!(e)
            } else if v["raw_turns"] != 4 {
                v["reason"] = json!("native roundtrip failed")
            } else {
                // Stamp validation only needs the immutable pin, not a second
                // copy of the geometry for every entry in a large snapshot.
                model.render = json!({"pin":p});
                active.insert(format!("community_{id}"), model);
                v["eligible"] = json!(true);
            }
        }
        Err(e) => v["reason"] = json!(e),
    }
    Ok(v)
}
pub(super) fn run(out: &Path, include_cached: bool) -> Res<Value> {
    if out.extension().and_then(|x| x.to_str()) != Some("json") || out.try_exists().map_err(io)? {
        return Err("use a new private .json report path".into());
    }
    let rows = index()?;
    let mut active = BTreeMap::new();
    let mut records = Vec::with_capacity(rows.len());
    let mut bundled = vec![];
    for entry in media::catalog().as_array().ok_or("bundled catalog")? {
        let k = entry["key"].as_str().ok_or("bundled key")?;
        let err = media::get(k).and_then(|a| probe(a, Some(k))).err();
        bundled.push(json!({"key":k,"name":entry["name"],"error":err}));
    }
    let mut ids = rows.iter().map(|r| r.id).collect::<BTreeSet<_>>();
    if include_cached {
        let dir = root()?.join("ids");
        if dir.try_exists().map_err(io)? {
            for file in fs::read_dir(dir).map_err(io)? {
                let file = file.map_err(io)?;
                let path = file.path();
                if file.file_type().map_err(io)?.is_file()
                    && path.extension().and_then(|x| x.to_str()) == Some("json")
                    && let Some(id) = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .and_then(|s| s.parse::<u32>().ok())
                    && valid_id(id).is_ok()
                    && path == pin_file(id)?
                {
                    ids.insert(id);
                }
            }
        }
    }
    for id in ids {
        let source = rows
            .binary_search_by_key(&id, |x| x.id)
            .ok()
            .map(|i| &rows[i]);
        let mut v = match audit_row(id, source, &mut active) {
            Ok(v) => v,
            Err(e) => json!({"id":id,"loaded":false,"eligible":false,"error":e}),
        };
        v["indexed"] = json!(source.is_some());
        records.push(v);
    }
    ACTIVE.set(active).map_err(|_| "library registry in use")?;
    for v in records.iter_mut().filter(|v| v["eligible"] == true) {
        let k = format!("community_{}", v["id"]);
        match media::get(&k).and_then(|a| probe(a, Some(&k))) {
            Ok(()) => v["installed_turns"] = json!(4),
            Err(e) => {
                v["installed_turns"] = json!(0);
                v["reason"] = json!(e);
            }
        }
    }
    let stats = json!({"version":env!("CARGO_PKG_VERSION"),"index_sha256":INDEX,
        "indexed":rows.len(),"checked":records.len(),"loaded":records.iter().filter(|v|v["loaded"]==true).count(),
        "native_4":records.iter().filter(|v|v["raw_turns"]==4).count(),
        "eligible":records.iter().filter(|v|v["eligible"]==true).count(),
        "embedded_4":records.iter().filter(|v|v["installed_turns"]==4).count(),
        "bundled":bundled.len(),"bundled_4":bundled.iter().filter(|v|v["error"].is_null()).count(),
        "scope":"offline native storage, model and proxy roundtrip only; requires job validation and client review"});
    let mut report = json!({"summary":stats,"bundled":bundled});
    report["community"] = Value::Array(records);
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(io)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
    serde_json::to_writer(&mut tmp, &report).map_err(io)?;
    tmp.as_file().sync_all().map_err(io)?;
    tmp.persist_noclobber(out).map_err(io)?;
    Ok(stats)
}
