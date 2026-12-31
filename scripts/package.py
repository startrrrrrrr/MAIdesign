"""Bundle prebuilt binaries without executing them. Keep model assets out of source."""
from __future__ import annotations
import argparse
import base64
import gzip
import hashlib
import io
import json
from pathlib import Path
import subprocess
import tempfile
import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from harness import FILES as HARNESS_FILES, check as check_harness, guard, private
from native_furniture import bake
from catalog_index import rated_catalog
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VER = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
LABEL = "MAIdesign-" + VER
REVISION = "fafb0f572dc74413802ec3668d4efd3cd31886f5"
CATALOG = json.loads((ROOT / "src/collection.json").read_text(encoding="utf-8"))

def sha(data):
    return hashlib.sha256(data).hexdigest()


CURVES_SHA = "300da6afdc071191bb85002f94812ff1eba8eea6e2afac6656ae82350cdec1e7"


def curves_package(path):
    raw=path.read_bytes()
    if sha(raw)!=CURVES_SHA:
        raise ValueError("expected the pinned SVoxel 1.0.0 Win64 archive")
    prefix="svoxel-v1.0.0-win64/"
    names={"SVoxel.exe","使用说明.md"} | {
        "SVoxel_examples/"+n for n in ("curves.json","profiles.json","eave_17.json","curves.schema.json")}
    with zipfile.ZipFile(io.BytesIO(raw)) as z:
        if sorted(z.namelist())!=sorted(prefix+n for n in names):
            raise ValueError("unexpected curve package layout")
        files={n:z.read(prefix+n) for n in names}
    if files["SVoxel_examples/curves.schema.json"]!=(ROOT/"contract/curves.schema.json").read_bytes():
        raise ValueError("mismatched curve schema")
    if sha(files["SVoxel.exe"]) not in (ROOT/"src/wireframe.rs").read_text(encoding="utf8"):
        raise ValueError("engine differs from the MAIdesign binding")
    return {"SVoxel-1.0.0/"+n:data for n,data in files.items()}


def sources(svoxel):
    paths = {}
    for n in ("README.md", "FURNITURE.md", "DOT.md", "AGENTS.md", "UPSTREAM.md", "VALIDATION.md", "Cargo.toml",
              "Cargo.lock", "LICENSE", "LICENSE-EXCEPTIONS.md", ".gitignore", ".gitattributes"):
        paths["MAIdesign/" + n] = (ROOT / n).read_bytes()
    allowed = {"harness/"+name for name in HARNESS_FILES}
    allowed.update("scripts/"+name for name in (
        "furniture-index.html", "native_furniture.py", "catalog_index.py", "decor_index.py", "library_index.py", "package.py",
        "harness.py", "test_harness.py", "run.cmd", "run.sh", "check-contract.cjs"))
    allowed.update("examples/"+name+".json" for name in (
        "dot/design", "cafe", "hotel", "immersive", "jiangnan-hall", "no-lights", "office", "residential", "two-storey"))
    allowed.add("src/studio_view.html")
    allowed.add("scripts/community_catalog.html")
    allowed.update("src/"+name+".json" for name in ("collection", "doll_profiles", "profiles", "scenes"))
    allowed.update(p.relative_to(ROOT).as_posix() for p in (ROOT/"src").glob("*.rs"))
    allowed.update("contract/"+name for name in ("CONTRACT.md","README.md","curves.schema.json","interior_plan.schema.json",
        "lighting_plan.schema.json","patch.schema.json","structure_manifest.schema.json"))
    for name in sorted(allowed):
        path=ROOT/name
        if private(name) or path.is_symlink() or path.resolve()!=path:
            raise ValueError("private or linked package input "+name)
        paths["MAIdesign/"+name]=path.read_bytes()

    def git(*args):
        return subprocess.check_output(["git", "-c", "safe.directory=" + svoxel.as_posix(),
                                        "-C", str(svoxel), *args])
    if git("rev-parse", "HEAD").decode().strip() != REVISION or git("status", "--porcelain", "--untracked-files=no"):
        raise ValueError("SVoxel must match the pinned source")
    for f in git("ls-files", "-z").decode("utf-8").split("\0"):
        if not f:
            continue
        if "/" in f and f.split("/")[0] not in {"src", "crates", "web", "licenses", "scripts",
                                                  "assets", "configs", "rules", "tests", "benches"}:
            continue
        if Path(f).suffix.lower() in {".nbt", ".schem", ".litematic", ".exe"}:
            continue
        paths["SVoxel/" + f] = (svoxel / f).read_bytes()
    paths["SVoxel/REVISION.txt"] = (REVISION + "\n").encode()
    return paths


def inventory(data):
    return "".join(sha(value) + "  " + name + "\n" for name, value in sorted(data.items())).encode()


def archive(path, prefix, files):
    files = {**files, "SHA256SUMS.txt": inventory(files)}
    executable = {"run.sh", "maidesign", "svoxel"}
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=5) as z:
        for name, data in sorted(files.items()):
            entry = zipfile.ZipInfo(prefix + "/" + name)
            entry.create_system = 3
            mode = 0o755 if name in executable else 0o644
            entry.external_attr = (0o100000 | mode) << 16
            z.writestr(entry, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=5)
    with zipfile.ZipFile(path, "r") as z:
        if len(z.infolist()) != len(files):
            raise ValueError("incomplete ZIP")
        for name, data in files.items():
            entry = z.getinfo(prefix + "/" + name)
            if z.read(entry) != data:
                raise ValueError(name)
            if name in executable and not (entry.external_attr >> 16) & 0o111:
                raise ValueError("missing executable mode on " + name)
    print(path.name, path.stat().st_size, flush=True)
    return sha(path.read_bytes()) + "  " + path.name + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("svoxel", "windows", "linux", "linux-svoxel", "out"):
        parser.add_argument("--" + arg, required=True, type=Path)
    parser.add_argument("--curves-win64",type=Path,
                        default=ROOT.parent/"资料/svoxel-v1.0.0-win64.zip")
    parser.add_argument("--library-index",type=Path,default=ROOT.parent/"资料/library-0.9.7.json.gz")
    a = parser.parse_args()
    index=a.library_index.read_bytes()
    if sha(index) not in (ROOT/"src/library.rs").read_text(encoding="utf-8"):
        raise ValueError("Public metadata index does not match this build")
    curves=curves_package(a.curves_win64)
    a.out.mkdir(exist_ok=True, parents=True)
    sv = a.svoxel.resolve()
    if (ROOT/".git").exists():
        check_harness()
    else:
        guard()
    source = sources(sv)
    rules = json.loads((ROOT / "src/scenes.json").read_text(encoding="utf-8"))
    if set(rules) != set(CATALOG) | {"pc", "healer", "doll"}:
        raise ValueError("Scene registry must cover each model and device")
    guide=(ROOT / "FURNITURE.md").read_text(encoding="utf-8")
    for key,rule in rules.items():
        if f"| {rule['label']} | `{key}` |" not in guide:
            raise ValueError("Missing scene documentation for " + key)
        if not rule["zones"] or not rule["label"] or any(k not in CATALOG for k in rule.get("on",[])):
            raise ValueError("Invalid scenario for " + key)
        if CATALOG.get(key,{}).get("layer")=="tabletop" and not rule.get("on"):
            raise ValueError("Missing support rule for " + key)
    allowed=set(rules["welcome"]["zones"])
    for key,rule in rules.items():
        if not (set(rule["zones"])|set(rule.get("only",[])))<=allowed:
            raise ValueError("Unrecognised furniture label for "+key)
        if rule.get("only") and not set(rule["zones"])<=set(rule["only"]):
            raise ValueError("Preference incompatible with hard limits for "+key)
        family=rule.get("family",key)
        if family in {"seating","sofa","settee","armchair","table"}:
            blocked={"cooking","prep"}
            if family not in {"seating","table"}:
                blocked.update(("sleep","study"))
            if not rule.get("only") or blocked.intersection(rule["only"]):
                raise ValueError("Inconsistent seat/desk restrictions for "+key)
        if family in {"curtain","door"} and CATALOG[key]["layer"]!="wall":
            raise ValueError("Unsafe opening accessory "+key)
    sums = ""
    common = {"source/" + k: v for k, v in source.items()}
    for n in ("README.md", "FURNITURE.md", "AGENTS.md", "DOT.md", "VALIDATION.md", "examples/dot/design.json", "LICENSE", "UPSTREAM.md", "LICENSE-EXCEPTIONS.md"):
        common[n] = source["MAIdesign/" + n]
    for name in HARNESS_FILES:
        common["harness/"+name] = source["MAIdesign/harness/"+name]
    common["scripts/harness.py"] = source["MAIdesign/scripts/harness.py"]
    json.loads(common["examples/dot/design.json"])
    common["library-index.json.gz"]=index
    rows=gzip.decompress(index)
    if len({r["id"] for r in json.loads(rows)})!=20966:
        raise ValueError("Incomplete public catalog")
    template=source["MAIdesign/scripts/community_catalog.html"]
    if template.count(b"__CATALOG__")!=1:
        raise ValueError("Catalog template requires one data block")
    common["community-catalog.html"]=template.replace(b"__CATALOG__",base64.b64encode(rows))
    rated_catalog(rules,CATALOG,common)
    for p in (sv / "assets").glob("*.json"):
        common["assets/" + p.name] = p.read_bytes()
    # Always generate a new, empty release cache from the published sources.
    # Never enumerate the user's local game or working model directory.
    with tempfile.TemporaryDirectory() as generated:
        catalog = bake(generated)
        if json.loads(json.dumps(catalog)) != CATALOG:
            raise ValueError("model index differs from generated models")
        if len({v["sha256"] for v in catalog.values()})!=len(catalog):
            raise ValueError("Duplicated model digest")
        for model in catalog.values():
            name = model["key"] + ".nbt"
            data = (Path(generated) / name).read_bytes()
            if model["origin"] != "studio" or sha(data) != model["sha256"]:
                raise ValueError(name)
            common["immersive_furniture/cache/" + name] = data
    for linux, platform in [(True, "-Dot-Linux-x64"), (False, "-Windows-x64")]:
        label = LABEL + platform
        files = common.copy()
        # Keep the older contract CLI and the Windows wireframe engine in separate locations.
        files.update({name:data for name,data in curves.items() if not linux or not name.endswith(".exe")})
        script = "run.sh" if linux else "run.cmd"
        launcher = source["MAIdesign/scripts/" + script].replace(b"\r\n", b"\n")
        files[script] = launcher if linux else launcher.replace(b"\n", b"\r\n")
        ext = "" if linux else ".exe"
        files["maidesign" + ext] = (a.linux if linux else a.windows).read_bytes()
        files["svoxel" + ext] = (a.linux_svoxel if linux else sv / "release/svoxel.exe").read_bytes()
        if not linux:
            viewer = a.windows.with_name("maidesign-viewer.exe").read_bytes()
            if not viewer.startswith(b"MZ"):
                raise ValueError("wrong viewer format")
            files["maidesign-viewer.exe"]=viewer
        if not linux and sha(files["svoxel.exe"]) != (sv / "release/svoxel.sha256").read_text().split()[0]:
            raise ValueError("SVoxel checksum mismatch")
        if not all(files[k + ext].startswith(b"\x7fELF" if linux else b"MZ") for k in ("maidesign", "svoxel")):
            raise ValueError("wrong binary format")
        sums += archive(a.out / (label + ".zip"), label, files)
    (a.out / (LABEL + "-SHA256SUMS.txt")).write_text(sums, encoding="utf-8")


if __name__ == "__main__":
    main()
