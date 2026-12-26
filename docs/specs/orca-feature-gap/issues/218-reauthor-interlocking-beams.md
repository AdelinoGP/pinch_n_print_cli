# 218 — Re-author interlocking beams (packet 52)

Type: task
Status: resolved
Assignee: —
Blocked by: 225 (resolved 2026-12-06: packet `orca-feature-gaps_60_prepass-slice-postprocess-seams` authored — awaits `/swarm` implementation) (ADR-0077 platform seams: `PrePass::SlicePostProcess` whole-print seam and sibling fill-bucket re-clip commit — 148 and 159 resolved)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P10, a dedicated ticket); seam updated by [148 — Rule the home of the slice-mutating passes](./148-rule-slice-mutating-pass-home.md) ([ADR-0077](../../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)).

Re-author `orca-feature-gaps_52`:

- Implement `com.core.interlocking-beams` as a **single whole-print core WASM module on `PrePass::SlicePostProcess`** (`slicer:prepass-slice-postprocess@1.0.0`, [ADR-0077](../../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)) — running as the last step of PrePass after `PrePass::PaintSegmentation`, `Support*`, and `SeamPlanning`. Neither a new public `InterlockingLatticeIR` nor a `LayerPreparation::prepare_print` opaque-byte split is needed because the stage is already whole-print.
- Drop the dead `LightningTreeIR` / `lightning_tree_ir` citations and the retired Tier-2 `Layer::SlicePostProcess` citations.
- Rename `mmu_segmented_region_interlocking_beam` to canonical
  `interlocking_beam` / `interlocking_depth`.
- Rely on ADR-0077's `PrePass::SlicePostProcess` host commit rule (re-clipping object-level `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, and `internal_solid_fill` onto updated sibling regions and syncing `infill_areas = polygons`), and test `interlocking_boundary_avoidance = 0` to prove solid/bridge fill is preserved across transferred beam teeth.
- Re-derive ADR (none expected beyond ADR-0077 unless a new deviation arises) and DEV IDs from disk at authoring time.

Drift: [158 asset](./158-asset-packet-drift-triage.md), row 52.

## Answer

Re-authored [`orca-feature-gaps_52_interlocking-beams-slice-postprocess`](../../../spec_packets/orca-feature-gaps_52_interlocking-beams-slice-postprocess/packet.spec.md) into the modern two-file layout (`packet.spec.md` + `implementation-plan.md`), removing the superseded legacy files (`requirements.md`, `design.md`, `task-map.md`).

### Key changes from legacy draft

1. **ADR-0077 seam update (`PrePass::SlicePostProcess`).** Replaced the retired Tier-2 `Layer::SlicePostProcess` + invented `PrePass::InterlockingLattice` + new `InterlockingLatticeIR` + deleted `LightningTreeIR` design with a **single whole-print core WASM module** `com.core.interlocking-beams` on `PrePass::SlicePostProcess` (`slicer:prepass-slice-postprocess@1.0.0`, `SharedPathPolicy::SoftOrdered`). Neither a new IR/WIT record nor a `LayerPreparation::prepare_print` opaque-byte split is needed.
2. **Zero new typed `ResolvedConfig` fields.** Only `interlocking_beam` stays a typed `ResolvedConfig` field (renamed from PnP-invented `mmu_segmented_region_interlocking_beam`, retaining `omit_from_config_block: true`, co-declared in `interlocking-beams.toml` **without `default =`** to avoid `RegistryWarning::ModuleDefaultForHostKey`). The other five keys (`interlocking_beam_width`, `interlocking_beam_layer_count`, `interlocking_depth`, `interlocking_orientation`, `interlocking_boundary_avoidance`) live as manifest `[config.schema]` extension keys.
3. **Clarified `mmu_segmented_region_interlocking_depth`.** Verified directly in `OrcaSlicerDocumented/src/libslic3r/PrintConfig.{cpp,hpp}` that both `mmu_segmented_region_max_width` and `mmu_segmented_region_interlocking_depth` are real canonical OrcaSlicer keys and stay **untouched**. Only `mmu_segmented_region_interlocking_beam` is PnP-invented and renamed to `interlocking_beam`.
4. **Live rename blast radius re-derived (14 occurrences across 7 files, not 9 across 3).** Includes `crates/slicer-ir/src/resolved_config.rs` (`cli` row, `to_config_map` comment, `omit_from_config_block_is_marked_on_exactly_the_five_keys`), `crates/slicer-ir/tests/resolved_config_eq_hash_cover_tdd.rs`, `crates/slicer-ir/tests/property_ir.rs`, `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs` (keeping `LegacyResolvedConfig.mmu_segmented_region_interlocking_beam` frozen for positional postcard decode, mapping it to `interlocking_beam`), `crates/slicer-config/tests/resolved_config_view_tdd.rs`, `crates/slicer-core/src/algos/paint_segmentation/mod.rs`, and `crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs`.
5. **Two canonical oracle-arithmetic bugs fixed (Authoring Rule 8).** Reading `OrcaSlicerDocumented/src/libslic3r/Feature/Interlocking/VoxelUtils.{cpp,hpp}` and `InterlockingGenerator.{hpp,cpp}` directly caught:
   - `DilationKernel` uses half-open `[-(k/2), k - k/2)`: `(2,2,2)` `Prism` yields **6** cells (not 15), `(3,3,3)` `Prism` yields **15** cells.
   - `VoxelUtils::toGridCoord` computes `coord / cell_size_[dim] - (coord < 0)`: for `size = 100`, `-100` evaluates to **`-2`** (not `-1`).
   - Also documented Phase 1 `(x, y)` swap CCW→CW winding restoration, direct vertical-scanline dot walk replacing `spreadDotsArea`, `ignored_gap_ = 100u` → `1` PnP unit, and `rounding_errors = 5` nm → `1` PnP unit where non-zero.
6. **Fill-bucket preservation AC (`interlocking_boundary_avoidance = 0`).** Added **AC-17** exercising real `interlocking-beams.wasm` via `execute_prepass` and proving ADR-0077 Decision 6's `apply_slice_mutator_output` re-clip transfers and conserves `top_solid_fill`, `bottom_solid_fill`, `bridge_areas`, and `internal_solid_fill` across interdigitated sibling regions and sets `infill_areas == polygons`.
7. **Ledger facts & Rule 8/9 compliance.** Dropped colliding legacy reservations (`DEV-199`, `ADR-0064`), instructed re-derivation of `DEV-###` / `ADR-####` from disk at write time, added a 7-case `orca-slicer.exe` live differential plan (`D-1`–`D-7`) for `/swarm` closure, and kept `docs/22_test_quality.md` compliance across all ACs (AC-1–AC-19, AC-N1–AC-N5).

### Note on `map.md` & follow-up ticket drafts

Per concurrency rules, `map.md` was not edited and no new numbered issue files were created; both the exact `map.md` update snippet and Rule 9 follow-up/deferral ticket drafts (per-object `config-view` on `slicer:prepass-slice-postprocess@1.0.0`, `filament_map` physical extruder pairing linked to packet 54 / ticket 171, and optional post-interlock seam planning note) are returned in the coordinator handback.
