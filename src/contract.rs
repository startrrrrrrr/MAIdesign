use crate::{
    B, P, Res, base, inside,
    io_guard::read_file_bounded,
    schem::{Grid, air},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

pub fn read_json(p: &Path) -> Res<Value> {
    let bytes = read_file_bounded(p, 32 << 20, &p.display().to_string())?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{} {e}", p.display()))
}

// The four bundled v1 schemas use only these keywords. Keep them as the source of truth.
pub fn validate(name: &str, v: &Value) -> Res<()> {
    let raw = match name {
        "structure" => include_str!("../contract/structure_manifest.schema.json"),
        "interior" => include_str!("../contract/interior_plan.schema.json"),
        "lighting" => include_str!("../contract/lighting_plan.schema.json"),
        "patch" => include_str!("../contract/patch.schema.json"),
        _ => return Err("unknown schema".into()),
    };
    let schema: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    check(&schema, &schema, v, name)
}
fn check(root: &Value, s: &Value, v: &Value, path: &str) -> Res<()> {
    if let Some(key) = s["$ref"].as_str() {
        return check(root, root.pointer(&key[1..]).ok_or("schema ref")?, v, path);
    }
    let fail = || format!("v1 schema violation at {path}");
    let typed = |t: &Value| match t.as_str() {
        Some("object") => v.is_object(),
        Some("array") => v.is_array(),
        Some("integer") => v.is_i64() || v.is_u64(),
        Some("string") => v.is_string(),
        Some("null") => v.is_null(),
        Some("boolean") => v.is_boolean(),
        _ => false,
    };
    if let Some(t) = s.get("type")
        && !t
            .as_array()
            .map_or_else(|| typed(t), |types| types.iter().any(typed))
    {
        return Err(fail());
    }
    if s.get("const").is_some_and(|x| x != v)
        || s["enum"].as_array().is_some_and(|a| !a.contains(v))
    {
        return Err(fail());
    }
    if let Some(x) = v.as_str() {
        if x.len() < (s["minLength"].as_u64().unwrap_or(0) as usize) {
            return Err(fail());
        }
        if s.get("pattern").is_some()
            && !(x.len() == 71
                && x.starts_with("sha256:")
                && x[7..]
                    .bytes()
                    .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f')))
        {
            return Err(fail());
        }
    }
    if let Some(n) = v.as_f64()
        && (s["minimum"].as_f64().is_some_and(|u| n < u)
            || s["maximum"].as_f64().is_some_and(|u| n > u))
    {
        return Err(fail());
    }
    if let Some(a) = v.as_array() {
        if a.len() as u64 > s["maxItems"].as_u64().unwrap_or(u64::MAX)
            || (a.len() as u64) < s["minItems"].as_u64().unwrap_or(0)
        {
            return Err(fail());
        }
        for (i, x) in a.iter().enumerate() {
            if let Some(spec) = s["prefixItems"].get(i).or_else(|| s.get("items")) {
                check(root, spec, x, &format!("{path}[{i}]"))?
            }
        }
    }
    if let Some(o) = v.as_object() {
        for key in s["required"].as_array().into_iter().flatten() {
            let k = key.as_str().unwrap();
            if !o.contains_key(k) {
                return Err(format!("{path}.{k} missing"));
            }
        }
        for (k, x) in o {
            if let Some(spec) = s["properties"]
                .get(k)
                .or_else(|| s.get("additionalProperties"))
            {
                if spec == false {
                    return Err(format!("{path}.{k} forbidden"));
                }
                check(root, spec, x, &format!("{path}.{k}"))?
            }
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize, Clone)]
pub struct Volume {
    pub bounds: B,
    pub volume_id: Option<String>,
    #[serde(default)]
    pub kind: String,
}
#[derive(Debug, Deserialize, Clone)]
pub struct Anchor {
    pub position: P,
    pub kind: String,
    pub anchor_id: String,
}
pub struct Shell {
    pub grid: Grid,
    pub manifest: Value,
    pub openings: Vec<Volume>,
    pub anchors: Vec<Anchor>,
    pub protected: Vec<Volume>,
    pub reserved: Vec<Volume>,
}
pub const GATES: [&str; 8] = [
    "support",
    "floating_blocks",
    "roof_enclosure",
    "opening_clearance",
    "entry_connectivity",
    "structural_connectivity",
    "protected_shell",
    "material_policy",
];

fn protected_kind(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "no_build"
            | "circulation"
            | "stair"
            | "stairs"
            | "stairwell"
            | "staircase"
            | "shaft"
            | "keep_clear"
            | "protected"
            | "void"
    )
}
impl Volume {
    pub fn keep_clear(&self) -> bool {
        protected_kind(&self.kind)
    }
    pub fn is_window(&self) -> bool {
        matches!(self.kind.as_str(), "window" | "glazing" | "skylight")
    }
    fn has_glass(&self, g: &Grid) -> bool {
        let [x, y, z, a, b, c] = self.bounds;
        (y..=b).any(|h| (x..=a).any(|i| (z..=c).any(|j| g.get([i, h, j]).contains("glass"))))
    }
    // A manifest may group non-coplanar panes into one large AABB.
    // Keep the original declaration. Narrow its membership to physical
    // panes when present; an unglazed declared aperture is still reserved.
    pub fn contains(&self, g: &Grid, p: P) -> bool {
        inside(self.bounds, p)
            && (!self.is_window()
                || g.get(p).contains("glass")
                || !g
                    .aperture_masks
                    .get(&self.bounds)
                    .copied()
                    .unwrap_or_else(|| self.has_glass(g)))
    }
}
impl Shell {
    pub fn load(dir: &Path) -> Res<Self> {
        let m = read_json(&dir.join("structure_manifest.json"))?;
        validate("structure", &m)?;
        if m["schema"] != base::STRUCTURE_SCHEMA || m["audit_ref"] != "structure_audit.json" {
            return Err("expected v1 and structure_audit.json".into());
        }
        let a = read_json(&dir.join("structure_audit.json"))?;
        let contract = a.get("contract").unwrap_or(&a);
        for k in ["build_id", "base_hash"] {
            if contract[k] != m[k] {
                return Err(format!("structure audit {k} mismatch"));
            }
        }
        if contract.get("schema").is_some() && contract["schema"] != base::STRUCTURE_SCHEMA {
            return Err("structure audit version mismatch".into());
        }
        if a["ok"] == false
            || a["passed"] == false
            || a.get("blocking_defects")
                .is_some_and(|v| v != 0 && v != &json!([]))
        {
            return Err("blocking structure audit".into());
        }
        for k in GATES {
            if contract["gates"][k] != true {
                return Err(format!("structure gate failed or absent: {k}"));
            }
        }
        let raw = read_file_bounded(&dir.join("structure.schem"), 128 << 20, "structure.schem")?;
        if m["base_hash"] != base::calculate_base_hash(&raw, &m) {
            return Err("base_hash mismatch".into());
        }
        let mut grid = Grid::load(&raw)?;
        grid.align(serde_json::from_value(m["bounds"].clone()).map_err(|e| e.to_string())?)?;
        if m["origin"] != json!(&grid.b[..3]) {
            return Err("bounds, Offset or origin mismatch".into());
        }
        if m["parts"].as_array().unwrap().is_empty() {
            return Err("empty structure parts".into());
        }
        for (k, key) in [
            ("parts", "part_id"),
            ("openings", "opening_id"),
            ("anchors", "anchor_id"),
            ("protected_regions", "volume_id"),
            ("reserved_volumes", "volume_id"),
        ] {
            let mut ids = BTreeSet::new();
            for entry in m[k].as_array().unwrap() {
                let id = entry[key].as_str().unwrap();
                if id.is_empty() || !ids.insert(id) {
                    return Err(format!("empty or duplicate {key} {id}"));
                }
                if let Some(bounds) = entry.get("bounds") {
                    let b: B = serde_json::from_value(bounds.clone()).map_err(|e| e.to_string())?;
                    if !valid_bounds(grid.b, b) {
                        return Err(format!("invalid {k} bounds {b:?}"));
                    }
                }
            }
        }
        let anchors: Vec<Anchor> =
            serde_json::from_value(m["anchors"].clone()).map_err(|e| e.to_string())?;
        if anchors.iter().any(|a| !inside(grid.b, a.position)) {
            return Err("anchor outside shell".into());
        }
        let volumes = |k: &str| {
            serde_json::from_value::<Vec<Volume>>(m[k].clone()).map_err(|e| e.to_string())
        };
        let mut reserved = volumes("reserved_volumes")?;
        for (r, raw) in reserved
            .iter_mut()
            .zip(m["reserved_volumes"].as_array().unwrap())
        {
            if r.volume_id.as_deref().is_none_or(str::is_empty) {
                return Err("missing reserved volume ID".into());
            }
            if raw["writable"] == false
                || ["kind", "purpose", "reason", "type"]
                    .iter()
                    .any(|k| raw[*k].as_str().is_some_and(protected_kind))
            {
                r.kind = "keep_clear".into();
            }
        }
        // Keep explicit structural stair and shaft parts protected even if
        // their descriptive IDs change or no opening is listed.
        let mut protected = volumes("protected_regions")?;
        for part in m["parts"].as_array().unwrap() {
            if part["kind"].as_str().is_some_and(protected_kind) && part.get("bounds").is_some() {
                protected.push(serde_json::from_value(part.clone()).map_err(|e| e.to_string())?);
            }
        }
        let openings = volumes("openings")?;
        for o in openings.iter().filter(|o| o.is_window()) {
            let physical = o.has_glass(&grid);
            grid.aperture_masks.insert(o.bounds, physical);
        }
        Ok(Shell {
            openings,
            reserved,
            protected,
            anchors,
            grid,
            manifest: m,
        })
    }
    pub fn writable(&self, p: P) -> bool {
        inside(self.grid.b, p)
            && air(self.grid.get(p))
            && self.grid.wb.as_ref().map_or_else(||self.reserved.iter().any(|r| inside(r.bounds,p)), |wb|wb.contains(p))
            && !self.reserved.iter().any(|r| inside(r.bounds,p) && r.keep_clear())
            && !self.protected.iter().any(|r| inside(r.bounds, p))
            // An inferred pane mask only refines visibility. The v1 contract
            // reserves the entire declared opening against patch writes.
            && !self.openings.iter().any(|r| inside(r.bounds, p))
            && !self
                .anchors
                .iter()
                .any(|a| a.position == p && a.kind.ends_with("_entry"))
    }
    pub fn clearance(&self, [x, y, z]: P) -> bool {
        crate::geometry::window(self, [x, y, z]).is_none()
            && self.openings.iter().filter(|o| !o.is_window()).all(|o| {
                let [a, b, c, u, v, w] = o.bounds;
                let pad = if o.kind == "stairwell" { 2 } else { 1 };
                y < b - 1 || y > v || x < a - pad || x > u + pad || z < c - pad || z > w + pad
            })
            && !self.anchors.iter().any(|a| {
                let [i, j, k] = a.position;
                a.kind.ends_with("_entry")
                    && (i - x).abs() + (k - z).abs() <= 1
                    && (j - y).abs() <= 1
            })
    }
    pub fn meta(&self) -> Value {
        let m = &self.manifest;
        json!({"coordinate_frame":{"manifest_origin":&self.grid.b[..3],"schem_offset":self.grid.offset},"build_id":m["build_id"],"base_hash":m["base_hash"],"seed":m["seed"],"mc_version":m["mc_version"],"tool_version":env!("CARGO_PKG_VERSION")})
    }
    pub fn patch(&self, owner: &str, ops: Vec<Value>) -> Value {
        let m = &self.manifest;
        json!({"schema":"svoxel.patch.v1","patch_id":format!("maidesign.{owner}.{}",&m["base_hash"].as_str().unwrap()[7..19]),"owner":owner,"build_id":m["build_id"],"base_hash":m["base_hash"],"target_region":self.grid.b,"operations":ops,"preconditions":[{"kind":"structure_snapshot","stamp":self.meta()},{"kind":"air_only"}],"conflict_policy":"fail"})
    }
}
pub fn valid_bounds(b: B, v: B) -> bool {
    (0..3).all(|i| b[i] <= v[i] && v[i] <= v[i + 3] && v[i + 3] <= b[i + 3])
}
