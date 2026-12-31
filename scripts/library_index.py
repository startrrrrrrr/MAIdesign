"""Build a local, metadata-only Immersive Library snapshot from the existing inventory."""
import argparse
import gzip
import json
from pathlib import Path
from decor_index import classify, annotate


def enrich(source):
    rows = json.loads(gzip.decompress(Path(source).read_bytes()))
    return encode([annotate(row) for row in rows])


def encode(rows):
    rows.sort(key=lambda r:r["id"])
    raw = json.dumps(rows, ensure_ascii=False, allow_nan=False, separators=(",",":")).encode()
    if not rows or len(raw)>48*1024*1024:
        raise ValueError("Unexpected snapshot size")
    return gzip.compress(raw, compresslevel=8, mtime=0)


def build(source):
    public = json.loads(Path(source).read_bytes())
    seen, rows = set(), []
    for x in public:
        uid = x["id"]
        if type(uid) is not int or not 0 < uid <= 2147483647 or uid in seen:
            raise ValueError("Invalid or duplicate furniture ID")
        seen.add(uid)
        group = classify(x)[0] or x["category"]
        p = x["profile"]
        rows.append(dict(id=uid, version=x["version"], name=x["name"], tags=x["tags"],
                         category=x["category"], group=group, area=x["area"],
                         styles=p["styles"], scenes=p["scenes"], warmth=p["warmth"],
                         decor=p["uses"].get("decor", 0), confidence=p["confidence"]))
    return encode([annotate(row) for row in rows])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("out", type=Path)
    args=parser.parse_args()
    args.out.write_bytes((enrich if args.source.suffix == ".gz" else build)(args.source))
