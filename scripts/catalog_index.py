"""Check complete profile coverage and embed only allowed data in offline indexes."""
import json
from pathlib import Path


def verify_profiles(rules, profiles, variants):
    if set(profiles) != set(rules):
        raise ValueError("Score profiles must cover all furniture and devices")
    expected = {"pokeblocks:pokedoll_" + k for k in ("eevee", "rowlet", "mareep")}
    if set(variants) != expected:
        raise ValueError("Expected individual PokeBlocks profiles")
    styles = {"warm", "country", "classic", "modern", "clean", "industrial"}
    for key, p in {**profiles, **variants}.items():
        rule = rules["doll" if key in variants else key]
        if not p["uses"] or set(p["scenes"]) != set(rule["zones"]) or set(p["styles"]) != styles:
            raise ValueError("Invalid profile " + key)
        values = [p["warmth"], *p["styles"].values(), *p["uses"].values(), *p["scenes"].values()]
        if any(type(x) != int or not 0 <= x <= 100 for x in values) or p["confidence"] != 100:
            raise ValueError("Rating outside range " + key)
        if ("装饰" in p["tags"]) != (p["uses"].get("decor", 0) > 0):
            raise ValueError("Inconsistent decor flag " + key)
    if not all(profiles["upright_piano"]["uses"][k] > 0 for k in ("music", "decor")):
        raise ValueError("Missing piano role")


def special_rows(rules, profiles, variants):
    rows = []
    for key, label in [("pc", "训练家电脑"), ("healer", "治疗仪"),
                       ("pokeblocks:pokedoll_eevee", "伊布玩偶"), ("pokeblocks:pokedoll_rowlet", "木木枭玩偶"),
                       ("pokeblocks:pokedoll_mareep", "咩利羊玩偶")]:
        doll = key in variants
        rule = rules["doll" if doll else key]
        rows.append(dict(key=key, name=label, category="玩偶" if doll else "功能设施", id=-1,
                         tags=["pokeblocks" if doll else "cobblemon"], source="模组场景规则", origin="模组",
                         profile=variants[key] if doll else profiles[key], area=" / ".join(rule["zones"]),
                         only=rule["only"], on=rule.get("on", []), auto_enabled=True,
                         layer="tabletop" if doll else "equipment"))
    return rows


def index_page(public, local, special):
    html = Path(__file__).with_name("furniture-index.html").read_text(encoding="utf-8")
    data = json.dumps([public, local, special], ensure_ascii=False, allow_nan=False, separators=(",", ":"))
    data = data.replace("<", r"\u003c").replace(">", r"\u003e").replace("&", r"\u0026")
    if html.count("DATA_MARKER") != 1:
        raise ValueError("Furniture index template missing")
    return html.replace("DATA_MARKER", data).encode("utf-8")


def rated_catalog(rules, assets, common):
    src = Path(__file__).resolve().parents[1] / "src"
    profiles = json.loads((src / "profiles.json").read_bytes())
    variants = json.loads((src / "doll_profiles.json").read_bytes())
    verify_profiles(rules, profiles, variants)
    catalog = {key: {**rules[key], **asset, "profile": profiles[key]} for key, asset in assets.items()}
    active = []
    for k, record in catalog.items():
        active.append(dict(key=k, name=record["label"], id=-1, category=record["label"], profile=record["profile"],
                           area=" / ".join(record["zones"]), auto_enabled=True, only=record.get("only", []),
                           on=record.get("on", []), tags=[*record["zones"],record.get("feature",record.get("family",k)),str(record["height_px"])+"px"], size=record["size"], layer=record["layer"],
                           origin="当前应用", source="应用专用选材表", sha256=record["sha256"]))
    special = special_rows(rules, profiles, variants)
    common["furniture-catalog.json"] = (json.dumps(catalog, ensure_ascii=False, indent=2, sort_keys=True)+"\n").encode()
    common["furniture-devices.json"] = (json.dumps(special, ensure_ascii=False, indent=2)+"\n").encode()
    common["furniture-index.html"] = index_page([], active, special)
