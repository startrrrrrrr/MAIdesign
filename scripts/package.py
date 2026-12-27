"""Bundle prebuilt binaries without executing them. Keep model assets out of source."""
from __future__ import annotations
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
from native_furniture import bake
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VER = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
LABEL = "MAIdesign-" + VER
REVISION = "fafb0f572dc74413802ec3668d4efd3cd31886f5"
CATALOG = json.loads((ROOT / "src/collection.json").read_text(encoding="utf-8"))

def sha(data):
    return hashlib.sha256(data).hexdigest()


def sources(svoxel):
    paths = {}
    for n in ("README.md", "DOT.md", "AGENTS.md", "UPSTREAM.md", "VALIDATION.md", "Cargo.toml",
              "Cargo.lock", "LICENSE", "LICENSE-EXCEPTIONS.md", ".gitignore", ".gitattributes"):
        paths["MAIdesign/" + n] = (ROOT / n).read_bytes()
    for part in ("src", "contract", "scripts", "examples"):
        for p in (ROOT / part).rglob("*"):
            if p.is_file() and p.suffix in {".rs", ".sh", ".py", ".md", ".cmd", ".json", ".cjs"}:
                paths["MAIdesign/" + p.relative_to(ROOT).as_posix()] = p.read_bytes()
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
    a = parser.parse_args()
    a.out.mkdir(exist_ok=True, parents=True)
    sv = a.svoxel.resolve()
    source = sources(sv)
    sums = ""
    common = {"source/" + k: v for k, v in source.items()}
    for n in ("README.md", "AGENTS.md", "DOT.md", "examples/dot/design.json", "LICENSE", "UPSTREAM.md", "LICENSE-EXCEPTIONS.md"):
        common[n] = source["MAIdesign/" + n]
    json.loads(common["examples/dot/design.json"])
    for p in (sv / "assets").glob("*.json"):
        common["assets/" + p.name] = p.read_bytes()
    # Always generate a new, empty release cache from the published sources.
    # Never enumerate the user's local game or working model directory.
    with tempfile.TemporaryDirectory() as generated:
        catalog = bake(generated)
        if json.loads(json.dumps(catalog)) != CATALOG:
            raise ValueError("model index differs from generated models")
        for model in catalog.values():
            name = model["key"] + ".nbt"
            data = (Path(generated) / name).read_bytes()
            if model["origin"] != "studio" or sha(data) != model["sha256"]:
                raise ValueError(name)
            common["immersive_furniture/cache/" + name] = data
    for linux, platform in [(True, "-Dot-Linux-x64"), (False, "-Windows-x64")]:
        label = LABEL + platform
        files = common.copy()
        script = "run.sh" if linux else "run.cmd"
        launcher = source["MAIdesign/scripts/" + script].replace(b"\r\n", b"\n")
        files[script] = launcher if linux else launcher.replace(b"\n", b"\r\n")
        ext = "" if linux else ".exe"
        files["maidesign" + ext] = (a.linux if linux else a.windows).read_bytes()
        files["svoxel" + ext] = (a.linux_svoxel if linux else sv / "release/svoxel.exe").read_bytes()
        if not linux and sha(files["svoxel.exe"]) != (sv / "release/svoxel.sha256").read_text().split()[0]:
            raise ValueError("SVoxel checksum mismatch")
        if not all(files[k + ext].startswith(b"\x7fELF" if linux else b"MZ") for k in ("maidesign", "svoxel")):
            raise ValueError("wrong binary format")
        sums += archive(a.out / (label + ".zip"), label, files)
    (a.out / (LABEL + "-SHA256SUMS.txt")).write_text(sums, encoding="utf-8")


if __name__ == "__main__":
    main()
