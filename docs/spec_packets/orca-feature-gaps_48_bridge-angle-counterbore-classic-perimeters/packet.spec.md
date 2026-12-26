---
packet: orca-feature-gaps_48_bridge-angle-counterbore-classic-perimeters
status: draft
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
