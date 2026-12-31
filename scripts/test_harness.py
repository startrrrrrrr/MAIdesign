"""Run with python scripts/test_harness.py. No client, images or generated structures."""
import copy
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import harness as h


def save(path, value):
    path.write_bytes(h.dump(value).encode())
    return path


def evidence(task, ch):
    return dict(task_id=task, base_hash="sha256:"+ch*64, checked=True, regression=False,
                before={"uniformity":.66}, after={"uniformity":.72}, improvement="均匀度提高",
                reviews=[dict(slot=k, before="原始观测", after="复验观测")
                         for k in ("exterior","floor-01","room-001")])


def lesson():
    return dict(id="unit", status="probation", scope=dict(building_type="hotel", scale="all", stage="plan"),
                symptom="灯位过密", minimal_edit="调整灯距", target_component="light",
                reason="fix", evidence=[evidence("task1","a")])


def metrics():
    plane=dict(area="zone",y=2,pairs=9,samples=18,min=6,max=10,uniformity=.7,
               symmetry_max=0,adjacent_max=3)
    day=dict(area="zone",y=2,day_min=6,day_max=13,day_uniformity=.7,day_symmetry_max=.05,
             day_adjacent_max=3,retained=.9,useful_fraction=.8)
    zone=dict(zone="zone",total_cells=50,walkable_bounds=[55,70],walkable_percent=61,
              floor_pieces=6,model_types=4,coverage=.32,elevated_accents=4,largest_unassigned_square=3,
              scene=dict(theme="media",room_type="living",required_families=["tv"],minimum_raised_details=2))
    facts=dict(schema="maidesign.geometry.v1",rules=dict(version=1),placement_sha256="e"*64,models=6,reserved_cells=12)
    space=dict(schema="maidesign.space.v2",geometry=copy.deepcopy(facts),reachable_furniture=6)
    return dict(geometry=facts,interior_blocks=12,tool_version="unit",base_hash="a",recipe_sha256="b",rooms=1,clusters=1,ok=True,
                unassigned_functions=[],views=dict(reviewer="Dot"),gates=dict.fromkeys(h.GATES,True),
                harness=dict(building_type="hotel",brief_sha256="c",policy_sha256="d"),
                daylight=dict(ok=True,sky_level=10,min_retained=.5,model="unit",planes=[day]),
                acceptance=dict(space=space,zones=[zone],planes=[plane],aesthetics=[dict(room="living",doll_target=1)],
                                preserved_structure=True,vanilla_furniture=0))


class Contracts(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp=Path(tmp.name).resolve()

    def test_policy_and_private_paths(self):
        self.assertTrue(h.check()["ok"])
        for path in ["a/job/design.json", "private.nbt", "test.PNG", "a/.harness-probes/B/brief.md",
                     "a/accepted.json", "archive.NBT.GZ", "a/x.regions.json","room_owners.json","wb.json","pending_delivery.json", "tmp/.maidesign/a.json"]:
            self.assertTrue(h.private(path))
        self.assertFalse(h.private("harness/EXPERIENCE.md"))
        with self.assertRaises(ValueError):
            h.loads('{"value":1,"value":2}')
        with self.assertRaises(ValueError):
            h.loads('{"value":NaN}')

    def test_protected_limits_or_cross_scope_edits_rejected(self):
        job=self.job()
        for b,c in [({"lighting":{"min":4}},None),({"lighting":{"symmetry_tolerance":1}},None),
                    ({"rooms":[{"kind":"passage"}]},None), ({"immersive_media":False},None),
                    ({"layout_seed":999,"lighting":{"budget":90}},None),
                    (None,{"quality":{}}),(None,{"furniture_preferences":{"default":{"warmth":80,"style":"warm"}}})]:
            with self.assertRaises(ValueError):
                h.prepare(job,"gate_failure",b and save(job/"B.json",b),c and save(job/"C.json",c))
        with self.assertRaises(ValueError):
            h.prepare(job,"routine",save(job/"B.json",{"layout_seed":1}),None)
        self.assertFalse((job/".harness-probes").exists())

    def job(self):
        job=self.tmp/"job"
        (job/".maidesign").mkdir(parents=True)
        (job/"brief.md").write_bytes(b"unit")
        save(job/"design.json",{"layout_seed":0,"quality":{"mods":["immersive_furniture"]},"immersive_media":True})
        save(job/".maidesign/layout_seed.json",123)
        save(job/"recipe.json",{})
        return job

    def test_workbench_probes_do_not_use_recipes(self):
        job=self.job()
        (job/"recipe.json").unlink()
        wb=job/".maidesign/wb.json"
        state=dict(selected=dict(building="input.schem",regions="zones.json"),pending=None,
                   proof=dict(status="ready",can_plan=True,pair_id="test@1"))
        save(wb,state)
        c=save(job/"C.json",{"furniture_preferences":{"by_room":{"desk":{"style":"country"}}}})
        work=Path(h.prepare(job,"visual_defect",None,c)["private_directory"])
        h.verify_probe_pair(work/"A",work/"C")
        state["proof"]["pair_id"]="test@2"
        save(work/"C/.maidesign/wb.json",state)
        with self.assertRaises(ValueError):
            h.verify_probe_pair(work/"A",work/"C")
        save(wb,dict(state,pending={"regions":"other.json"}))
        with self.assertRaises(ValueError):
            h.prepare(job,"visual_defect",None,c)

    def test_isolated_probe_hash_binding_and_cleanup(self):
        job=self.job()
        original=(job/"design.json").read_bytes()
        b=save(job/"B.json",{"lighting":{"mount_pitch":2}})
        c=save(job/"C.json",{"furniture_preferences":{"by_theme":{"conversation":{"purpose":"music"}}}})
        directory=Path(h.prepare(job,"visual_defect",b,c)["private_directory"])
        for name in "ABC":
            child=directory/name
            self.assertEqual({p.name for p in child.iterdir()},{"brief.md","design.json"})
            self.assertEqual(h.read(child/"design.json")["layout_seed"],123)
            (child/"recipe.json").write_bytes((job/"recipe.json").read_bytes())
        a=directory/"A"
        h.verify_probe_pair(a,directory/"B")
        h.verify_probe_pair(a,directory/"C")
        save(directory/"B/design.json",{"rooms":[]})
        with self.assertRaises(ValueError):
            h.verify_probe_pair(a,directory/"B")
        save(job/".maidesign/layout_seed.json",456)
        with self.assertRaises(ValueError):
            h.verify_probe_pair(a,directory/"C")
        with self.assertRaises(ValueError):
            h.clean(job)
        stray=directory/"other.txt"
        stray.touch()
        with self.assertRaises(ValueError):
            h.clean(directory)
        stray.unlink()
        h.clean(directory)
        self.assertFalse(directory.exists())
        self.assertEqual((job/"design.json").read_bytes(),original)

    def test_evidence_transition_and_rollback(self):
        (self.tmp/"EXPERIENCE.md").write_text("# Unit\n```json\n[]\n```\n",encoding="utf8")
        save(self.tmp/"routes.json",{"hotel":["酒店","service"]})
        row=lesson()
        def record():
            return h.record(save(self.tmp/"unit.json",row))
        with patch.object(h,"RULES",self.tmp), patch.object(h,"confirm_evidence"):
            record()
            row["status"]="verified"
            with self.assertRaises(ValueError):
                record()
            row["evidence"].append(evidence("task2","a"))
            with self.assertRaises(ValueError):
                record()
            row["evidence"][1]=evidence("task2","b")
            self.assertEqual(record()["status"],"verified")
            row["status"]="deprecated"
            self.assertEqual(record()["status"],"deprecated")
            row["status"]="verified"
            with self.assertRaises(ValueError):
                record()

    def test_record_needs_checked_metrics_and_every_review(self):
        row=lesson()
        with self.assertRaises(ValueError):
            h.confirm_evidence(row,None,None,False)
        data=dict(rechecked=True,blockers=[],building_type="hotel",base_hash="a"*64,
                  observations={r["slot"]:{} for r in row["evidence"][0]["reviews"]},
                  improvements=["/planes/0/uniformity"],
                  diff_metrics={"/planes/0/uniformity":{"before":.66,"after":.72}})
        with patch.object(h,"diff_metrics",return_value=data):
            h.confirm_evidence(row,"left","right",False)
            data["blockers"].append("regression")
            with self.assertRaises(ValueError):
                h.confirm_evidence(row,"left","right",True)
            data["blockers"].clear()
            data["observations"]["room-002"]={}
            with self.assertRaisesRegex(ValueError,"reviewed slot"):
                h.confirm_evidence(row,"left","right",False)
            del data["observations"]["room-002"]
            data["diff_metrics"]["/planes/0/uniformity"]["after"]=.69
            with self.assertRaisesRegex(ValueError,"unmatched"):
                h.confirm_evidence(row,"left","right",False)

    def test_no_missing_views_self_promotion_or_overflow(self):
        for change in [{"reviews":[]},{"checked":False},{"regression":True},
                       {"after":{"uniformity":.66},"reviews":[dict(slot=s,before="a",after="a")
                                                        for s in ("exterior","floor-01","room-001")]}]:
            row=lesson()
            row["evidence"][0].update(change)
            with self.assertRaises(ValueError):
                h.validate([row],{"hotel"})
        with self.assertRaisesRegex(ValueError,"cap"):
            h.validate([lesson()]*25,{"hotel"})
        with self.assertRaisesRegex(ValueError,"two new"):
            h.validate([dict(lesson(),id=str(i),symptom=str(i)) for i in range(3)],{"hotel"})

    def test_l0_pose_may_change_but_each_receipt_must_agree(self):
        a,b=metrics(),metrics()
        b["geometry"]["placement_sha256"]="b"*64
        self.assertTrue(h.compare(a,b)["blockers"])
        b["acceptance"]["space"]["geometry"]=copy.deepcopy(b["geometry"])
        self.assertFalse(h.compare(a,b)["blockers"])
        b["geometry"]["rules"]["sight"]="proxy"
        b["acceptance"]["space"]["geometry"]=copy.deepcopy(b["geometry"])
        self.assertIn("changed geometry rules",h.compare(a,b)["blockers"])

    def test_measurements_aligned_without_score_hacking(self):
        planes=[dict(area="b",y=4,v=1),dict(area="a",y=4,v=2)]
        self.assertEqual(h.numbers(dict(planes=planes)),h.numbers(dict(planes=planes[::-1])))
        a=metrics()
        b=copy.deepcopy(a)
        b["acceptance"]["planes"][0]["uniformity"]=.77
        b["acceptance"]["zones"][0]["scene"]["rating"]=92
        d=h.compare(a,b)
        self.assertFalse(d["blockers"])
        self.assertEqual(len(d["improvements"]),1)
        self.assertAlmostEqual(d["diff_metrics"][d["improvements"][0]]["diff"],.07)
        self.assertTrue(any(k.endswith("/rating") for k in d["diff_metrics"]))
        b["daylight"]["planes"][0]["retained"]=.8
        self.assertTrue(any("regression" in s for s in h.compare(a,b)["blockers"]))
        b["harness"]["policy_sha256"]="new"
        b["acceptance"]["zones"][0]["floor_pieces"]=2
        b["acceptance"]["planes"][0]["samples"]=11
        blockers=h.compare(a,b)["blockers"]
        for issue in ["policy_sha256","floor coverage","reduced light"]:
            self.assertTrue(any(issue in s for s in blockers))

    def test_wireframe_is_bound_to_the_baseline(self):
        job=self.job()
        source=save(job/"curves.json",{"schema":"svoxel.curves.v1"})
        b=save(job/"B.json",{"layout_seed":51})
        root=Path(h.prepare(job,"visual_defect",b,None)["private_directory"])
        for role in ("A","B"):
            (root/role/"recipe.json").write_bytes((job/"recipe.json").read_bytes())
            (root/role/"curves.json").write_bytes(source.read_bytes())
        h.verify_probe_pair(root/"A",root/"B")
        save(root/"B/curves.json",{})
        with self.assertRaisesRegex(ValueError,"changed wireframe"):
            h.verify_probe_pair(root/"A",root/"B")
        h.clean(root)
        a,b=metrics(),metrics()
        b["wireframe"]={"input":{"source":"curves.json","sha256":"different"}}
        self.assertIn("changed wireframe",h.compare(a,b)["blockers"])

    def test_diagnostics_never_authorize_delivery(self):
        a=metrics()
        b=copy.deepcopy(a)
        b["acceptance"]["zones"][0]["largest_unassigned_square"]=2
        files=[save(self.tmp/f"{i}.json",v) for i,v in enumerate((a,b))]
        raw=[p.read_bytes() for p in files]
        d=h.diff_metrics(*files)
        self.assertTrue(d["manual_review_required"] and d["blockers"])
        self.assertFalse(d["auto_merge"] or d["rechecked"])
        self.assertEqual(raw,[p.read_bytes() for p in files])


if __name__=="__main__":
    unittest.main()
