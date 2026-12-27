//! A deterministic test fixture. It never edits an imported building.
use crate::{
    Res, base,
    contract::{GATES, validate},
    save, save_json,
    schem::Grid,
};
use serde_json::json;
use std::path::Path;
fn localize(v: &mut serde_json::Value) {
    for (i, n) in v.as_array_mut().unwrap().iter_mut().enumerate() {
        *n = json!(n.as_i64().unwrap() - [-4, 64, 0][i % 3]);
    }
}
pub fn create(out: &Path) -> Res<()> {
    let b = [-4, 64, 0, 29, 76, 10];
    let mut g = Grid::empty(b);
    let mut parts = vec![];
    let mut anchors = vec![];
    let mut openings = vec![];
    let mut reserve = vec![];
    let mut protected = vec![];
    for p @ [x, y, z] in g.coords() {
        if [64, 70, 76].contains(&y) {
            if y == 70 && x == -2 && (2..=7).contains(&z) {
                continue;
            }
            g.put(p, "minecraft:oak_planks")?
        } else if [-4, 0, 19, 29].contains(&x) || [0, 10].contains(&z) {
            g.put(p, "minecraft:quartz_bricks")?
        }
    }
    for i in 0..6 {
        g.put(
            [-2, 65 + i, 2 + i],
            "minecraft:oak_stairs[facing=south,half=bottom,shape=straight,waterlogged=false]",
        )?
    }
    for y in [64, 70, 76] {
        let bounds = [-4, y, 0, 29, y, 10];
        parts.push(json!({"part_id":format!("slab.{y}"),"kind":if y==76{"roof"}else{"floor"},"bounds":bounds,"owner":"structure","material_tags":["wood"]}));
        protected.push(json!({"volume_id":format!("slab.{y}"),"bounds":bounds}));
    }
    for (id, bounds) in [
        ("west", [-4, 65, 0, 0, 75, 10]),
        ("north", [1, 65, 0, 29, 75, 0]),
        ("east", [29, 65, 1, 29, 75, 10]),
        ("south", [1, 65, 10, 28, 75, 10]),
        ("partition", [19, 65, 1, 19, 75, 9]),
    ] {
        parts.push(json!({"part_id":id,"kind":"wall","bounds":bounds,"owner":"structure","material_tags":["masonry"]}));
        protected.push(json!({"volume_id":id,"bounds":bounds}));
    }
    let stair = [-3, 65, 1, -1, 75, 9];
    parts.push(json!({"part_id":"stair","kind":"stairwell","bounds":stair,"owner":"structure","material_tags":["wood"]}));
    openings
        .push(json!({"opening_id":"stairs","kind":"stairwell","bounds":stair,"traversable":true}));
    for y in [65, 71] {
        let mut holes = vec![
            (19, 5, "arch"),
            (0, if y == 65 { 1 } else { 9 }, "door"),
            (9, 0, "window"),
            (24, 0, "window"),
        ];
        if y == 65 {
            holes.push((5, 10, "door"))
        }
        for (x, z, kind) in holes {
            let window = kind == "window";
            let bottom = if window { y + 1 } else { y };
            for h in bottom..=bottom + 1 {
                g.put(
                    [x, h, z],
                    if window {
                        "minecraft:glass"
                    } else {
                        "minecraft:air"
                    },
                )?
            }
            openings.push(json!({"opening_id":format!("{kind}.{x}.{y}"),"kind":kind,"bounds":[x,bottom,z,x,bottom+1,z],"traversable":!window}));
            anchors.push(json!({"anchor_id":format!("entry.{x}.{y}"),"kind":if window{"window_mount"}else if x==0{"stair_entry"}else{"door_entry"},"position":[x,bottom,z]}));
        }
        for (x0, x1) in [(1, 18), (20, 28)] {
            let bounds = [x0, y, 1, x1, y + 4, 9];
            reserve.push(json!({"volume_id":format!("interior.{x0}.{y}"),"bounds":bounds,"reason":"interior and finishing stages"}));
            for x in (x0 + 4..=x1).step_by(9) {
                anchors.push(json!({"anchor_id":format!("furniture.{x}.{y}"),"kind":"furniture_zone","position":[x,y,5]}));
            }
            for x in (x0 + 1..=x1).step_by(3) {
                for z in [2, 5, 8] {
                    anchors.push(json!({"anchor_id":format!("mount.{x}.{y}.{z}"),"kind":"fixture_mount","position":[x,y+4,z]}))
                }
            }
        }
    }
    let bytes = g.encode()?;
    let mut m = json!({"schema":base::STRUCTURE_SCHEMA,"build_id":"maidesign-demo-house","mc_version":"1.21.1","seed":42,"origin":&b[..3],"bounds":b,
        "parts":parts,"openings":openings,"anchors":anchors,"protected_regions":protected,"reserved_volumes":reserve,
        "palette":{"floor":"minecraft:oak_planks","wall":"minecraft:quartz_bricks"},"audit_ref":"structure_audit.json"});
    // Emulate SVoxel's structure generate -> load_world_headless import frame.
    for key in ["bounds", "origin"] {
        localize(&mut m[key])
    }
    for key in [
        "parts",
        "openings",
        "protected_regions",
        "reserved_volumes",
        "anchors",
    ] {
        for row in m[key].as_array_mut().unwrap() {
            localize(
                &mut row[if key == "anchors" {
                    "position"
                } else {
                    "bounds"
                }],
            )
        }
    }
    m["base_hash"] = json!(base::calculate_base_hash(&bytes, &m));
    validate("structure", &m)?;
    // Known-good input for integration tests, not a general building audit.
    let mut gates = json!({});
    for k in GATES {
        gates[k] = json!(true)
    }
    let audit = json!({"fixture":true,"note":"Synthetic two-storey contract fixture with stipulated structure gates","contract":{"schema":base::STRUCTURE_SCHEMA,"stage":"structure","build_id":m["build_id"],"base_hash":m["base_hash"],"gates":gates}});
    save(&out.join("structure.schem"), &bytes)?;
    save_json(out, "structure_manifest.json", &m)?;
    save_json(out, "structure_audit.json", &audit)
}
