// Optional independent check. Install Ajv 8 externally, then pass structure and run directories.
const Ajv = require("ajv/dist/2020");
const assert = require("node:assert/strict");
const {readFileSync} = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const ajv = new Ajv({strict: false,allErrors:true});
const [input,result] = process.argv.slice(2);
const read = f=>JSON.parse(readFileSync(f,"utf8"));
const contract = name => read(path.join(__dirname,"..","contract",name+".schema.json"));
const validators = Object.fromEntries(["structure_manifest","interior_plan","lighting_plan","patch"].map(k=>[k,ajv.compile(contract(k))]));
const manifest=read(path.join(input,"structure_manifest.json"));
const checked=(name,doc)=>{
    const test=validators[name];
    assert(test(doc),JSON.stringify(test.errors));
    assert.equal(doc.base_hash,manifest.base_hash);assert.equal(doc.build_id,manifest.build_id);
    return doc;
};
checked("structure_manifest",manifest);
const seen=new Set();
for (const stage of ["interior","lighting"]){
    checked(stage+"_plan",read(path.join(result,stage,stage+"_plan.json")));
    const p=checked("patch",read(path.join(result,stage,stage+".patch.json")));
    assert.equal(p.owner,stage);
    for(const op of p.operations){
        const id=op.position.join();
        assert(!seen.has(id));seen.add(id);
        const a=manifest.anchors.find(x=>x.anchor_id===op.anchor_id);
        assert(a);assert.deepEqual(a.position.map((v,i)=>v+op.metadata.offset[i]),op.position);
        for (const vol of [...manifest.openings,...manifest.protected_regions]){
            assert(!op.position.every((v,i)=>v>=vol.bounds[i] && v<=vol.bounds[i+3]));
        }
    }
}
const final=read(path.join(result,"final_manifest.json"));
const interiorAudit=read(path.join(result,"interior/interior_audit.json"));
const lightingAudit=read(path.join(result,"lighting/lighting_audit.json"));
const finalAudit=read(path.join(result,"final_audit.json"));
assert.equal(finalAudit.gates.geometry_consistent,true);
assert.equal(finalAudit.geometry.schema,"maidesign.geometry.v1");
assert.match(finalAudit.geometry.placement_sha256,/^[0-9a-f]{64}$/);
for (const stage of [interiorAudit,lightingAudit]){
    assert.equal(stage.base_hash,manifest.base_hash);
    assert.deepEqual(stage.geometry,finalAudit.geometry);
}
const ops=read(path.join(result,"interior/interior.patch.json")).operations;
assert.equal(finalAudit.geometry.reserved_cells,ops.length);
assert.equal(crypto.createHash("sha256").update(readFileSync(path.join(result,"final.schem"))).digest("hex"),final.final_sha256);
const samples=read(path.join(result,"lighting/illuminance.json")).samples;
const cfg=read(path.join(result,"design.json")).lighting;
const index=new Map(samples.map(([x,y,z,e])=>[[x,y,z].join(),e]));
assert.equal(index.size,samples.length);
for(const [,,,e] of samples){assert(e>=cfg.min && e<=cfg.max)}
const plan=read(path.join(result,"interior/interior_plan.json"));
for(const {bounds:b} of [...plan.rooms,...plan.furniture_zones]){
    for (const h of cfg.heights){
        const y=b[1]+h-1;
        const points=samples.filter(([x,j,z])=>y===j && x>=b[0]&&x<=b[3]&&z>=b[2]&&z<=b[5]);
        assert(points.length>0);
        const values=points.map(t=>t[3]);
        assert(Math.min(...values)*values.length >= cfg.min_uniformity*values.reduce((a,b)=>a+b,0)-1e-8);
        for(const [x,,z,e] of points){
            const r=index.get([b[0]+b[3]-x,y,b[2]+b[5]-z].join());
            if(r!==undefined)assert(Math.abs(e-r)<=cfg.symmetry_tolerance);
            for(const [a,c] of [[x+1,z],[x,z+1]]){
                const v=index.get([a,y,c].join());
                if(a<=b[3]&&c<=b[5]&&v!==undefined)assert(Math.abs(e-v)<=cfg.max_step);
            }
        }
    }
}
console.log("PASS", manifest.build_id,"5 v1 files,",seen.size,"unique writes,",samples.length,"illumination samples");
