# 217 — Re-author shell-classification prepass and slice compensation (packets 45, 48(b), 43, 49+51, 50)

Type: task
Status: resolved
Assignee: design-subagent
Blocked by: — (unblocked after `orca-feature-gaps_60_prepass-slice-postprocess-seams` landed on `master`)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P9); slice-mutator placement updated by [148 — Rule the home of the slice-mutating passes](./148-rule-slice-mutating-pass-home.md) ([ADR-0077](../../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md)).

- **Split `_45`.**
  - Vertical shells + `extra_solid_infills` are prepass-only.
  - `infill_combination` needs a new `SlicedRegion` field, WIT and a
    `SliceIR` bump. Propagate it to every sparse holder, not only
    rectilinear.
- **`_48(b)`.** Counterbore hole bridging. Re-derive it against canonical
  `PerimeterGenerator::process_no_bridge` and against
  `classify_unsupported_bridge_areas` in its post-225 home
  (`PrePass::ShellClassification`). `bridge_angle` is handled in ticket 221.
- **`_43`, `_49` merged with `_51`, and `_50` — three core WASM modules on `PrePass::SliceTransform` (ADR-0077), NOT host built-ins and NOT Tier-2 `Layer::SlicePostProcess`.**
  - `com.core.conical-overhang` (`_43`): whole-print module on `PrePass::SliceTransform` (`slicer:prepass-slice-postprocess@1.0.0`).
  - `com.core.slice-compensation` (`_49` + `_51` coupled): whole-print module on `PrePass::SliceTransform`, soft-ordered `after = ["com.core.conical-overhang"]`. Merges XY contour/hole compensation and elephant-foot compensation into one coupled pass as canonical `PrintObject::slice_volumes` does, writing EFC-shrunk printable polygons alongside the ADR-0077 un-EFC reference footprint (`lslices_elfoot_uncompensated`) on EFC-compensated layers.
  - `com.core.polyhole` (`_50`): whole-print module on `PrePass::SliceTransform`, soft-ordered `after = ["com.core.slice-compensation"]`. Updates both printable polygons and the un-EFC reference footprint (matching canonical `PrintObject::_transform_hole_to_polyholes`).
  - Use `RegionMapIR::config_for` / module-scoped config views for per-object/per-region keys, not global raw reads.
- Use per-object wording on `ConfigScope::Object` / `resolve_scope_stack`
  / `denied_scopes`.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 43, 45 and
48–51, plus S13.

## Answer

Re-authored all six legacy draft packets (`orca-feature-gaps_{43,45,48,49,50,51}_*`) into the modern two-file layout (`packet.spec.md` + `implementation-plan.md`), removed superseded legacy files (`design.md`, `requirements.md`, `task-map.md`) inside those six directories, grounded every symbol and path against HEAD (post-`orca-feature-gaps_60_prepass-slice-postprocess-seams`), and re-verified canonical arithmetic/defaults against `OrcaSlicerDocumented` (cited by file + function only, never line numbers).

### Packet outcomes

1. **`orca-feature-gaps_43_conical-overhang-slice-prepass` (`draft`)** — Core WASM module `com.core.conical-overhang` (`modules/core-modules/conical-overhang/`) on `PrePass::SliceTransform` (`priority = 100`, ungated kernel `crates/slicer-core/src/algos/conical_overhang.rs`). Declares 3 P71 keys (`make_overhang_printable`, `make_overhang_printable_angle`, `make_overhang_printable_hole_size`; zero padding twins, zero declaration-only keys). Corrects legacy offset prose to canonical negative upper-layer inset `-tan(angle) * layer_height` (`PrintObject::apply_conical_overhang`, `PrintObjectSlice.cpp`). **Shared platform gap surfaced:** `slicer:prepass-slice-postprocess@1.0.0`'s `slice-postprocess-view` currently exposes only `regions: func() -> list<slice-region>;` with a single global `config-view`; Step 1 adds additive `region-config: func(key: region-key) -> option<config-view>;` backed by `RegionMapIR::config_for` (`ConfigScope::Object` / `resolve_scope_stack` / `denied_scopes`), reused by `_49` and `_50`.
2. **`orca-feature-gaps_45_object-level-shell-infill-planning` (`draft`)** — Split into **Half A** (prepass-only, zero IR/WIT bump: `ensure_vertical_shell_thickness`, `extra_solid_infills` matching `check_layer_id_pattern` in `utils.cpp`) and **Half B** (additive `#[serde(default)]` `SlicedRegion` fields + `SliceIR` minor bump above `4.11.0` + `slice-region-view` WIT accessor + propagation to every sparse `Layer::Infill` holder: `rectilinear-infill`, `gyroid-infill`, `lightning-infill`, plus `wave-overhangs` audit). All 4 keys live in `HOST_RUNTIME_KEYS` + `extensions` (no typed `ResolvedConfig` postcard churn, S8). Zero padding twins, zero declaration-only keys.
3. **`orca-feature-gaps_48_bridge-angle-counterbore-classic-perimeters` (`draft`)** — Scoped strictly to `_48(b)` `counterbore_hole_bridging` (`HOST_RUNTIME_KEYS`, canonical default `"none"`, zero padding twins, zero declaration-only keys). `_48(a)` (`bridge_angle` + deleting `("bridge_angle", "0")` padding twin) stays on ticket [221](./221-direct-config-and-surface-keys.md). Re-derived against `PerimeterGenerator::process_no_bridge` (`PerimeterGenerator.cpp`) and placed inside `commit_shell_classification_builtin` immediately after packet 60's relocated `classify_unsupported_bridges_in_slices`, reading `SliceIR::object_reference_footprint` as `lower_slices`.
4. **`orca-feature-gaps_49_elefant-foot-slice-postprocess` (`draft`, absorbs `_51`)** — Coupled core WASM module `com.core.slice-compensation` (`modules/core-modules/slice-compensation/`) on `PrePass::SliceTransform`, soft-ordered `after = ["com.core.conical-overhang"]`, `priority = 200`. Ungated kernels `crates/slicer-core/src/algos/{elephant_foot,xy_size_compensation}.rs`. Declares all 4 P86+P88 keys (`elefant_foot_compensation`, `elefant_foot_compensation_layers`, `xy_contour_compensation`, `xy_hole_compensation`) and **deletes all 4 `ORCA_CONFIG_PADDING` twins** in `crates/slicer-gcode/src/serialize.rs` (S4 canary). Writes post-XY, pre-EFC footprints via `set_uncompensated_polygons` (`SlicedRegion.uncompensated_polygons`, ADR-0077) alongside EFC-shrunk printable polygons; excludes `MODIFIER_FOOTPRINT_REGION_ID` (`crates/slicer-ir/src/region_id.rs`).
5. **`orca-feature-gaps_50_polyhole-slice-prepass` (`draft`)** — Core WASM module `com.core.polyhole` (`modules/core-modules/polyhole/`) on `PrePass::SliceTransform`, soft-ordered `after = ["com.core.slice-compensation"]`, `priority = 300`, ungated kernel `crates/slicer-core/src/algos/polyhole.rs`. Declares 3 P87 queue keys + supporting non-queue key `hole_to_polyhole_max_edges` and **deletes both existing `ORCA_CONFIG_PADDING` twins** (`hole_to_polyhole`, `hole_to_polyhole_twisted`) in `crates/slicer-gcode/src/serialize.rs` (correcting the legacy draft's false claim that none existed). Updates **both** `polygons` and `uncompensated_polygons` when present (ADR-0077 Decision 4; canonical `_transform_hole_to_polyholes` in `PrintObject.cpp`).
6. **`orca-feature-gaps_51_xy-size-compensation-slice-prepass` (`superseded`)** — Two-file supersession record with `superseded_by: orca-feature-gaps_49_elefant-foot-slice-postprocess`.

### Verification & gate compliance

- All 6 directories hold exactly `packet.spec.md` + `implementation-plan.md` (zero legacy files remain).
- Zero declaration-only keys across all 5 active packets (Authoring Rule 1).
- All `ORCA_CONFIG_PADDING` twins re-derived against `crates/slicer-gcode/src/serialize.rs` (7 twins total: 4 deleted by `_49`, 2 deleted by `_50`, 1 stays with ticket 221 for `bridge_angle`).
- No `DEV-###` IDs frozen (every packet instructs re-deriving `max(DEV-*)` at implementation time).
- Every active packet includes a Rule 8 live differential plan against `orca-slicer.exe`, `docs/22_test_quality.md`-compliant ACs, non-zero pass-count guards, and verified in-tree crate-qualified symbols/paths.
- Follow-up / deferral ticket drafts and `map.md` update snippet were returned to the coordinator (no `map.md` edit, no new issue files created, no Rust edits, no git staging/commit).
