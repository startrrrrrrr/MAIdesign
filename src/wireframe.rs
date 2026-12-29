//! SVoxel 1.0.0 produces curves, not a sealed, auditable contract structure.
//! Add only its non-air voxels BEFORE recipe execution and all structure gates.
use crate::{Grid, P, Res, digest::sha256_bytes_hex as hash, io_guard::read_file_bounded};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const ENGINE_SHA: &str = "4140347b224d023048a325727b75c1ee354fc0f0404d5cabb05fa5a3ddd56cb3";
const CURVES: &str = "curves.json";
const SCHEM: &str = "SVoxel_curves.schem";
const AUDIT: &str = "SVoxel_curves.audit.json";
const PREVIEW: &str = "SVoxel_curves.png";

pub enum Input {
    Plain,
    Curves(Vec<u8>),
    Portable(Vec<u8>),
}

fn file(dir: &Path, name: &str, max: u64) -> Res<Vec<u8>> {
    let path = dir.join(name);
    if path.is_symlink() || !path.is_file() {
        return Err(format!("missing or linked wireframe file {name}"));
    }
    read_file_bounded(&path, max, name)
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

fn export(raw: &[u8], dir: &Path) -> Res<()> {
    if !cfg!(windows) {
        return Err("SVoxel 1.0.0 is Windows-only. Supply its SVoxel_curves.schem instead of curves.json in this Linux job.".into());
    }
    let bin = std::env::current_exe()
        .map_err(io)?
        .with_file_name("SVoxel-1.0.0");
    if hash(&file(&bin, "SVoxel.exe", 2 << 20)?) != ENGINE_SHA {
        return Err("SVoxel 1.0.0 digest mismatch, restore the Windows package".into());
    }
    fs::create_dir(dir).map_err(io)?;
    fs::write(dir.join(CURVES), raw).map_err(io)?;
    // A unique staging directory prevents a failed run from reusing stale outputs.
    for args in [vec![CURVES, "--check"], vec![CURVES, "--out", "."]] {
        let result = Command::new(bin.join("SVoxel.exe"))
            .current_dir(dir)
            .args(&args)
            .output()
            .map_err(|e| format!("SVoxel 1.0.0: {e}"))?;
        if !result.status.success() {
            let msg = format!(
                "{} {}",
                String::from_utf8_lossy(&result.stderr),
                String::from_utf8_lossy(&result.stdout)
            );
            return Err(format!(
                "SVoxel 1.0.0 {} failed: {}",
                args[1],
                msg.chars().take(1500).collect::<String>()
            ));
        }
    }
    Ok(())
}

fn supported(name: &str) -> bool {
    static PALETTE: std::sync::LazyLock<std::collections::BTreeSet<String>> =
        std::sync::LazyLock::new(|| {
            let schema: Value =
                serde_json::from_str(include_str!("../contract/curves.schema.json"))
                    .expect("bundled SVoxel 1.0.0 schema");
            serde_json::from_value(schema["$defs"]["edge"]["properties"]["block"]["enum"].clone())
                .expect("SVoxel curve block palette")
        });
    PALETTE.contains(name)
}

fn parse(bytes: &[u8]) -> Res<(Grid, usize)> {
    let grid = Grid::wireframe(bytes)?;
    let mut count = 0;
    let mut occupied = [i32::MAX, i32::MAX, i32::MAX, i32::MIN, i32::MIN, i32::MIN];
    for p in grid.coords() {
        let block = grid.get(p);
        if block == "minecraft:air" {
            continue;
        }
        if !supported(block) || count >= 400_000 + 4096 {
            return Err(format!(
                "invalid SVoxel wireframe material or too many cells at {p:?}"
            ));
        }
        count += 1;
        for i in 0..3 {
            occupied[i] = occupied[i].min(p[i]);
            occupied[i + 3] = occupied[i + 3].max(p[i]);
        }
    }
    if occupied != grid.b {
        return Err("empty or padded wireframe, use the original SVoxel 1.0.0 export".into());
    }
    Ok((grid, count))
}

fn compile(mut recipe: Value, grid: &Grid) -> Res<Value> {
    let steps=recipe["steps"].as_array_mut().filter(|v|!v.is_empty())
        .ok_or("wireframe needs a nonempty solid-building recipe with floors, walls, roof and openings")?;
    let mut original = std::mem::take(steps);
    let mut voxels = grid
        .coords()
        .filter(|&p| grid.get(p) != "minecraft:air")
        .map(|[x, y, z]| json!({"x":x,"y":y,"z":z,"block":grid.get([x,y,z])}));
    loop {
        let blocks: Vec<_> = voxels.by_ref().take(4096).collect();
        if blocks.is_empty() {
            break;
        }
        steps.push(json!({"tool":"svoxel_set_blocks","args":{"blocks":blocks}}));
    }
    // The architect's regular recipe still owns all filled surfaces and doors.
    steps.append(&mut original);
    Ok(recipe)
}

fn retained(frame: &Grid, structure: &Grid) -> Res<()> {
    for p in frame.coords() {
        let name = frame.get(p);
        if name == "minecraft:air" {
            continue;
        }
        let local: P = std::array::from_fn(|i| p[i] - structure.offset[i] + structure.b[i]);
        if structure.get(local) != name {
            return Err(format!(
                "wireframe conflict at world {p:?} / manifest {local:?}: expected {name}, got {}. Align the recipe and curves before shell.",
                structure.get(local)
            ));
        }
    }
    Ok(())
}

impl Input {
    pub fn read(job: &Path) -> Res<Self> {
        let present = |name: &str| -> Res<bool> {
            let p = job.join(name);
            if p.is_symlink() {
                return Err(format!("linked wireframe input {name}"));
            }
            p.try_exists().map_err(io)
        };
        match (present(CURVES)?, present(SCHEM)?) {
            (false, false) => Ok(Self::Plain),
            (true, true) => {
                Err("ambiguous wireframe, provide only curves.json or SVoxel_curves.schem".into())
            }
            (false, true) => Ok(Self::Portable(file(job, SCHEM, 32 << 20)?)),
            (true, false) => {
                let bytes = file(job, CURVES, 4 << 20)?;
                let doc: Value =
                    serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(&bytes))
                        .map_err(|e| format!("curves.json: {e}"))?;
                if doc.get("schema").is_some_and(|s| s != "svoxel.curves.v1")
                    || !doc["points"].is_object()
                    || !doc["curves"].is_array()
                {
                    return Err("expected svoxel.curves.v1 in curves.json".into());
                }
                Ok(Self::Curves(bytes))
            }
        }
    }

    pub fn identity(&self) -> Value {
        match self {
            Self::Plain => Value::Null,
            Self::Curves(bytes) => {
                json!({"source":CURVES,"sha256":hash(bytes),"engine_sha256":ENGINE_SHA})
            }
            Self::Portable(bytes) => json!({"source":SCHEM,"sha256":hash(bytes)}),
        }
    }

    fn load(&self, dir: &Path) -> Res<std::borrow::Cow<'_, [u8]>> {
        match self {
            Self::Curves(_) => Ok(std::borrow::Cow::Owned(file(dir, SCHEM, 32 << 20)?)),
            Self::Portable(bytes) => Ok(std::borrow::Cow::Borrowed(bytes)),
            Self::Plain => Err("no wireframe".into()),
        }
    }

    pub fn prepare(&self, recipe: &Path, stage: &Path) -> Res<PathBuf> {
        let doc = crate::read_json(recipe)?;
        if doc["schema"] != "svoxel.recipe.v1" {
            return Err("expected svoxel.recipe.v1 in recipe.json. Save svoxel.curves.v1 separately as curves.json and include a solid recipe.".into());
        }
        if matches!(self, Self::Plain) {
            return Ok(recipe.to_owned());
        }
        if doc["steps"].as_array().is_none_or(Vec::is_empty) {
            return Err(
                "wireframe needs nonempty recipe.json steps for solid surfaces and openings".into(),
            );
        }
        let dir = stage.join("wireframe");
        if let Self::Curves(raw) = self {
            export(raw, &dir)?;
        }
        let (grid, _) = parse(&self.load(&dir)?)?;
        let compiled = compile(doc, &grid)?;
        let path = stage.join("combined.recipe.json");
        fs::write(
            &path,
            serde_json::to_vec(&compiled).map_err(|e| e.to_string())?,
        )
        .map_err(io)?;
        Ok(path)
    }

    pub fn verify(&self, home: &Path, structure: &Grid) -> Res<Value> {
        if matches!(self, Self::Plain) {
            return Ok(Value::Null);
        }
        let dir = home.join("wireframe");
        let bytes = self.load(&dir)?;
        let (grid, n) = parse(&bytes)?;
        retained(&grid, structure)?;
        let size: P = std::array::from_fn(|i| grid.b[i + 3] - grid.b[i] + 1);
        let mut proof = json!({"input":self.identity(),"schem_sha256":hash(&bytes),
            "block_count":n,"min":grid.offset,"size":size});
        if let Self::Curves(src) = self {
            let audit = file(&dir, AUDIT, 64 << 20)?;
            let v: Value =
                serde_json::from_slice(&audit).map_err(|e| format!("wireframe audit: {e}"))?;
            let vector = |key: &str| {
                if v[key].is_object() {
                    json!([v[key]["x"], v[key]["y"], v[key]["z"]])
                } else {
                    v[key].clone()
                }
            };
            if v["block_count"] != n
                || vector("min") != proof["min"]
                || vector("size") != proof["size"]
                || file(&dir, CURVES, 4 << 20)? != *src
            {
                return Err("wireframe source or audit mismatch".into());
            }
            proof["audit_sha256"] = json!(hash(&audit));
            proof["preview_sha256"] = json!(hash(&file(&dir, PREVIEW, 64 << 20)?));
        }
        Ok(proof)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wireframe_world_offset_survives_manifest_alignment() {
        let mut grid = Grid::empty([-5, 67, 3, -3, 67, 3]);
        grid.put([-5, 67, 3], "minecraft:stone").unwrap();
        grid.put([-3, 67, 3], "minecraft:oak_planks").unwrap();
        let bytes = grid.encode().unwrap();
        let (frame, count) = parse(&bytes).unwrap();
        assert_eq!(count, 2);
        let mut solid = Grid::empty([0, 0, 0, 6, 6, 6]);
        solid.offset = [-6, 65, 0];
        solid.put([1, 2, 3], "minecraft:stone").unwrap();
        solid.put([2, 2, 3], "minecraft:quartz_block").unwrap();
        solid.put([3, 2, 3], "minecraft:oak_planks").unwrap();
        retained(&frame, &solid).unwrap();
        let recipe = json!({"steps":[{"tool":"svoxel_fill_box","args":{}}]});
        let result = compile(recipe.clone(), &frame).unwrap();
        assert_eq!(result["steps"][1], recipe["steps"][0]);
        assert_eq!(result["steps"][0]["tool"], "svoxel_set_blocks");
        let blocks = result["steps"][0]["args"]["blocks"].as_array().unwrap();
        assert_eq!(blocks.len(), 2);
        assert_eq!(
            blocks[0],
            json!({"x":-5,"y":67,"z":3,"block":"minecraft:stone"})
        );
        solid.put([3, 2, 3], "minecraft:stone").unwrap();
        assert!(retained(&frame, &solid).is_err());
    }

    #[test]
    fn wireframe_is_not_an_unrestricted_structure_import() {
        let mut grid = Grid::empty([0, 0, 0, 0, 0, 0]);
        assert!(parse(&grid.encode().unwrap()).is_err());
        grid.put([0, 0, 0], "minecraft:chest").unwrap();
        assert!(parse(&grid.encode().unwrap()).is_err());
        grid.put([0, 0, 0], "minecraft:light_blue_concrete")
            .unwrap();
        assert!(parse(&grid.encode().unwrap()).is_ok());
        assert!(compile(json!({"steps":[]}), &grid).is_err());
    }

    #[test]
    fn unambiguous_private_input_and_content_binding() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert!(Input::read(dir).unwrap().identity().is_null());
        fs::write(dir.join(CURVES), br#"{"schema":"svoxel.recipe.v1"}"#).unwrap();
        assert!(Input::read(dir).is_err());
        fs::write(dir.join(CURVES), br#"{"points":{},"curves":[]}"#).unwrap();
        let id = Input::read(dir).unwrap().identity();
        fs::write(
            dir.join(CURVES),
            br#"{"points":{},"curves":[],"tolerance":0.05}"#,
        )
        .unwrap();
        assert_ne!(id, Input::read(dir).unwrap().identity());
        fs::write(dir.join(SCHEM), []).unwrap();
        assert!(Input::read(dir).is_err());
    }
}
