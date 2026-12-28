---
packet: orca-feature-gaps_50_polyhole-slice-prepass
status: implemented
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

## Implementation closure record (2026-12-28)

### Files changed

- Ungated kernel: `crates/slicer-core/src/algos/polyhole.rs` (AGPLv3 porting header; `create_polyholes`, `transform_holes_to_polyholes`, `PolyholeLayer`, `PolyholeRegion`, `PolyholeParams`, `PolyholeThreshold`, `PolyholeUpdate`), exported ungated from `crates/slicer-core/src/algos/mod.rs`; kernel tests `crates/slicer-core/tests/algo_polyhole_tdd.rs`.
- Core WASM module: `modules/core-modules/polyhole/{Cargo.toml,polyhole.toml,src/lib.rs,wit-guest/Cargo.toml,wit-guest/Cargo.lock,wit-guest/src/lib.rs,tests/slicer_module_binding_tdd.rs}` — `com.core.polyhole`, stage `PrePass::SliceTransform`, `priority = 300`, `compatibility.after = ["com.core.slice-compensation"]`, empty `holds`/`requires`, `reads`/`writes = ["SliceIR"]`; manifest declares the four polyhole keys (`hole_to_polyhole`, `hole_to_polyhole_threshold`, `hole_to_polyhole_twisted`, `hole_to_polyhole_max_edges`) plus the supporting `nozzle_diameter` key; emits `set_polygons` and, when the region carries a changed reference footprint, `set_uncompensated_polygons`.
- Wiring: root `Cargo.toml`; `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}` (43rd integrated module, `integrated-all`, roster-count test updated); `crates/slicer-runtime/Cargo.toml` (feature + dev-dependency); `crates/pnp-cli/Cargo.toml` (`integrated-polyhole`); `crates/pnp-cli/tests/frontend_contract_tdd.rs` catalog count 42 → 43; `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs` 42 → 43.
- Dual-footprint transport fix: `crates/slicer-wasm-host/src/marshal/in_.rs` `project_slice_postprocess_view` and `crates/slicer-wasm-host/src/marshal/native.rs` `build_native_prepass_request` now project `SlicedRegion.uncompensated_polygons` instead of the stale `None` placeholder, so both WASM and native `SliceTransform` legs receive the reference footprint.
- Padding/registry (S4): `crates/slicer-gcode/src/compat/orca.rs` deleted the two Packet-50 padding twins `("hole_to_polyhole", "0")` and `("hole_to_polyhole_twisted", "1")`, and also removed the pre-existing stale `ironing_enabled` row from `ORCA_CONFIG_REJECTED_KEYS` plus the stale `ironing_type` / `ironing_inset` padding shadows of live top-surface-ironing registry keys so the padding/registry disjointness canary passes; `crates/slicer-gcode/src/serialize.rs` fixture `.take(48)` → `.take(52)`.
- Tests: `crates/slicer-runtime/tests/executor/polyhole_tdd.rs` (+ `mod` in `crates/slicer-runtime/tests/executor/main.rs`) covering AC-5 `polyhole_updates_uncompensated_footprint` and AC-6 `polyhole_per_region_and_ordering`.
- Docs: `docs/15_config_keys_reference.md` regenerated via `cargo xtask gen-config-docs` (667 module keys, 167 host keys, 33 deviations); `docs/DEVIATION_LOG.md` DEV-241; `docs/specs/orca-feature-gap/issues/{04-asset-tier-assignment,05-asset-packet-list}.md` P87 owner updated to `com.core.polyhole` (`PrePass::SliceTransform`).

### Verification gates

| Gate | Result |
|---|---|
| `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` | pass (exit 0; `polyhole.wasm` discovered and fresh) |
| `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check` | pass (exit 0; 667 module keys, 167 host keys, 33 deviations) |
| `cargo build --workspace` | pass (exit 0) |
| `cargo check --workspace --all-targets` | pass (exit 0) |
| `cargo check --target wasm32-unknown-unknown -p pnp-wasm` | pass (exit 0) |
| `cargo clippy --workspace --all-targets -- -D warnings` | pass (exit 0) |
| `cargo xtask check-literals` | pass (0 violations) |
| `cargo xtask check-test-quality` | pass (0 findings) |
| `cargo xtask check-fmt` | pass (93 packages clean) |
| `cargo test -p slicer-core --test algo_polyhole_tdd` | pass (10 passed; bare run proves kernel is ungated) |
| `cargo test -p polyhole` | pass (5 passed; doc-tests 0) |
| `cargo test -p slicer-runtime --test executor -- polyhole` | pass (2 passed) |
| `cargo test -p slicer-scheduler --test scheduler_contract -- soft_ordering` | pass (7 passed) |
| `cargo test -p slicer-scheduler --test scheduler_integration -- core_modules_directory_is_discoverable_and_all_load` | pass (1 passed; discovers 43 core modules) |
| `cargo test -p slicer-gcode --lib padding` | pass (4 passed) |
| `cargo test -p slicer-runtime --test e2e -- wedge_per_region_config_delivery_structural_canary` | pass (1 passed; padding/registry disjointness canary; the literal `padding` filter in AC-1 matches 0 tests in this tree) |
| `cargo test -p slicer-runtime --test e2e -- slice_end_to_end` | pass (34 passed) |
| `cargo test -p pnp-cli --test frontend_contract_tdd -- config_schema_reports_1_6_0` | pass (1 passed; 43 integrated modules) |

### Rule 8 live differential

- **Port:** `pnp_cli 0.1.0` (`target/debug/pnp_cli.exe`, built from this branch); `slice --model <model> --config <cfg.json> --module-dir modules/core-modules --no-default-module-paths --no-progress-events --output <out.gcode>`.
- **Oracle:** installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`; presets from `D:\slicerProject\pinch_n_print_cli\target\orca-vendor` (machine `BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`, process `BBL/process/0.20mm Standard @BBL X1C.json`, filament `BBL/filament/Bambu PLA Basic @BBL X1C.json`).
- **Synthetic models (`target/scratch/orca-diff-50/`, transient, not committed):** `block_holes.3mf` (20 × 20 × 2 mm block with a 6 mm-diameter circular through-hole and a 6 mm square through-hole), `block_jitter.3mf` (same with 0.05 mm peak-to-peak radial jitter on the circular hole), `block_pocket.3mf` (20 × 20 × 2 mm block with a 1-layer blind circular pocket at Z = 0..0.2 mm), `plate_circular_holes.3mf` (40 × 40 × 2 mm plate with four 6 mm-diameter circular through-holes, used for the review G-code).
- **Orca base CLI overrides:** `--slice 0 --arrange 0 --layer-height 0.2 --initial-layer-print-height 0.2 --line-width 0.42 --initial-layer-line-width 0.42 --outer-wall-line-width 0.42 --inner-wall-line-width 0.42 --wall-loops 2 --top-shell-layers 2 --bottom-shell-layers 2 --skirt-loops 0 --brim-width 0 --enable-support=0 --enable-prime-tower=0 --elefant-foot-compensation=0` (C5 overrides to 0.2); per-case flags `--hole-to-polyhole`, `--hole-to-polyhole-twisted`, `--hole-to-polyhole-max-edges`, `--hole-to-polyhole-threshold`. Port JSON mirrors the same base (`hole_to_polyhole*` camel/snake keys as declared; no `elefant_foot_compensation` because packet 49 is not landed on this branch).
- **Metric extraction:** `target/scratch/orca-diff-50/analyze_gcode.py` parses wall-feature extrusion loops per layer, locates the block center translation-invariantly from the layer bounds, and reports circular-hole corner count / outer-loop max segment / max radius plus the square-hole loop; raw runs under `target/scratch/orca-diff-50/{orca,port}_C*/plate_1.gcode`.

| Case | Override / model | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| C1 default | block holes, `hole_to_polyhole = 0` | circle: 32 corners, max segment 0.713 mm, rmax 3.633 mm; square: 4 corners, max segment 7.26 mm (unchanged) | circle: 32 corners, max segment 0.708 mm, rmax 3.590 mm; square: max segment 6.181 mm constant (seam-split analyzer counts 8 corners; shape unchanged) | Match — circular holes remain circular; constant toolpath-offset difference is pre-existing |
| C2 enabled, untwisted | block holes, `hole_to_polyhole = 1`, `twisted = 0`, `max_edges = 50` | circle: 12 corners at 0/30°, max segment 1.946 mm, rmax 3.758 mm (ratio 1.035 = 1/cos 15°); square unchanged | circle: 12 corners at 0/30°, max segment 1.923 mm, rmax 3.714 mm (ratio 1.035); square max segment 6.181 mm unchanged | Match — circular hole converts to canonical 12-gon; square hole stays square |
| C3 enabled, twisted | block holes, `hole_to_polyhole = 1`, `twisted = 1`, `max_edges = 50` | layer 1–5 first-corner phase: 12°, 24°, 6°, 18°, 0° (layer 5 = 0°) | layer 1–5 first-corner phase: 12°, 24°, 6°, 18°, 0° (layer 5 = 0°) | Match — canonical 5-slot interleave rotation per layer |
| C4 edge cap | block holes, `hole_to_polyhole = 1`, `twisted = 0`, `max_edges = 6` | 6-sided hexagon (analyzer sees 7 corners due seam split), max segment 4.192 mm, rmax 4.192 mm (ratio 1.154 = 1/cos 30°) | 6 corners at 60°, max segment 4.142 mm, rmax 4.142 mm (ratio 1.154) | Match — `max_edges = 6` caps the 3 mm-radius hole to 6 edges (vs 48 at cap 50) |
| C5 coupled EFC pocket | block pocket, `hole_to_polyhole = 1`, `twisted = 0`, `elefant_foot_compensation = 0.2` | layer 0 pocket converts (13-gon; EFC changes radius -> 13 edges); layers 1–9 solid (no hole) | layer 0 pocket converts (12-gon; no slice-compensation module on branch); layers 1–9 solid (no hole) | Match on lone-layer-0 conversion; vertex-count delta is packet 49 (EFC) not landed; dual `uncompensated_polygons` update is verified by AC-5 |
| C6 jitter, tight threshold | block jitter, `hole_to_polyhole = 1`, `threshold = 0.01` | stays unconverted: 17 corners, max segment 1.430 mm, rmax 3.666 mm | stays unconverted: 16–17 corners, max segment 1.419–1.420 mm, rmax 3.623 mm | Match — 0.05 mm jitter rejected at 0.01 mm |
| C7 jitter, loose threshold | block jitter, `hole_to_polyhole = 1`, `threshold = 0.5` | converts: 12 corners at 0/30°, max segment 1.959 mm, rmax 3.784 mm | converts: 12 corners at 0/30°, max segment 1.936 mm, rmax 3.739 mm | Match — same jitter accepted at 0.5 mm |

- **Live convexity/tolerance evidence:** actual slice-plane holes carry sub-unit resampling spikes (measured 1–2 unit edges on a layer-0 144-point circle; max turn ~0.47 sin after raw inspection) and a jittered 132-point circle has small left turns up to 0.0467 sin (~2.7°) that canonical `convex_points(PI)` accepts. The kernel therefore filters vertices closer than 10 units (0.001 mm) and rejects only clockwise left turns sharper than sin 0.25 (~14.5°); the AC-N1 L-shaped reflex vertex (sin 1.0) is still rejected.

### Visual verification artifacts

Sliced with `pnp_cli` from `target/scratch/orca-diff-50/plate_circular_holes.3mf` (four 6 mm circular holes, 2 mm tall) into `D:\slicerProject\review_artifacts\gcode\`:

- `pkt50-polyhole-off.gcode` — `hole_to_polyhole = false`.
- `pkt50-polyhole-on.gcode` — `hole_to_polyhole = true`, `hole_to_polyhole_twisted = false`, `hole_to_polyhole_max_edges = 50`.
- `pkt50-polyhole-twisted.gcode` — `hole_to_polyhole = true`, `hole_to_polyhole_twisted = true`, `hole_to_polyhole_max_edges = 50`.

### Rule 9 deferral candidates (returned to coordinator; no new issue files allocated)

1. Multi-extruder grouping (`outer_wall_filament_id`) and per-tool `nozzle_diameter` lookup: deferred to packet 54 / ticket 279 (recorded as DEV-241); current module uses `filament_id = 0` and the single `nozzle_diameter` region-config value.
2. Live coupled EFC + polyhole uncompensated-footprint verification awaits packet 49 (`com.core.slice-compensation`) landing; the executor AC-5 test verifies the dual `set_polygons` + `set_uncompensated_polygons` contract with a layer-0 EFC-style reference footprint fixture.
3. `cargo test -p slicer-runtime --test e2e -- padding` (AC-1's literal filter) matches 0 tests in this tree; the real canary is `wedge_per_region_config_delivery_structural_canary`, run explicitly and green.
