"""Local evidence tools. No generation, approval, delivery or network access."""
import argparse
import copy
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import uuid

ROOT = Path(__file__).resolve().parents[1]
RULES = ROOT / "harness"
PIN = "adecb252d6672e96e4cd9afd1941dc40bdd8dc7eace8aa4e08f5eb63575b5900"
CARDS = {"home", "service", "quiet", "court", "layers", "light"}
FILES = {"GUARDRAILS.md", "TOOL_GUIDE.md", "EXPERIENCE.md", "EVOLVE_PROTOCOL.md",
         "routes.json"} | {"skills/"+k+".md" for k in CARDS}
PRIVATE = {"job", "jobs", "views", ".maidesign", "delivery", ".harness-probes",
           ".harness-private", "test-images", "test_images", "private-cache", "immersive_furniture"}
EXTENSIONS = {".png", ".jpg", ".jpeg", ".webp", ".gif", ".nbt", ".schem", ".litematic"}
WIRE_INPUTS = ("curves.json","SVoxel_curves.schem")
REPORTS = {"wb.json","room_owners.json","pending_delivery.json","curves.json","svoxel_curves.audit.json","combined.recipe.json","last_lighting_failure.json","accepted.json", "review.json", "review.template.json", "requests.json"}
TRIGGERS = ("gate_failure", "repeat_rework", "visual_defect", "new_typology", "complex_plan")
GATES = {"base_hash_match", "patch_conflicts", "deterministic_replay", "final_structure_audit",
         "final_interior_audit", "final_lighting_audit", "geometry_consistent"}


def require(flag, message):
    if not flag:
        raise ValueError(message)


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def loads(raw):
    def unique(pairs):
        obj = dict(pairs)
        require(len(obj) == len(pairs), "duplicate JSON field")
        return obj
    def number(token):
        value = float(token)
        require(math.isfinite(value), "invalid JSON number")
        return value
    return json.loads(raw, object_pairs_hook=unique, parse_float=number, parse_constant=number)


def read(path):
    require(path.is_file() and path.stat().st_size <= 32 << 20, "missing or oversized "+str(path))
    return loads(path.read_bytes())


def dump(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, indent=2) + "\n"


def safe_text(s, limit=160):
    return (isinstance(s, str) and 0 < len(s.strip()) <= limit and len(s) <= limit
            and not re.search(r"[\x00-\x1f<>\\/]|https?:|\.nbt\b|\.schem\b", s, re.I))


def private(path):
    p = Path(str(path).lower())
    return (bool(PRIVATE.intersection(p.parts)) or p.name in REPORTS
            or p.suffix in EXTENSIONS or p.name.endswith((".nbt.gz",".regions.json")))


def experience():
    doc = (RULES / "EXPERIENCE.md").read_text(encoding="utf8")
    prefix, sep, rest = doc.partition("```json")
    require(len(doc.encode())<=262144, "experience exceeds 256 KiB")
    require(sep and rest.endswith("```\n") and rest.count("```") == 1, "bad experience envelope")
    return prefix, loads(rest[:-4])


def validate(entries, routes):
    require(isinstance(entries, list) and len(entries) <= 32, "experience total cap 32")
    require(sum(e["status"] != "deprecated" for e in entries) <= 24, "active lesson cap 24")
    ids, fingerprints, per_task = set(), set(), {}
    for row in entries:
        require(set(row) == set("id scope symptom minimal_edit evidence target_component status reason".split()),
                "unexpected or missing lesson fields")
        key, sc = row["id"], row["scope"]
        require(re.fullmatch(r"[-_A-Za-z0-9]{1,48}", key) and key not in ids, "duplicate/invalid lesson ID")
        ids.add(key)
        require(set(sc) == {"building_type","stage","scale"} and sc["building_type"] in routes
                and sc["stage"] in ("brief","shell","plan","review","finish","check")
                and sc["scale"] in ("all","small","medium","large","complex"), "invalid scope")
        require(row["status"] in ("probation","verified","deprecated") and row["reason"] in
                ("fix","first_pass","improvement"), "invalid status or reason")
        require(row["target_component"] in CARDS | {"workflow","tool_guide"}
                and safe_text(row["symptom"],120) and safe_text(row["minimal_edit"]), "invalid lesson text")
        fp = tuple(sc[k] for k in ("building_type","stage","scale")) + (row["symptom"].strip(),)
        require(fp not in fingerprints, "merge duplicate symptoms within the same scope")
        fingerprints.add(fp)
        evidence = row["evidence"]
        require(isinstance(evidence, list) and evidence, "missing evidence")
        tasks, structures = set(), set()
        for ev in evidence:
            require(set(ev) == set("task_id base_hash before after reviews checked regression improvement".split()),
                    "evidence fields")
            task = ev["task_id"]
            base = ev["base_hash"].removeprefix("sha256:").lower()
            require(re.fullmatch(r"[-_A-Za-z0-9]{1,48}",task) and re.fullmatch("[a-f0-9]{64}",base)
                    and task not in tasks and base not in structures, "need independent jobs and structures")
            tasks.add(task)
            structures.add(base)
            require(type(ev["checked"]) is bool and type(ev["regression"]) is bool, "invalid evidence flags")
            if row["status"] != "deprecated":
                require(ev["checked"] and not ev["regression"], "unverified or regressed evidence")
            require(safe_text(ev["improvement"]) and isinstance(ev["before"],dict)
                    and isinstance(ev["after"],dict) and ev["before"] and ev["before"].keys()==ev["after"].keys(),
                    "need comparable metrics")
            for side in ("before","after"):
                require(all(re.fullmatch(r"[\w.=@:-]{1,120}",m) and type(n) in (float,int) and math.isfinite(n)
                            for m,n in ev[side].items()), "invalid evidence metric")
            slots = set()
            for view in ev["reviews"]:
                slot = view["slot"]
                require(set(view)=={"slot","before","after"} and slot not in slots
                        and re.fullmatch(r"exterior|floor-(?:0[1-9]|[1-9][0-9]+)|room-(?:00[1-9]|0[1-9][0-9]|[1-9][0-9]{2,})",slot)
                        and safe_text(view["before"]) and safe_text(view["after"]), "invalid view evidence")
                slots.add(slot)
            require({"exterior","floor","room"} <= {s.split("-")[0] for s in slots}, "missing view evidence")
            require(row["status"]=="deprecated" or ev["before"]!=ev["after"] or any(
                v["before"].strip()!=v["after"].strip() for v in ev["reviews"]), "no observed change")
        require(row["status"]!="verified" or len(tasks)>=2, "verification requires two independent tasks")
        task=evidence[0]["task_id"]
        per_task[task]=per_task.get(task,0)+1
        require(per_task[task]<=2,"at most two new lessons per task")


def confirm_evidence(row, baseline, candidate, visual):
    require(baseline and candidate,"new evidence requires both --baseline and --candidate")
    result=diff_metrics(baseline,candidate,True,visual)
    require(result["rechecked"] and not result["blockers"],"unproven comparison: "+repr(result["blockers"]))
    ev=row["evidence"][-1]
    require({r["slot"] for r in ev["reviews"]}==result["observations"].keys(),
            "record each reviewed slot exactly once")
    scope=row["scope"]["building_type"]
    require(result["building_type"] in (scope,read(RULES/"routes.json")[scope][0]),"different building type")
    require(ev["base_hash"].removeprefix("sha256:").lower()==result["base_hash"].removeprefix("sha256:").lower(),
            "structure differs from evidence")
    for name,x in ev["before"].items():
        require(any(k.rsplit("/",1)[-1]==name and vals["before"]==x and vals["after"]==ev["after"][name]
                    for k,vals in result["diff_metrics"].items()),"unmatched before/after metric "+name)
    if not visual:
        require(any(k.rsplit("/",1)[-1] in ev["before"] and
                    result["diff_metrics"][k]["before"]==ev["before"][k.rsplit("/",1)[-1]] and
                    result["diff_metrics"][k]["after"]==ev["after"][k.rsplit("/",1)[-1]]
                    for k in result["improvements"]), "include the improved metric in evidence")
    else:
        require(any(v["before"]!=v["after"] for v in ev["reviews"]), "record the visual difference")


def record(path, baseline=None, candidate=None, visual=False):
    db=RULES/"EXPERIENCE.md"
    original=db.read_bytes()
    header, rows=experience()
    row=read(path)
    existing=next((e for e in rows if e["id"]==row["id"]),None)
    prior=[]
    if existing is None:
        require(row["status"]=="probation","new lessons start on probation")
        rows.append(row)
    else:
        for field in existing.keys()-{"status","evidence"}:
            require(row.get(field)==existing[field],"do not change an existing lesson in place")
        require(existing["status"]!="deprecated" and
                not (existing["status"]=="verified" and row["status"]=="probation"), "invalid transition")
        prior=existing["evidence"]
        require(row["evidence"][:len(prior)]==prior,"keep prior evidence")
        rows[rows.index(existing)]=row
    validate(rows, read(RULES/"routes.json"))
    added=len(row["evidence"])-len(prior)
    if row["status"]=="deprecated":
        require(not added,"retire immediately without promoting new evidence")
    else:
        require(added==1 or (added==0 and existing["status"]=="probation" and row["status"]=="verified"),
                "append one independent job at a time")
        if added:
            confirm_evidence(row,baseline,candidate,visual)
    data=(header+"```json\n"+dump(rows)+"```\n").encode()
    require(len(data)<=262144,"experience exceeds 256 KiB")
    with tempfile.NamedTemporaryFile(dir=RULES,delete=False,suffix=".tmp") as tmp:
        tmp.write(data)
    try:
        require(db.read_bytes()==original,"experience changed, retry")
        os.replace(tmp.name,db)
    finally:
        Path(tmp.name).unlink(missing_ok=True)
    return {"id":row["id"],"status":row["status"]}


def guard():
    for name in FILES:
        file=RULES/name
        require(file.is_file() and not file.is_symlink() and RULES.resolve() in file.resolve().parents,
                "missing or linked harness file "+name)
    require(digest((RULES/"GUARDRAILS.md").read_text(encoding="utf8").encode())==PIN, "changed hard guardrails")
    routes=read(RULES/"routes.json")
    require(set(routes)==set("residential homestay hotel courtyard cafe shop research pokecenter office gym public".split()),
            "missing building types")
    for group in routes.values():
        require(len(group)>=2 and set(group[1:])<=CARDS-{"layers","light"}, "unknown skill route")
    for name in CARDS:
        text=(RULES/"skills"/(name+".md")).read_text(encoding="utf8")
        require(text.startswith("# ") and safe_text(" ".join(text.splitlines()[1:]),240), "invalid card "+name)
    _,entries=experience()
    validate(entries,routes)
    for name in ["AGENTS.md","DOT.md"]:
        doc=(ROOT/name).read_text(encoding="utf8")
        require("harness/GUARDRAILS.md" in doc and "harness/EVOLVE_PROTOCOL.md" in doc,"missing harness entry")
    return len(entries)


def check():
    count=guard()
    samples=[x+"/private.json" for x in PRIVATE]+["tmp/a"+x for x in EXTENSIONS]+[
        "tmp/job/brief.md","tmp/views/a.txt","tmp/.harness-probes/C/design.json","tmp/a.nbt.gz","tmp/a.regions.json",
        *["tmp/"+r for r in REPORTS]]
    def git(*args, data=None):
        p=subprocess.run(["git","-c","safe.directory="+ROOT.as_posix(),"-C",str(ROOT),*args],
                         input=data,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
        require(p.returncode in (0,1),p.stderr.decode("utf8","replace"))
        return p.stdout.decode("utf8","replace").split("\0")[:-1]
    repo=(ROOT/".git").exists()
    source=(ROOT/"Cargo.toml").is_file() and (ROOT/"src/harness.rs").is_file()
    rules = (ROOT if repo or source else ROOT/"source/MAIdesign")/".gitignore"
    ignore=set(rules.read_text(encoding="utf8").splitlines())
    required={d+"/" for d in PRIVATE-{"immersive_furniture"}} | {"*"+x for x in EXTENSIONS} | {
        "**/"+x for x in REPORTS} | {"**/immersive_furniture/cache/", "*.nbt.gz","*.regions.json"}
    require(required<=ignore,"missing ignore rules "+repr(sorted(required-ignore)))
    if repo:
        matched=git("check-ignore","--no-index","-z","--stdin",data=("\0".join(samples)+"\0").encode())
        require(set(matched)==set(samples),"unignored private paths: "+repr(sorted(set(samples)-set(matched))))
        require(not any(private(s) for s in git("ls-files","-z")), "private files in Git index")
        require(not any(private(s) for s in git("ls-files","-z","--others","--exclude-standard")),
                "unignored private file")
    elif (ROOT/"maidesign").is_file() or (ROOT/"maidesign.exe").is_file():
        for name in ("routes.json","GUARDRAILS.md"):
            require((ROOT/"source/MAIdesign/harness"/name).read_bytes()==(RULES/name).read_bytes(),
                    "package policy differs from source")
    elif not source:
        raise ValueError("missing source or complete package")
    return {"ok":True,"active_rules":len(FILES),"lessons":count,"git_index":"checked" if repo else "source only" if source else "package only"}

# No scalar reward. Every numeric leaf survives, even counts and coordinates
# without a universally better direction. Identity is independent of list order.
def numbers(value, path=""):
    out={}
    def visit(x,p):
        if type(x) in (int,float):
            require(math.isfinite(x) and p not in out,"nonfinite or duplicate metric "+p)
            out[p]=x
        elif isinstance(x,dict):
            for k,v in x.items():
                visit(v,p+"/"+k.replace("~","~0").replace("/","~1"))
        elif isinstance(x,list):
            seen=set()
            for i,row in enumerate(x):
                key=str(i)
                if isinstance(row,dict):
                    for fields in (("area","y"),("zone",),("room",),("slot",),("level",)):
                        if all(k in row for k in fields) and (p.endswith("/planes") or p.endswith("/zones")
                                or p.endswith("/aesthetics") or p.endswith("/visual_area_samples")
                                or p.endswith("/sightlines") or p.endswith("/floors") or p.endswith("/surfaces")):
                            key="@"+json.dumps([row[k] for k in fields],ensure_ascii=False,separators=(",",":"))
                            break
                require(key not in seen,"duplicate row "+key)
                seen.add(key)
                visit(row,p+"/"+key.replace("~","~0").replace("/","~1"))
    visit(value,path)
    return out


def observed(report):
    a=report.get("acceptance",{})
    day=report.get("daylight",{})
    gates=report.get("gates",{})
    require(report.get("ok") is True and GATES<=gates.keys() and all(v is True for v in gates.values())
            and report.get("unassigned_functions")==[] and a.get("preserved_structure") is True
            and a.get("vanilla_furniture")==0 and day.get("ok") is True,"hard gate not passed")
    if "workbench" in report:
        proof=report["workbench"]["proof"]
        evidence=report.get("structure_verification",{})
        require(proof["status"]=="ready" and proof["can_plan"] is True
                and "recipe_sha256" not in report and "wireframe" not in report
                and evidence.get("source")=="svoxel.regions.v1" and evidence.get("input_pair")==proof["pair_id"]
                and evidence.get("outside_patch_unchanged") is True and evidence.get("round_trip") is True
                and evidence.get("checked_coordinates")==math.prod(proof["size"])
                and 0<evidence.get("written",0)<=evidence["checked_coordinates"],"missing WB structure evidence")
    facts=report.get("geometry")
    space=a.get("space")
    require(isinstance(facts,dict) and facts.get("schema")=="maidesign.geometry.v1"
            and isinstance(facts.get("rules"),dict) and facts["rules"].get("version")==1
            and re.fullmatch("[0-9a-f]{64}",facts.get("placement_sha256",""))
            and isinstance(space,dict) and space.get("schema")=="maidesign.space.v2"
            and space.get("geometry")==facts and facts["models"]==space["reachable_furniture"]
            and facts["reserved_cells"]==report["interior_blocks"], "inconsistent L0 geometry")
    require(a["zones"] and len(a["zones"])==report["clusters"] and len(a["aesthetics"])==report["rooms"]
            and a["planes"] and day["planes"],"missing acceptance rows")
    for plane in a["planes"]:
        require(plane["pairs"]>0 and plane["samples"]>0 and 5<=plane["min"]<=plane["max"]<=14
                and plane["uniformity"]>=.65 and plane["symmetry_max"]<=1e-7
                and plane["adjacent_max"]<=5, "lighting bounds failed")
    require(day["min_retained"]>=.5 and all(5<=p["day_min"]<=p["day_max"]<=14 for p in day["planes"]),
            "daylight bounds failed")
    require(report["views"]["reviewer"]=="Dot","missing Dot review")
    for room in a["aesthetics"]:
        require(room.get("tabletop_min_free",1)>=.40,"tabletop clearance failed")
    for zone in a["zones"]:
        lo,hi=zone["walkable_bounds"]
        require(lo<=zone["walkable_percent"]<=hi,"walkable bounds failed")
        if zone["scene"]["theme"]!="circulation":
            cells=zone["total_cells"]
            require(.30<=zone["coverage"]<=.45 and zone["floor_pieces"]>=max(4,2+math.ceil(cells/22))
                    and zone["model_types"]>=(4 if cells>=60 else 3)
                    and zone["elevated_accents"]>=math.ceil(cells/55)
                    and zone["largest_unassigned_square"]<5, "floor coverage or variety failed")
    return a


def wire_inputs(job):
    present={}
    for name in WIRE_INPUTS:
        path=job/name
        require(not path.is_symlink(),"linked wireframe input")
        if path.exists():
            require(path.is_file() and path.stat().st_size<=((4 if name=="curves.json" else 32)<<20),
                    "invalid wireframe file")
            present[name]=digest(path.read_bytes())
    require(len(present)<=1,"ambiguous wireframe")
    return present


def source_binding(job):
    path=job/".maidesign/wb.json"
    if not path.exists():
        return None
    require(path.resolve().is_relative_to(job.resolve()),"external WB selection")
    state=read(path)
    require(state.get("pending") is None,"incomplete WB selection")
    if not state.get("selected"):
        return None
    proof=state["proof"]
    require(proof.get("status")=="ready" and proof.get("can_plan") is True and not wire_inputs(job),
            "WB input is preview-only or mixed with wireframe")
    return {"files":state["selected"],"proof":proof}


def source_files(job):
    return ("brief.md","design.json",".maidesign/wb.json" if source_binding(job) else "recipe.json")


def observations(path,r):
    # Do not trust arbitrary filesystem paths in a receipt.
    require(path.name=="accepted.json" and path.parent.name==".maidesign","expected .maidesign/accepted.json")
    job=path.parent.parent
    proof=r["harness"]
    wire=r.get("wireframe",{}).get("input")
    require(wire_inputs(job)==({wire["source"]:wire["sha256"]} if wire else {}),
            "changed wireframe input")
    binding=source_binding(job)
    require(binding==r.get("workbench"),"changed WB binding")
    inputs=[("design.json","design_sha256"),("brief.md","brief_sha256")]
    if binding:
        require("recipe_sha256" not in r and not wire,"unexpected recipe or wireframe")
    else:
        inputs.append(("recipe.json","recipe_sha256"))
    for file,field in inputs:
        sha=(r if file=="recipe.json" else proof)[field]
        require(digest((job/file).read_bytes())==sha,"stale "+file)
    notes={}
    for kind in ("exterior","interiors"):
        binding=proof[kind]
        rid=binding["request_id"]
        require(re.fullmatch("[0-9a-f]{64}",rid),"bad review ID")
        folder=job/"views"/rid
        require(folder.resolve().is_relative_to(job.resolve()),"external views")
        raw=(folder/"review.json").read_bytes()
        require(digest(raw)==binding["sha256"],"changed review")
        doc=loads(raw)
        req=read(folder/"requests.json")
        require(doc["request_id"]==req["id"]==rid and len(doc["views"])==len(req["required"]),"wrong review request")
        expected={row["slot"]:row["review_checks"] for row in req["required"]}
        for row in doc["views"]:
            slot=row["slot"]
            note=row["observations"].strip()
            require(slot not in notes and note and slot in expected and expected[slot] and
                    all(row["checks"].get(k) is True for k in expected[slot]),"missing view evidence")
            notes[slot]=note
    require(len(notes)==r["views"]["required"] and "exterior" in notes and any(k.startswith("floor-")for k in notes)
            and any(k.startswith("room-")for k in notes),"incomplete review")
    return notes


def recheck(path,r):
    job=path.resolve().parent.parent
    ext=".exe" if os.name=="nt" else ""
    exe=ROOT/("maidesign"+ext)
    require(exe.is_file(),"recheck from the compiled package root")
    cmd=[str(exe),"dot","check","--job",str(job),"--out",r["output"],"--svoxel",str(ROOT/("svoxel"+ext))]
    env={**os.environ,"MAIDESIGN_FURNITURE":str(ROOT/"immersive_furniture/cache")}
    result=subprocess.run(cmd,cwd=ROOT,env=env,stdout=subprocess.PIPE,check=True)
    require(loads(result.stdout)==r and read(path)==r,"report differs from read-only Dot replay")


def compare(a,b):
    left,right=numbers(a),numbers(b)
    deltas={k:{"before":left.get(k),"after":right.get(k),
               "diff":right[k]-left[k] if k in left and k in right else None}
            for k in sorted(left.keys()|right.keys())}
    problems=[]
    good=[]
    def same(x,y,k):
        if k not in x or k not in y or x[k]!=y[k]:
            problems.append("changed or missing "+k)
    # Poses may differ between candidates. The geometric definitions must match.
    if (a.get("geometry") or {}).get("rules")!=(b.get("geometry") or {}).get("rules"):
        problems.append("changed geometry rules")
    if a.get("wireframe")!=b.get("wireframe"):
        problems.append("changed wireframe")
    source="workbench" if "workbench" in a or "workbench" in b else "recipe_sha256"
    for k in ["tool_version","base_hash",source,"rooms","clusters"]:
        same(a,b,k)
    for k in ["building_type","brief_sha256","policy_sha256"]:
        same(a.get("harness",{}),b.get("harness",{}),k)
    for k in ("sky_level","min_retained","model"):
        same(a.get("daylight",{}),b.get("daylight",{}),k)
    for doc in [a,b]:
        try:
            observed(doc)
        except (ValueError,KeyError,TypeError) as err:
            problems.append("insufficient or failing acceptance: "+str(err))
    def groups(doc):
        acc=doc.get("acceptance",{})
        return [(acc.get("zones",[]),"zone"),(acc.get("aesthetics",[]),"room"),
                (acc.get("planes",[]),"plane"),(doc.get("daylight",{}).get("planes",[]),"plane")]
    for (x,kind),(y,_) in zip(groups(a),groups(b)):
        def index(rows):
            return {(r.get("area"),r.get("y")) if kind=="plane" else r.get(kind):r for r in rows}
        l,r=index(x),index(y)
        if l.keys()!=r.keys() or len(l)!=len(x) or len(r)!=len(y):
            problems.append("changed comparison set "+kind)
        for identity in l.keys()&r.keys():
            i,j=l[identity],r[identity]
            if kind=="zone":
                for prop in ["total_cells","walkable_bounds"]:
                    same(i,j,prop)
                for prop in ["theme","room_type","required_families","minimum_raised_details"]:
                    same(i.get("scene",{}),j.get("scene",{}),prop)
            if kind=="plane":
                for prop in ("target_sky_fraction","empty_sky_mean"):
                    if prop in i or prop in j:
                        same(i,j,prop)
                for prop in ("samples","pairs"):
                    if prop in i and (prop not in j or j[prop]<i[prop]):
                        problems.append("reduced light coverage "+str(identity)+" "+prop)
            if kind=="room":
                same(i,j,"doll_target")
    for k,row in deltas.items():
        field=k.rsplit("/",1)[-1]
        sign=0
        if k.startswith("/acceptance/planes/"):
            sign={"uniformity":1,"symmetry_max":-1,"adjacent_max":-1}.get(field,0)
        if k.startswith("/daylight/planes/"):
            sign={"retained":1,"useful_fraction":1,"day_uniformity":1,"day_adjacent_max":-1,"day_symmetry_max":-1}.get(field,0)
        if k.startswith("/acceptance/zones/"):
            sign={"largest_unassigned_square":-1}.get(field,0)
        if k.startswith("/acceptance/aesthetics/"):
            sign={"view_preference":1}.get(field,0)
        if not sign:
            continue
        d=row["diff"]
        if d is None:
            problems.append("missing directional metric "+k)
        elif d*sign < -1e-10:
            problems.append("regression "+k)
        elif d*sign > 1e-10:
            good.append(k)
    return {"diff_metrics":deltas,"improvements":good,"blockers":sorted(set(problems)),
            "manual_review_required":True,"auto_merge":False}


def diff_metrics(left,right,replay=False,visual=False):
    left,right=left.resolve(),right.resolve()
    x,y=read(left),read(right)
    result=compare(x,y)
    result["building_type"]=x.get("harness",{}).get("building_type")
    result["base_hash"]=x.get("base_hash")
    result["visual_review_declared"]=visual
    result["observations"]={}
    result["rechecked"]=False
    try:
        verify_probe_pair(left.parent.parent, right.parent.parent)
        notes=[observations(p,r) for p,r in ((left,x),(right,y))]
        require(notes[0].keys()==notes[1].keys(),"different view sets")
        result["observations"]={k:{"before":notes[0][k],"after":notes[1][k]} for k in sorted(notes[0])}
        if replay:
            for p,r in ((left,x),(right,y)):
                recheck(p,r)
            result["rechecked"]=True
    except (KeyError,ValueError,TypeError,OSError,subprocess.SubprocessError) as e:
        result["blockers"].append("missing proof: "+str(e))
    if not result["rechecked"]:
        result["blockers"].append("diagnostic only: both Dot checks required")
    if visual:
        if x.get("sha256")==y.get("sha256") or not any(
            k.startswith("room-") and n["before"]!=n["after"] for k,n in result["observations"].items()):
            result["blockers"].append("visual claim needs different outputs and room observations")
    elif not result["improvements"]:
        result["blockers"].append("no positive directional metric, visual change requires independent review")
    return result

def verify_probe_pair(a, candidate):
    if not any(".harness-probes" in {v.lower() for v in p.parts} for p in (a,candidate)):
        return
    work=a.parent
    require(work.parent.name==".harness-probes" and work==candidate.parent and a.name=="A"
            and candidate.name in {"B","C"},"compare A to B or C in one probe")
    manifest=read(work/"probe.json")
    require(manifest["schema"]=="mai.probe.v1" and manifest["id"]==work.name and
            manifest["trigger"] in TRIGGERS,"invalid probe")
    baseline=work.parent.parent
    for p in (baseline,a,candidate):
        require(wire_inputs(p)==manifest["baseline"].get("wireframe",{}),"changed wireframe "+p.name)
        require(source_files(p)==source_files(baseline),"changed input mode")
    for file in source_files(baseline):
        require(file in manifest["baseline"],"different baseline input")
        expected=manifest["baseline"][file]
        require(digest((baseline/file).read_bytes())==expected,"changed baseline "+file)
        for p in (a,candidate):
            ref=manifest["variants"][p.name] if file=="design.json" else expected
            require(digest((p/file).read_bytes())==ref,"changed probe "+p.name+" "+file)
    if "seed_sha256" in manifest:
        require(digest((baseline/".maidesign/layout_seed.json").read_bytes())==manifest["seed_sha256"],
                "original seed changed")


def prepare(job,trigger,b,c):
    job=job.resolve(strict=True)
    require(trigger in TRIGGERS and (b or c),"trigger and one or two independent patches required")
    src={f:(job/f).read_bytes() for f in source_files(job)}
    d=loads(src["design.json"])
    require(d.get("immersive_media",True) is True and "immersive_furniture" in d["quality"]["mods"],
            "keep immersive furniture enabled")
    require(".harness-probes" not in {v.lower() for v in job.parts},"nested probes are forbidden")
    auto=not d.get("layout_seed")
    if auto:
        seed=(job/".maidesign/layout_seed.json").read_bytes()
        d["layout_seed"]=loads(seed)
    require(type(d["layout_seed"]) is int and d["layout_seed"]>0,"run plan to pin the seed first")
    variants={"A":d}
    for name,path in [("B",b),("C",c)]:
        if not path:
            continue
        patch=read(path)
        require(isinstance(patch,dict) and len(patch)==1,"one minimal change per candidate")
        key,value=next(iter(patch.items()))
        candidate=copy.deepcopy(d)
        if name=="B":
            if key=="lighting":
                require(isinstance(value,dict) and len(value)==1 and set(value)<={"mount_pitch","expand_mounts","budget"},
                        "protected lighting parameters")
                candidate.setdefault(key,{}).update(value)
            else:
                require(key=="layout_seed" and type(value) is int and value>0,"B only accepts seed or mounts")
                candidate[key]=value
        else:
            require(key=="furniture_preferences" and isinstance(value,dict) and len(value)==1,"C only accepts preferences")
            scope,opts=next(iter(value.items()))
            require(scope in {"default","by_theme","by_room"} and isinstance(opts,dict) and len(opts)==1,"one preference scope")
            target=candidate.setdefault(key,{}).setdefault(scope,{})
            if scope in {"by_theme","by_room"}:
                theme,opts=next(iter(opts.items()))
                target=target.setdefault(theme,{})
            require(isinstance(opts,dict) and len(opts)==1 and set(opts)<={"style","purpose","warmth","weights"},
                    "one preference field")
            if "weights" in opts:
                require(isinstance(opts["weights"],dict) and len(opts["weights"])==1,"change only one weight")
                target.setdefault("weights",{}).update(opts["weights"])
            else:
                target.update(opts)
        require(d!=candidate,"unchanged candidate")
        variants[name]=candidate
    parent=job/".harness-probes"
    require(not parent.is_symlink() and parent.resolve()==parent,"linked probe directory")
    parent.mkdir(exist_ok=True)
    work=parent/uuid.uuid4().hex
    work.mkdir()
    try:
        manifest={"schema":"mai.probe.v1","id":work.name,"trigger":trigger,
                  "baseline":{k:digest(v)for k,v in src.items()},"variants":{}}
        manifest["baseline"]["wireframe"]=wire_inputs(job)
        if auto:
            manifest["seed_sha256"]=digest(seed)
        for label,design in variants.items():
            child=work/label
            child.mkdir()
            if ".maidesign/wb.json" in src:
                (child/".maidesign").mkdir()
                (child/".maidesign/wb.json").write_bytes(src[".maidesign/wb.json"])
            (child/"brief.md").write_bytes(src["brief.md"])
            (child/"design.json").write_bytes(dump(design).encode())
            manifest["variants"][label]=digest((child/"design.json").read_bytes())
        (work/"probe.json").write_text(dump(manifest),encoding="utf8")
    except Exception:
        shutil.rmtree(work)
        raise
    return {"private_directory":str(work),"candidates":list(variants),"next":"Dot must run all seven gates separately"}


def clean(work):
    work=work.absolute()
    require(work==work.resolve(strict=True) and work.parent.name==".harness-probes"
            and re.fullmatch("[a-f0-9]{32}",work.name), "not an isolated probe")
    meta=read(work/"probe.json")
    require(meta["schema"]=="mai.probe.v1" and meta["id"]==work.name
            and set(meta["variants"]) in ({"A","B"},{"A","C"},{"A","B","C"}),"unrecognized probe")
    allowed=set(meta["variants"])|{"probe.json","comparison-B.json","comparison-C.json","delivery"}
    require(all(p.name in allowed for p in work.iterdir()),"unexpected files; inspect before cleanup")
    for p in work.rglob("*"):
        require(not p.is_symlink() and p.resolve()==p,"refusing linked probe data")
    shutil.rmtree(work)
    return {"removed":work.name}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    actions=parser.add_subparsers(dest="action",required=True)
    actions.add_parser("check")
    d=actions.add_parser("diff_metrics",aliases=["diff"])
    d.add_argument("baseline",type=Path)
    d.add_argument("candidate",type=Path)
    d.add_argument("--recheck",action="store_true")
    d.add_argument("--visual",action="store_true",help="human confirmed an improvement in the room images")
    p=actions.add_parser("probe")
    p.add_argument("--job",type=Path,required=True)
    p.add_argument("--trigger",choices=TRIGGERS,required=True)
    p.add_argument("--b",type=Path)
    p.add_argument("--c",type=Path)
    actions.add_parser("clean").add_argument("directory",type=Path)
    r=actions.add_parser("record")
    r.add_argument("lesson",type=Path)
    r.add_argument("--baseline",type=Path)
    r.add_argument("--candidate",type=Path)
    r.add_argument("--visual",action="store_true")
    args=parser.parse_args()
    if args.action=="check":
        return check()
    if args.action=="clean":
        return clean(args.directory)
    guard()
    if args.action=="record":
        return record(args.lesson,args.baseline,args.candidate,args.visual)
    if args.action=="probe":
        return prepare(args.job,args.trigger,args.b,args.c)
    return diff_metrics(args.baseline,args.candidate,args.recheck,args.visual)


if __name__=="__main__":
    import sys
    try:
        result=main()
        sys.stdout.buffer.write(dump(result).encode("utf8"))
        sys.exit(3 if result.get("blockers") else 0)
    except (KeyError,IndexError,ValueError,OverflowError,TypeError,AttributeError,OSError,subprocess.SubprocessError) as err:
        sys.stderr.buffer.write(dump({"error":str(err)}).encode("utf8"))
        sys.exit(2)
