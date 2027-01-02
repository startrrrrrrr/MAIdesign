//! Independently generated exchange fixtures. No third-party assets.
use flate2::{Compression, write::GzEncoder};
use maidesign::{
    P, hash,
    pair::{Pair, Regions},
    space::Snapshot,
};
use serde_json::json;
use std::io::Write;

fn tag(v: &mut Vec<u8>, t: u8, s: &str) {
    if t != 0 {
        v.push(t)
    }
    v.extend((s.len() as u16).to_be_bytes());
    v.extend(s.as_bytes());
}
fn scalar(v: &mut Vec<u8>, name: &str, n: i32) {
    tag(v, 3, name);
    v.extend(n.to_be_bytes())
}
pub fn coupling() -> serde_json::Value {
    serde_json::from_str(include_str!("coupling.json")).unwrap()
}

pub fn regions() -> Regions {
    let cells: Vec<_> = (0..12).flat_map(|x| (0..9).map(move |z| [x, z])).collect();
    serde_json::from_value(json!({
        "schema":"svoxel.regions.v1","building_id":"demo","revision":"1","pair_id":"demo@1",
        "size":[12,6,9],"schematic_offset":[0,0,0],"data_version":3955,"schematic_sha256":"",
        "status":"ready","levels":[{"id":"L","y":0,"regions":[{"id":"R","room":"开放空间","function":"测试","cells":cells}],
         "void_cells":[],"boundaries":[{"id":"soft","construction":"virtual","adjacent":["R"],"line":[[3,4]],"openings":[],"occupied_openings":[]}]}]
    })).unwrap()
}

pub fn files(r: &mut Regions, extra: &[P], reverse: bool) -> (Vec<u8>, Vec<u8>) {
    let mut v = vec![10, 0, 0];
    tag(&mut v, 10, "Schematic");
    scalar(&mut v, "DataVersion", 3955);
    scalar(&mut v, "Version", 3);
    let [w, h, d] = r.size.map(|v| v as i32);
    for (key, n) in [("Width", w), ("Height", h), ("Length", d)] {
        tag(&mut v, 2, key);
        v.extend((n as i16).to_be_bytes())
    }
    tag(&mut v, 11, "Offset");
    v.extend(3i32.to_be_bytes());
    v.extend([0; 12]);
    tag(&mut v, 10, "Metadata");
    tag(&mut v, 8, "svoxel:pair_id");
    tag(&mut v, 0, "demo@1");
    if reverse {
        let data = serde_json::to_vec(&(r.status, &r.levels)).unwrap();
        tag(&mut v, 8, "svoxel:regions_sha256");
        tag(&mut v, 0, &hash(&data));
    }
    v.push(0);
    tag(&mut v, 10, "Blocks");
    tag(&mut v, 10, "Palette");
    scalar(&mut v, "minecraft:air", 0);
    scalar(&mut v, "minecraft:stone", 1);
    v.push(0);
    tag(&mut v, 9, "BlockEntities");
    v.extend([10, 0, 0, 0, 0]);
    tag(&mut v, 7, "Data");
    v.extend((w * h * d).to_be_bytes());
    for y in 0..h {
        for z in 0..d {
            for x in 0..w {
                v.push(u8::from(y == 0 || y == h - 1 || extra.contains(&[x, y, z])));
            }
        }
    }
    v.extend([0, 0, 0]);
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(&v).unwrap();
    let blob = gz.finish().unwrap();
    r.schematic_sha256 = hash(&blob);
    (blob, serde_json::to_vec(r).unwrap())
}

pub fn scene(extra: &[P]) -> Snapshot {
    let (a, b) = files(&mut regions(), extra, true);
    Snapshot::new(Pair::parse(&a, &b, false).unwrap())
}
