# Svoxel Architecture Pipeline Contract v1

## 1. Purpose

This contract defines the boundary between the structure generator and the finishing tools.
The structure stage produces a stable architectural shell and semantic metadata. The interior and lighting stages consume that snapshot and submit scoped patches. The compose stage applies accepted patches and creates the final export.

The contract applies to Minecraft building generation and uses integer block coordinates.

## 2. Artifacts

A completed structure stage must produce all three artifacts below.

```text
structure.schem
structure_manifest.json
structure_audit.json
```

An interior stage produces:

```text
interior_plan.json
interior.patch.json
interior_audit.json
```

A lighting stage produces:

```text
lighting_plan.json
lighting.patch.json
lighting_audit.json
```

The compose stage produces:

```text
final.schem
final_manifest.json
final_audit.json
```

A `.schem` file without its manifest is not a valid pipeline input.

## 3. Ownership

| Namespace | Owner | Allowed writes |
|---|---|---|
| `structure.*` | Structure tool | terrain contact, foundations, frame, walls, columns, floors, roof, openings, structural stairs, courtyard boundaries |
| `interior.*` | Interior tool | rooms, partitions, furniture, circulation details, interior finishes |
| `lighting.*` | Lighting tool | fixtures, light blocks, lighting metadata, light coverage data |
| `core.*` | Shared core | coordinate conversion, palette resolution, export, patch application, common audit |

The structure tool must not write furniture or light fixtures. The interior and lighting tools must not rewrite protected structural regions.

## 4. Structural invariants

A structure snapshot is accepted only when all of these conditions hold.

1. Every structural part has a stable `part_id` and bounding box.
2. Every door and window opening is declared in `openings`.
3. Every downstream insertion point is declared in `anchors`.
4. Every protected shell region is declared in `protected_regions`.
5. `base_hash` is computed from the exact `structure.schem` bytes and the canonical manifest payload.
6. The structure audit has no blocking defect.
7. The structure can be deterministically replayed using the same seed and version.

## 5. Coordinate rules

- Coordinates are integer block coordinates.
- The origin is the structure snapshot origin.
- Bounds are inclusive and use `[x0, y0, z0, x1, y1, z1]`.
- `mc_version` is mandatory.
- A patch may only target coordinates inside the declared structure bounds or an explicitly declared extension region.
- Tools must not silently convert between coordinate systems.

## 6. Structure manifest

The canonical manifest shape is defined by `structure_manifest.schema.json`.

Required top-level fields are:

```text
schema
build_id
mc_version
seed
origin
bounds
base_hash
parts
openings
anchors
reserved_volumes
protected_regions
palette
audit_ref
```

### Parts

A part represents a named architectural component such as a foundation, wall, roof, column or stairwell.

Each part requires:

```text
part_id
kind
bounds
owner
material_tags
```

### Openings

An opening represents a traversable or visible void in the shell.

Examples include:

```text
door
window
arch
ventilation
stairwell
```

Each opening requires a volume, a kind and a connection target when applicable.

### Anchors

Anchors are stable interface points for later stages.

Recommended anchor kinds include:

```text
door_entry
window_mount
stair_entry
room_entry
fixture_mount
furniture_zone
```

## 7. Patch rules

All interior and lighting changes use `svoxel.patch.v1`.

A patch must include:

```text
schema
patch_id
build_id
base_hash
owner
operations
preconditions
conflict_policy
```

The default conflict policy is `fail`.

A patch is rejected when:

- `base_hash` does not match the current structure snapshot
- an operation touches a protected region
- an operation violates a precondition
- two operations from different owners write the same cell
- a target region is outside the declared bounds

The patch engine must report conflicts with coordinates, owning namespace and operation index.

## 8. Operation ownership

### Structure operations

Allowed examples:

```text
place_foundation
place_frame
place_wall
place_column
place_floor
place_roof
carve_opening
place_structural_stair
place_courtyard_boundary
```

### Interior operations

Allowed examples:

```text
create_room
place_partition
place_furniture
place_floor_finish
place_wall_finish
place_interior_stair_detail
```

### Lighting operations

Allowed examples:

```text
place_fixture
place_light_block
set_light_profile
reserve_light_mount
compute_coverage
```

## 9. Audit gates

### Structure gate

Required checks:

```text
support
floating_blocks
roof_enclosure
opening_clearance
entry_connectivity
structural_connectivity
protected_shell
material_policy
```

### Interior gate

Required checks:

```text
room_connectivity
headroom
furniture_collision
door_clearance
window_clearance
path_continuity
shell_integrity
```

### Lighting gate

Required checks:

```text
fixture_support
floating_fixture
dark_zone
overexposure
fixture_collision
window_obstruction
light_budget
```

### Compose gate

Required checks:

```text
base_hash_match
patch_conflicts
deterministic_replay
final_structure_audit
final_interior_audit
final_lighting_audit
```

## 10. Recommended commands

```bash
svoxel structure generate building.json --out build/structure
svoxel structure audit --input build/structure
svoxel finish interior generate --structure build/structure --out build/interior
svoxel finish lighting generate --structure build/structure --interior build/interior --out build/lighting
svoxel compose --base build/structure/structure.schem --patch build/interior/interior.patch.json --patch build/lighting/lighting.patch.json --out build/final.schem
```

A compatibility wrapper may run all stages:

```bash
svoxel full generate building.json --out build/final
```

The wrapper must preserve the same artifact boundaries and audit results as the individual commands.

## 11. Versioning

- `schema` changes require a new major contract version.
- Additive optional fields may be added within v1.
- Existing fields must retain their meaning within v1.
- `build_id`, `seed`, `mc_version`, tool version and base hash must be recorded in every stage output.
- A stage must not consume a newer major schema than it declares support for.

## 12. Migration rule

The existing combined generator should remain available while this contract is introduced.
Migration should add `structure_only` first, emit the manifest second, move furniture and light writes into patches third, add stage audits fourth and remove old direct writes only after golden replay samples pass.
