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
        let (plan, patch, _) =
            furniture::furnish(&s, &rooms, usage, 0, &Default::default(), None).unwrap();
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
            assert_eq!(instances("coffee") + instances("coffee_compact"), 1);
            assert_eq!(instances("runner"), 0);
            for key in ["linen_sofa", "tv"] {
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
    if let Some(node) = std::env::var_os("MAIDESIGN_CONTRACT_NODE") {
        let result = std::process::Command::new(node)
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/scripts/check-contract.cjs"
            ))
            .arg(&t.0)
            .arg(&out)
            .status()
            .unwrap();
        assert!(
            result.success(),
            "independent SVoxel schema/photometry checks failed"
        );
    }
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
    let (_, mut p, _) =
        furniture::furnish(&s, &rooms, "residential", 0, &Default::default(), None).unwrap();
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

#[test]
fn anchor_math_respects_half_cells_and_all_turns() {
    use layout::Cells;
    use media::{plus, rot};
    let p = [-7, 65, 12];
    for n in 0..4 {
        let local = |x, z| plus(p, rot([x, 0, z], n));
        for key in ["coffee", "coffee_compact"] {
            let tea = media::get(key).unwrap();
            let carpet = rugs::attached(key, p, n).unwrap().cells();
            let legs: Cells = carpet
                .iter()
                .copied()
                .filter(|&v| !tea.soft(p, n, v))
                .collect();
            assert_eq!(legs.len(), 2);
            assert_eq!(layout::connected(&carpet), carpet);
            for i in [0, 2] {
                assert_eq!(
                    carpet.iter().map(|v| v[i]).sum::<i32>() * 2,
                    legs.iter().map(|v| v[i]).sum::<i32>() * carpet.len() as i32
                );
            }
        }
        for key in ["bed", "quilt_bed"] {
            let cloth = rugs::attached(key, p, n).unwrap().cells();
            assert_eq!(
                cloth,
                Cells::from([local(-1, 0), local(-1, 1), local(3, 0), local(3, 1)])
            );
            assert!(cloth.is_disjoint(&media::get(key).unwrap().volume(p, n)));
        }
        assert_eq!(aesthetic::pillow(p, n), plus(local(0, 2), [0, 1, 0]));
        for key in ["sink", "pc", "healer"] {
            assert_eq!(
                rugs::attached(key, p, n).unwrap().cells(),
                Cells::from([local(0, -1)])
            );
        }
        assert!(rugs::attached("table", p, n).is_none());
    }
}
#[test]
fn two_door_leaves_share_one_mat_behind_the_clearance() {
    use contract::Volume;
    let b = [0, 1, 1, 5, 3, 5];
    let cells = (0..=5)
        .flat_map(|x| (1..=5).map(move |z| [x, 1, z]))
        .collect::<layout::Cells>();
    let z = layout::Zone {
        id: "hall.1".into(),
        kind: "circulation".into(),
        b,
        cells: cells.clone(),
    };
    let rooms = [layout::Room {
        id: "hall".into(),
        kind: "passage".into(),
        b,
        cells,
        zones: vec![z.clone()],
        level: 0,
    }];
    let volume = |name: &str, bounds| Volume {
        bounds,
        volume_id: None,
        kind: name.into(),
    };
    let s = Shell {
        grid: Grid::empty([0, 0, 0, 5, 4, 5]),
        manifest: json!({}),
        anchors: vec![],
        protected: vec![],
        reserved: vec![volume("interior", b)],
        openings: vec![volume("door", [2, 1, 0, 3, 2, 0])],
    };
    let mats = rugs::thresholds(&s, &rooms, Some([2, 1, 1]));
    assert_eq!(mats.get(&z).len(), 1);
    assert_eq!(
        mats.get(&z)[0].cells(),
        layout::Cells::from([[2, 1, 2], [3, 1, 2]])
    );
}
#[test]
fn bedside_pair_cannot_be_split_or_shifted() {
    let p = [1, 1, 1];
    let b = [0, 1, 0, 6, 4, 6];
    let mut g = Grid::empty([0, 0, 0, 6, 5, 6]);
    let group = rugs::attached("quilt_bed", p, 0).unwrap();
    let cells = group.cells();
    for &[x, y, z] in &cells {
        g.put([x, y - 1, z], "minecraft:oak_planks").unwrap();
    }
    for at in [[0, 1, 1], [4, 1, 1]] {
        let piece = geometry::Piece::new("runner", at, 1);
        g.mask.add(geometry::Shape::new(piece).unwrap()).unwrap();
    }
    let z = layout::Zone {
        id: "bed".into(),
        kind: "sleep".into(),
        b,
        cells: (0..=6)
            .flat_map(|x| (0..=6).map(move |k| [x, 1, k]))
            .collect(),
    };
    let plan = json!({"rug_groups":[group],"focal":[2,1,1]});
    let item = |k: &str, p: P, n: usize| {
        let a = media::get(k).unwrap();
        json!({"position":p,"block":a.blocks(p,n)[0].1,"metadata":{"zone":"bed","rotation_degrees":n*90,"model":a.stamp(k),"layer":a.layer}})
    };
    let mut ops = vec![
        item("quilt_bed", p, 0),
        item("runner", [0, 1, 1], 1),
        item("runner", [4, 1, 1], 1),
    ];
    assert!(rugs::audit(&z, &ops, &plan, &g, &[]).is_ok());
    ops.pop();
    assert!(rugs::audit(&z, &ops, &plan, &g, &[]).is_err());
    ops.push(item("runner", [3, 1, 0], 0));
    assert!(rugs::audit(&z, &ops, &plan, &g, &[]).is_err());
}
#[test]
fn quiet_rooms_do_not_inherit_residential_toys() {
    assert!(aesthetic::doll_room("住宅", "living", "media"));
    assert!(aesthetic::doll_room("homestay", "bedroom", "sleep"));
    for (typ, room, zone) in [
        ("住宅", "study", "study"),
        ("住宅", "bedroom", "study"),
        ("office", "meeting", "conference"),
        ("research", "lounge", "conversation"),
        ("cafe", "reading", "reading"),
    ] {
        assert!(!aesthetic::doll_room(typ, room, zone));
    }
}

#[test]
fn seating_is_bound_to_parent_room_and_zone() {
    let seats = [
        "chair",
        "linen_chair",
        "willow",
        "reed",
        "cloud",
        "sofa",
        "linen_sofa",
        "settee",
        "linen_settee",
        "armchair",
        "linen_armchair",
    ];
    assert_eq!(layout::themes("kitchen").unwrap(), ("cooking", "prep"));
    for theme in ["cooking", "prep", "dining"] {
        for key in seats {
            assert!(!scenes::allows("kitchen", theme, key));
        }
        assert!(!scenes::allows("kitchen", theme, "table"));
    }
    for theme in ["sleep", "study"] {
        for key in seats {
            assert_eq!(
                scenes::allows("bedroom", theme, key),
                scenes::task_chair(key)
            );
        }
        assert!(scenes::allows("bedroom", theme, "table"));
    }
    assert!(!scenes::allows("bedroom", "conversation", "linen_sofa"));
    assert!(scenes::allows("dining", "dining", "linen_chair"));
    assert!(scenes::allows("living", "media", "linen_sofa"));
    assert!(!scenes::allows("living", "reading", "armchair"));
    assert!(!scenes::allows("training", "training", "sofa"));
    assert!(!scenes::allows("bedroom", "sleep", "unknown_model"));
}
#[test]
fn bedroom_chair_requires_alignment_in_all_four_directions() {
    let p = [-5, 10, 6];
    for dir in 0..4 {
        for x in 0..2 {
            let seat = media::plus(p, media::rot([x, 0, -2], dir));
            assert!(scenes::desk_chair_matches(p, dir, seat, (dir + 2) % 4));
            assert!(!scenes::desk_chair_matches(p, dir, seat, dir));
            assert!(!scenes::desk_chair_matches(
                p,
                dir,
                media::plus(seat, [0, 1, 0]),
                (dir + 2) % 4
            ));
        }
        assert!(!scenes::desk_chair_matches(p, dir, p, (dir + 2) % 4));
    }
}
#[test]
fn detail_supports_and_toy_budgets_are_explicit() {
    assert!(scenes::supports("bread_board", "island"));
    assert!(!scenes::supports("bread_board", "table"));
    assert!(scenes::supports("doll", "quilt_bed"));
    assert!(scenes::supports("doll", "console"));
    assert!(!scenes::supports("doll", "table"));
    assert!(!scenes::supports("doll", "island"));
    assert!(scenes::allows("kitchen", "prep", "cup_shelf"));
    assert!(!scenes::allows("bedroom", "study", "kitchen_rail"));
    assert_eq!([48, 49, 99, 100].map(scenes::doll_target), [1, 2, 2, 3]);
    assert_eq!(
        [40, 55, 81, 125].map(|a| scenes::minimum("sleep", a)),
        [2, 3, 4, 5]
    );
    let ids = ["pillow_doll", "companion", "third_doll"].map(|role| aesthetic::doll("住宅", role));
    assert!(ids.iter().all(|s| aesthetic::is_doll(s)));
    assert_eq!(
        ids.into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
}

#[test]
fn essential_families_accept_alternatives_but_never_skip_cold_storage() {
    let kitchen = ["sink", "enamel_range", "island", "cane_cabinet"];
    assert_eq!(scenes::missing("cooking", kitchen.into_iter()), ["fridge"]);
    for model in ["fridge", "icebox", "french_fridge"] {
        assert!(scenes::allows("kitchen", "cooking", model));
        assert!(!scenes::allows("bath", "wash", model));
        assert!(
            scenes::missing(
                "cooking",
                ["sink", "enamel_range", "island", "cane_cabinet", model].into_iter()
            )
            .is_empty()
        );
    }
    for model in [
        "alcove_shower",
        "bath_tub",
        "cedar_tub",
        "rain_shower",
        "shower",
    ] {
        assert!(
            scenes::missing(
                "wash",
                ["basin", model, "compact_wc", "endtable"].into_iter()
            )
            .is_empty()
        );
        assert!(!scenes::allows("bedroom", "sleep", model));
    }
}
#[test]
fn scene_preferences_and_support_are_independent() {
    assert!(scenes::allows("study", "reading", "gallery"));
    assert!(!scenes::prefers("reading", "gallery"));
    assert!(scenes::prefers("sleep", "gallery"));
    assert!(scenes::supports("soap_set", "blue_drawers"));
    assert!(!scenes::supports("soap_set", "wc"));
    assert!(media::tabletop("cane_cabinet"));
    assert_eq!(scenes::family("gingham_curtain"), "curtain");
    assert_eq!(scenes::family("oak_door"), "door");
    assert!(rugs::attached("basin", [0, 0, 0], 0).is_some());
}
#[test]
fn each_theme_has_a_minimum_program_and_exact_open_area_limits() {
    for theme in [
        "cooking",
        "prep",
        "wash",
        "laundry",
        "sleep",
        "media",
        "conversation",
        "reading",
        "study",
        "dining",
        "training",
        "equipment",
        "conference",
        "presentation",
        "care",
        "counter",
        "circulation",
    ] {
        let [lo, hi] = scenes::bounds(theme);
        assert!(lo < hi);
        assert!(scenes::in_range(theme, lo, 100) && scenes::in_range(theme, hi, 100));
        assert!(!scenes::in_range(theme, lo - 1, 100) && !scenes::in_range(theme, hi + 1, 100));
        assert!(!scenes::in_range(theme, 0, 0));
        assert!(!scenes::missing(theme, std::iter::empty()).is_empty());
        assert!(scenes::minimum(theme, 49) >= 1);
    }
    assert!(scenes::in_range("cooking", 29, 49));
    assert!(!scenes::in_range("cooking", 28, 49));
    assert!(!scenes::in_range("cooking", 34, 49));
}

#[test]
fn food_settings_require_the_same_rotated_top_and_a_second_display() {
    for theme in ["cooking", "prep", "dining"] {
        let rule = scenes::meal(theme).unwrap();
        for n in 0..4 {
            let mut items = [
                (rule.base, [4, 2, 4], n),
                (rule.low[0], [4, 3, 4], n),
                (
                    rule.high[0],
                    media::plus([4, 3, 4], media::rot([1, 0, 0], n)),
                    n,
                ),
                ("mug_rail", [9, 4, 9], n),
            ];
            assert!(scenes::meal_audit(theme, &items).is_ok());
            assert!(scenes::meal_audit(theme, &items[..3]).is_err());
            items[2].1 = [6, 3, 6];
            assert!(scenes::meal_audit(theme, &items).is_err());
            items[2].1 = items[1].1;
            assert!(scenes::meal_audit(theme, &items).is_err());
        }
        assert!(!rule.fits(rule.low[0], rule.low[0]));
    }
}
#[test]
fn actual_heights_and_selective_accents() {
    let mut edge = [([0, 0, 0], 42), ([1, 0, 0], 27), ([2, 0, 0], 16)];
    assert!(aesthetic::stepped(&edge));
    edge[1].0[0] = 9;
    assert!(!aesthetic::stepped(&edge));
    edge[1] = ([1, 0, 0], 16);
    assert!(!aesthetic::stepped(&edge));
    assert!(!scenes::eligible_feature("rag_bear", true, true));
    assert!(!scenes::eligible_feature("wood_blocks", false, false));
    assert!(!scenes::substantial("market_crate"));
    for (family, count) in [("plant", 5), ("flowers", 4), ("vine", 4)] {
        assert!(
            scenes::models()
                .filter(|k| scenes::family(k) == family)
                .count()
                >= count
        );
    }
}

#[test]
fn decor_admission_and_carriers_ignore_soft_score() {
    for theme in ["wash", "laundry", "cooking", "prep"] {
        for key in ["rag_bear", "wood_blocks", "book_stack", "camera", "writing"] {
            assert_eq!(decor::tier(theme, key, false), "forbidden");
        }
    }
    for k in ["doll", "market_crate", "floor_basket", "shelf", "basket"] {
        assert_eq!(decor::tier("circulation", k, false), "forbidden")
    }
    assert_eq!(decor::tier("sleep", "wood_blocks", true), "forbidden");
    assert_eq!(decor::tier("sleep", "wood_blocks", false), "core");
    assert!(!decor::feature_ok("aquarium", true, true));
    assert!(!decor::feature_ok("upright_piano", false, false));
    assert!(decor::feature_ok("hearth", false, true));
    assert!(decor::carrier("dining", "supper_plate", "table"));
    assert!(!decor::carrier("dining", "writing", "table"));
    assert!(!decor::carrier("study", "supper_plate", "table"));
    assert!(decor::carrier("study", "pencil_cup", "table"));
    assert_eq!(
        decor::table_check(1, 0.45, "wood_blocks", &[]),
        Err("table_free_limit")
    );
    assert_eq!(
        decor::table_check(2, 0.40, "wood_blocks", &[8]),
        Err("table_height_gap")
    );
    assert!(decor::table_check(2, 0.5, "wood_blocks", &[6]).is_ok());
}

#[test]
fn elevated_decor_protects_reference_plane_and_pitch_three() {
    use geometry::Piece;
    let c = light::Limits {
        expand_mounts: true,
        mount_pitch: 3,
        ..Default::default()
    };
    let b = [0, 0, 0, 8, 5, 8];
    assert!(light::on_pitch(1, 4, b, c.mount_pitch));
    assert!(!light::on_pitch(2, 4, b, c.mount_pitch));
    let grid = (0..=8)
        .flat_map(|x| (0..=8).map(move |z| [x, 5, z]))
        .filter(|&[x, _, z]| c.expand_mounts && light::on_pitch(x, z, b, c.mount_pitch));
    let reserved = light::mount_buffer(grid);
    assert_eq!(reserved.len(), 18);
    for k in scenes::models().filter(|k| media::get(k).is_ok_and(|m| m.layer == "ceiling")) {
        for p in &reserved {
            assert_eq!(
                decor::elevated(Piece::new(k, *p, 0), 0, &reserved, |_| false),
                Err("lamp_mount_reserved")
            );
        }
    }
    for k in scenes::models()
        .filter(|k| media::get(k).is_ok_and(|m| m.layer == "wall") && decor::accent(k))
    {
        let high = Piece::new(k, [3, 2, 3], 0);
        assert_eq!(
            decor::elevated(high, 0, &reserved, |_| false),
            Err("light_shadow_pocket")
        );
        assert!(decor::elevated(high, 0, &reserved, |_| true).is_ok());
        assert!(decor::elevated(Piece::new(k, [3, 1, 3], 0), 0, &reserved, |_| false).is_ok());
    }
}

#[test]
fn adjacent_room_history_and_local_echoes() {
    let history = std::collections::BTreeMap::from([("gallery", 1), ("fan_palm", 2)]);
    for (recent, fresh) in [("gallery", "picture"), ("fan_palm", "rubber_tree")] {
        assert!(decor::prior_uses(&history, recent) > decor::prior_uses(&history, fresh));
    }
    let mut centers = vec![];
    for (p, num) in [
        ([1, 1, 1], 1),
        ([2, 1, 1], 1),
        ([4, 1, 1], 2),
        ([7, 1, 1], 3),
    ] {
        assert_eq!(decor::cluster(&mut centers, p), num)
    }
}

#[test]
fn wall_and_display_require_a_front_observer() {
    let t = Fixture::new();
    let s = t.shell();
    let z = layout::plan(&s, "住宅", &[])
        .unwrap()
        .remove(0)
        .zones
        .remove(0);
    let [x, y, k, _, _, _] = z.b;
    let front = [x + 2, y, k + 1];
    for (key, h) in [("picture", 1), ("aquarium", 0)] {
        let item = geometry::Piece::new(key, [x + 2, y + h, k + 3], 0);
        let model = geometry::Shape::new(item).unwrap();
        let verify = |pos| {
            space::inspect(
                &s,
                &s.grid,
                &z,
                &space::Intent::default(),
                &layout::Cells::from([pos]),
                std::slice::from_ref(&model),
            )
        };
        assert!(verify([front[0], y, k + 2]).is_ok());
        assert!(verify([front[0], y, k + 4]).is_err());
    }
}

#[test]
fn reserved_names_and_prefilled_kitchen_do_not_change_other_programs() {
    use contract::Volume;
    let b = [0, 0, 0, 15, 5, 4];
    let mut g = Grid::empty(b);
    for x in 0..16 {
        for z in 0..5 {
            g.put([x, 0, z], "minecraft:stone").unwrap();
        }
    }
    let mut s = Shell {
        grid: g,
        manifest: json!({}),
        anchors: vec![],
        openings: vec![],
        protected: vec![],
        reserved: vec![Volume {
            kind: "interior".into(),
            volume_id: Some("upstairs_bedroom".into()),
            bounds: b,
        }],
    };
    assert!(s.writable([0, 1, 0]));
    s.reserved[0].volume_id = Some("stairs".into());
    assert!(s.writable([0, 1, 0]));
    s.reserved[0].kind = "stairwell".into();
    assert!(!s.writable([0, 1, 0]));
    s.reserved[0].kind = "interior".into();
    let specs = (0..4)
        .map(|i| layout::RoomSpec {
            id: format!("r{i}"),
            bounds: [4 * i, 1, 0, 4 * i + 3, 4, 4],
            function: (i == 3).then(|| "kitchen".into()),
        })
        .collect::<Vec<_>>();
    let rooms = layout::plan(&s, "residential", &specs).unwrap();
    assert!(layout::missing("residential", &rooms).unwrap().is_empty());
    assert_eq!(rooms[0].kind, "living");
    for key in [media::MAIN, media::PROXY] {
        s.grid
            .put([2, 1, 2], &format!("{key}facing=south]"))
            .unwrap();
        assert!(!style::wall(&s.grid, [2, 1, 2]));
    }
}
#[test]
fn mirrored_accents_do_not_depend_on_integer_rounding() {
    let mut rows = vec!["BBBBBBTTTT".to_owned(); 10];
    rows[0] = "BBBBBBAAAA".into();
    rows[1] = "BBBBBBAATT".into();
    rows[4] = "BBBBBBAAAA".into();
    for _ in 0..4 {
        let review = aesthetic::review_grid(&json!({"color_grid":rows})).unwrap();
        assert!(
            review["accent_centres"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|x| x.as_f64().unwrap().fract() != 0.))
        );
        rows = (0..10)
            .map(|x| {
                rows.iter()
                    .rev()
                    .map(|s| s.as_bytes()[x] as char)
                    .collect::<String>()
            })
            .collect();
    }
}
#[test]
fn portraits_precede_picks_and_do_not_share_required_models() {
    let rooms = (0..2)
        .map(|i| {
            let id = format!("r{i}");
            layout::Room {
                id: id.clone(),
                kind: "bedroom".into(),
                b: [0; 6],
                cells: Default::default(),
                level: 0,
                zones: vec![layout::Zone {
                    id: format!("{id}.1"),
                    kind: "sleep".into(),
                    b: [0; 6],
                    cells: Default::default(),
                }],
            }
        })
        .collect::<Vec<_>>();
    let mut prefs: scoring::Config =
        serde_json::from_value(json!({"by_room":{"r0":{"style":"country"}}})).unwrap();
    prefs.personalize(&rooms, "residential", 44).unwrap();
    let portraits = json!(prefs.owners);
    assert_ne!(portraits["r0"]["interest"], portraits["r1"]["interest"]);
    assert_eq!(
        prefs
            .resolve("residential", &rooms[0].zones[0])
            .style_name(),
        "country"
    );
    prefs.personalize(&rooms, "residential", 44).unwrap();
    assert_eq!(portraits, json!(prefs.owners));
    // Both demand a single bed, and a bundled-only environment has just one.
    assert!(
        prefs
            .allocate(&rooms, "residential", 44)
            .unwrap_err()
            .contains("bed")
    );
}

#[test]
fn personal_interest_changes_decoration_ranking() {
    let zone = layout::Zone {
        id: "f/one.1".into(),
        kind: "reading".into(),
        b: [0; 6],
        cells: Default::default(),
    };
    let room = layout::Room {
        id: "f/one".into(),
        kind: "bedroom".into(),
        level: 0,
        b: zone.b,
        cells: Default::default(),
        zones: vec![zone],
    };
    let mut prefs = scoring::Config::default();
    prefs
        .personalize(std::slice::from_ref(&room), "residential", 44)
        .unwrap();
    let z = &room.zones[0];
    let mut scores = |target: &str| {
        prefs.owners.get_mut(&room.id).unwrap().interest = target.into();
        let c = prefs.resolve("residential", z);
        (
            c.rate(z, "wall_lute", 0).score_100,
            c.rate(z, "book_stack", 0).score_100,
        )
    };
    let music = scores("music");
    let books = scores("reading");
    assert!(music.0 > books.0 && books.1 > music.1);
}
