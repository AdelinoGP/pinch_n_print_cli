---
packet: orca-feature-gaps_49_elefant-foot-slice-postprocess
status: draft
legacy_id: 303-elefant-foot-slice-postprocess (P86) + 305-xy-size-compensation-slice-prepass (P88)
backlog_source: docs/specs/orca-feature-gap/issues/93-author-packet-p86-quality-precision-new-elefant-foot.md, docs/specs/orca-feature-gap/issues/95-author-packet-p88-quality-precision-new-contour-compensation.md
reauthored_by: docs/specs/orca-feature-gap/issues/217-reauthor-shell-prepass-and-slice-compensation.md
absorbs: orca-feature-gaps_51_xy-size-compensation-slice-prepass
---

# Coupled XY size + elephant-foot compensation module (`com.core.slice-compensation`)

## Goal

Ship P86 (`elefant_foot_compensation`, `elefant_foot_compensation_layers`) and P88 (`xy_contour_compensation`, `xy_hole_compensation`) together as **one coupled core WASM module** `modules/core-modules/slice-compensation/` (`com.core.slice-compensation`) on the shipped ADR-0077 **`PrePass::SliceTransform`** seam (`slicer:prepass-slice-postprocess@1.0.0`, soft-ordered `after = ["com.core.conical-overhang"]`, `priority = 200`), matching canonical `PrintObject::slice_volumes` (`PrintObjectSlice.cpp`):

- Apply positive XY contour/hole deltas, then negative XY contour/hole deltas (`PrintObject::_shrink_contour_holes`), with canonical single-region vs multi-region-merge/re-split branches.
- On elephant-foot-compensated layers (`raft_layers == 0 && layer_id < elefant_foot_compensation_layers && elefant_foot_compensation > 0`), **write the pre-EFC (post-conical-overhang, post-XY) footprint** via `set_uncompensated_polygons` (`SlicedRegion.uncompensated_polygons`, ADR-0077 / canonical `lslices_elfoot_uncompensated`) alongside the linearly tapered EFC-shrunk printable polygons via `set_polygons` (`elephant_foot_compensation`, `ElephantFootCompensation.cpp`).
- Delete all **four** matching `ORCA_CONFIG_PADDING` twins from `crates/slicer-gcode/src/serialize.rs` in the same change (padding/registry disjointness canary, S4).

## Why

1. **Canonical coupling (ADR-0077 & ticket 217).** In canonical `PrintObject::slice_volumes` (`PrintObjectSlice.cpp`), XY contour/hole compensation and elephant-foot compensation execute inside the **same** parallel layer loop, and the un-EFC footprint stored in `lslices_elfoot_uncompensated` is explicitly the **post-XY, pre-EFC** geometry. Splitting `_49` and `_51` across separate seams (legacy `_49` on retired Tier-2 `Layer::SlicePostProcess`, legacy `_51` as a host built-in) inverted canonical order against polyhole (`_50`), broke the un-EFC footprint contract, and created an artificial scheduler conflict. Merging them into `com.core.slice-compensation` on `PrePass::SliceTransform` reproduces canonical faithfully.
2. **Un-EFC reference footprint prevents spurious layer-1 rims.** Without `set_uncompensated_polygons`, a `0.15–0.2 mm` EFC shrink on layer 0 exceeds the `0.1 × outer_wall_line_width` bridge opening, causing `PrePass::OverhangAnnotation`, `PrePass::ShellClassification` (incl. packet 60's relocated `classify_unsupported_bridges_in_slices`), and `PrePass::SupportAnalysis` to flag layer 1's lip as overhang/bridge/support. Packet 60 already wired all three readers to `SliceIR::object_reference_footprint` (`crates/slicer-ir/src/slice_ir.rs`) AND preserved `uncompensated_polygons` across `PrePass::PaintSegmentation` (`execute_paint_segmentation` in `crates/slicer-core/src/algos/paint_segmentation/mod.rs` and `split_modifier_sub_regions_for_prepass` in `crates/slicer-runtime/src/region_partition.rs`).
3. **Padding/registry disjointness (S4).** `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` enforces that `ORCA_CONFIG_PADDING` rows never name a registry-declared key. Verified on disk in `crates/slicer-gcode/src/serialize.rs`: **all four keys** currently have padding twins (`xy_hole_compensation`, `xy_contour_compensation`, `elefant_foot_compensation`, `elefant_foot_compensation_layers`). All four rows MUST be deleted when this module's manifest declares them.
4. **Legacy drift cleared.** Legacy `_49` cited vanished `classic_0p4mm_bead_0p2mm_layer` and retired `Layer::SlicePostProcess`; legacy `_51` placed `MODIFIER_FOOTPRINT_REGION_ID` in `slice_ir.rs` (real home: `crates/slicer-ir/src/region_id.rs`). Both legacy drafts reserved taken `DEV-###` IDs.

## Scope

- In:
  - Ungated pure kernel `crates/slicer-core/src/algos/elephant_foot.rs` (AGPLv3 porting header, canonical `elephant_foot_compensation` in `ElephantFootCompensation.cpp`).
  - Ungated pure kernel `crates/slicer-core/src/algos/xy_size_compensation.rs` (AGPLv3 porting header, canonical `PrintObject::_shrink_contour_holes` and coupled layer compensation in `PrintObjectSlice.cpp`).
  - New core WASM module `modules/core-modules/slice-compensation/` (`com.core.slice-compensation`, `stage = "PrePass::SliceTransform"`, `compatibility.after = ["com.core.conical-overhang"]`, `module.priority = 200` [< `COMMUNITY_PRIORITY_FLOOR = 1000`], `reads`/`writes = ["SliceIR"]`, empty `holds`/`requires`).
  - Four module-manifest-declared keys in `modules/core-modules/slice-compensation/slice-compensation.toml`.
  - Delete all 4 `ORCA_CONFIG_PADDING` rows in `crates/slicer-gcode/src/serialize.rs` (`xy_hole_compensation`, `xy_contour_compensation`, `elefant_foot_compensation`, `elefant_foot_compensation_layers`).
  - Reads per-object/per-region config through `slice-postprocess-view.region-config` (shared additive WIT/host/SDK extension specified in [`orca-feature-gaps_43_conical-overhang-slice-prepass`](../orca-feature-gaps_43_conical-overhang-slice-prepass/packet.spec.md) D1).
  - Excludes `MODIFIER_FOOTPRINT_REGION_ID` (`crates/slicer-ir/src/region_id.rs`).
- Out:
  - `brim_use_efc_outline` (`Brim.cpp::use_brim_efc_outline`) — skirt/brim batch (ticket 210); this packet supplies `uncompensated_polygons` only.
  - `elefant_foot_layers_density` (`Fill.cpp`) — separate queue key (ticket 123 / 166).
  - Canonical `ConfigManipulation.cpp` `> 1` mm GUI clamp on `elefant_foot_compensation` (GUI hint, ticket 113).
  - Canonical MM-painted and fuzzy-skin-painted XY-compensation suppression warnings (`PrintObject::slice_volumes` in `PrintObjectSlice.cpp`): explicit Rule 9 deferral (see D4; `PrePass::PaintSegmentation` runs *after* `PrePass::SliceTransform`).
  - Conical overhang (`_43`) and polyhole (`_50`).

## Key Disposition Table

All four keys are declared in `modules/core-modules/slice-compensation/slice-compensation.toml` (`[config.schema]`) and read per region via `slice-postprocess-view.region-config` (`ConfigScope::Object` / `resolve_scope_stack` / `denied_scopes`). None overlaps a host-declared key (`HOST_RUNTIME_KEYS` / `ResolvedConfig::typed_field_keys()`).

| Key | Type | Canonical default | Bounds | Scope | Decision point | Padding twin (DELETE in same change) | Disposition |
|---|---|---|---|---|---|---|---|
| `elefant_foot_compensation` | `float` | `0.0` | `min = 0.0` | `ConfigScope::Object` | Width-limited variable inward offset & taper base in `slice_volumes` | `("elefant_foot_compensation", "0")` | wired |
| `elefant_foot_compensation_layers` | `int` | `1` | `min = 1` | `ConfigScope::Object` | Active layer guard (`layer_id < layers`) & linear taper divisor | `("elefant_foot_compensation_layers", "1")` | wired |
| `xy_contour_compensation` | `float` | `0.0` | none | `ConfigScope::Object` | Outer contour delta (positive then negative) in `_shrink_contour_holes` | `("xy_contour_compensation", "0")` | wired |
| `xy_hole_compensation` | `float` | `0.0` | none | `ConfigScope::Object` | Hole delta (positive enlarges hole!) in `_shrink_contour_holes` | `("xy_hole_compensation", "0")` | wired |

**Declaration-only keys: 0.** Rule 4 does not fire: these four scalar parameters configure one coupled geometric pass (no claim holders).

## Depends on

- [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) (`status: implemented`): `PrePass::SliceTransform`, `SlicedRegion.uncompensated_polygons`, `SliceIR::object_reference_footprint`, `carry_reference_footprint_from` across paint/modifier splits, soft ordering, and relocated `classify_unsupported_bridges_in_slices`.
- Shared WIT extension from [`orca-feature-gaps_43_conical-overhang-slice-prepass`](../orca-feature-gaps_43_conical-overhang-slice-prepass/packet.spec.md) D1: `slice-postprocess-view.region-config` (if `_49` implements before `_43`, Step 1 adds it once and `_43` reuses it).

## Design notes

### D1. Coupled control flow (canonical `PrintObject::slice_volumes`)

Oracle: `PrintObject::slice_volumes` and `PrintObject::_shrink_contour_holes` (`OrcaSlicerDocumented/src/libslic3r/PrintObjectSlice.cpp`).

- **Taper formula:**
  ```text
  efc_active = (raft_layers == 0) && (elefant_foot_compensation > 0.0) && (layer_id < elefant_foot_compensation_layers)
  elfoot_mm  = efc_active ? efc - (efc / efc_layers) * layer_id : 0.0
  ```
- **Single-region object layer** (excluding `MODIFIER_FOOTPRINT_REGION_ID`):
  1. If `xy_contour > 0 || xy_hole > 0`: apply `shrink_contour_holes(max(0, xy_contour), max(0, xy_hole), polys)`.
  2. If `xy_contour < 0 || xy_hole < 0`: apply `shrink_contour_holes(min(0, xy_contour), min(0, xy_hole), polys)`.
  3. If `elfoot_mm > 0`:
     - Emit `output.set_uncompensated_polygons(key, polys_post_xy)` (ADR-0077 reference footprint!).
     - Compute `compensated = union_ex(elephant_foot_compensation(polys_post_xy, min_contour_width, elfoot_mm))`.
     - Emit `output.set_polygons(key, compensated)`.
  4. Else if `xy_contour != 0 || xy_hole != 0`: emit `output.set_polygons(key, polys_post_xy)`.
- **Multi-region object layer** (excluding `MODIFIER_FOOTPRINT_REGION_ID`):
  - `max_growth = max(xy_hole, xy_contour)`, `min_growth = min(xy_hole, xy_contour)`.
  - If `max_growth > 0`: merge printable regions with `SCALED_EPSILON`, apply positive `shrink_contour_holes` to `union_ex(merged)`, then iterate regions in index order: `slices = intersection_ex(offset(region, max_growth), merged)`, subtract union of already-processed regions (`region_id > 0`), append to `processed`.
  - If `min_growth < 0 || elfoot_mm > 0`:
    - If `elfoot_mm > 0`: `eps = slice_closing_radius * 1.5`, `pre_efc = offset(merged(eps), -eps)`; emit `output.set_uncompensated_polygons(key, pre_efc)` for the layer's regions (keeping `SliceIR::object_reference_footprint` equal to the exact pre-EFC union; note `carry_reference_footprint_from` precedent uses one carrier or per-region consistent footprint so union is exact); `trimming = elephant_foot_compensation(pre_efc, min_contour_width, elfoot_mm)`.
    - Else: `trimming = merged(SCALED_EPSILON)`.
    - If `min_growth < 0`: `trimming = shrink_contour_holes(min(0, xy_contour), min(0, xy_hole), trimming)`.
    - Intersect each region with `trimming` (`intersection_ex`) and emit `set_polygons`.
- **No-op default:** when `xy_contour == 0`, `xy_hole == 0`, and `elfoot_mm == 0`, emit zero updates on both `set_polygons` and `set_uncompensated_polygons`.

### D2. `elephant_foot_compensation` kernel

Oracle: `elephant_foot_compensation` (`OrcaSlicerDocumented/src/libslic3r/ElephantFootCompensation.cpp`).

- `min_contour_width = outer_wall_width + outer_wall_spacing`, resolved via `slicer_core::flow::{resolve_role_width, line_width_to_spacing, RoleWidthContext}`. Non-positive spacing returns fatal `ModuleError` (`NegativeSpacingError` contract — never silently substitute a fallback width).
- Coordinate units: `slicer_ir::UNITS_PER_MM` / `mm_to_units()` (`docs/08_coordinate_system.md`).
- Tiny-contour early-out: if `bbox_x < min_w_comp + SCALED_EPSILON`, `bbox_y < min_w_comp + SCALED_EPSILON`, or `area < 5.0 * min_w_comp^2` (where `min_w_comp = min_contour_width + 2.0 * compensation`), return input unchanged.
- Width-limited variable inward offset: simplify (`SCALED_EPSILON`), resample (`0.5 mm`), compute distance-to-opposite-boundary fan rays, map `d < min_w → 0`, `d > min_w_comp → -compensation`, else `-(d - min_w) / 2.0`, smooth via banded smoothing (`0.8 * resample_interval`, weight `0.3`, 3 passes), apply variable inner offset (fallback to input if multi-contour failure).

### D3. `_shrink_contour_holes` kernel (hole sign hazard!)

Oracle: `PrintObject::_shrink_contour_holes` (`OrcaSlicerDocumented/src/libslic3r/PrintObjectSlice.cpp`).

- Positive `xy_hole_compensation` makes a **hole aperture bigger** (material shrinks inward from the hole edge). In PnP's `ExPolygon` winding (check hole winding against `slicer_core::polygon_ops::offset` before coding!), verify explicitly with AC-2 so the sign is **never** inverted.
- If `offset(contour, contour_delta)` returns empty (island annihilated), drop the island rather than emitting an invalid `ExPolygon`.
- Reconstruct via `diff_ex(union(contours), union(holes))` and `union_ex`.

### D4. Ordering, config inputs & canonical deferrals (Rule 9)

- Reads `raft_layers`, `slice_closing_radius`, and `outer_wall_line_width` via the config view (check key names in `docs/config/host-keys.toml` and `crates/slicer-ir/src/resolved_config.rs` at Step 0; note `support_raft_layers` vs `raft_layers`!).
- **Deferral (Rule 9):** Canonical `PrintObject::slice_volumes` suppresses XY compensation with a critical warning when an object is MM-painted (`filament_diameter.size() > 1 && is_mm_painted()`) or fuzzy-skin-painted (`is_fuzzy_skin_painted()`). Because `PrePass::PaintSegmentation` runs *after* `PrePass::SliceTransform`, detecting paint flags inside `com.core.slice-compensation` requires reading `MeshObjectView.paint_layers` (already passed into `slice-postprocess.run`!). Step 0 confirms whether `paint_layers` carries both signals; if not, file a follow-up ticket rather than silently ignoring painted objects (and record a freshly re-derived `DEV-###` row).

## OrcaSlicer references

Oracle: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (file + function only, never line numbers).

- `src/libslic3r/PrintObjectSlice.cpp` `PrintObject::slice_volumes`: coupled XY + EFC loop, `raft_layers == 0` guard, linear taper, `lslices_elfoot_uncompensated`, single-region vs multi-region merge/re-split, `eps = scale_(slice_closing_radius) * 1.5`.
- `src/libslic3r/PrintObjectSlice.cpp` `PrintObject::_shrink_contour_holes`: separate contour/hole offset, annihilated-island drop, `diff_ex` reconstruction.
- `src/libslic3r/ElephantFootCompensation.cpp` `elephant_foot_compensation`: tiny-contour early-out, resample, width-limited delta curve, `smooth_compensation_banded`, variable inner offset.
- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: defaults/bounds for all 4 keys.
- `src/libslic3r/PrintConfig.hpp` `PrintObjectConfig`: confirms all 4 keys are per-object (`ConfigScope::Object`).

## Acceptance criteria

- **AC-1** `slice-compensation.toml` declares `PrePass::SliceTransform`, `after = ["com.core.conical-overhang"]`, `priority = 200`, empty `holds`/`requires`, `reads`/`writes = ["SliceIR"]`, and all 4 keys with canonical defaults and `min` bounds (`0.0`, `1`, none, none); **all 4 padding twins are deleted** from `crates/slicer-gcode/src/serialize.rs`, and the padding/registry disjointness canary passes. | `cargo test -p slice-compensation --test slicer_module_binding_tdd && cargo test -p slicer-runtime --test e2e -- padding 2>&1 | tee target/test-output.log`
- **AC-2** EFC kernel parity: zero compensation is identity; 20 × 20 mm square shrinks inside input (`compensation = 0.2`, `min_contour_width = 0.757`); tiny contour below `min_w_comp` or `5 * min_w_comp^2` returns unchanged; 20 mm square + 2 mm rib reduces rib width by strictly less than `2 * compensation` while reducing body width by `2 * compensation` (±0.02 mm). | `cargo test -p slicer-core --test algo_elephant_foot_tdd 2>&1 | tee target/test-output.log`
- **AC-3** XY kernel parity on 10 mm square with concentric 4 mm hole: `(0.5, 0.0)` → contour 11 mm, hole 4 mm; `(0.0, 0.5)` → contour 10 mm, **hole 5 mm** (positive enlarges aperture); `(-0.5, -0.5)` → contour 9 mm, hole 3 mm; `(0.5, -0.5)` → contour 11 mm, hole 3 mm (positive then negative pass); annihilated 0.4 mm island dropped. | `cargo test -p slicer-core --test algo_xy_size_compensation_tdd 2>&1 | tee target/test-output.log`
- **AC-4** Multi-region XY merge/re-split: overlapping 10 mm regions with `(0.5, 0.5)` assign shared band strictly to lower region index with zero inter-region overlap; `(-0.5, -0.5)` trims both against merged set without growing either. | `cargo test -p slicer-core --test algo_xy_size_compensation_tdd multi_region 2>&1 | tee target/test-output.log`
- **AC-5** Default invariance: with all 4 keys at default (`0.0`, `1`, `0.0`, `0.0`), module emits zero `set_polygons` and zero `set_uncompensated_polygons` calls. | `cargo test -p slice-compensation --test slice_compensation_tdd default_writes_no_updates 2>&1 | tee target/test-output.log`
- **AC-6** Coupled EFC taper + ADR-0077 un-EFC footprint: with `xy_contour_compensation = 0.1`, `elefant_foot_compensation = 0.2`, `elefant_foot_compensation_layers = 3`, `raft_layers = 0`, layers 0/1/2 apply `0.2`, `0.2 - 0.2/3`, `0.2 - 2*(0.2/3)` and layer 3 applies none; layers 0/1/2 emit `uncompensated_polygons` equal to the **post-XY, pre-EFC** footprint (10.2 mm square for a 10 mm input), and downstream `PrePass::OverhangAnnotation`, `PrePass::ShellClassification` (incl. `classify_unsupported_bridges_in_slices`), and `PrePass::SupportAnalysis` (including across `PrePass::PaintSegmentation`) flag **no** spurious 0.2 mm rim on layer 1. | `cargo test -p slicer-runtime --test executor -- slice_compensation_uncompensated_footprint_end_to_end 2>&1 | tee target/test-output.log`
- **AC-7** Raft disables EFC while keeping XY: with `support_raft_layers = 3`, `elefant_foot_compensation = 0.2`, `xy_contour_compensation = 0.1`, layer 0 applies XY `+0.1` and zero EFC (and emits no `uncompensated_polygons`). | `cargo test -p slice-compensation --test slice_compensation_tdd raft_disables_efc_keeps_xy 2>&1 | tee target/test-output.log`
- **AC-8** Per-object isolation (`ConfigScope::Object` via `region-config`) + `MODIFIER_FOOTPRINT_REGION_ID` exclusion + WASM/native parity. | `cargo test -p slicer-runtime --test executor -- slice_compensation_per_object_and_modifier_exclusion 2>&1 | tee target/test-output.log`
- **AC-9** Both kernels are ungated (`cargo test -p slicer-core --test algo_elephant_foot_tdd` and `algo_xy_size_compensation_tdd` report non-zero passes without `--features host-algos`), and `cargo xtask build-guests --check` exits `0`.
- **AC-N1** Negative spacing (`line_width_to_spacing` returning `NegativeSpacingError`) fails with fatal `ModuleError`. | `cargo test -p slice-compensation --test slice_compensation_tdd negative_spacing_is_fatal 2>&1 | tee target/test-output.log`
- **AC-N2** `elefant_foot_compensation_layers = 0` and `elefant_foot_compensation = -0.1` are rejected by manifest `min` bounds via `resolve_scope_stack` / `validate_extension`. | `cargo test -p slice-compensation --test slicer_module_binding_tdd below_manifest_min_rejected 2>&1 | tee target/test-output.log`
- **AC-N3** Negative `xy_contour_compensation = -5.0` is accepted without validation error (canonical has no `min`/`max`). | `cargo test -p slice-compensation --test slicer_module_binding_tdd unbounded_xy_negative_accepted 2>&1 | tee target/test-output.log`

## Verification

Run every `cargo test` with `mkdir -p target && <cmd>` and assert non-zero passes (`rg 'test result: ok\. [1-9]' target/test-output.log`).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit code `0`)
- `cargo test -p slicer-core --test algo_elephant_foot_tdd --test algo_xy_size_compensation_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slice-compensation 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- slice_compensation 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end 2>&1 | tee target/test-output.log`
- Closure gate (after narrow runs pass): `cargo xtask test --summary --workspace`

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs`.
- `docs/DEVIATION_LOG.md`: record any painted-object suppression deferral with a freshly re-derived `DEV-###` ID.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` & `05-asset-packet-list.md`: link P86 and P88 to `com.core.slice-compensation` (`PrePass::SliceTransform`, `_51` superseded by `_49`).

## Open questions

None blocking authoring. At `/swarm` closure, run the Rule 8 live differential against `orca-slicer.exe` (see `implementation-plan.md`).
