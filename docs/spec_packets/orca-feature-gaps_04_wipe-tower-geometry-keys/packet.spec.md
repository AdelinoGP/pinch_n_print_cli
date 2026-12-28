---
packet: orca-feature-gaps_04_wipe-tower-geometry-keys
status: implemented
legacy_id: 255-wipe-tower-geometry-keys (P03)
---

# Wipe-tower wall shapes, rotation, and extra purge flow

## Goal

Add configurable **tower walls**, **footprint rotation**, and **extra purge flow** to `modules/core-modules/wipe-tower` so seven P03 OrcaSlicer keys drive real geometry:

1. `wipe_tower_wall_type` (`rectangle` / `cone` / `rib`, default `rib`) selects among three closed wall loops emitted ahead of the layer's scan lines, reusing [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md)'s planned `layer_depth` (and leaving `plan_tower_depths` untouched — no rib-mode square-tower re-planning, `DIV-1`).
2. `wipe_tower_cone_angle` controls the cone wall's two 40-segment arcs (top edge `ru → lu` and mirrored bottom edge `ld → rd`), tapering linearly to the top tower layer.
3. `wipe_tower_rib_width`, `wipe_tower_extra_rib_length`, and `wipe_tower_fillet_wall` control the rib wall's thickened diagonal arms, height-tapered extension, and junction rounding (`rounding_polygon`).
4. `wipe_tower_rotation_angle` rotates every emitted tower point about `(tower_x, tower_y)` and validates the **rotated wall vertices** against both `printable_area` and `bed_exclude_area` (absorbed from `05(b)` into `_20`).
5. `wipe_tower_extra_flow` scales effective purge line width, point `width`, `flow_factor`, scan-line pitch, and cross-section together so purge volume is conserved.

Delete the `ORCA_CONFIG_PADDING` twin `("wipe_tower_rotation_angle", "0")` in `crates/slicer-gcode/src/serialize.rs` in the same change so the e2e canary (`crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`) stays green.

## Why

Phase 2 re-authoring under ticket [209](../../specs/orca-feature-gap/issues/209-reauthor-prime-tower-stack.md) fixes five drift items found in [158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md) and by re-reading `OrcaSlicerDocumented`:

1. **Systemic S4 (padding twin):** the legacy draft told implementers to leave `("wipe_tower_rotation_angle", "0")` in `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`). The e2e canary fails if any `ORCA_CONFIG_PADDING` row names a registry-declared key — this packet deletes it.
2. **Systemic S3 (bounds path):** bounds/enum validation and `percent` default seeding go through `assemble_registry` → `resolve_scope_stack` → `validate_extension` / `seed_registry_defaults` (`crates/slicer-config/src/lib.rs`, `crates/slicer-config/src/resolution.rs`), not retired `ConfigBoundsIndex`.
3. **Cone geometry correction from `OrcaSlicerDocumented`:** the legacy draft said "a 40-segment arc at each corner". Reading `WipeTower2::generate_support_cone_wall` (`WipeTower2.cpp`) shows **two** 40-segment arcs — one along the top edge (`ru → lu`) and one mirrored along the bottom edge (`ld → rd`), centered on `center = (lu + rd) / 2` with `r = tan(angle / 2) * (tower_top_z - z)`.
4. **Fillet angle tolerance correction from `OrcaSlicerDocumented`:** reading `rounding_polygon` (`WipeTower2.cpp`) shows the corner test is `abs(ab.dot(bc)) < abs(cos(30°))` (turns strictly between `30°` and `150°`), not simply "turn > 30°".
5. **Reconciled key ownership across `_04` and `_20`:** `wipe_tower_bridging` and `wipe_tower_no_sparse_layers` moved into [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md), and `wipe_tower_max_purge_speed` is **already live** in `crates/slicer-ir/src/feedrate.rs` (`default = 90.0`, `min = 10.0`). Only `purge_in_prime_tower`, `single_extruder_multi_material`, and `wipe_tower_extra_spacing` remain unimplemented (Rule 9 deferral ticket drafts returned in ticket 209's reply).

## Scope

- In:
  - `modules/core-modules/wipe-tower/wipe-tower.toml`: 7 new `[config.schema.*]` tables (exact specs in disposition table).
  - `modules/core-modules/wipe-tower/src/lib.rs`: read the 7 keys in `WipeTower::from_config`; add `wall_loop`, `rib_polygon`, `cone_polygon`, `round_corners`, and `place` helpers; emit the rotated wall loop ahead of scan lines; apply `effective_width` in `generate_purge_paths` and `purge_depth_for`; extend `run_finalization`'s bed check (for both `printable_area` and `bed_exclude_area`) to validate the placed wall vertices; clip wall vertices via `belt_floor.clip_polyline_above_floor` when on a belt without `belt_purge_tower_enabled`.
  - `crates/slicer-gcode/src/serialize.rs`: delete `("wipe_tower_rotation_angle", "0")` from `ORCA_CONFIG_PADDING` (Authoring Rule 2 + S4 canary disjointness).
  - Tests: extend `modules/core-modules/wipe-tower/tests/wipe_tower_config_schema_tdd.rs` (created by `_20`), add `modules/core-modules/wipe-tower/tests/wipe_tower_wall_tdd.rs`, extend `bed_bounds_tdd.rs`, `wipe_tower_tdd.rs`, `finalization_live_tdd.rs`, `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`, and `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs`.
  - Rebuild `wipe-tower` guest WASM via `cargo xtask build-guests`.
  - Regenerate `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
- Out:
  - `wipe_tower_bridging`, `wipe_tower_no_sparse_layers`, `prime_tower_infill_gap`, `prime_tower_brim_width`, `prime_tower_enable_framework`, `prime_tower_skip_points`, `wipe_tower_filament`, `timelapse_type`, `bed_exclude_area`, `filament_prime_volume`, `tool_change_on_wipe_tower`, `wait_for_temp_on_wipe_tower` — owned by [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md).
  - `wipe_tower_max_purge_speed` — already live in `crates/slicer-ir/src/feedrate.rs`.
  - `purge_in_prime_tower`, `single_extruder_multi_material`, `wipe_tower_extra_spacing` — unimplemented; Rule 9 deferral ticket drafts returned in ticket 209's Answer.
  - Rib-mode square-tower re-planning (`WipeTower::plan_tower_new`) — excluded by `DIV-1`, reconciled with `_20`'s `plan_tower_depths`.
  - Zero WIT changes, zero new core modules, zero new typed `ResolvedConfig` fields.

## Depends on

- [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md) (`status: draft`, FORWARD-DEP) — supplies `plan_tower_depths`, planned `layer_depth` / `tower_top_z`, `bed_exclude_area` validation site, `wipe_tower_config_schema_tdd.rs`, and `toml = "0.8"` dev-dep.
- [`orca-feature-gaps_03_prime-tower-interface-and-ramming`](../orca-feature-gaps_03_prime-tower-interface-and-ramming/packet.spec.md) (`status: draft`, ordering) — shares `wipe-tower.toml` and `generate_purge_paths`. Recommended landing order: `66` → `20` → `03` → `04`.

## Design notes

### Key disposition table (Authoring Rules 1, 3, 4, 6)

Zero declaration-only keys. All 7 keys are `vector_scope = "none"` with `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]` (`WHOLE_PRINT_ONLY`):

| Key | Type | Default | Bounds / values | Canonical read site (`OrcaSlicerDocumented`) | Non-default AC |
|---|---|---|---|---|---|
| `wipe_tower_wall_type` | `enum` | `"rib"` | `["rectangle", "cone", "rib"]` | `PrintConfig.hpp` (`WipeTowerWallType`), `WipeTower2.cpp::generate_support_cone_wall` / `generate_support_rib_wall` | AC-2, AC-3, AC-4 |
| `wipe_tower_cone_angle` | `float` | `30.0` | `[0.0, 90.0]` | `WipeTower2.cpp::get_wipe_tower_cone_base` & `generate_support_cone_wall` | AC-3 |
| `wipe_tower_rib_width` | `float` | `8.0` | `[0.0, 300.0]` | `WipeTower2.cpp::generate_rib_polygon` (`m_rib_width` clamped to `min(depth, width) / 2`) | AC-4 |
| `wipe_tower_extra_rib_length` | `float` | `0.0` | `max = 300.0` (no `min`) | `WipeTower2.cpp::generate_rib_polygon` (`max(diagonal, diagonal + extra)`, height-tapered) | AC-5 |
| `wipe_tower_fillet_wall` | `bool` | `true` | — | `WipeTower2.cpp::generate_support_rib_wall` → `rounding_polygon` (rib branch only) | AC-6 (`false`) |
| `wipe_tower_rotation_angle` | `float` | `0.0` | none | `GCode.cpp::WipeTowerIntegration::transform_wt_pt`, `Print.cpp::first_layer_wipe_tower_corners` | AC-7, AC-8 |
| `wipe_tower_extra_flow` | `percent` | `"100%"` | `[100, 300]` | `WipeTower2.cpp::toolchange_Wipe`, `get_wipe_depth`, `set_toolchange` | AC-9 |

### Rule 4 Q8 / ADR-0076 check on `wipe_tower_wall_type`

`wipe_tower_wall_type` is **in-module mode branching** (Rule 4 Q8), not a cross-module algorithm selector governed by [ADR-0076](../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md): all three shapes are variations of the single tower rectangle owned exclusively by `com.core.wipe-tower` (`writes = ["LayerCollectionIR.wipe-tower"]`), sharing the same planned `layer_depth` and rotation frame. Creating a claim ID and two extra core modules for three polygons of one rectangle would duplicate `wipe-tower` with zero extensibility gain.

### Reconciling `DIV-1` with `_20`'s `plan_tower_depths`

- **`DIV-1` (no rib-mode square-tower re-planning):** canonical `WipeTower::plan_tower_new` forces rib towers to a square width (`width = align_ceil(sqrt(max_depth * width), perimeter_width)`) and re-plans every toolchange. Packet `_20`'s `plan_tower_depths` already computes each layer's planned `layer_depth` (via backward max-propagation with `wipe_tower_no_sparse_layers` and `prime_tower_enable_framework`). Re-planning to a square width here would fight `_20`'s planner and silently mutate the user's `prime_tower_width`.
- **Contract between `_20` and `_04`:** `_20` supplies `(tower_width, planned_layer_depth, tower_top_z)` to `_04`'s `wall_loop(z, layer_depth, tower_top_z)`; `_04` builds the rectangle/cone/rib loop directly over that rectangle without changing `tower_width` or `planned_layer_depth`.
- **`DIV-2` (taper height):** `tower_top_z` is the max `z` over tower-bearing layers computed by `_20`'s `plan_tower_depths`.
- **`DIV-3` (generation-time rotation):** rotate inside `wipe-tower` via `place(p) = origin + R(θ)·(p - origin)` about `origin = (tower_x, tower_y)` instead of adding a host transform stage.
- **`DIV-4` (`extra_flow` single effective width):** `effective_width = line_width * (extra_flow / 100.0)` drives scan-line `width`, pitch, and cross-section together, with `flow_factor = extra_flow / 100.0` (matching canonical `WipeTower2::get_wipe_depth`'s `length_to_extrude / extra_flow`).
- **`DIV-5` (fillet is rib-only):** `round_corners` runs only in the `rib` branch, never in `rectangle` or `cone`, matching `WipeTower2::generate_support_rib_wall`.

### Exact geometry formulas (`OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower2.cpp`)

- **Rectangle:** `[(x, y), (x+w, y), (x+w, y+d), (x, y+d), (x, y)]`.
- **Cone (`WipeTower2::generate_support_cone_wall`):**
  - `r = tan(deg2rad(cone_angle / 2.0)) * (tower_top_z - z)`, `center = (x + w/2, y + d/2)`.
  - If `r > 0.5 * d + 0.01`, emit a 40-segment arc along the top side (`alpha` from `asin(0.5 * d / r)` to `π - alpha_start`, `x = center.x + r * cos(alpha) / support_scale`, `y = center.y + r * sin(alpha)` where `support_scale` comes from `get_wipe_tower_cone_base`), and mirror it symmetrically across `y = center.y` for the bottom side (`ld → rd`). Otherwise degenerate to the rectangle corners.
- **Rib (`WipeTower2::generate_rib_polygon`):**
  - `diagonal = hypot(w, d)`, `rib_length = (diagonal + extra_rib_length).max(diagonal)`.
  - `effective_rib_width = rib_width.min(d.min(w) / 2.0)`.
  - `extra_ext = ((rib_length - diagonal) / 2.0).max(0.0) * ((tower_top_z - z).abs() / tower_top_z)` (guard `tower_top_z > 0.0`).
  - Thicken both diagonals `(0,0)→(w,d)` and `(w,0)→(0,d)` extended by `extra_ext` to width `effective_rib_width`, union analytically with the footprint rectangle (no new boolean crate dependency).
- **Fillet (`rounding_polygon`):**
  - For consecutive vertices `a, b, c`, compute unit vectors `ab`, `bc` and `cosangle = ab.dot(bc).clamp(-1.0, 1.0)`.
  - If `cosangle.abs() < cos(30°)` (turns strictly between `30°` and `150°`), replace `b` with a tangent arc using `real_rounding_dis = min(2.0, ab_len / 2.1, bc_len / 2.1)`.
- **Belt compatibility (late-merge delta):** when `self.belt_floor.is_some()` and `!self.belt_purge_tower_enabled`, pass wall loops through `belt_floor.clip_polyline_above_floor` before emitting; when `self.belt_floor.is_some() && self.belt_purge_tower_enabled`, `run_finalization` returns early (unchanged).
- **Coordinate system:** plain mm `f32` throughout (`docs/08_coordinate_system.md`); never port `scaled()`/`scale_()` literals.
- **Note on canonical fork:** `WipeTower2.cpp` in `OrcaSlicerDocumented` contains locally commented `ORCA:` rib parity logic; follow that checkout as the canonical oracle for this effort.

## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_fff_params` & `s_keys_map_WipeTowerWallType`; `PrintConfig.hpp` `WipeTowerWallType`: types, defaults, bounds, and enum values for all 7 keys.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower2.cpp` `get_wipe_tower_cone_base`, `generate_support_cone_wall`, `generate_rib_polygon`, `generate_support_rib_wall`, `rounding_polygon`, `toolchange_Wipe`, `get_wipe_depth`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower.cpp` `generate_support_wall_new`, `plan_tower_new` (`DIV-1` non-borrow).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `WipeTowerIntegration::transform_wt_pt`; `OrcaSlicerDocumented/src/libslic3r/Print.cpp` `first_layer_wipe_tower_corners`.

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, and test comments naming the canonical oracle function.

- **AC-1** Manifest schema guard. `modules/core-modules/wipe-tower/wipe-tower.toml` declares all 7 keys with exact `type`, `default`, `min`, `max`, `values`, `vector_scope = "none"`, and `denied_scopes = WHOLE_PRINT_ONLY`; none of the 3 deferred keys (`purge_in_prime_tower`, `single_extruder_multi_material`, `wipe_tower_extra_spacing`) appear. `cargo test -p wipe-tower --test wipe_tower_config_schema_tdd 2>&1 | tee target/test-output.log`
- **AC-2** Rectangle wall. With `wipe_tower_wall_type = "rectangle"`, emits one closed `ExtrusionRole::WipeTower` loop matching the 4 footprint corners `(x, y), (x+w, y), (x+w, y+d), (x, y+d), (x, y)` ahead of scan lines; `wipe_tower_fillet_wall = true` vs `false` produces vertex-identical rings. `cargo test -p wipe-tower --test wipe_tower_wall_tdd 2>&1 | tee target/test-output.log`
- **AC-3** Cone wall (two 40-segment arcs). With `wipe_tower_wall_type = "cone"` and `wipe_tower_cone_angle = 60.0` (vs `30.0` vs `0.0`), mid-layer loop emits two symmetric 40-segment arcs along the top and bottom sides when `r = tan(angle/2) * (tower_top_z - z) > 0.5 * d + 0.01`, `60.0` yields strictly larger `r` than `30.0`, and both `angle = 0.0` and `z == tower_top_z` degenerate to AC-2's rectangle ring. `cargo test -p wipe-tower --test wipe_tower_wall_tdd 2>&1 | tee target/test-output.log`
- **AC-4** Rib wall & width clamp. With `wipe_tower_wall_type = "rib"` (default), arm half-width at `wipe_tower_rib_width = 16.0` is 2× the half-width at `8.0` (when below `min(d, w) / 2`), and an oversized value (e.g. `200.0`) clamps cleanly to `min(d, w) / 2` so arms stay attached to the footprint. `cargo test -p wipe-tower --test wipe_tower_wall_tdd 2>&1 | tee target/test-output.log`
- **AC-5** Rib extension, taper & negative clamp. With `wipe_tower_extra_rib_length = 20.0`, arms extend beyond the footprint diagonal and taper linearly by `(tower_top_z - z).abs() / tower_top_z` (vanishing at `z == tower_top_z`); with `-50.0`, `rib_length` re-clamps to `diagonal` (identical to `0.0`). `cargo test -p wipe-tower --test wipe_tower_wall_tdd 2>&1 | tee target/test-output.log`
- **AC-6** Fillet rounding (rib-only). With `wipe_tower_wall_type = "rib"`, `wipe_tower_fillet_wall = false` leaves sharp arm-to-footprint vertices, whereas `true` replaces junctions satisfying `abs(cosangle) < cos(30°)` with tangent arcs of radius `min(2.0, ab_len / 2.1, bc_len / 2.1)`, strictly increasing vertex count. `cargo test -p wipe-tower --test wipe_tower_wall_tdd 2>&1 | tee target/test-output.log`
- **AC-7** Footprint rotation about `(tower_x, tower_y)`. With `wipe_tower_rotation_angle = 45.0`, every emitted point (wall, travel, ramming, scan lines, ironing, brim) equals `origin + R(45°)·(p - origin)` with identical point count; at `0.0`, output is bit-identical to pre-rotation output. `cargo test -p wipe-tower --test wipe_tower_wall_tdd 2>&1 | tee target/test-output.log`
- **AC-8** Rotated wall bed & exclusion validation. With `wipe_tower_rotation_angle = 45.0` where the unrotated rectangle fits `printable_area` (and clears `bed_exclude_area`) but a rotated wall vertex exits `printable_area` (or enters `bed_exclude_area`), `run_finalization` returns `ModuleError::fatal(3, ...)` naming the offending vertex; at `0.0` the same tower returns `Ok`. `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`
- **AC-9** Extra flow volume conservation. With `wipe_tower_extra_flow = "200%"`, scan-line points carry `width = 2.0 * line_width` and `flow_factor = 2.0`, and line count is halved relative to `"100%"` for a fixed purge volume; travel `flow_factor` remains `0.0`. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-10** Registry bounds, enum rejection, percent seeding & padding canary.
  - `wipe_tower_cone_angle = 91.0`, `wipe_tower_rib_width = 301.0`, `wipe_tower_extra_rib_length = 301.0`, `wipe_tower_extra_flow = "99%"` / `"301%"`, and `wipe_tower_wall_type = "hexagon"` fail `validate_extension` naming the key; `wipe_tower_extra_rib_length = -50.0` and `wipe_tower_rotation_angle = -270.0` pass; `seed_registry_defaults` seeds `wipe_tower_extra_flow` as `ConfigValue::Percent(100.0)`.
  - `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) no longer contains `wipe_tower_rotation_angle`, and the e2e disjointness canary passes.
  - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log` and `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`
- **AC-N1** Cross-module leakage guard. A module not declaring these 7 keys sees `None` for each via `bind_module_config_view`. `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`
- **AC-N2** Enable-gate silence. With `enable_prime_tower = false` and all 7 keys non-default, `run_finalization` emits zero entities and raises zero bed errors. `cargo test -p wipe-tower --test finalization_live_tdd 2>&1 | tee target/test-output.log`
- **AC-N3** Belt clipping & `belt_purge_tower_enabled` early return. With `belt_floor = Some(_)` and `belt_purge_tower_enabled = false`, wall vertices are clipped above the belt floor; with `belt_purge_tower_enabled = true`, zero entities are emitted. `cargo test -p wipe-tower --test wipe_tower_wall_tdd 2>&1 | tee target/test-output.log`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

- `cargo test -p wipe-tower --test wipe_tower_config_schema_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p wipe-tower --test wipe_tower_wall_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p wipe-tower --test finalization_live_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit `0` after rebuilding `wipe-tower`)
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 5.

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` (adds all 7 keys under `wipe-tower`). Verify: `cargo xtask gen-config-docs --check`.
- `docs/DEVIATION_LOG.md`: append rows for `DIV-1..DIV-5` only if output-affecting (re-derive next `DEV-###` ID via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).

## Implementation closure record (2026-12-28)

Implemented on branch `pkt/04-wipe-tower-geometry-keys` (from `pkt/03` commit `3505e6fc`).

### Files changed

- `modules/core-modules/wipe-tower/wipe-tower.toml`: declared the seven keys (`wipe_tower_wall_type`, `wipe_tower_cone_angle`, `wipe_tower_rib_width`, `wipe_tower_extra_rib_length`, `wipe_tower_fillet_wall`, `wipe_tower_rotation_angle`, `wipe_tower_extra_flow`) with canonical types, defaults, bounds, enum domain, `vector_scope = "none"`, `WHOLE_PRINT_ONLY` denied scopes; the three deferred keys are absent.
- `modules/core-modules/wipe-tower/src/lib.rs`: reads all seven keys in `from_config`; adds `WallType` parsing, analytic `union_polygons` / `rib_bar` / `round_corners` helpers, `wall_loop`, `cone_polygon` (`generate_support_cone_wall`: two 40-segment arcs via `asin(0.5*d/r)` and `get_wipe_tower_cone_base` support scale), `rib_polygon` (`generate_rib_polygon`: clamped width, tapered extra length, rib-only fillet rounded back with the footprint box), `place` rotation about `(tower_x, tower_y)`; replaces `emit_finish_layer`'s outer wall with the placed `wall_loop` (keeping packet-20 skip-points opening on non-cone walls); applies `effective_width` / `effective_flow` to scan rows, pitch, cross-section and `flow_factor`; validates placed wall vertices plus brim-expanded corners against `printable_area` and `bed_exclude_area` (code 3); clips wall paths through `push_body_path` belt-floor clipping.
- `crates/slicer-gcode/src/compat/orca.rs`: deleted the `("wipe_tower_rotation_angle", "0")` `ORCA_CONFIG_PADDING` twin (the spec's `serialize.rs` reference reconciled to the file that holds the table).
- Tests: new `modules/core-modules/wipe-tower/tests/wipe_tower_wall_tdd.rs` (AC-2..AC-7, AC-N3); extended `wipe_tower_config_schema_tdd.rs` (AC-1), `bed_bounds_tdd.rs` (AC-8), `wipe_tower_tdd.rs` (AC-9), `finalization_live_tdd.rs` (AC-N2), `wipe_tower_body_tdd.rs` and `packet20_config` in `wipe_tower_tdd.rs` (isolate packet-20 shape/count fixtures with explicit `wipe_tower_wall_type = "rectangle"` against packet 04's new `rib` default), `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (AC-10 including `Percent(100.0)` seed), `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs` (AC-N1).
- `docs/15_config_keys_reference.md`: regenerated (`513 module keys, 82 host keys, 33 Orca deviation(s)`).
- `docs/DEVIATION_LOG.md`: appended `DEV-226`..`DEV-228` (IDs re-derived at write time as next free after `DEV-225`) for output-affecting `DIV-1`, `DIV-2`, and `DIV-4`.
- `Cargo.lock` plus guest lockfiles refreshed by `cargo xtask build-guests --sync-locks`; `wipe-tower` guest WASM rebuilt.

### Implementation notes

- **Wall placement point:** packet 20's `finish_layer` emission order already reserves the outer-wall slot for `_04`; the wall loop is emitted there (after inner perimeter/grid, before first-layer brim), and `push_body_path` provides belt clipping. `prime_tower_skip_points` retains packet-20 open/closed gap-corridor behavior for non-cone walls (`WipeTower2::use_gap_wall` excludes cone).
- **60° fillet count:** `round_corners` (`rounding_polygon`) replaces each qualifying junction with 20 arc points plus the right tangent point, then unions back with the plain footprint rectangle (`generate_support_rib_wall`); the union trims arc points outside the footprint, so the ring count is strictly larger than the sharp ring (`sharp.len() + qualified < rounded.len()`), not a simple `+20 * qualified` identity.

### Verification results (closing tree)

- `cargo xtask gen-config-docs` and `--check` — exit 0 (`513 module keys, 82 host keys, 33 Orca deviation(s)`).
- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — exit 0 (48 lockfiles synced, 27 root-workspace members skipped; `wipe-tower-guest` rebuilt; final `--check` exit 0; later `--force` refreshed all 75 staged artifacts after formatting and in-tree parity passed).
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s)`).
- `cargo xtask check-fmt` — exit 0 (`80 package(s) clean`).
- `cargo test -p wipe-tower --no-fail-fast` — 94 passed across 8 binaries (14 unit + 13 bed_bounds + 11 finalization_live + 1 binding + 15 body + 5 config_schema + 28 wipe_tower_tdd + 7 wipe_tower_wall_tdd), 0 failed.
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd` — 39 passed (71 filtered), 0 failed.
- `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd` — 21 passed (303 filtered), 0 failed.
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd` — 34 passed (170 filtered), 0 failed.
- `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower_tdd` — 1 passed (323 filtered), 0 failed.

### Rule 8 live differential

- OrcaSlicer: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`; output header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`.
- Presets: `target/orca-vendor` (`BBL/machine/Custom X1 Carbon 0.4 nozzle.json` + `BBL/process/0.20mm Standard @Custom X1C.json`, `--wipe-tower-type=type2 --layer-change-gcode=G92\ E0 --single-extruder-multi-material=0`; `P92 Filament A/B`). Installed BBL Type1 (`Bambu Lab X1 Carbon 0.4 nozzle.json` + `0.20mm Standard @BBL X1C.json`) was probed first and returned identical geometry/length/moves for rectangle vs cone 60/0 and extra-flow 200% vs 100%, so Type2 is the live oracle where the wall/fillet/rotation/extra-flow keys act (Type1/Type2 selector remains packet-20 Rule 9 / DEV-215).
- Model: `target/scratch/orca-diff-20/models/two_tool_10.3mf` (two 10 mm synthetic cubes, extruder sidecars 1/2; 50 tower layers). Port config: `layer_height=0.2`, `nozzle_diameter=0.4`, `line_width=0.5`, `prime_tower_width=60`, `prime_volume=45`, `retract_length=2`, tower `(30,50)`, matching start/end/change macros, nozzles `[200,230]`.
- Driver/evidence: `target/scratch/orca-diff-04/run_diff04_t2.py`, `results_t2.json`, per-case `out/orca_T2_*.gcode` and `out/port_T2_*.gcode` (ignored under `target/`). Metrics: tower-region extruding `G1` moves/length/E and layer bboxes, plus targeted mid-layer scan-row probes.
- Orca command shape: `orca-slicer.exe --slice 0 --load-settings <machine>;<process> --load-filaments <P92 A;B> --arrange=0 --auxiliary-fan=0 --additional-cooling-fan-speed=0 --machine-start-gcode=START --machine-end-gcode=END --change-filament-gcode=CHANGE --enable-prime-tower=1 --wipe-tower-x=30 --wipe-tower-y=50 --prime-tower-width=60 --wipe-tower-type=type2 --layer-change-gcode=G92\ E0 --single-extruder-multi-material=0 [per-case overrides] --outputdir <dir> <model>`.
- Port command shape: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <per-case JSON> --output <out.gcode> --no-progress-events`.

| Case | CLI overrides | OrcaSlicer 2.5.1 measured (Type2) | Port measured | Verdict |
|---|---|---|---|---|
| D1 rectangle fillet 1 vs 0 | `--wipe-tower-wall-type=rectangle --wipe-tower-fillet-wall=1` / `=0` | Both identical: 1228 moves, length `27967.851`, E sum `1240.9744`, bbox `[26.8,44.8,93.2,55.2]` | Both identical: 1376 moves, length `64413.876`, E sum `2856.4275`, bbox `[26.8,46.8,93.2,59.2]` | Match: rectangle wall ring is unaffected by fillet (AC-2) |
| D2 cone 60 vs 30 vs 0 | `--wipe-tower-wall-type=cone --wipe-tower-cone-angle=60/30/0` | First-layer bbox y `41.141..58.859` (60) -> `44.174..55.826` (30) -> `44.8..55.2` (0, rect); moves `4098` / `2382` / `928`; mid-layer moves `100` / `18` / `18` | First-layer move count `88` (60) -> `54` (30) -> `54` (0); lengths `64751.481` / `64713.876` / `64713.876`; 60° arcs present, 30°/0° degenerate at this depth (port planned depth 6.0 -> `0.5*d+0.01 = 3.01 > r30 = 2.636`) | Both scale arc width with angle and degenerate at 0; 30° live degeneracy follows the port's deeper single body (DEV-215), AC-3 unit fixture (`top=50`, `d=6`) pins both 41-point arcs at 30°/60° |
| D3 rib width 16 vs 8 vs 200 | `--wipe-tower-wall-type=rib --wipe-tower-rib-width=8/16/200 --wipe-tower-fillet-wall=0` | 8: 4276 moves, length `23096.828`, bbox `[25.486,43.486,53.104,72.448]`; 16: 4076 moves, `21688.425`, bbox `[25.478,43.478,52.962,71.622]`; 200: 3375 moves, `11965.962`, bbox `[25.487,43.487,47.607,66.617]` (canonical square replan) | 8/16/200 all identical: 1826 moves, `66993.892`, bbox `[26.8,46.8,93.2,59.2]`; shallow 60x6 body clamps every value to `min(d,w)/2 = 3` (DIV-1/DEV-226) | Oversized value stays attached/clamped in both; scaling (8 -> 4 mm, 16 -> 8 mm, 200 -> 15 mm half-width) pinned by AC-4 on a 60x60 `wall_loop` fixture; live port width unchanged by DIV-1 |
| D4 extra rib length 20 vs -50 | `--wipe-tower-wall-type=rib --wipe-tower-extra-rib-length=20/-50 --wipe-tower-fillet-wall=0` | 20: 4278 moves, `25605.546`, bbox `[25.485,43.486,65.977,87.228]`; -50: identical to D3 base (4276, `23096.828`, bbox `[25.486,43.486,53.104,72.448]`) | 20: 1826 moves, `68953.711`, bbox `[20.099,46.8,99.901,59.2]`; -50: 1826 moves, `66993.892`, bbox `[26.8,46.8,93.2,59.2]` (exact base) | Match: 20 extends arms past footprint; -50 re-clamps to diagonal (AC-5) |
| D5 rib fillet 0 vs 1 | `--wipe-tower-wall-type=rib --wipe-tower-fillet-wall=0/1` | 0: 4276 moves, `23096.828`, E sum `1055.8809`, bbox `[25.486,43.486,53.104,72.448]`; 1: 22430 moves, `22809.871`, E sum `1045.2046`, bbox `[26.798,44.798,51.398,69.398]` | 0: 1826 moves, `66993.892`, bbox `[26.8,46.8,93.2,59.2]`; 1: 2476 moves, `64803.790`, bbox `[29.858,48.576,90.142,57.425]` (mid-layer moves 36 -> 49) | Match: fillet=true replaces sharp junctions with arcs (many more moves, slightly shorter/inset perimeter) (AC-6) |
| D6 rotation 0 vs 45 | `--wipe-tower-wall-type=rectangle --wipe-tower-rotation-angle=0/45` | 0: 1228 moves, length `27967.851`, bbox `[26.8,44.8,93.2,55.2]`; 45: 1228 moves, `27967.878`, bbox `[22.646,43.475,76.952,97.78]` | 0: 1376 moves, `64413.876`, bbox `[26.8,46.8,93.2,59.2]`; 45: 1376 moves, `64413.839`, bbox `[21.233,45.475,76.951,101.194]` | Match: identical point/move count, invariant length, bbox rotated about `(30,50)`; port exact `origin + R(45)·(p-origin)` and rotated bed check pinned by AC-7/AC-8 |
| D7 extra flow 200% vs 100% | `--wipe-tower-wall-type=rectangle --wipe-tower-extra-flow=100%/200%` | 100%: 1228 moves, length `27967.851`, E sum `1240.9744`, mid pitch `0.5`, long-row E `2.1284`; 200%: 932 moves, `19182.851`, E sum `1348.4842`, mid pitch `1.0`, long-row E `4.2567` | 100%: 1376 moves, `64413.876`, E sum `2856.4275`; 200%: 976 moves, `40613.876`, E sum `3363.6327`; mid-layer scan rows 8 -> 4, scan pitch `0.75` -> `1.5` mm, row E `2.4945` -> `9.978` | Both double pitch and fatten rows; port also halves scan rows (AC-9) but row E quadruples from width x flow_factor (`DEV-228` / `DIV-4`) vs Orca 2x |

Live observations beyond the recorded rows:

- Installed OrcaSlicer 2.5.1's default BBL Type1 path ignored `wipe_tower_wall_type` cone/rectangle differences, `wipe_tower_fillet_wall`, and `wipe_tower_extra_flow` in the probed runs (identical `1396` moves / `36875.336` length); the non-BBL Type2 run exercises them, matching packet 20's finding that the installed binary selects Type1 for BBL presets.
- Port's planned depth (`6.0` mm on this fixture) differs from Type2's live depth (`4.0` mm), which shifts the cone arc threshold (`r > 0.5*d + 0.01`) at 30° and accounts for the D2 30° live geometry difference (already covered by packet 20's single-body/Type1-Type2 observations, DEV-215).

### Rule 9 deferral drafts (unnumbered — orchestrator assigns IDs)

1. **Rib-mode square-tower replanning + `limit_depth_by_height` rib extension.** Implement `WipeTower::plan_tower_new`-style square width and re-planning for `wipe_tower_wall_type = rib` (reconciling `DIV-1`/`DEV-226`), paired with the Type1/Type2 selector (`DEV-215`).
2. **Canonical gap-wall cut (`use_gap_wall` / `construct_gap_for_skip_points`).** Port still approximates `prime_tower_skip_points` by dropping the closing vertex of non-cone wall loops rather than cutting a real skip-point corridor; reconcile with emitter-side travel avoidance (`DEV-217`).
3. **Extra-flow E/width semantics reconciliation.** Re-examine `WipeTower2::toolchange_Wipe`'s analyzer line width vs extrusion flow vs `get_wipe_depth` against AC-9's `width = 2*line_width` and `flow_factor = 2.0` contract (`DEV-228`/`DIV-4`).
4. **Top-layer degenerate wall in smooth timelapse / idle layer body schedule.** `tower_top_z` currently reads max z over body-emitting layers (`DEV-227`); if canonical `m_wipe_tower_height` includes non-body top layers, align once a plan-wide height is exposed.
