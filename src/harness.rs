//! Bounded, advisory context. The Dot phase machine remains the sole authority.
use crate::{Design, Res, io_guard::read_file_bounded};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const START: &str = "<!-- MAIdesign:harness:begin -->";
const END: &str = "<!-- MAIdesign:harness:end -->";
const GUARD: &str = include_str!("../harness/GUARDRAILS.md");
const ROUTES: &str = include_str!("../harness/routes.json");

fn text(file: &Path, limit: u64) -> Res<String> {
    let bytes = read_file_bounded(file, limit, &file.display().to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}
pub fn location() -> Res<PathBuf> {
    let path = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("harness");
    if path.is_dir() {
        return Ok(path);
    }
    // Only development builds may fall back to the source checkout.
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("harness");
    if cfg!(debug_assertions) && src.is_dir() {
        return Ok(src);
    }
    Err("missing harness/ next to maidesign. Use the complete package".into())
}
pub fn enforce(dir: &Path, d: &Design) -> Res<()> {
    let guard = text(&dir.join("GUARDRAILS.md"), 16384)?;
    if guard.replace("\r\n", "\n") != GUARD.replace("\r\n", "\n") {
        return Err("changed harness/GUARDRAILS.md. Restore the original package".into());
    }
    if text(&dir.join("routes.json"), 16384)?.replace("\r\n", "\n") != ROUTES.replace("\r\n", "\n")
    {
        return Err("changed harness/routes.json. Restore the original package".into());
    }
    let l = &d.lighting;
    let reference = crate::light::Limits::default();
    if l.min < reference.min
        || l.max > reference.max
        || l.min_uniformity < reference.min_uniformity
        || l.symmetry_tolerance > reference.symmetry_tolerance
        || l.max_step > reference.max_step
        || l.min_sky_retained < reference.min_sky_retained
        || l.level != 15
        || !d.immersive_media
    {
        return Err(
            "Dot hard guardrail: restore lighting limits, retention and immersive_media".into(),
        );
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lesson {
    id: String,
    scope: Scope,
    symptom: String,
    minimal_edit: String,
    evidence: Vec<Evidence>,
    target_component: String,
    status: String,
    reason: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    building_type: String,
    scale: String,
    stage: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Evidence {
    task_id: String,
    base_hash: String,
    before: BTreeMap<String, f64>,
    after: BTreeMap<String, f64>,
    reviews: Vec<Review>,
    checked: bool,
    regression: bool,
    improvement: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    slot: String,
    before: String,
    after: String,
}
fn short(s: &str, n: usize) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= n
        && !s.contains(['\r', '\n', '<', '>', '\\', '/'])
        && !s.chars().any(char::is_control)
}
fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}
fn valid_evidence(ev: &Evidence) -> bool {
    let slots = ev
        .reviews
        .iter()
        .map(|r| r.slot.as_str())
        .collect::<BTreeSet<_>>();
    let hash = ev
        .base_hash
        .strip_prefix("sha256:")
        .unwrap_or(&ev.base_hash);
    ev.checked
        && !ev.regression
        && slug(&ev.task_id)
        && hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && !ev.before.is_empty()
        && ev.before.keys().eq(ev.after.keys())
        && (ev.before != ev.after || ev.reviews.iter().any(|r| r.before.trim() != r.after.trim()))
        && ev.before.keys().all(|k| short(k, 120))
        && short(&ev.improvement, 160)
        && slots.len() == ev.reviews.len()
        && slots.contains("exterior")
        && slots.iter().any(|s| s.starts_with("floor-"))
        && slots.iter().any(|s| s.starts_with("room-"))
        && ev.reviews.iter().all(|r| {
            let slot = r.slot.as_str();
            let valid = slot == "exterior"
                || [("floor-", 2), ("room-", 3)]
                    .into_iter()
                    .any(|(prefix, width)| {
                        slot.strip_prefix(prefix)
                            .and_then(|n| n.parse::<usize>().ok())
                            .is_some_and(|n| n > 0 && slot == format!("{prefix}{n:0width$}"))
                    });
            valid && short(&r.before, 160) && short(&r.after, 160)
        })
}
fn lessons(
    s: &str,
    typ: &str,
    scale: &str,
    routes: &BTreeMap<String, Vec<String>>,
) -> Res<Vec<String>> {
    let (_, data) = s.split_once("```json").ok_or("missing experience array")?;
    let (data, tail) = data.split_once("```").ok_or("unclosed experience array")?;
    if !tail.trim().is_empty() {
        return Err("unexpected experience log".into());
    }
    let entries: Vec<Lesson> =
        serde_json::from_str(data).map_err(|e| format!("EXPERIENCE.md: {e}"))?;
    if entries.len() > 32 || entries.iter().filter(|x| x.status != "deprecated").count() > 24 {
        return Err("experience budget exceeded".into());
    }
    let mut chosen = vec![];
    let mut ids = BTreeSet::new();
    let mut per_task = BTreeMap::new();
    let mut symptoms = BTreeSet::new();
    for item in entries {
        let sc = &item.scope;
        if !slug(&item.id)
            || !ids.insert(item.id.clone())
            || !routes.contains_key(&sc.building_type)
            || !matches!(
                sc.scale.as_str(),
                "all" | "small" | "medium" | "large" | "complex"
            )
            || !matches!(
                sc.stage.as_str(),
                "brief" | "review" | "shell" | "plan" | "finish" | "check"
            )
            || !matches!(
                item.target_component.as_str(),
                "home"
                    | "service"
                    | "quiet"
                    | "court"
                    | "layers"
                    | "light"
                    | "workflow"
                    | "tool_guide"
            )
            || !matches!(item.reason.as_str(), "fix" | "first_pass" | "improvement")
            || !matches!(
                item.status.as_str(),
                "probation" | "verified" | "deprecated"
            )
            || !short(&item.symptom, 120)
            || !short(&item.minimal_edit, 160)
            || item.evidence.is_empty()
        {
            return Err(format!("invalid lesson {}", item.id));
        }
        let count = per_task
            .entry(item.evidence[0].task_id.clone())
            .or_insert(0);
        *count += 1;
        if *count > 2
            || !symptoms.insert((
                sc.building_type.clone(),
                sc.scale.clone(),
                sc.stage.clone(),
                item.symptom.trim().to_owned(),
            ))
        {
            return Err(format!("excess or duplicate lesson {}", item.id));
        }
        if item.status == "deprecated" {
            continue;
        }
        let tasks = item
            .evidence
            .iter()
            .map(|e| &e.task_id)
            .collect::<BTreeSet<_>>();
        let hashes = item
            .evidence
            .iter()
            .map(|e| {
                e.base_hash
                    .trim_start_matches("sha256:")
                    .to_ascii_lowercase()
            })
            .collect::<BTreeSet<_>>();
        if !item.evidence.iter().all(valid_evidence)
            || tasks.len() != item.evidence.len()
            || hashes.len() != tasks.len()
            || item.status == "verified" && tasks.len() < 2
        {
            return Err(format!("insufficient independent evidence for {}", item.id));
        }
        if item.status == "verified"
            && sc.building_type == typ
            && (sc.scale == "all" || sc.scale == scale)
        {
            chosen.push(format!(
                "- [{} · {}] {} → {}",
                item.id, sc.stage, item.symptom, item.minimal_edit
            ))
        }
    }
    Ok(chosen.into_iter().rev().take(2).collect())
}
fn body(s: &str) -> Res<String> {
    match (s.matches(START).count(), s.matches(END).count()) {
        (0, 0) => Ok(s.to_owned()),
        (1, 1) => {
            let (before, rest) = s.split_once(START).unwrap();
            let (section, after) = rest.split_once(END).ok_or("invalid harness markers")?;
            if !section.trim_start().starts_with("## MAIdesign 参考 · ") {
                return Err("unknown content inside harness markers".into());
            }
            Ok(format!("{before}{after}"))
        }
        _ => Err("ambiguous harness markers in brief.md".into()),
    }
}
pub fn enrich(dir: &Path, typ: &str, original: &str) -> Res<String> {
    let raw = body(original)?;
    let raw = raw.trim_end();
    if raw.trim_start_matches('\u{feff}').trim().is_empty() {
        return Err("brief.md is empty".into());
    }
    let routes: BTreeMap<String, Vec<String>> =
        serde_json::from_str(ROUTES).map_err(|e| e.to_string())?;
    let (key, cards) = routes
        .iter()
        .find(|(k, v)| k.as_str() == typ || v[0] == typ)
        .ok_or("unknown building_type")?;
    let scale = raw
        .lines()
        .find_map(|s| s.trim().strip_prefix("harness_scale="))
        .unwrap_or("all");
    if !matches!(scale, "all" | "small" | "medium" | "large" | "complex") {
        return Err("invalid harness_scale".into());
    }
    let mut lines = vec![format!(
        "## MAIdesign 参考 · {key} · {scale}（仅建议，遵守硬护栏）"
    )];
    for card in cards[1..]
        .iter()
        .map(String::as_str)
        .chain(["layers", "light"])
    {
        let content = text(&dir.join("skills").join(format!("{card}.md")), 2048)?;
        let hint = content.lines().skip(1).collect::<Vec<_>>().join(" ");
        if !short(&hint, 240) {
            return Err(format!("invalid or oversized skill {card}"));
        }
        lines.push(format!("- [{card}] {hint}"))
    }
    lines.extend(lessons(
        &text(&dir.join("EXPERIENCE.md"), 262144)?,
        key,
        scale,
        &routes,
    )?);
    Ok(format!("{raw}\n\n{START}\n{}\n{END}\n", lines.join("\n")))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brief_is_scoped_bounded_and_idempotent() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("harness");
        let a = enrich(&path, "住宅", "保留客户要求\n").unwrap();
        assert_eq!(a, enrich(&path, "residential", &a).unwrap());
        assert!(a.contains("[home]") && !a.contains("[service]"));
        let b = enrich(&path, "研究所", &a).unwrap();
        assert!(b.starts_with("保留客户要求") && b.contains("[service]") && !b.contains("[home]"));
        assert!(enrich(&path, "住宅", START).is_err());
        assert!(enrich(&path, "住宅", "  ").is_err());
        let d = Design::default();
        enforce(&path, &d).unwrap();
        let mut d = d;
        d.lighting.symmetry_tolerance *= 10.;
        assert!(enforce(&path, &d).is_err());
    }

    #[test]
    fn require_independent_evidence_and_exclude_retired_lessons() {
        use serde_json::json;
        let routes = serde_json::from_str(ROUTES).unwrap();
        let proof = |task: &str, hash: &str| {
            json!({
                "task_id":task, "base_hash":hash.repeat(64),"checked":true, "regression":false,
                "before":{"uniformity":0.7},"after":{"uniformity":0.8},"improvement":"均匀度增加",
                "reviews":(["exterior","floor-01","room-001"].map(|slot|json!({"slot":slot,"before":"原观察","after":"对照观察"})))
            })
        };
        let mut item = json!({"id":"test","status":"verified","scope":{"building_type":"hotel","scale":"large","stage":"plan"},
            "symptom":"灯组不均","minimal_edit":"调整灯位","target_component":"light","reason":"fix",
            "evidence":[proof("a","a"),proof("b","b")]});
        let run = |v: &serde_json::Value, scale: &str| {
            lessons(&format!("```json\n[{v}]\n```\n"), "hotel", scale, &routes)
        };
        assert_eq!(run(&item, "large").unwrap().len(), 1);
        assert!(run(&item, "small").unwrap().is_empty());
        item["evidence"][1] = proof("b", "a");
        assert!(run(&item, "large").is_err());
        item["evidence"][1] = proof("a", "b");
        assert!(run(&item, "large").is_err());
        item["evidence"].as_array_mut().unwrap().pop();
        assert!(run(&item, "large").is_err());
        item["status"] = json!("probation");
        assert!(run(&item, "large").unwrap().is_empty());
        item["evidence"][0]["regression"] = json!(true);
        assert!(run(&item, "large").is_err());
        item["status"] = json!("deprecated");
        assert!(run(&item, "large").unwrap().is_empty());
    }
    #[test]
    fn package_policy_cannot_be_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("GUARDRAILS.md"), "changed").unwrap();
        std::fs::write(tmp.path().join("routes.json"), ROUTES).unwrap();
        assert!(enforce(tmp.path(), &Design::default()).is_err());
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("harness");
        let mut d = Design::default();
        d.lighting.min -= 1.;
        assert!(enforce(&path, &d).is_err());
        d.lighting = Default::default();
        d.immersive_media = false;
        assert!(enforce(&path, &d).is_err());
    }
}
