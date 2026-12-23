# Implementation Plan: module-state-machines

Five code steps, then the guest rebuild and the one docs row the deviation log owes. Ordering is load-bearing twice: Step 1 is the only behaviour change (`M-07`) and lands before any pure representation change, so a fixture shift can be attributed to one cause; and Step 3 moves the DFS visit state out of `SupportElementState` **before** Step 4 folds the remaining `marked` meaning into `PlacementState`, so `marked` is deleted exactly once and every step leaves the crate compiling. The criteria are split to match: AC-6's `!marked` half is checkable at Step 3, while AC-6b's `placement` half cannot exist until Step 4 has introduced the enum. Steps 1–4 touch only `tree-support-planner`; Step 5 touches only `part-cooling`. Nothing in this packet needs `--features` on the two module crates (`property_testing` gates `src/property_tests.rs`, which this packet does not modify).

`SupportElementState`'s fields are `pub`, so every step's "fallout" line names the read and write sites that move with the field.

## Step 1: `RoofRecovery` replaces `missing_roof_layers` + `roof_recovery_dtt` (`M-07`)

- Objective: make "a roof depth with no pending layer" unrepresentable, so `propagate_down` can no longer manufacture a stale depth for `merge_support_element_states` to pair with a live count. This is the packet's only behaviour change.
- Surface:
  - `modules/core-modules/tree-support-planner/src/organic/initial_areas.rs` `RoofRecovery`: new `pub enum` as specified in D1, with `pending(pending_layers: usize, recovery_depth: usize) -> Self`, `tick(self) -> Self`, `depth(self) -> Option<usize>`, `remaining(self) -> usize`, and `merge_of(first: Self, second: Self) -> Self`; `use std::num::NonZeroUsize;` at the head of the file.
  - `modules/core-modules/tree-support-planner/src/organic/initial_areas.rs` `SupportElementState`: replace the two `usize` fields with `pub roof_recovery: RoofRecovery`, delete `set_pending_roof_recovery` and `has_pending_roof_recovery`, make `propagate_down` call `dst.roof_recovery = dst.roof_recovery.tick()`, and replace the manual `impl Default` with `#[derive(Default)]` on the struct (every remaining field is `Default`, `AreaIncreaseSettings::default()` already holds the intended non-zero `avoid_type`, and `Point2` derives `Default`). Keep the field order of the remaining fields as it is, so the diff is a substitution rather than a reordering.
  - `modules/core-modules/tree-support-planner/src/organic/initial_areas.rs` `RichInterfacePlacer::add_point_as_influence_area`: `state.roof_recovery = RoofRecovery::pending(dont_move_until, roof_recovery_dtt)` replaces the `force_tip_to_roof` call to `set_pending_roof_recovery`.
  - `modules/core-modules/tree-support-planner/src/organic/pathing.rs` `merge_support_element_states`: drop the `..SupportElementState::default()`-based `set_pending_roof_recovery(max, max)` and assign `roof_recovery: RoofRecovery::merge_of(first.roof_recovery, second.roof_recovery)` inside the struct literal.
  - `modules/core-modules/tree-support-planner/src/organic/draw.rs` `recover_pending_branch_roofs`: replace the `has_pending_roof_recovery()` guard and the two `st.roof_recovery_dtt` reads with one `let Some(roof_depth) = st.roof_recovery.depth() else { break };` placed where the guard is today, keeping the `break`/`continue` split exactly as it is (`break` on no pending recovery, `continue` on an out-of-range layer, an empty slice, or `roof_depth > interface_placer.num_top_interface_layers`).
- New contract: `RoofRecovery::pending`, `tick`, `depth`, `remaining`, `merge_of` as above; `SupportElementState.roof_recovery` replaces two public fields.
- Fallout: the manual `impl Default` assignment block is deleted with the derive, so every `..SupportElementState::default()` site (including `RichInterfacePlacer::add_point_as_influence_area`'s literal and the two `tests/organic_tree_engine_tdd.rs` literals) keeps compiling untouched; the only other sites are `draw::recover_pending_branch_roofs` and `merge_support_element_states`'s arming call, both listed above.
- Verify: `cargo test -p tree-support-planner --lib -- propagate_down_retires_the_roof_depth_with_the_last_pending_layer 2>&1 | tee target/test-output.log | tail -5`, then the same for `merge_pairs_a_live_roof_depth_and_drops_a_ticked_out_one`, `zero_pending_layers_arm_nothing`, and `cargo test -p tree-support-planner --test organic_tree_engine_tdd -- recover_pending_branch_roofs_stops_at_the_first_element_without_pending_recovery`.
- Done when: AC-1, AC-2, AC-3, and AC-N2 pass, and `cargo test -p tree-support-planner 2>&1 | tee target/test-output.log` is green — including `draw_recovers_pending_roofs_and_projects_bottom_interfaces_without_off_by_one`, which drives the real recovery path.

## Step 2: `PropagationOutcome` replaces `lost` + `verylost`

- Objective: one answer to "how did this element grow down", replacing a write-only bool beside a once-read bool.
- Surface:
  - `modules/core-modules/tree-support-planner/src/organic/initial_areas.rs` `PropagationOutcome`: new `pub enum` as specified in D2 with `is_lost(self) -> bool` and `is_recovered(self) -> bool`, added to `SupportElementState` as `pub propagation: PropagationOutcome`.
  - `modules/core-modules/tree-support-planner/src/organic/pathing.rs` `create_layer_pathing`: `st.propagation = PropagationOutcome::Recovered` in the `!area_settings.no_error` arm (where `st.lost = true` is today) and `p_state.propagation = PropagationOutcome::Lost` where `p_state.verylost = true` is today.
  - `modules/core-modules/tree-support-planner/src/organic/draw.rs` `organic_draw_branches`: `if first_state.propagation.is_lost()` replaces `if first_state.verylost`.
- Fallout: `merge_support_element_states` keeps building through `..SupportElementState::default()`, so a merge still resets the outcome to `Regular`; AC-5 pins that rather than changing it. No other read site exists (`rg '\.lost\b|\.verylost\b' modules/core-modules/tree-support-planner` returns only the sites above).
- Verify: `cargo test -p tree-support-planner --lib -- merge_resets_the_propagation_outcome_to_regular 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-5 passes and `cargo test -p tree-support-planner --test organic_tree_engine_tdd 2>&1 | tee target/test-output.log` is green.

## Step 3: the DFS visit state leaves `SupportElementState`

- Objective: stop one bool from serving two traversals, so Step 4 can fold `marked`'s remaining meaning into `PlacementState` without losing the DFS protocol.
- Surface:
  - `modules/core-modules/tree-support-planner/src/organic/draw.rs` `extract_trees`: take `move_bounds: &MoveBounds`, delete the reset loop over `el.state.marked`, allocate `let mut visited: Vec<Vec<bool>> = move_bounds.iter().map(|layer| vec![false; layer.len()]).collect();`, and read the "unvisited with parents" predicate from `visited[layer_idx][elem_idx]`.
  - `modules/core-modules/tree-support-planner/src/organic/draw.rs` `visit_recursive`: take `visited: &mut [Vec<bool>]` as a second parameter and set `visited[layer_idx][elem_idx] = true` at the three sites that set `state.marked` today.
  - `modules/core-modules/tree-support-planner/src/organic/draw.rs` `organic_draw_branches`: passes `move_bounds` unchanged through the `&mut`-to-`&` reborrow.
- Fallout: `SupportElementState.marked` is still read by `pathing.rs` at this point, so the field stays until Step 4; `tests/organic_tree_engine_tdd.rs`'s existing `extract_trees(&mut move_bounds)` calls keep compiling, and the new AC-6 test calls through `&move_bounds`.
- Verify: `cargo test -p tree-support-planner --test organic_tree_engine_tdd -- extract_trees_is_a_read_that_repeats 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-6 passes — the `!marked` half; AC-6b's `placement` assertion is owed by Step 4, which is when the enum that names `Unreached` exists — and the existing `draw_extrude_branch_slices_to_positive_ccw_area_and_flat_foot` is green without edits.

## Step 4: `PlacementState` replaces `marked` (placement meaning) + `deleted`

- Objective: one enum for the bottom-up placement sweep, with the tombstone terminal so a per-layer reset cannot resurrect it.
- Surface:
  - `modules/core-modules/tree-support-planner/src/organic/initial_areas.rs` `PlacementState`: new `pub enum` as specified in D3 with `is_deleted(self) -> bool`, `is_reached(self) -> bool`, `clear_reached(&mut self)`; `SupportElementState` drops `marked` and `deleted` and gains `pub placement: PlacementState`.
  - `modules/core-modules/tree-support-planner/src/organic/pathing.rs` `set_points_on_areas`: skip a `Deleted` parent as today, then assign `next.state.placement = PlacementState::Reached`.
  - `modules/core-modules/tree-support-planner/src/organic/pathing.rs` `create_nodes_from_area`: the two reset loops become `el.state.placement.clear_reached()`; `if move_bounds[layer_idx][elem_idx].state.deleted` reads become `... .placement.is_deleted()`; the `target_height` rule becomes `el.state.placement == PlacementState::Unreached && !is_promoted && el.state.target_height == layer_idx`; its two tombstone assignments become `PlacementState::Deleted`.
  - `modules/core-modules/tree-support-planner/src/organic/pathing.rs` `set_to_model_contact_to_model_gracious`: `move_bounds[c_layer][c_idx].state.placement = PlacementState::Deleted`.
  - `modules/core-modules/tree-support-planner/src/organic/pathing.rs` `remove_deleted_elements`: both `state.deleted` reads become `state.placement.is_deleted()`.
- Fallout: no test in the crate sets or asserts `marked`/`deleted`; the two `tests/organic_tree_engine_tdd.rs` literals use `..SupportElementState::default()`, which now supplies `PlacementState::Unreached`.
- Verify: `cargo test -p tree-support-planner --lib -- set_points_on_areas_marks_reached_without_resurrecting_a_tombstone 2>&1 | tee target/test-output.log | tail -5`, then `cargo test -p tree-support-planner --test organic_tree_engine_tdd -- extract_trees_is_a_read_that_repeats 2>&1 | tee target/test-output.log | tail -5` for AC-6b's rewritten assertion.
- Done when: AC-4 and AC-6b pass, `rg 'state\.marked|state\.deleted' modules/core-modules/tree-support-planner/src` returns nothing, and `cargo test -p tree-support-planner 2>&1 | tee target/test-output.log` is green.

## Step 5: `OverhangRun` replaces `in_overhang` + `cached_event_speed` (`MX-009`)

- Objective: give the per-layer overhang fan protocol one owner whose variant set is its state set, with the cached event speed carried only where it exists, and leave the emitted annotations byte-identical.
- Surface:
  - `modules/core-modules/part-cooling/src/lib.rs`: new private `enum OverhangRun { Idle, Open { fan_s: u8 }, Closed { fan_s: u8 } }` as specified in D5.
  - `modules/core-modules/part-cooling/src/lib.rs` `PartCooling::emit_overhang_fan_runs(&self, view: &LayerCollectionView, layer_index: u32, base_fan_s: u8, output: &mut FinalizationOutputBuilder)`: the six-arm `match (run, is_overhang)` walk described in D5, with no catch-all arm; it replaces the `if self.enable_overhang_bridge_fan` block's two locals and two branches.
  - `modules/core-modules/part-cooling/src/lib.rs` `PartCooling::run_finalization`: computes `layer_time` and `base_speed` as today, pushes the layer duty through `push_fan_speed` as today, and calls the new walk when `enable_overhang_bridge_fan` is set. The empty-`layers` early return, the `fan_max_speed == 0.0` early return, and the trailing `M107` at `after_entity_index: u32::MAX` are untouched.
- Fallout: `tests/part_cooling_tdd.rs`'s existing assertions all keep their exact strings and anchors (`first_layers_disabled_then_fan_on`, `overhang_region_bumps_fan`, `overhang_at_or_below_base_does_not_bump`, `overhang_fan_disabled_no_bump`, `fan_max_speed_zero_emits_single_m107`, `interpolation_band_*`, `full_fan_speed_layer_ramp`, `pwm_floor_*`, `reduce_fan_idle_at_min`); AC-7 and AC-N1 are the only additions.
- Verify: `cargo test -p part-cooling --test part_cooling_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-7 and AC-N1 pass, every pre-existing test in that binary is green with no edit, and `cargo test -p slicer-gcode --test by_object_emission_tdd 2>&1 | tee target/test-output.log` is green — AC-8, the cross-crate pin on the producer order.

## Step 6: rebuild both guests and close the gates

- Objective: restore guest freshness for the two edited directories and prove the rebuilt artifacts slice correctly.
- Surface: no source edit. `cargo xtask build-guests` rebuilds only the stale guests; `modules/core-modules/tree-support-planner/tree-support-planner.wasm` and `modules/core-modules/part-cooling/part-cooling.wasm` are the only two that should be reported stale first.
- Verify: `cargo build --workspace`, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo xtask check-literals`, `cargo xtask check-test-quality`, `cargo check -p pnp-cli --features integrated-tree-support-planner,integrated-part-cooling --all-targets`, `cargo xtask build-guests --check` (exit `0`), `cargo test -p pnp-cli --test visual_debug_organic_tree_tdd 2>&1 | tee target/test-output.log`.
- Done when: `build-guests --check` exits `0` (exit `3` is infrastructure and must be re-run, never read as clean), the CLI organic-tree test is green against the rebuilt artifact, and no `crates/` source or `crates/slicer-gcode/tests/by_object_emission_tdd.rs` file was edited.

## Step 7: file the `MX-009` deviation row and regenerate the deviation map

- Objective: discharge `MX-009`'s `gcode_parity_risk` the second sanctioned way, because D5 keeps every emitted command byte-identical. Canonical behaviour is already established in D5 — `CoolingBuffer::apply_layer_cooldown` (`src/libslic3r/GCode/CoolingBuffer.cpp`) for the run protocol, `GCodeWriter::set_fan` (`src/libslic3r/GCodeWriter.cpp`) for the zero-fan text — so this step records the surviving divergence and changes no Rust.
- Surface:
  - `docs/DEVIATION_LOG.md` — append the `DEV-211` placeholder row quoted verbatim under D5's `Deviation to record` subsection, after re-deriving the id from the highest `DEV-NNN` in the file (`DEV-210` at authoring) and renumbering the row if a packet claimed the number in between. **Pre-existing baseline hazard:** on the current baseline tree, `docs/DEVIATION_LOG.md` contains a pre-existing duplicate `DEV-209` (lines 20 and 22) that causes `cargo xtask check-deviations --check` to exit `2`; if still present when Step 7 executes, renumber the duplicate row first so the log is valid before regenerating doc 07. No other row is added or closed.
  - `docs/07_implementation_status.md` — no hand edit: `cargo xtask check-deviations` rewrites the block between the `open-deviations` markers from the log.
- Verify: `cargo xtask check-deviations`, then `cargo xtask check-deviations --check` (exit `0`), `rg -q 'rust-audit-remediation_16_module-state-machines' docs/DEVIATION_LOG.md`, and `git diff --stat docs/` naming only the log and the regenerated map.
- Done when: `check-deviations --check` exits `0`, the new row is the only row added to the log (aside from clearing the pre-existing `DEV-209` duplicate id if still unfixed on the branch), and no existing `Status` cell changed.
