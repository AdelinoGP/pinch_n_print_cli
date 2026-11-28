# Implementation Plan: test-quality-remediation_17_gcode

These steps are test-only. Each step leaves the tree compiling. Before Step 1, re-derive the census and `#[test]` counts listed in `packet.spec.md` §Census, and record any drift. Every test command runs after `set -o pipefail; mkdir -p target` and tees to `target/test-output.log`. Read results from the log; never re-run a test to see more output.

## Step 1: Merge the relative-extrusion pairs

- Objective: fold the four `rejects_*` tests into their positive counterparts, keeping the union of inputs, and give the delta test an exact oracle.
- Surface: `crates/slicer-gcode/tests/gcode_relative_extrusion_tdd.rs`
  - Delete `rejects_m82_in_relative_mode` (survivor `default_is_relative_m83`).
  - Delete `rejects_xyzf_drift_across_modes` (survivor `xyzf_unchanged_across_modes`).
  - `absolute_mode_when_flag_false`: iterate over `[0.12345, 0.24690, 0.37035]` and `[0.1, 0.2, 0.35]`, keeping every existing assertion for each input. Then delete `rejects_m83_or_deltas_in_absolute_mode`.
  - `e_values_are_per_move_deltas`: iterate over `[0.05, 0.12, 0.22, 0.35, 0.50]` and `(1..=8).map(|i| i as f32 * 0.15)`. For each input, assert that the emitted E count equals the input count and that each emitted E is within `1e-5` of `abs[i] - abs[i-1]`, with `abs[-1] = 0`. Then delete `rejects_monotonic_e_run`.
  - Leave `delta_sum_matches_absolute_per_g92_block` and `absolute_mode_gcode_retract_emits_updated_absolute_e_position` unchanged.
- Verify: `cargo test -p slicer-gcode --test gcode_relative_extrusion_tdd 2>&1 | tee target/test-output.log` reports `6 passed`. Then run the AC-N3 scratch control and restore the edit.
- Done when: AC-1 and AC-N3 hold.

## Step 2: Retire the four single-file duplicates

- Objective: remove the subsumed tests named in the survivor map.
- Surface:
  - `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs`: delete `default_is_marlin`.
  - `crates/slicer-gcode/tests/finalization_aware_travel_tdd.rs`: extract the four-invariant snapshot-and-compare logic into a file-local helper. Make `reconciliation_preserves_model_extrusion_entity_order` run it over two fixtures:
    - the existing five-entity fixture;
    - the `[OuterWall, WipeTower (topo 1), OuterWall (topo 2)]` fixture moved from `reconciliation_preserves_model_extrusion_entity_order_with_wipe_tower`.

    Then delete `reconciliation_preserves_model_extrusion_entity_order_with_wipe_tower`.
  - `crates/slicer-gcode/tests/m73.rs`: delete `filament_stats_block_falls_back_to_first_density_for_missing_tools`. Add its fallback rationale to the doc comment of `filament_stats_block_two_tools_with_density`.
  - `crates/slicer-gcode/tests/thumbnail_formats_tdd.rs`: delete `rendered_thumbnail_format_tag_png`. If `encode_base64` is then unused in the file, drop it from the `use` list.
- Verify: run the four AC-2 commands.
- Done when: AC-2 and AC-3 hold.

## Step 3: Drive the feedrate negatives through the real emitter

- Objective: replace the scaffolding negatives with corruption controls over real `DefaultGCodeEmitter` output, sharing one predicate with the positive tests.
- Surface: `crates/slicer-gcode/tests/gcode_feedrate_emission_tdd.rs`
  - Add the helpers `passes_distinct_feedrate_contract(&GCodeIR) -> bool` and `max_moves_without_f(&GCodeIR) -> usize`, plus a `clear_move_feedrates(&GCodeIR) -> GCodeIR` corruption helper that sets every `Move.f` to `None`.
  - `distinct_feedrates_present`: replace its inline loop with `assert!(passes_distinct_feedrate_contract(&gcode_ir))`. Extract its two-entity layer into a fixture fn so it can be reused.
  - `f_token_within_200_lines`: keep the per-`Move` check unchanged; add no `max_moves_without_f` assertion (it would be implied, so decorative).
  - Rewrite `rejects_only_retract_speed` and `rejects_stale_f_window` per `packet.spec.md` §Feedrate predicates. Reuse `p189_point`, `p189_entity` and `p189_no_simplification_config` for the 260-point zigzag.
  - Every new `LayerCollectionIR` / `PrintEntity` literal uses `..`.
- Verify: `cargo test -p slicer-gcode --test gcode_feedrate_emission_tdd 2>&1 | tee target/test-output.log` reports `17 passed`. Then run the AC-N2 scratch controls and restore the file.
- Done when: AC-4, AC-N1 and AC-N2 hold.

## Step 4: Remove the `emit.rs` twin and the getter readback

- Objective: delete the duplicate role-marker test and the version-getter readback test from `emit::tests`.
- Surface: the `#[cfg(test)] mod tests` in `crates/slicer-gcode/src/emit.rs`
  - Delete `base_interface_role_maps_to_support_interface_marker` and `default_gcode_emitter_stores_slicer_version`.
  - Leave the module's `use super::*;` and `print_entity_base` imports in place. The remaining tests still use them; drop an import only if clippy reports it unused.
  - Do not touch `crates/slicer-gcode/src/lib.rs`.
- Verify: run the AC-5 and AC-6 commands.
- Done when: AC-5 and AC-6 hold.

## Step 5: Census, ledger and gates

- Objective: record the wave.
- Surface:
  - `docs/specs/test-quality-remediation-census.json`: replace only the `slicer-gcode` key with the 18 test targets from `cargo metadata --no-deps --format-version 1`, as `{target, required}` entries in the existing shape. `property_gcode` gets `["property_testing"]`.
  - `docs/specs/test-quality-remediation-plan.md`: one update to the §7 `gcode` row, setting state `done`. Name the retired and merged symbols, point to this packet's survivor map for surviving coverage, give `cargo test -p slicer-gcode --no-fail-fast` as the validation command, and record the `slicer_version()` getter gap as the remaining gap.
- Verify: run AC-7, AC-8 and every Verification gate in `packet.spec.md`.
- Done when: all ACs and gates pass, and `check-test-quality --report` shows 0 unwaived findings on the touched paths.
