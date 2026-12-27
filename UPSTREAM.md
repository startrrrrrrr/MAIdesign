# Source provenance

MAIdesign 0.3.0 is a local implementation on top of [startrrrrrrr/MAIdesign at cead873](https://github.com/startrrrrrrr/MAIdesign/tree/cead873f965f4dc13f9e57c97f67f49534722239). At checkout, this commit contained only the placeholder README. No released implementation was present in that repository.

The matching structure producer is [SVoxel at fafb0f572dc74413802ec3668d4efd3cd31886f5](https://github.com/startrrrrrrr/SVoxel/tree/fafb0f572dc74413802ec3668d4efd3cd31886f5). Its structure schema matches the supplied Svoxel contract v1 byte for byte. Its structure stage remains separate.

| MAIdesign file | SVoxel source and adaptations |
|---|---|
| src/base.rs | src/contract.rs, v1 canonicalization and base hash |
| src/digest.rs | src/base_atlas.rs, digest routines |
| src/codecs.rs | crates/svoxel-io/src/codecs.rs, Sponge VarInt routines |
| src/io_guard.rs | crates/svoxel-io/src/io_guard.rs, NBT limits and bounded I/O |
| src/nbt.rs | src/import_world/nbt.rs and src/export_mca/mod.rs, standalone reader and writer with sorted compounds, strict strings, retention of original tags and rejection of duplicate keys |
| src/schem.rs | Implements the Sponge v3 frame and Y-Z-X order used by src/export_mca/schematics.rs, preserves original Offset and existing entities |

Original SVoxel components are copyright their contributors. The adapted engine is distributed under AGPL-3.0-or-later. See LICENSE and LICENSE-EXCEPTIONS.md. The contract directory contains the four schemas, README and specification from the user-supplied svoxel_contract_v1.zip. No upstream web UI, renderer or service is required.

The Immersive Furniture adapter uses the placement conventions and cache format supported by the local Ouranix-fix implementation. All 33 models in the public build are generated from the original geometry in scripts/native_furniture.py. The release builder never uses a game installation or personal model cache. No third-party mod JAR is bundled.

Version 0.3.0 adds full-room model compositions in src/furniture.rs, a pinned catalog in src/collection.json and model/proxy verification in src/media.rs. The portable builds include SVoxel as a separate program. Its source is packaged under source/SVoxel with its own license and notices.
