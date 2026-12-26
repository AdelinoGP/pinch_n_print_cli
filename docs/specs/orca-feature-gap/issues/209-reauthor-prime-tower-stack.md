# 209 — Re-author the prime-tower stack (packets 02, 03, 04, 20, 05(b))

Type: task
Status: resolved
Assignee: design sub-agent
Blocked by: 159, 171 (packet 54 two-tier tool model: `wipe_tower_filament`, per-filament `filament_tower_*`), 173 (per-filament temperature seam for 03's interface temperature)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P1). Rewrite the prime-tower draft packets once, as the modern
two-file standard requires, against the current tree:

- **Fold `orca-feature-gaps_02` into `_20`.** The map ruling says the tower
  framework, brim-width and infill-gap keys are not declared before the tower
  body exists.
- **Re-seam `_03`.** Check whether a whole new module for one `Temperature`
  command is justified, or whether the emitter or the 173 seam should consume
  it. All `filament_tower_*` keys are per-filament under ADR-0075. Splitting
  ramming/geometry from interface temperature is allowed.
- **`_04`.** Reconcile DIV-1 (skip `plan_tower_new`) with `_20`'s `plan_tower`.
- **`_20`.** Respect packet 58's forced `enable_prime_tower = false` for
  by-object multi-object prints.
- **`_05(b)`.** Add the wipe-tower-corner bed check.

The per-packet drift, the systemic findings S1–S14 and the padding twins to
delete are in [158's asset](./158-asset-packet-drift-triage.md) (rows 02, 03,
04, 05, 20). Re-derive DEV/ADR IDs at the point of use. Record the late-merge
delta from 159 before starting.

Delete the superseded draft directories (`git rm`) in the authoring commit.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** upstream belt printing added `belt_purge_tower_*` and the belt purge prism on top of flush-into (`64ce24c2`); the tower body must compose with it.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) & [166](./166-queue-pre-snapshot-source-omissions.md) (2026-12-04):** add `filament_prime_volume` (`_20`, `coFloats` `45.0`, `vector_scope = tool`), `filament_cooling_before_tower` (`_03`, `coFloats` `10.0`, `vector_scope = tool`, dual read in `WipeTower::set_extruder` + `GCode::update_placeholder_parser_with_variant_params`), `tool_change_on_wipe_tower` (`_20`, `coBool` `false`), and `wait_for_temp_on_wipe_tower` (Type2 tower park wait + pre-toolchange `M104`).

## Answer

Re-authored the prime-tower stack into the two-file SOTA packet standard (`packet.spec.md` + `implementation-plan.md`) under Authoring Rules 1–6, 8, 9, ADR-0075, and `docs/22_test_quality.md`, re-grounded against implemented packet `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`, draft packet `orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`, packet 58's by-object override, the late-merge `belt_purge_tower_*` delta, and `OrcaSlicerDocumented`:

### Packet dispositions

1. **`orca-feature-gaps_02_prime-tower-geometry-keys` → superseded (folded into `_20`).** Legacy 6-file draft removed and replaced with a `status: superseded` tombstone (`superseded_by: orca-feature-gaps_20_prime-tower-body-parity`). Its 4 keys (`prime_tower_infill_gap`, `prime_tower_brim_width`, `prime_tower_enable_framework`, host-owned `layer_height` co-declaration with no `default`), per-layer depth model, first-layer brim builder, Auto brim height formula, and `ORCA_CONFIG_PADDING` twin deletion (`prime_tower_brim_width`) now live in `_20`.
2. **`orca-feature-gaps_03_prime-tower-interface-and-ramming` → re-authored (2-file SOTA, re-seamed — zero new core modules).** Legacy `requirements.md`, `design.md`, `task-map.md`, and `preflight-report.md` removed.
   - Drops the legacy draft's proposed 25th core module (`prime-tower-interface`) and re-seats `filament_tower_interface_print_temp`, `enable_tower_interface_cooldown_during_tower`, and folded `filament_cooling_before_tower` onto existing `modules/core-modules/machine-gcode-emit`, reusing packet 66's per-tool thermal seam (`nozzle_temperature`, `nozzle_temperature_initial_layer`, `tool_config_value`, `vector_lookup`, `GcodeOutputBuilder::push_temperature`).
   - All 6 `filament_*` keys now use ADR-0075 `vector_scope = "tool"` (superseding legacy `D-254b-1`).
   - Fixes two canonical bugs caught by re-reading `OrcaSlicerDocumented`:
     - `filament_tower_interface_print_temp == -1` resolves canonically to `nozzle_temperature_range_high` (`WipeTower.cpp::set_extruder` & `WipeTower2.cpp::set_extruder`), which is already declared in `machine-gcode-emit.toml` (retires legacy `D-254b-2`).
     - `enable_tower_interface_cooldown_during_tower` chooses whether non-blocking `M104` cooldown to `base_temp` fires **before** (`true`) or **after** (`false`) the wipe run (`WipeTower2.cpp::tool_change`), after blocking `M109` (unless suppressed by `wait_for_temp_on_wipe_tower`).
   - `enable_tower_interface_features` is co-declared identically on `machine-gcode-emit.toml` so `assemble_registry` reconciles both declarations cleanly.
3. **`orca-feature-gaps_04_wipe-tower-geometry-keys` → re-authored (2-file SOTA).** Legacy `requirements.md`, `design.md`, and `task-map.md` removed.
   - Keeps the 7 wall/rotation/extra-flow keys on `wipe-tower`.
   - Fixes cone geometry to **two** symmetric 40-segment arcs (top `ru → lu`, mirrored bottom `ld → rd`) matching `WipeTower2.cpp::generate_support_cone_wall`, and fillet trigger to `abs(ab.dot(bc)) < abs(cos(30°))` matching `WipeTower2.cpp::rounding_polygon`.
   - Deletes `ORCA_CONFIG_PADDING` twin `("wipe_tower_rotation_angle", "0")` in `crates/slicer-gcode/src/serialize.rs` (S4 canary disjointness).
   - Reconciles `DIV-1` (no rib-mode square-tower re-planning) with `_20`'s `plan_tower_depths`: wall generation uses `_20`'s `(tower_width, planned_layer_depth, tower_top_z)` without mutating `tower_width`.
   - Confirms `wipe_tower_wall_type` stays in-module mode branching (Rule 4 Q8, not ADR-0076 holder-only), `wipe_tower_bridging` / `wipe_tower_no_sparse_layers` moved to `_20`, and `wipe_tower_max_purge_speed` is already live in `crates/slicer-ir/src/feedrate.rs`.
4. **`orca-feature-gaps_05_wipe-tower-bed-exclude-area` → surgical `05(b)` migration note only.** Legacy sibling files are preserved untouched because ticket `210` still owns `05(a)` (`bed_exclude_area` host object validator in `slicer_runtime::sequential_print::validate_sequential_print_clearance`) and `05(c)` (`start_end_points` / `travel_point_*`). `05(b)` (the wipe-tower corner check against `bed_exclude_area`) moved into `_20`.
5. **`orca-feature-gaps_20_prime-tower-body-parity` → re-authored (2-file SOTA, absorbs `_02`, `05(b)`, and 165/166 folds).** Legacy `requirements.md`, `design.md`, and `task-map.md` removed.
   - Adds `prime_tower_infill_gap`, `prime_tower_brim_width`, `prime_tower_enable_framework`, `layer_height` (no `default`, S9), `bed_exclude_area` (no `default`, co-declared with `210`), `filament_prime_volume` (`vector_scope = "tool"`, no `default` so explicit `prime_volume` overrides are preserved), `tool_change_on_wipe_tower` (pre-`Tx` zero-E travel in `crates/slicer-gcode/src/emit.rs`), and `wait_for_temp_on_wipe_tower` (on `machine-gcode-emit.toml`: pre-`Tx` non-blocking `M104` + blocking `M109` at tower run entry, suppressing duplicate `M109` from `_03`).
   - Deletes `ORCA_CONFIG_PADDING` twins `("prime_tower_brim_width", "3")` and `("wipe_tower_no_sparse_layers", "0")` (S4).
   - Respects packet 58's forced `enable_prime_tower = false` for `PrintSequence::ByObject && mesh_ir.objects.len() > 1` (`crates/slicer-runtime/src/run.rs`) even when `timelapse_type == "smooth"`.
   - Composes with the late-merge `belt_purge_tower_*` delta (`belt_floor.is_some() && belt_purge_tower_enabled` early return, `belt_floor.clip_polyline_above_floor` on all emitted body/brim/wall paths, `has_belt_purge_target` in `crates/slicer-gcode/src/emit.rs`).
   - Uses live `slicer_sdk::host::extruder_count() > 1` for `machine-gcode-emit`'s timelapse gate (already closed by ADR-0075).
   - Drops frozen `DEV-201/202/203` IDs (already taken in `docs/DEVIATION_LOG.md`) in favor of re-derivation at closure.

### Rule 9 deferral ticket drafts (returned for sequential numbering)

1. **`purge_in_prime_tower` (`PrintConfig.cpp::init_fff_params`, `coBool`, default `true`):** requires a flush-volume matrix zeroing / tool-ordering model (`ToolOrdering.cpp::reorder_extruders_for_minimum_flush_volume`, `Print.cpp::_make_wipe_tower`). Absent from `ORCA_CONFIG_PADDING`.
2. **`single_extruder_multi_material` (`PrintConfig.cpp::init_fff_params`, `coBool`, default `true`):** requires SEMM toolchange/temperature/ooze branching (`GCode.cpp::_do_export`, `WipeTower2.cpp::wait_for_temp_enabled`, `Print.cpp::_make_wipe_tower`); excluded from `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) because `GCodeProcessor` reads it. Also tracks the `wait_for_temp_on_wipe_tower && !single_extruder_multi_material` guard in `_20` and packet 66's layer-2 guard.
3. **`wipe_tower_extra_spacing` (`PrintConfig.cpp::init_fff_params`, `coPercent`, min `100`, max `300`):** Type2 ramming/wipe `y_step` multiplier (`WipeTower2.cpp::WipeTower2` ctor → `toolchange_Unload`, `set_toolchange`). Absent from `ORCA_CONFIG_PADDING`.
4. **Staged MMU unload/load cooling moves (`WipeTower2.cpp::toolchange_Unload` / `toolchange_Load`):** multi-stage retraction/cooling state machine beyond `_03`'s ramming zigzag.
5. **Emitter-side travel-avoid-perimeter routing through skip-point gaps (`GCode.cpp::WipeTowerIntegration::append_tcr` / `travel_to_tower_gap`):** travel-planning facility consuming `_20`'s `prime_tower_skip_points` gap corridor.
6. **Single-tower union (`wipe_tower_type`) & soluble-lookahead solid trigger:** separate Type1/Type2 tower selection and per-filament solubility lookahead beyond `_20`'s first-layer solid rule.

### Housekeeping for orchestrator commit

- Update `docs/specs/orca-feature-gap/map.md` (mark `209` resolved, record `_02` folded into `_20`, `05(b)` absorbed into `_20`, `_03` re-seamed onto `machine-gcode-emit` + packet 66, and note recommended landing order `66` → `20` → `03` → `04`).
- Optionally `git rm -r docs/spec_packets/orca-feature-gaps_02_prime-tower-geometry-keys` once `map.md` references are updated.
- File sequential numbered tickets from the 6 Rule 9 deferral drafts above.

