---
packet: orca-feature-gaps_50_polyhole-slice-prepass
status: draft
legacy_id: 304-polyhole-slice-prepass (P87)
backlog_source: docs/specs/orca-feature-gap/issues/94-author-packet-p87-quality-precision-new-polyhole.md
reauthored_by: docs/specs/orca-feature-gap/issues/217-reauthor-shell-prepass-and-slice-compensation.md
---

# Hole-to-polyhole slice-transform module (`com.core.polyhole`)

## Goal

Ship the three P87 queue keys plus supporting non-queue key `hole_to_polyhole_max_edges` as a core WASM module `modules/core-modules/polyhole/` (`com.core.polyhole`) on the shipped ADR-0077 **`PrePass::SliceTransform`** seam (`slicer:prepass-slice-postprocess@1.0.0`, soft-ordered `after = ["com.core.slice-compensation"]`, `priority = 300`), matching canonical `PrintObject::_transform_hole_to_polyholes` and `create_polyholes` (`PrintObject.cpp`):

- Detect near-circular convex holes persisting across ≥ 2 contiguous layers (plus lone layer-0 rescue) and replace each with a circumscribing regular polygon sized from the nozzle diameter, optionally interleaved/twisted across 5 rotations.
- **Update both** printable `polygons` (`set_polygons`) **and** `uncompensated_polygons` (`set_uncompensated_polygons`) whenever a layer carries an un-EFC reference footprint, matching canonical updating both `layerm->slices` and `layer->lslices` (ADR-0077 Decision 4).
- Delete the **two** existing `ORCA_CONFIG_PADDING` twins from `crates/slicer-gcode/src/serialize.rs` in the same change (`hole_to_polyhole`, `hole_to_polyhole_twisted`, S4).

## Why

1. **ADR-0077 placement (supersedes legacy host built-in design).** Legacy draft `304` created a new host-only stage `PrePass::PolyholeTransform` because Tier-2 stages could not run whole-print cross-layer hole grouping. [ADR-0077](../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md) and [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) provide `PrePass::SliceTransform` specifically as a whole-print WASM module seam with soft ordering (`after = ["com.core.slice-compensation"]`), keeping canonical order (`conical-overhang` → `slice-compensation` → `polyhole`).
2. **Dual footprint update preserves ADR-0077 invariant.** Canonical `PrintObject::_transform_hole_to_polyholes` (`PrintObject.cpp`) replaces matching holes in **both** `layerm->slices` and `layer->lslices` (which holds `lslices_elfoot_uncompensated` on EFC layers). Updating only `polygons` would make `PrePass::OverhangAnnotation`, `PrePass::ShellClassification`, and `PrePass::SupportAnalysis` see circular holes on layer 0 beneath polyholes on layer 1.
3. **Padding/registry disjointness (S4) — legacy draft was factually wrong.** Legacy draft `304` claimed "not even an `ORCA_CONFIG_PADDING` twin to disregard". Verified in `crates/slicer-gcode/src/serialize.rs`: **two** twins exist today — `("hole_to_polyhole", "0")` and `("hole_to_polyhole_twisted", "1")`. Both MUST be deleted when `polyhole.toml` declares them.
4. **Legacy verification fix (S6).** Legacy AC-9 invoked non-existent `--test contract` on `slicer-scheduler` (real target: `scheduler_contract`).

## Scope

- In:
  - Pure ungated kernel `crates/slicer-core/src/algos/polyhole.rs` (AGPLv3 porting header, canonical `create_polyholes` and `PrintObject::_transform_hole_to_polyholes` in `PrintObject.cpp`).
  - New core WASM module `modules/core-modules/polyhole/` (`com.core.polyhole`, `stage = "PrePass::SliceTransform"`, `compatibility.after = ["com.core.slice-compensation"]`, `module.priority = 300` [< `COMMUNITY_PRIORITY_FLOOR = 1000`], `reads`/`writes = ["SliceIR"]`, empty `holds`/`requires`).
  - Four module-manifest-declared keys in `modules/core-modules/polyhole/polyhole.toml` (`hole_to_polyhole`, `hole_to_polyhole_threshold`, `hole_to_polyhole_twisted`, and supporting non-queue key `hole_to_polyhole_max_edges` — leaves queue count unchanged).
  - Delete the 2 `ORCA_CONFIG_PADDING` twins (`hole_to_polyhole`, `hole_to_polyhole_twisted`) in `crates/slicer-gcode/src/serialize.rs`.
  - Reads per-object/per-region config through `slice-postprocess-view.region-config` (shared additive extension specified in [`orca-feature-gaps_43_conical-overhang-slice-prepass`](../orca-feature-gaps_43_conical-overhang-slice-prepass/packet.spec.md) D1).
- Out:
  - `hole_to_polyhole_max_edges` GUI `min = 3` rejection: canonical's kernel clamps with `max(3, ..)` internally (`create_polyholes`); no manifest `min` rejection is added beyond the kernel floor (ticket 113 precedent).
  - Multi-extruder `outer_wall_filament_id` / per-tool `nozzle_diameter` lookup: soft cross-reference to packet `orca-feature-gaps_54` (ADR-0075); single-nozzle `nozzle_diameter` is used when `tool_count == 1` (Rule 9 note).
  - Conical overhang (`_43`) and coupled XY + EFC (`_49`).

## Key Disposition Table

All four keys are declared in `modules/core-modules/polyhole/polyhole.toml` (`[config.schema]`) and read per region via `slice-postprocess-view.region-config` (`ConfigScope::Object` / `resolve_scope_stack` / `denied_scopes`).

| Key | Queue key? | Type | Canonical default | Scope | Decision point | Padding twin (DELETE in same change) | Disposition |
|---|---|---|---|---|---|---|---|
| `hole_to_polyhole` | yes (P87) | `bool` | `false` | `ConfigScope::Object` / region | Per-region enable gate in `_transform_hole_to_polyholes` | `("hole_to_polyhole", "0")` | wired |
| `hole_to_polyhole_threshold` | yes (P87) | `float_or_percent` | `0.01` (mm, abs) | `ConfigScope::Object` / region | `max_variation` circularity & cross-layer matching tolerance | none | wired |
| `hole_to_polyhole_twisted` | yes (P87) | `bool` | `true` | `ConfigScope::Object` / region | `multiple = true` 5-rotation interleaved polyhole bank | `("hole_to_polyhole_twisted", "1")` | wired |
| `hole_to_polyhole_max_edges` | supporting non-queue | `int` | `50` | `ConfigScope::Object` / region | Upper edge-count cap `min(max_edges, max(3, ...))` | none | wired |

**Declaration-only keys: 0.** Rule 4 does not fire: scalar parameters of one geometric pass (no claim holders).

## Depends on

- [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) (`status: implemented`): `PrePass::SliceTransform`, `SlicedRegion.uncompensated_polygons`, soft ordering, and relocated `classify_unsupported_bridges_in_slices`.
- Shared WIT extension from [`orca-feature-gaps_43_conical-overhang-slice-prepass`](../orca-feature-gaps_43_conical-overhang-slice-prepass/packet.spec.md) D1: `slice-postprocess-view.region-config`.

## Design notes

### D1. Canonical `create_polyholes` & `_transform_hole_to_polyholes`

Oracle: `create_polyholes` and `PrintObject::_transform_hole_to_polyholes` (`OrcaSlicerDocumented/src/libslic3r/PrintObject.cpp`).

- **Coordinate units (`docs/08_coordinate_system.md`):** use `slicer_ir::UNITS_PER_MM` / `mm_to_units()` (`1 unit = 100 nm`, `SCALED_EPSILON = 1 unit = 1e-4 mm`).
- **Edge count & circumscribed radius (`create_polyholes`):**
  ```text
  nb_edges   = min(max_edges, max(3, round(4.0 * radius_mm * 0.4 / nozzle_diameter_mm)))
  new_radius = radius / cos(PI / nb_edges)
  nb_poly    = twisted ? 5 : 1
  rotation   = twisted ? 2 * PI / (nb_edges * nb_poly) : 0.0
  slot_index = (i % 2 == 0) ? (i / 2) : ((nb_poly + 1) / 2 + i / 2)
  ```
  Each polygon has vertices `center + new_radius * (cos(angle), sin(angle))` for `angle = rotation * i + 2 * PI * e / nb_edges`, wound **clockwise** (hole orientation).
- **Detection predicates (per region where `hole_to_polyhole == true`):**
  1. Hole is convex (`convex_points(PI)` empty — respecting clockwise hole winding!) and `points.len() > 8`.
  2. Center = `hole.centroid()`; compute `diameter_min`, `diameter_max`, `diameter_sum` from vertex distances, and `diameter_line_min`, `diameter_line_max` from **edge-midpoint** distances (rejects resampled squares).
  3. `max_variation = max(SCALED_EPSILON, threshold.get_abs_value(mean_radius_mm))` (check canonical unit argument: `unscaled(diameter_sum / hole.points.size())`, which is mean **radius** in mm!).
  4. Accept iff `(diameter_max - diameter_min < max_variation * 2)` AND `(diameter_line_max - diameter_line_min < max_variation * 2)`.
- **Contiguous vertical grouping:**
  - Group holes matching `(extruder_id, center_dist < max_variation, |diam_a - diam_b| < max_variation)` across contiguous layers (`next_layer.print_z - next_layer.height - max_z <= EPSILON`, breaking on first gap).
  - Replace iff `group.len() >= 2` OR `(group.len() == 1 && layer_idx == 0)` (lone first-layer rescue for EFC!).
- **Dual replacement (ADR-0077 Decision 4):**
  - Replace each matched hole with `polyholes[layer_index % polyholes.len()]` in `region.polygons` (`set_polygons`).
  - Whenever `region.uncompensated_polygons` is `Some(unc)`, also replace any hole in `unc` matching the original hole's points (`poly_slice.points == orig_hole.points`) with the exact same `polyhole` and emit `set_uncompensated_polygons(key, unc)`. (If `uncompensated_polygons` is `None`, do not invent one.)
- **Verify `float_or_percent` base resolution:** host-side or module-side `ConfigView` exposes `hole_to_polyhole_threshold` as raw `{ value, is_percent }`; compute `threshold.value / 100.0 * mean_radius_mm` when `is_percent` else `threshold.value` directly inside the kernel so the base is exact (immune to `get_abs_value` nozzle-base mismatch!).

### D2. Ordering & canonical deferrals (Rule 9)

- Manifest: `modules/core-modules/polyhole/polyhole.toml` with `[stage] id = "PrePass::SliceTransform"`, `[compatibility] after = ["com.core.slice-compensation"]`, `[module] priority = 300`, empty `holds`/`requires`, `reads`/`writes = ["SliceIR"]`.
- **Deferral (Rule 9):** multi-extruder grouping key (`outer_wall_filament_id`) and per-extruder `nozzle_diameter` lookup default to single-extruder (`0` / `nozzle_diameter`) until packet `orca-feature-gaps_54` (ADR-0075) provides per-tool `nozzle_diameter` and filament IDs across `ConfigView`. Re-derive `max(DEV-*)` when recording.

## OrcaSlicer references

Oracle: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (file + function only, never line numbers).

- `src/libslic3r/PrintObject.cpp` `create_polyholes`: edge count formula, circumscribed radius `radius / cos(PI / nb_edges)`, 5-rotation interleave, clockwise winding.
- `src/libslic3r/PrintObject.cpp` `PrintObject::_transform_hole_to_polyholes`: convexity & `> 8` point guard, vertex + edge-midpoint circularity check, `max_variation` tolerance, contiguous-layer grouping, lone layer-0 rescue, dual replacement in `layerm->slices` and `layer->lslices`.
- `src/libslic3r/PrintObjectSlice.cpp` `PrintObject::slice`: confirms execution after `slice_volumes` (conical overhang + coupled XY + EFC).
- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: defaults/types for all 4 keys (`false`, `0.01`, `true`, `50`).

## Acceptance criteria

- **AC-1** `polyhole.toml` declares `PrePass::SliceTransform`, `after = ["com.core.slice-compensation"]`, `priority = 300`, empty `holds`/`requires`, `reads`/`writes = ["SliceIR"]`, and all 4 keys at canonical defaults; **both padding twins (`hole_to_polyhole`, `hole_to_polyhole_twisted`) are deleted** from `crates/slicer-gcode/src/serialize.rs`, and the padding/registry disjointness canary passes. | `cargo test -p polyhole --test slicer_module_binding_tdd && cargo test -p slicer-runtime --test e2e -- padding 2>&1 | tee target/test-output.log`
- **AC-2** `create_polyholes` formula: `center = (0, 0)`, `radius = 5.0` mm, `nozzle = 0.4` mm, `twisted = false`, `max_edges = 50` → 1 clockwise polygon with `20` points at radius `5.0 / cos(PI / 20)` mm (±1 internal unit); `twisted = true` → 5 polygons interleaved at canonical indices (`0, 3, 1, 4, 2`). | `cargo test -p slicer-core --test algo_polyhole_tdd create_polyholes 2>&1 | tee target/test-output.log`
- **AC-3** Default disabled (`enabled = false`): 3-layer circular-hole fixture returns `0` replacements and leaves `SliceIR` byte-identical. | `cargo test -p slicer-core --test algo_polyhole_tdd disabled_is_identity 2>&1 | tee target/test-output.log`
- **AC-4** Contiguous 3-layer 3 mm circular hole with `enabled = true` replaces all 3 holes leaving outer contours untouched; `threshold = 0.01` mm rejects a 0.05 mm jittered hole while `threshold = 0.5` mm replaces it; `twisted = false` reuses 1 rotation while `twisted = true` varies by `layer_index % 5`; `max_edges = 6` caps a 12 mm hole to 6 vertices (vs 48 at `max_edges = 50`). | `cargo test -p slicer-core --test algo_polyhole_tdd 2>&1 | tee target/test-output.log`
- **AC-5** Dual replacement on EFC layer (ADR-0077 Decision 4): when layer 0 carries `uncompensated_polygons = Some(...)` containing the same circular hole, `com.core.polyhole` emits **both** `set_polygons` and `set_uncompensated_polygons` with the faceted polyhole replacing that hole in both sets, and downstream `PrePass::ShellClassification` sees consistent holes across layers 0 and 1. | `cargo test -p slicer-runtime --test executor -- polyhole_updates_uncompensated_footprint 2>&1 | tee target/test-output.log`
- **AC-6** Per-region isolation (`ConfigScope::Object` via `region-config`), soft ordering after `com.core.slice-compensation` (when both loaded and when unloaded), and WASM/native parity. | `cargo test -p slicer-runtime --test executor -- polyhole_per_region_and_ordering 2>&1 | tee target/test-output.log`
- **AC-7** Kernel is ungated (bare `cargo test -p slicer-core --test algo_polyhole_tdd` passes non-zero tests), and `cargo xtask build-guests --check` exits `0`.
- **AC-N1** Negative control — hole with `<= 8` points or reflex vertex (L-shape) is rejected. | `cargo test -p slicer-core --test algo_polyhole_tdd non_convex_or_low_point_rejected 2>&1 | tee target/test-output.log`
- **AC-N2** Negative control — 32-point resampled square hole is rejected by the edge-midpoint radius test. | `cargo test -p slicer-core --test algo_polyhole_tdd square_hole_rejected_by_midpoint_test 2>&1 | tee target/test-output.log`
- **AC-N3** Negative control — single-layer circular hole is rejected on layer 3 but rescued on layer 0. | `cargo test -p slicer-core --test algo_polyhole_tdd lone_layer_zero_rescue_only 2>&1 | tee target/test-output.log`
- **AC-N4** Negative control — qualifying holes on layers 0 and 2 with a Z gap at layer 1 do not group or replace. | `cargo test -p slicer-core --test algo_polyhole_tdd z_gap_breaks_group 2>&1 | tee target/test-output.log`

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
- `cargo test -p slicer-core --test algo_polyhole_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p polyhole 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- polyhole 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_contract -- soft_ordering 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end 2>&1 | tee target/test-output.log`
- Closure gate (after narrow runs pass): `cargo xtask test --summary --workspace`

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs`.
- `docs/DEVIATION_LOG.md`: record single-nozzle / `outer_wall_filament_id` deferral (re-derive `max(DEV-*)`) if not yet resolved by packet 54.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` & `05-asset-packet-list.md`: update P87 owner to `com.core.polyhole` (`PrePass::SliceTransform`).

## Open questions

None blocking authoring. At `/swarm` closure, run the Rule 8 live differential against `orca-slicer.exe` (see `implementation-plan.md`).
