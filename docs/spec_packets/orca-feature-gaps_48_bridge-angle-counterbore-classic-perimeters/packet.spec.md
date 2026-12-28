---
packet: orca-feature-gaps_48_bridge-angle-counterbore-classic-perimeters
status: implemented
legacy_id: 302-bridge-angle-counterbore-classic-perimeters (P77)
backlog_source: docs/specs/orca-feature-gap/issues/84-author-packet-p77-quality-bridging-classic-perimeters.md
reauthored_by: docs/specs/orca-feature-gap/issues/217-reauthor-shell-prepass-and-slice-compensation.md
---

# Counterbore hole bridging (`_48(b)`, `PrePass::ShellClassification`)

## Goal

Implement `counterbore_hole_bridging` (`none` / `partiallybridge` / `sacrificiallayer`, canonical default `"none"`) inside `PrePass::ShellClassification` (`commit_shell_classification_builtin`, `crates/slicer-runtime/src/slice_postprocess_prepass.rs`), immediately after packet 60's relocated `classify_unsupported_bridges_in_slices`, matching canonical `PerimeterGenerator::process_no_bridge` (`PerimeterGenerator.cpp`) for hole-bearing unsupported spans with zero declaration-only keys and byte-identical default output.

**Split note (`_48(a)` removed):** `bridge_angle` (including deletion of its `("bridge_angle", "0")` twin in `crates/slicer-gcode/src/serialize.rs`'s `ORCA_CONFIG_PADDING`) is **out of scope here** and owned by direct ticket [221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md).

## Why

1. **Legacy draft drifted badly.** Legacy draft `302` cited vanished symbols (`assemble_bridge_areas`, `gate_bridge_areas_by_unsupported_span`, `angle_override`), wrongly claimed `bridge_angle` had no padding twin, proposed new typed `ResolvedConfig` fields (frozen postcard churn, S8), and reserved taken `DEV-193`. Today `classify_unsupported_bridges_in_slices` lives at the top of `PrePass::ShellClassification` (packet 60, D3), and `determine_bridging_angle` (`crates/slicer-core/src/algos/bridge_over_infill.rs`) already accepts `inputs.override_deg` for ticket 221.
2. **Accurate canonical grounding required.** Reading `PerimeterGenerator::process_no_bridge` (`PerimeterGenerator.cpp`) clarifies that counterbore bridging is **not** simply "add unsupported hole interiors to `bridge_areas`":
   - In `sacrificiallayer` (`chbFilled`), canonical filters convex, bridgeable unsupported islands, expands by `perimeter_spacing + bridge_anchor_offset` clamped to `last`, erases only holes whose wall (`ext_perimeter_width / 2` around the hole contour, clipped to `expol`) has **zero** overlap with `lower_slices`, and carves inner islands back out as holes.
   - In `partiallybridge` (`chbBridges`), canonical builds a mask from simplified `BridgeDetector` coverage (`opening_ex(..., ext_perimeter_width)`), constrains anchor overlap to `bridge_anchor_offset = min(BRIDGE_INFILL_MARGIN, perimeter_spacing, ext_perimeter_width)`, and trims narrow hole-side wall contact via `opening_ex(..., bridge_anchor_offset)`.
   - Crucially, `lower_slices` in this tree after packet 60 is `SliceIR::object_reference_footprint` (`crates/slicer-ir/src/slice_ir.rs`), so elephant-foot compensation never creates fake counterbore triggers on layer 1.
3. **Rule 4 & S8.** `counterbore_hole_bridging` is a single scalar enum branching inside one host prepass seam (`HOST_RUNTIME_KEYS` + `extensions`, `ConfigScope::Object` / `resolve_scope_stack`), not cross-module algorithm selection — no new claim or holder is needed.

## Scope

- In:
  - `counterbore_hole_bridging` (`string` enum: `"none"`, `"partiallybridge"`, `"sacrificiallayer"`, default `"none"`) declared in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), resolved per region via `RegionMapIR::config_for` (`ConfigScope::Object` / `resolve_scope_stack`).
  - Pure ungated (or `host-algos` if reusing `prepass_slice` helpers) counterbore classification pass called inside `commit_shell_classification_builtin` (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`) strictly after `classify_unsupported_bridges_in_slices` and before `update_external_bridge_orientation` and `gate_internal_bridge_sites`.
  - Updates `region.bridge_areas` (and `region.is_bridge` where non-empty) while preserving the five-way partition invariant (disjoint from solid fills at `region_partition`).
- Out:
  - `bridge_angle` and `relative_bridge_angle` and deleting `("bridge_angle", "0")` from `ORCA_CONFIG_PADDING` — owned by ticket [221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md).
  - `ORCA_CONFIG_PADDING` edits in this packet: verified `counterbore_hole_bridging` has **no** padding twin in `crates/slicer-gcode/src/serialize.rs`.
  - Canonical `PrintObject::detect_surfaces_type`'s `chbFilled` slice-union treatment (counting sacrificial fill as solid support for layers above) and `Layer::make_perimeters`'s `chbFilled` extra-fill recovery — explicit Rule 9 deferrals recorded below and drafted as follow-up ticket material in the ticket 217 closure reply.

## Key Disposition Table

| Key | Type | Canonical default | Scope | Decision point | Padding twin | Disposition |
|---|---|---|---|---|---|---|
| `counterbore_hole_bridging` | `string` (enum) | `"none"` | `ConfigScope::Object` / region | `process_no_bridge`-equivalent stage in `commit_shell_classification_builtin` (immediately after `classify_unsupported_bridges_in_slices`) | none | wired |

**Declaration-only keys: 0.** `bridge_angle` is not counted in this packet (owned by ticket 221).

## Depends on

- [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) (`status: implemented`): places `classify_unsupported_bridges_in_slices` at the top of `commit_shell_classification_builtin` and provides `SliceIR::object_reference_footprint`.
- Soft coordination: ticket [221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md) (`bridge_angle` override runs in `update_external_bridge_orientation` / `determine_bridging_angle` right after this stage).

## Design notes

### D1. Placement inside `commit_shell_classification_builtin`

Current sequence (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`):
1. `classify_unsupported_bridges_in_slices(&mut new_vec, Some(region_map.as_ref()))` (packet 60, D3)
2. **[NEW]** Counterbore hole bridging pass (reads `region.polygons` + previous layer's `SliceIR::object_reference_footprint`, mutates `region.bridge_areas` / `region.is_bridge` — and for `chbFilled`, records hole-filled sacrificial areas for `region.polygons` / `infill_areas`? Wait: keep `region.polygons` intact unless needed for perimeter suppression, and document clearly!)
3. Pass 1 & Pass 2 shell classification (`resolve_shell_counts`, `resolve_opening_params`, `compute_region_updates`)
4. `convert_small_sparse_islands`
5. `update_external_bridge_orientation` (picks up orientation on authored counterbore bridge areas automatically!)
6. `gate_internal_bridge_sites`

Verify in Step 0 whether unsupported hole interiors on a stepped-hole fixture are **already** absent from `region.bridge_areas` (expected: `region.polygons` has a hole, so `current - lower` does not cover the hole interior; only the unsupported rim around the hole is in `region.bridge_areas`!). That confirms `sacrificiallayer` genuinely bridges the hole interior rather than duplicating existing `classify_unsupported_bridge_areas` output.

### D2. Mode semantics (canonical `PerimeterGenerator::process_no_bridge`)

Oracle: `PerimeterGenerator::process_no_bridge` (`OrcaSlicerDocumented/src/libslic3r/PerimeterGenerator.cpp`).

- Shared constants (check `BRIDGE_INFILL_MARGIN` in `OrcaSlicerDocumented` at Step 0; convert via `slicer_ir::mm_to_units()`):
  - `bridge_anchor_offset = min(BRIDGE_INFILL_MARGIN, perimeter_spacing, ext_perimeter_width)`
  - `ext_perimeter_width` resolved via `resolve_external_perimeter_width_mm` (`crates/slicer-core/src/algos/prepass_slice.rs`)
  - `lower_slices = previous_slice.object_reference_footprint(&region.object_id)` (never raw post-EFC `region.polygons`)
- Gate: skip if `mode == "none"`, `lower_slices` is empty, `unsupported = diff_ex(surface, lower_slices)` opened by `perimeter_spacing` is empty, `surface.holes` is empty, or bridgeable detector coverage (`bridgeable`) is empty.
- **`sacrificiallayer` (`chbFilled`):**
  1. Shrink `unsupported_filtered` by `-perimeter_spacing`. Keep islands that are convex after `simplify(perimeter_spacing)`, intersect `bridgeable`, and whose grown contour stays inside `last ∪ offset(bridgeable, ...)`.
  2. Restore by `+(perimeter_spacing + bridge_anchor_offset)` and intersect with `last`.
  3. For each hole in `expol`: build `hole_wall_area = diff_ex(offset(hole, ext_perimeter_width / 2), hole) ∩ expol`. If non-empty and `hole_wall_area ∩ lower_slices` is empty (hole wall is unsupported), **erase the hole** so the sacrificial bridge layer spans straight across it; otherwise keep the hole (already supported).
  4. Re-carve any inner sibling surface inside `expol` (offset `-bridged_infill_margin - perimeter_spacing`, `+perimeter_spacing`) back as a hole.
  5. Union resulting sacrificial spans into `region.bridge_areas` (setting `region.is_bridge = true`).
- **`partiallybridge` (`chbBridges`):**
  1. Derive `remaining = diff_ex(last, unsupported_filtered)`.
  2. Simplify `bridgeable` by `perimeter_spacing`, open by `ext_perimeter_width`, regularize against `remaining` (grow/shrink by `perimeter_spacing`, subtract `remaining`, open by `ext_perimeter_width / 2`, restore by `perimeter_spacing`).
  3. Prevent deep intrusion into supported material: subtract `offset(remaining, -bridge_anchor_offset)`.
  4. Add anchor band `remaining ∩ offset(unsupported_filtered, bridge_anchor_offset)` and open by `bridge_anchor_offset` to drop narrow hole-side wall contact.
  5. Union resulting partial spans into `region.bridge_areas` (setting `region.is_bridge = true`), leaving unsupported hole interiors open.
- **Orientation:** when `bridge_angle` (ticket 221) is wired, `update_external_bridge_orientation` / `determine_bridging_angle` applies it automatically to all `region.bridge_areas`, including counterbore spans.
- **Unknown enum spelling:** rejected strictly at config validation (`resolve_scope_stack` / `validate_extension`), or if exercising the prepass directly on an unvalidated map, falls back to `"none"` with zero mutation (reconcile against current `HOST_RUNTIME_KEYS` enum validation convention at Step 0; never silently invent a new mode).

### D3. Canonical divergences / deferrals (Rule 9)

- `PrintObject::detect_surfaces_type` (`PrintObject.cpp`) counts `chbFilled` sacrificial fill as solid support for layers above. Not ported here (requires coupling `PerimeterGenerator`-equivalent output back into an earlier surface pass); record as a follow-up ticket and a `DEV-###` row (re-derive `max(DEV-*)`).
- `Layer::make_perimeters` (`Layer.cpp`) performs `chbFilled` extra-fill recovery after region merging; verify against this tree's `region_partition.rs` in Step 0 and record if a gap exists.
- `BRIDGE_INFILL_MARGIN` exact value and `BridgeDetector` coverage resolution (`perimeter_spacing / 4`): re-read `OrcaSlicerDocumented` at Step 0 before coding.

## OrcaSlicer references

Oracle: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (file + function only, never line numbers).

- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: `counterbore_hole_bridging` (`coEnum`, default `chbNone`, values `"none"`, `"partiallybridge"`, `"sacrificiallayer"`).
- `src/libslic3r/PerimeterGenerator.cpp` `PerimeterGenerator::process_no_bridge`: complete counterbore algorithm (`chbFilled` and `chbBridges` branches, `hole_wall_width = ext_perimeter_width / 2`, `bridge_anchor_offset`, `opening_ex` trims).
- `src/libslic3r/PrintObject.cpp` `PrintObject::detect_surfaces_type`: `chbFilled` upper-layer support reference (deferred; see D3).
- `src/libslic3r/Layer.cpp` `Layer::make_perimeters`: `chbFilled` recovery reference (deferred; see D3).

## Acceptance criteria

- **AC-1** `HOST_RUNTIME_KEYS` declares `counterbore_hole_bridging` (`string`, default `"none"`), validated via `assemble_registry` → `resolve_scope_stack`, with no `ORCA_CONFIG_PADDING` row and no `ResolvedConfig` struct-field change. | `cargo test -p slicer-config --lib host_runtime_keys 2>&1 | tee target/test-output.log`
- **AC-2** Default invariance: cuboid and stepped-hole fixtures sliced with unset vs explicit `"none"` produce byte-identical `SliceIR`. | `cargo test -p slicer-runtime --lib counterbore_defaults_leave_regions_untouched 2>&1 | tee target/test-output.log`
- **AC-3** `sacrificiallayer` (`chbFilled`): on a two-layer stepped-hole fixture (solid lower slab with a larger cavity, upper slab with a smaller through-hole whose wall sits over air), `bridge_areas` spans continuously across the unsupported hole interior, `is_bridge` is `true`, and `bridge_orientation_deg` is computed by `update_external_bridge_orientation`. | `cargo test -p slicer-runtime --test executor -- counterbore_filled_authors_hole_interior_as_bridge 2>&1 | tee target/test-output.log`
- **AC-4** `partiallybridge` (`chbBridges`): on the same stepped-hole fixture, `bridge_areas` covers the bridgeable rim spans anchored by at most `bridge_anchor_offset` while leaving the unsupported hole interior open (strictly smaller bridge area than `sacrificiallayer`, hole center not covered). | `cargo test -p slicer-runtime --test executor -- counterbore_partial_leaves_hole_interior_unbridged 2>&1 | tee target/test-output.log`
- **AC-5** Supported hole preserved: in `sacrificiallayer` mode, a hole whose wall (`ext_perimeter_width / 2`) overlaps `lower_slices` is **not** erased/bridged over. | `cargo test -p slicer-runtime --test executor -- counterbore_supported_hole_remains_open 2>&1 | tee target/test-output.log`
- **AC-6** Un-EFC footprint respect (ADR-0077): on a two-layer fixture where layer 0 has `polygons` shrunk by 0.2 mm and `uncompensated_polygons = Some(original)`, `sacrificiallayer` reads `object_reference_footprint` and does **not** trigger a spurious counterbore bridge on layer 1. | `cargo test -p slicer-runtime --test executor -- counterbore_respects_uncompensated_footprint 2>&1 | tee target/test-output.log`
- **AC-N1** Negative control — hole-free overhang fixture produces identical `bridge_areas` across `none`, `partiallybridge`, and `sacrificiallayer`. | `cargo test -p slicer-runtime --lib counterbore_hole_free_spans_unaffected 2>&1 | tee target/test-output.log`
- **AC-N2** Negative control — unrecognised spelling (`"invalid_mode"`) produces no new bridge behaviour (strict validation error at registry resolution, or `"none"` fallback if calling the prepass helper directly). | `cargo test -p slicer-runtime --lib counterbore_unknown_spelling_rejected_or_noop 2>&1 | tee target/test-output.log`

## Verification

Run every `cargo test` with `mkdir -p target && <cmd>` and assert non-zero passes (`rg 'test result: ok\. [1-9]' target/test-output.log`).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo test -p slicer-runtime --lib counterbore 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- counterbore 2>&1 | tee target/test-output.log`
- Closure gate (after narrow runs pass): `cargo xtask test --summary --workspace`

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs`.
- `docs/DEVIATION_LOG.md`: record D3 canonical deferrals (`detect_surfaces_type` upper-layer support / `make_perimeters` recovery) using a freshly re-derived `DEV-###` ID (never reuse `DEV-193`).
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` & `05-asset-packet-list.md`: record split (`_48(b)` `counterbore_hole_bridging` here; `_48(a)` `bridge_angle` on ticket 221).

## Open questions

None blocking authoring. At `/swarm` closure, run the Rule 8 live differential against `orca-slicer.exe` (see `implementation-plan.md`).

## Closure record

### Files changed

- `crates/slicer-ir/src/resolved_config.rs`: appended `HOST_RUNTIME_KEYS` row `counterbore_hole_bridging` (`field_type: "string"`, `scope: SCOPE_PRINT`, default `"none"`, object-capable `denied_scopes: &[]`, `HostKeyMeta` wire enum `["none", "partiallybridge", "sacrificiallayer"]`, `selector: false`, `VectorScope::None`). No `ResolvedConfig` struct field, no `ORCA_CONFIG_PADDING` edit, no `bridge_angle` change.
- `docs/config/host-keys.toml`: added the `[host_runtime]` `counterbore_hole_bridging` row with matching type/default; regenerated `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs` (659 module keys, 168 host keys, 33 Orca deviations).
- `crates/slicer-core/src/algos/counterbore_bridge.rs` (new, AGPLv3 porting header): `CounterboreHoleBridging` enum + `parse`; `BridgeDetector` subset (`initialize`, `direction_candidates`, `detect_angle`, precise/non-precise `coverage`, `get_trapezoids3_half` / `get_trapezoids2`); `apply_counterbore_to_region` porting `PerimeterGenerator::process_no_bridge` (`chbFilled` sacrificiallayer + `chbBridges` partiallybridge); `classify_counterbore_bridges_in_slices` whole-slice pass mirroring `classify_unsupported_bridges_in_slices` (previous layer snapshot via `SliceIR::object_reference_footprint`, per-region `RegionMapIR::config_for`).
- `crates/slicer-core/src/algos/mod.rs`: registered `counterbore_bridge` under `#[cfg(feature = "host-algos")]`.
- `crates/slicer-runtime/src/slice_postprocess_prepass.rs`: calls `classify_counterbore_bridges_in_slices(&mut new_vec, Some(region_map.as_ref()))` immediately after `classify_unsupported_bridges_in_slices` and before the shell passes, `convert_small_sparse_islands`, `update_external_bridge_orientation` and `gate_internal_bridge_sites`; unit tests `counterbore_defaults_leave_regions_untouched`, `counterbore_hole_free_spans_unaffected`, `counterbore_unknown_spelling_rejected_or_noop`.
- `crates/slicer-runtime/tests/executor/counterbore_bridging_tdd.rs` (new) + `crates/slicer-runtime/tests/executor/main.rs`: AC-3/AC-4/AC-5/AC-6 executor tests (`counterbore_filled_authors_hole_interior_as_bridge`, `counterbore_partial_leaves_hole_interior_unbridged`, `counterbore_supported_hole_remains_open`, `counterbore_respects_uncompensated_footprint`).
- `crates/slicer-config/src/lib.rs`: unit test `host_runtime_keys_counterbore_hole_bridging_reconciles` (AC-1: row shape, `assemble_registry` enum domain/default, `resolve_scope_stack` default + object override).
- Test edits: `crates/slicer-config/tests/registry_census_tdd.rs` roster count 149 → 150 and key list append (packet key addition); no other checks weakened.
- `docs/DEVIATION_LOG.md`: appended `DEV-242` (re-derived next free ID after `DEV-240` at write time) for the `detect_surfaces_type` / `Layer::make_perimeters` deferrals and the non-mutating sibling-surface carve.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` & `05-asset-packet-list.md`: recorded the `_48(b)` implemented / `_48(a)` ticket-221 split. No `map.md`, `docs/07_implementation_status.md`, or new numbered issue files touched.

### Implementation notes

- **Mode semantics.** `sacrificiallayer` ports `chbFilled`: shrink unsupported islands by `-perimeter_spacing`, keep convex simplified islands intersecting `bridgeable` whose `bridged_infill_margin`-grown contour stays inside `last ∪ offset(bridgeable, margin + spacing/2)`, restore by `+(perimeter_spacing + bridge_anchor_offset)` clamped to `last`, erase holes whose `ext_perimeter_width / 2` wall band has zero overlap with `lower_slices` (safety-offset diff), and author the resulting span (spanning the unsupported hole interior) into `region.bridge_areas` / `region.is_bridge`. `partiallybridge` ports `chbBridges`' mask pipeline (simplify/opening/remaining-union/reshrink/anchor-band/open) leaving the hole center open. `none` / unset / unparsable spellings short-circuit before any mutation.
- **Sibling-surface carve.** Canonical re-carves sibling surfaces inside an erased hole by shrinking them into holes of the bridge span and replacing the sibling surface. This port leaves `region.polygons` intact and subtracts `offset2_ex(sibling, -margin - spacing, +spacing)` from the authored bridge span, yielding the same net fill footprint (recorded in `DEV-242`).
- **`BRIDGE_INFILL_MARGIN` = 1.0 mm** (`libslic3r.h`), `bridge_anchor_offset = min(1.0, perimeter_spacing, ext_perimeter_width)`; `BridgeDetector` coverage spacing = `perimeter_spacing / 4`; safety offsets follow the tree's `SCALED_EPSILON_MM = 0.0001` convention (`classify_unsupported_bridge_areas`).

### Verification results (closing tree)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — exit 0 (58 lockfiles synced, 27 root-workspace members skipped, 75 guests built, final `--check` exit 0).
- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check` — exit 0 (`659 module keys, 168 host keys, 33 Orca deviation(s)`).
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 248 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`91 package(s) clean`).
- `cargo test -p slicer-config --lib host_runtime_keys` — 1 passed, 0 failed.
- `cargo test -p slicer-runtime --lib counterbore` — 3 passed, 0 failed.
- `cargo test -p slicer-runtime --test executor -- counterbore` — 4 passed, 0 failed (269 filtered).
- `cargo test -p slicer-config --test registry_census_tdd` — 11 passed, 0 failed.
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd` — 9 passed, 0 failed.
- `cargo test -p slicer-config --test registry_assembly_tdd` — 34 passed, 0 failed.
- Observation (unrelated pre-existing): `cargo test -p slicer-config --test scope_eligibility_tdd whole_print_denials_include_extruder` fails on `concentric-infill denies seam_gap at tool scope but leaves it statable per extruder`; none of the packet changes touch that manifest or key.

### Rule 8 live differential against installed OrcaSlicer

- **Installed binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code header `; generated by OrcaSlicer 2.5.1` (2026-12-28).
- **Oracle checkout:** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`, HEAD `3e1daccd7c` (`PerimeterGenerator::process_no_bridge`, `BridgeDetector.cpp`).
- **Presets:** `target/orca-vendor` (`BBL.json` version `02.08.00.16`): machine `Bambu Lab X1 Carbon 0.4 nozzle.json`, process `0.20mm Standard @BBL X1C.json`, filament `Bambu PLA Basic @BBL X1C.json`.
- **Models:** synthetic 3MFs under `target/scratch/orca-diff-48/models/` (scratch, ignored): `stepped_counterbore.3mf` (lower slab z 0..1 with 12 mm square cavity, upper slab z 1..2 with 6 mm centered through-hole), `supported_hole.3mf` (20×20×2 block with continuous 6 mm through-hole), `hole_free_overhang.3mf` (10×5 pillar z 0..1 + 20×10 ledge z 1..2).
- **Commands:** Orca `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<filament>" --arrange 0 --counterbore-hole-bridging=<mode> --outputdir <dir> <model>` (note: installed CLI accepts only the hyphenated option name; `--counterbore_hole_bridging` is rejected as an invalid option). Port `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config target/scratch/orca-diff-48/port/cfg_<mode>.json --output <dir>/port.gcode --no-progress-events` with config `layer_height 0.2, line_width 0.42, outer_wall_line_width 0.42, inner_wall_line_width 0.45, sparse_infill_line_width 0.45, wall_loops 2, top/bottom_shell_layers 4, sparse_infill_density 20, counterbore_hole_bridging <mode>`.
- **Metric:** layer-6 (first upper layer, z 1.0–1.2) bridge-role extrusion length (mm), layer-6 bridge hole-interior grid coverage (fraction of 0.5 mm samples inside the centered 5×5 mm test square within 0.3 mm of a bridge extrusion), and per-engine mode invariance. Analyzer: `target/scratch/orca-diff-48/analyze.py`; raw results `target/scratch/orca-diff-48/results.json`.

| Case | Mode | OrcaSlicer 2.5.1 layer-6 bridge len / hole-interior coverage / bbox | Port layer-6 bridge len / hole-interior coverage / bbox | Verdict |
|---|---|---|---|---|
| stepped_counterbore | `none` | 439.38 mm / 0.182 / [121.04, 118.61, 134.96, 133.39] | 224.96 mm / 0.000 / [122.02, 122.38, 133.98, 133.69] | Both center-open; absolute footprint differs (pre-existing engine/bridge-baseline difference) |
| stepped_counterbore | `partiallybridge` | 204.97 mm / 0.273 / [121.61, 120.11, 134.39, 131.89] | 262.92 mm / 0.000 / [121.96, 121.61, 134.03, 134.39] | Center open in both; smaller than sacrificial on both engines. Orca shrinks the bridge footprint vs `none` (−234.4 mm), port grows it vs `none` (+37.9 mm) because the port unions the partial span into the normal unsupported rim — recorded follow-up candidate |
| stepped_counterbore | `sacrificiallayer` | 435.68 mm / 1.000 / [122.11, 119.61, 133.89, 132.23] | 275.90 mm / 0.000 / [121.96, 121.61, 134.03, 134.39] | **Known Rule 9 divergence:** SliceIR `bridge_areas` spans the hole center (executor AC-3 green), but G-code leaves hole interior unextruded because `region_partition::sync_perimeter_infill_areas_into_slice` intersects `bridge_areas` with the hole-bearing slice polygons; canonical `Layer::make_perimeters` extra-fill recovery is deferred to issue 277 / `DEV-242` |
| supported_hole | `none` / `partiallybridge` / `sacrificiallayer` | 625.36 mm / 0.182 / [118.81, 116.81, 137.19, 134.99] identical across all 3 modes (`Internal Bridge` role on layer 6) | 0.00 mm layer-6, 527.68 mm bridge-role total on layer 7, identical across all 3 modes | Mode invariance holds on both engines (hole wall supported → no counterbore bridge) |
| hole_free_overhang | `none` / `partiallybridge` / `sacrificiallayer` | 376.93 mm / 0.909 / [118.81, 121.81, 137.03, 129.99] identical across all 3 modes | 196.50 mm / 0.545 / [128.02, 124.32, 137.04, 131.86] identical across all 3 modes (plus 151.48 mm internal-bridge layer 7 identical) | Mode invariance holds on both engines (no holes → no counterbore bridge) |

### Rule 9 deferral candidates (returned unnumbered — orchestrator assigns IDs)

1. `PrintObject::detect_surfaces_type` (`PrintObject.cpp`) `chbFilled` slice-union treatment: count sacrificial fill as solid support for layers above; not ported here (`DEV-242`, existing issue 277).
2. `Layer::make_perimeters` (`Layer.cpp`) `chbFilled` extra-fill recovery after region merging: needed for the G-code sacrificial layer to actually extrude across the hole interior (observed: Orca hole coverage 1.000 vs port 0.000 while SliceIR `bridge_areas` covers the center); not ported here (`DEV-242`, existing issue 277).
3. Partial-mode bridge-footprint reconciliation: the port unions `chbBridges` spans into `region.bridge_areas` alongside the normal unsupported-bottom rim (port layer-6 bridge length `none` 224.96 → `partiallybridge` 262.92), whereas installed Orca 2.5.1 shows `none` 439.38 → `partiallybridge` 204.97 (canonical `process_no_bridge` subtracts unsupported fill from `last`/replaces bridge surfaces); evaluate whether `bridge_areas` should replace or subtract the normal rim in `partiallybridge`.
4. Sibling-surface carve currently applied as a subtraction from the authored bridge span while `region.polygons` stays intact (net fill equivalent; differs from canonical's in-place sibling surface mutation / new-surface split) — recorded in `DEV-242`.

### Human visual verification artifacts

- `D:\slicerProject\review_artifacts\gcode\pkt48-counterbore-none.gcode`
- `D:\slicerProject\review_artifacts\gcode\pkt48-counterbore-partiallybridge.gcode`
- `D:\slicerProject\review_artifacts\gcode\pkt48-counterbore-sacrificiallayer.gcode`
