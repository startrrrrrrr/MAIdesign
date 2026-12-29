# Svoxel Contract v1

Human-readable contract: `CONTRACT.md`

Machine-readable schemas:

- `structure_manifest.schema.json`
- `patch.schema.json`
- `interior_plan.schema.json`
- `lighting_plan.schema.json`

The contract separates structure generation from interior and lighting passes while keeping a shared coordinate, hash, anchor and patch model.

SVoxel 1.0.0 also provides `curves.schema.json` for optional exterior linework. Its input is separate from the four v1 contracts above. See DOT.md for the audit sequence.
