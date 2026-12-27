use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "maidesign-test-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        demo::create(&dir).unwrap();
        Self(dir)
    }
    fn shell(&self) -> Shell {
        Shell::load(&self.0).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.parent() == Some(std::env::temp_dir().as_path())
            && self
                .0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("maidesign-test-")
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
#[test]
fn two_storey_programs_and_groups() {
    let t = Fixture::new();
    let s = t.shell();
    for (usage, types) in [
        ("住宅", ["living", "kitchen", "bedroom", "bath"]),
        ("hotel", ["reception", "dining", "bedroom", "bath"]),
        ("office", ["reception", "meeting", "work", "reading"]),
        ("cafe", ["dining", "kitchen", "reading", "lounge"]),
    ] {
        let rooms = layout::plan(&s, usage, &[]).unwrap();
        assert_eq!(
            rooms.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(),
            types
        );
        assert_eq!(
            rooms.iter().map(|r| r.level).collect::<Vec<_>>(),
            [0, 0, 1, 1]
        );
        let (plan, patch, _) = furniture::furnish(&s, &rooms, usage, None).unwrap();
        assert_eq!(plan["furniture_zones"].as_array().unwrap().len(), 6);
        for op in patch["operations"].as_array().unwrap() {
            let z = rooms
                .iter()
                .flat_map(|r| &r.zones)
                .find(|z| op["metadata"]["zone"] == z.id)
                .unwrap();
            let p: P = serde_json::from_value(op["position"].clone()).unwrap();
            assert!(z.cells.contains(&[p[0], z.b[1], p[2]]) && s.clearance(p) && s.writable(p));
            assert!(
                op["block"]
                    .as_str()
                    .unwrap()
                    .starts_with("immersive_furniture:")
            );
        }
        if usage == "住宅" {
            let z = &plan["furniture_zones"][0];
            assert_eq!(z["primary"], "coffee");
            let instances = |key: &str| {
                patch["operations"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|o| {
                        o["metadata"]["zone"] == z["zone_id"]
                            && o["metadata"]["model"]["key"] == key
                            && o["block"].as_str().unwrap().starts_with(media::MAIN)
                    })
                    .count()
            };
            for key in ["coffee", "sofa", "tv", "runner"] {
                assert_eq!(instances(key), 1)
            }
            let mut missing = patch.clone();
            let ops = missing["operations"].as_array_mut().unwrap();
            let proxy = ops
                .iter()
                .position(|o| o["block"].as_str().unwrap().starts_with(media::PROXY))
                .unwrap();
            ops.remove(proxy);
            assert!(media::validate(&s, &missing).is_err());
        }
    }
}
#[test]
fn failed_structure_gate_and_bad_hash_are_blocking() {
    let t = Fixture::new();
    let audit = t.0.join("structure_audit.json");
    let mut v = read_json(&audit).unwrap();
    v["contract"]["gates"]["support"] = json!(false);
    fs::write(&audit, v.to_string()).unwrap();
    assert!(Shell::load(&t.0).err().unwrap().contains("support"));
    let t = Fixture::new();
    let file = t.0.join("structure.schem");
    let mut raw = fs::read(&file).unwrap();
    raw.push(0);
    fs::write(file, raw).unwrap();
    assert!(Shell::load(&t.0).err().unwrap().contains("base_hash"))
}
#[test]
fn preserve_offset_and_existing_voxels() {
    let t = Fixture::new();
    let s = t.shell();
    let out = t.0.join("output");
    finish(&t.0, &Design::default(), &out, Mode::Run).unwrap();
    let mut built = Grid::load(&fs::read(out.join("final.schem")).unwrap()).unwrap();
    assert_eq!(built.offset, [-4, 64, 0]);
    built.align(s.grid.b).unwrap();
    for p in s.grid.coords().filter(|&p| !s.writable(p)) {
        assert_eq!(s.grid.get(p), built.get(p))
    }
    let light = read_json(&out.join("lighting/lighting_plan.json")).unwrap();
    let n = light["coverage"]["valid_points"].as_u64().unwrap();
    assert!(n > 0 && n < 486);
    assert!(built.furniture_entities().unwrap().len() >= 24);
    for plane in light["coverage"]["planes"].as_array().unwrap() {
        assert!(
            plane["symmetry_max"].as_f64().unwrap() <= light::Limits::default().symmetry_tolerance
        );
        assert!(plane["uniformity"].as_f64().unwrap() >= light::Limits::default().min_uniformity);
    }
}
#[test]
fn independent_stages_replay_and_detect_tamper() {
    let t = Fixture::new();
    let d = Design::default();
    let out = t.0.join("all");
    let i = t.0.join("i");
    let l = t.0.join("l");
    let c = t.0.join("c");
    finish(&t.0, &d, &i, Mode::Interior).unwrap();
    finish(&t.0, &d, &l, Mode::Lighting(&i)).unwrap();
    finish(&t.0, &d, &c, Mode::Compose(&i, &l)).unwrap();
    finish(&t.0, &d, &out, Mode::Run).unwrap();
    finish(&t.0, &d, &out, Mode::Verify).unwrap();
    assert_eq!(
        fs::read(out.join("final.schem")).unwrap(),
        fs::read(c.join("final.schem")).unwrap()
    );
    assert!(finish(&t.0, &d, &out, Mode::Run).is_err());
    let file = out.join("interior/interior.patch.json");
    let mut patch = read_json(&file).unwrap();
    patch["operations"][0]["block"] = json!("minecraft:stone");
    fs::write(&file, patch.to_string()).unwrap();
    assert!(
        finish(&t.0, &d, &out, Mode::Verify)
            .unwrap_err()
            .contains("proxy")
    );
}
#[test]
fn duplicate_write_protected_cell_and_wrong_anchor() {
    let t = Fixture::new();
    let s = t.shell();
    let rooms = layout::plan(&s, "residential", &[]).unwrap();
    let (_, mut p, _) = furniture::furnish(&s, &rooms, "residential", None).unwrap();
    let mut l = s.patch("lighting", vec![p["operations"][0].clone()]);
    assert!(
        apply(&s, &[("interior", &p), ("lighting", &l)])
            .unwrap_err()
            .contains("conflict with interior[0]")
    );
    p["operations"][0]["position"] = json!([4, 1, 2]);
    assert!(
        apply(&s, &[("interior", &p)])
            .unwrap_err()
            .contains("bad master position")
    );
    l["operations"][0]["anchor_id"] = json!("unlisted");
    assert!(
        apply(&s, &[("lighting", &l)])
            .unwrap_err()
            .contains("undeclared")
    );
}
#[test]
fn impossible_budget_never_writes_executable_lighting() {
    let t = Fixture::new();
    let mut d = Design::default();
    d.lighting.budget = 0;
    let out = t.0.join("bad");
    assert!(finish(&t.0, &d, &out, Mode::Run).is_err());
    let a = read_json(&out.join("lighting/lighting_audit.json")).unwrap();
    assert_eq!(a["gates"]["dark_zone"], false);
    assert!(!out.join("lighting/lighting.patch.json").exists());
    assert!(!out.join("final.schem").exists());
}
#[test]
fn existing_hotspot_is_not_clipped() {
    let t = Fixture::new();
    let mut s = t.shell();
    let rooms = layout::plan(&s, "residential", &[]).unwrap();
    s.grid.put([7, 3, 3], "minecraft:glowstone").unwrap();
    let r = light::solve(&s, &s.grid, &rooms, &light::Limits::default()).unwrap();
    assert_eq!(r.audit["gates"]["overexposure"], false);
    assert!(r.patch.is_none());
    assert!(
        r.audit["violations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["type"] == "overexposed" && e["value"].as_f64().unwrap() > 15.)
    );
}
#[test]
fn walls_glass_and_furniture_masks_attenuate_both_directions() {
    let mut g = Grid::empty([0, 0, 0, 8, 8, 8]);
    let (a, b) = ([1, 1, 1], [7, 7, 7]);
    assert_eq!(light::transmission(&g, a, b), 1.);
    g.put([4, 4, 4], "minecraft:glass").unwrap();
    assert_eq!(light::transmission(&g, b, a), 0.9);
    g.put([5, 5, 5], "minecraft:bookshelf").unwrap();
    assert_eq!(light::transmission(&g, a, b), 0.);
    g.put([5, 5, 5], "minecraft:air").unwrap();
    g.mask.insert([2, 2, 2]);
    assert_eq!(light::transmission(&g, b, a), 0.)
}
#[test]
fn bounds_and_schema_are_checked() {
    let t = Fixture::new();
    let s = t.shell();
    let mut m = s.manifest.clone();
    m["unknown"] = json!(0);
    assert!(validate("structure", &m).is_err());
    let r = layout::RoomSpec {
        id: "bad".into(),
        bounds: [-20, 1, 1, 20, 5, 10],
        function: None,
    };
    assert!(layout::plan(&s, "residential", &[r]).is_err());
    let d = light::Limits {
        min: 14.,
        max: 12.,
        ..Default::default()
    };
    assert!(d.check().is_err());
}
#[test]
fn strict_mounts_require_ceiling_support() {
    let t = Fixture::new();
    let mut s = t.shell();
    let rooms = layout::plan(&s, "residential", &[]).unwrap();
    s.anchors.retain(|a| a.kind != "fixture_mount");
    let r = light::solve(&s, &s.grid, &rooms, &light::Limits::default()).unwrap();
    assert_eq!(r.audit["candidates"], 0);
    assert!(r.patch.is_none())
}

#[test]
fn floor_quota_excludes_rugs_and_detail_layers() {
    assert_eq!(furniture::quotas(81), (6, 4, 25, 2));
    assert_eq!(media::get("runner").unwrap().layer, "rug");
    assert_eq!(media::get("tray").unwrap().layer, "tabletop");
    assert_eq!(media::get("picture").unwrap().layer, "wall");
    let sofa = media::get("sofa").unwrap();
    for dir in 0..4 {
        let blocks = sofa.blocks([4, 1, 4], dir);
        assert!(blocks.len() > 1);
        assert_eq!(
            blocks
                .iter()
                .filter(|(_, name)| name.starts_with(media::MAIN))
                .count(),
            1
        );
    }
}

#[test]
fn palette_sampling_and_area_budgets_are_hard_gates() {
    let mut grid = vec!["BBBBBBTTTT"; 10];
    grid[0] = "BBBBBBAAAA";
    grid[1] = "BBBBBBAATT";
    grid[9] = "BBBBBBAAAA";
    assert!(aesthetic::review_grid(&json!({"color_grid":grid})).is_ok());
    grid[1] = "BBBBBBTTTT";
    assert!(aesthetic::review_grid(&json!({"color_grid":grid})).is_err());
    assert_eq!(furniture::quotas(100).2, 30);
    assert!(aesthetic::table_fraction("doll") / 2. <= 0.6);
    assert!(aesthetic::table_fraction("tray") > 0.6);
    assert!(aesthetic::is_doll("pokeblocks:pokedoll_eevee[facing=east]"));
    assert!(!aesthetic::is_doll("pokeblocks:gigantic_pokedoll_eevee"));
}
