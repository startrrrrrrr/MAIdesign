//! A read-only consumer of native models. Has no access to the placement
//! registry, game patch writers, or approval files.
use super::*;

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
struct Instance {
    id: u32,
    room: String,
    position: [f64; 3],
    #[serde(default)]
    yaw: f64,
    #[serde(default)]
    role: String,
    #[serde(default)]
    purpose: String,
    #[serde(default)]
    rationale: String,
    #[serde(default)]
    sha256: Option<String>,
    #[serde(default)]
    version: Option<u32>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Scene {
    items: Vec<Instance>,
    #[serde(default)]
    materials: BTreeMap<String, String>,
    #[serde(default)]
    mods: BTreeSet<String>,
}
impl Scene {
    fn check(&self) -> Res<()> {
        if self.items.is_empty()
            || self.items.len() > 256
            || self
                .items
                .iter()
                .map(|a| a.id)
                .collect::<BTreeSet<_>>()
                .len()
                > 64
        {
            return Err(
                "studio takes 1..256 instances and at most 64 distinct IDs per scene".into(),
            );
        }
        if self.mods.len() > 256
            || self.materials.len() > 1024
            || self.materials.iter().any(|(k, v)| {
                k.len() > 256
                    || !v.starts_with('#')
                    || v.len() != 7
                    || !v.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
            })
        {
            return Err("expected a material ID to #RRGGBB palette".into());
        }
        for a in &self.items {
            valid_id(a.id)?;
            if a.room.trim().is_empty()
                || [&a.room, &a.role, &a.purpose, &a.rationale]
                    .iter()
                    .any(|v| v.len() > 768 || v.chars().any(char::is_control))
                || !a.position.iter().all(|v| v.abs() <= 30_000_000.)
                || !(a.yaw.is_finite() && a.yaw.abs() <= 36000.)
                || a.version.is_some() != a.sha256.is_some()
            {
                return Err(format!(
                    "invalid room, transform, annotation or pin for {}",
                    a.id
                ));
            }
        }
        Ok(())
    }
}
fn clean(v: Option<&V>) -> Option<String> {
    v.and_then(V::as_str)
        .map(|s| s.chars().filter(|c| !c.is_control()).take(256).collect())
}
pub(super) fn geometry(
    pin: &Pin,
    f: &Fields,
    row: Option<&Row>,
    mods: &BTreeSet<String>,
) -> Res<Value> {
    let parts = f
        .get("Elements")
        .and_then(V::as_list)
        .ok_or("missing native Elements")?;
    if parts.len() > 16384 {
        return Err("studio element limit exceeded".into());
    }
    let mut boxes = vec![];
    let mut poses = vec![];
    let mut skipped = BTreeMap::<String, usize>::new();
    let mut sources = BTreeSet::new();
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut approximations = 0;
    for v in parts {
        let Some(e) = v.as_compound() else {
            *skipped.entry("invalid".into()).or_default() += 1;
            continue;
        };
        let kind = clean(e.get("Type")).unwrap_or_default();
        let (Ok(a), Ok(b)) = (vector(e, "From"), vector(e, "To")) else {
            *skipped.entry(kind).or_default() += 1;
            continue;
        };
        if a.iter().chain(&b).any(|t| t.abs() > 1e6) {
            *skipped.entry("coordinate_limit".into()).or_default() += 1;
            continue;
        }
        if kind == "player_pose" {
            poses.push(json!({"from":a,"to":b}));
            continue;
        }
        let mat = e.get("Material").and_then(V::as_compound);
        let source = clean(mat.and_then(|m| m.get("Source"))).unwrap_or_else(|| "unknown".into());
        let axis = clean(e.get("Axis"))
            .unwrap_or_else(|| "y".into())
            .to_lowercase();
        let angle = safe_number(e.get("Rotation"), 0.)
            .ok()
            .filter(|v| v.abs() <= 36000.);
        let center: [f64; 3] = std::array::from_fn(|i| (a[i] + b[i]) / 2.);
        let origin = vector(e, "Origin")
            .or_else(|_| vector(e, "Pivot"))
            .or_else(|_| vector(e, "RotationOrigin"))
            .ok()
            .filter(|o| o.iter().all(|v| v.abs() < 1e6));
        let approx = kind != "element"
            || source == "unknown"
            || angle.is_none()
            || (angle != Some(0.) && !matches!(axis.as_str(), "x" | "y" | "z"));
        if approx {
            approximations += 1;
        }
        sources.insert(source.clone());
        for i in 0..3 {
            min[i] = min[i].min(a[i]).min(b[i]);
            max[i] = max[i].max(a[i]).max(b[i]);
        }
        boxes.push(json!({"kind":kind,"from":a,"to":b,"axis":axis,"rotation":angle.unwrap_or(0.),"pivot":origin.unwrap_or(center),
            "material":source,"color":e.get("Color").and_then(V::as_i32),"approximate":approx,
            "transparency":clean(mat.and_then(|m|m.get("Transparency"))),"texture_axis":clean(mat.and_then(|m|m.get("Axis"))),
            "wrap":clean(mat.and_then(|m|m.get("Wrap"))),"emission":safe_number(e.get("Emission"),0.).ok()}));
    }
    if boxes.is_empty() {
        return Err(format!("{} has no usable static geometry", pin.id));
    }
    let namespaces = sources
        .iter()
        .filter_map(|s| s.split_once(':').map(|v| v.0))
        .filter(|s| *s != "minecraft")
        .collect::<BTreeSet<_>>();
    let missing = namespaces
        .iter()
        .filter(|k| !mods.contains(**k))
        .collect::<Vec<_>>();
    let dims: [f64; 3] = std::array::from_fn(|i| (max[i] - min[i]) / 16.);
    let auto = classify(&pin.title, row.map_or("", |r| &r.group));
    let shape = if !poses.is_empty() {
        "seat"
    } else if dims[1] < 0.15 && dims[0] * dims[2] > 0.65 {
        "floor_textile"
    } else if dims[2] < 0.28 && max[2] >= 15.9 {
        "wall_detail"
    } else if dims[1] <= 0.86 && dims[0].max(dims[2]) <= 1. {
        "tabletop"
    } else if dims[1] >= 1.5 {
        "tall_floor"
    } else {
        "floor"
    };
    let deps= ["Dependencies","Sources"].map(|k| {
        let list=f.get(k).and_then(V::as_list);
        json!({"field":k,"count":list.map(|v|v.len()),"names":list.into_iter().flatten().take(512).filter_map(|v|clean(Some(v)).or_else(||v.as_compound().and_then(|o|clean(o.get("Name").or_else(||o.get("Source")))))).collect::<Vec<_>>()})
    });
    let d = Design {
        quality: Some(crate::style::Quality {
            entry: [0; 3],
            mods: mods.clone(),
        }),
        ..Default::default()
    };
    let eligible = require_target(f, &d).and_then(|_| inspect(pin, f, row));
    let game = match eligible {
        Ok(m) => json!({"eligible":true,"slot":m.slot,"needs_job_validation":true}),
        Err(e) => json!({"eligible":false,"reason":e}),
    };
    Ok(
        json!({"pin":pin,"name":clean(f.get("Name")),"record":row,"game":game,
        "size":(["SizeX","SizeY","SizeZ"].map(|k|integer(f,k).ok())),
        "classification":{"suggested_role":auto,"shape":shape,"box_extent_blocks":dims,"pose_count":poses.len(),
        "hint":"Dot should inspect shape, materials, scale and use. Set role, purpose and rationale per instance. Suggestions never constrain studio placement."},
        "materials":sources,"dependencies":deps,"mod_namespaces":namespaces,"undeclared_namespaces":missing,
        "approximations":approximations,"skipped_parts":skipped,"poses":poses,"boxes":boxes}),
    )
}
fn page(data: &[u8]) -> String {
    // JSON never becomes markup. The template has no external requests.
    include_str!("studio_view.html").replacen(
        "__MAI_DATA__",
        &base64::engine::general_purpose::STANDARD.encode(data),
        1,
    )
}
pub(super) fn run(
    id: Option<u32>,
    scene: Option<PathBuf>,
    out: PathBuf,
    offline: bool,
) -> Res<Value> {
    let mut scene: Scene = if let Some(id) = id {
        Scene {
            items: vec![Instance {
                id,
                room: "预览".into(),
                position: [0.; 3],
                yaw: 0.,
                role: String::new(),
                purpose: String::new(),
                rationale: String::new(),
                version: None,
                sha256: None,
            }],
            materials: BTreeMap::new(),
            mods: BTreeSet::new(),
        }
    } else {
        serde_json::from_slice(&read_file_bounded(
            &scene.ok_or("missing scene")?,
            1 << 20,
            "studio scene",
        )?)
        .map_err(io)?
    };
    scene.check()?;
    let out = std::path::absolute(out).map_err(io)?;
    if out.is_symlink() || out.try_exists().map_err(io)? {
        return Err("choose a new private studio output directory".into());
    }
    let rows = index()?;
    let mut models = BTreeMap::<u32, Value>::new();
    let mut hits = 0;
    let mut requests = 0;
    let mut geometry_bytes = 0;
    let mut count = 0;
    for v in &mut scene.items {
        let model = if let Some(m) = models.get(&v.id) {
            m
        } else {
            let (pin, f, hit) = if let (Some(ver), Some(sha)) = (v.version, &v.sha256) {
                let p =
                    cached_pin(&blob(sha)?.with_file_name(format!("{}-{ver}-{sha}.json", v.id)))?;
                if p.id != v.id || p.sha256 != *sha || p.version != ver {
                    return Err("invalid version pin".into());
                }
                let f = restore(&p)?;
                (p, f, true)
            } else {
                if !pin_file(v.id)?.is_file() {
                    requests += 1;
                    if requests > 16 {
                        return Err(
                            "studio download budget exceeded, cached IDs can be reused on retry"
                                .into(),
                        );
                    }
                }
                obtain(v.id, offline, false)?
            };
            identity(&pin, &f)?;
            hits += usize::from(hit);
            let record = geometry(&pin, &f, lookup(&rows, &pin), &scene.mods)?;
            geometry_bytes += serde_json::to_vec(&record).map_err(io)?.len();
            if geometry_bytes > 32 << 20 {
                return Err("split the studio scene into smaller rooms".into());
            }
            models.entry(v.id).or_insert(record)
        };
        count += model["boxes"].as_array().ok_or("missing boxes")?.len();
        if count > 65536 {
            return Err("too many visible components in one scene".into());
        }
        let p: Pin = serde_json::from_value(model["pin"].clone()).map_err(io)?;
        if v.version.is_some_and(|n| n != p.version)
            || v.sha256.as_ref().is_some_and(|s| s != &p.sha256)
        {
            return Err(format!("mixed revisions for ID {}", v.id));
        }
        v.version = Some(p.version);
        v.sha256 = Some(p.sha256);
    }
    let bundle = json!({"schema":"maidesign.studio.v1","design_only":true,"scene":scene,"models":models,
       "basis":{"unit":"block","element_units_per_block":16,"origin":"master cell","pivot_xz":[0.5,0.5],"yaw":"degrees clockwise from north","positive_y":"up"}});
    let data = serde_json::to_vec(&bundle).map_err(io)?;
    let html = page(&data);
    let parent = out.parent().ok_or("missing studio parent")?;
    fs::create_dir_all(parent).map_err(io)?;
    let dir = tempfile::tempdir_in(parent).map_err(io)?;
    for (file, bytes) in [
        ("studio.html", html.as_bytes()),
        ("studio.geometry.json", data.as_slice()),
        (
            "studio.scene.json",
            serde_json::to_vec_pretty(&scene).map_err(io)?.as_slice(),
        ),
    ] {
        save(&dir.path().join(file), bytes, false)?;
    }
    fs::rename(dir.path(), &out).map_err(io)?;
    Ok(
        json!({"design_only":true,"directory":out,"preview":out.join("studio.html"),"dot_geometry":out.join("studio.geometry.json"),
        "scene":out.join("studio.scene.json"),"model_count":models.len(),"instances":scene.items.len(),"cache_hits":hits,"parts":count,
        "diagnostics":models.iter().map(|(id,m)|json!({"id":id,"game":m["game"],"classification":m["classification"],"unknown_mods":m["undeclared_namespaces"],"skipped":m["skipped_parts"],"approximate":m["approximations"]})).collect::<Vec<_>>() }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn design_transform_is_not_an_install_request() {
        let scene =
            json!({"items":[{"room":"loft","position":[0.,2.25,0.],"yaw":37.5,"id":40644}]});
        let draft = serde_json::from_value::<Scene>(scene.clone()).unwrap();
        assert!(draft.check().is_ok());
        assert!(serde_json::from_value::<Policy>(scene).is_err());
        assert!(serde_json::from_value::<Fixed>(json!(draft.items[0])).is_err());
    }
    #[test]
    fn html_uses_inert_encoded_data() {
        let raw = br#"{"name":"</script><script id='untrusted'>"}"#;
        let html = page(raw);
        assert!(!html.contains("__MAI_DATA__"));
        assert!(!html.contains("<script id='untrusted'>"));
        assert!(html.contains(&base64::engine::general_purpose::STANDARD.encode(raw)));
    }
    #[test]
    fn rotation_and_mod_texture_survive_a_game_rejection() {
        let xyz = |x: f64| V::List(6, vec![V::Double(x); 3]);
        let mat = V::Compound(BTreeMap::from([(
            "Source".into(),
            V::String("custom:linen".into()),
        )]));
        let el = V::Compound(BTreeMap::from([
            ("Type".into(), V::String("element".into())),
            ("From".into(), xyz(0.)),
            ("To".into(), xyz(12.)),
            ("Rotation".into(), V::Double(30.)),
            ("Material".into(), mat),
        ]));
        let f = BTreeMap::from([("Elements".into(), V::List(10, vec![el]))]);
        let pin = Pin {
            id: 1,
            version: 1,
            title: "cloth".into(),
            sha256: "0".repeat(64),
        };
        let out = geometry(&pin, &f, None, &BTreeSet::new()).unwrap();
        assert_eq!(out["game"]["eligible"], false);
        assert_eq!(out["boxes"][0]["rotation"], 30.);
        assert_eq!(out["undeclared_namespaces"][0], "custom");
    }
}
