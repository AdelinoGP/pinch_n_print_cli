---
packet: test-quality-remediation_25_runtime-planner-fidelity
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (Packet Queue row #25; task ids runtime/WORLD-Z, runtime/PRECEDENCE, runtime/SUPPORT)
---

# Runtime planner fidelity: WORLD-Z, PRECEDENCE and SUPPORT tests on the real planner

## Goal

The §5.11 runtime WORLD-Z, PRECEDENCE and SUPPORT tests assert outputs that the production planner, region mapper and support modules actually produced, with a nonempty population before every loop. The expected values come from analytic layer schedules and input fixtures, not from scripted runners. The `| runtime |` §7 ledger row records this packet.

## Why

The WORLD-Z files (`crates/slicer-runtime/tests/unit/translated_object_z_floor_tdd.rs`, `transformed_model_world_z_tdd.rs`, `multi_object_transform_world_z_tdd.rs`) never run a planner. Each injects a hand-built `LayerPlanIR` through a `ScriptedRunner` / `ScriptedLayerPlanningRunner` and then asserts that the blackboard holds the plan it injected (docs/22 §2.7). Grounding against the real planner falsifies their premises:

- `layer-planner-default` (`modules/core-modules/layer-planner-default/src/lib.rs`, `generate_object_layers_f64`) plans bed-relative tops from `object_height` alone.
- `object_height` is `world_z_extent.1 - world_z_extent.0` (`crates/slicer-runtime/src/run.rs`, `resolve_runtime_scopes` feeding `slicer_config::query_z_grid` and `layer_top_zs`). A +10 mm translation therefore does not move any print Z, and "global_layers[0].z >= 10.0" is false in production.
- The real merge (`merge_different_heights`) is a union of each object's native tops with catch-up rows. It is not an LCM-quantised grid.
- `slicer_wasm_host::marshal::in_` (`crates/slicer-wasm-host/src/marshal/in_.rs`) always writes `is_sync_layer: false`.

`scenario_traces_tdd::scenario_1_mixed_heights_indices_are_monotonic_and_sync_window_is_marked` (`crates/slicer-runtime/tests/e2e/scenario_traces_tdd.rs`) asserts invariants over a `Vec<GlobalLayer>` the test wrote itself. Several SUPPORT tests loop over empty populations. One example is `support_plan_has_finite_branch_paths` on the traditional plan, whose `skeleton` is always `None`; it is docs/22 §2.3's own example. Others check a field their name does not mean, or simulate the module decision they claim to observe.

This packet only strengthens tests; row #24 does the merges. Grounding forces 4 retirements in one file, because those test names claim properties that have no IR field (justified below). Every other edit keeps the test count.

## Scope

- In: test functions and test-only helpers in the files of the disposition table. The `slicer-runtime` key of `docs/specs/test-quality-remediation-census.json` (verify-only refresh). The `| runtime |` row of the §7 ledger in `docs/specs/test-quality-remediation-plan.md`.
- Out:
  - Any production change, including the floating-object slicing gap and the docs/10 drift (see Open questions).
  - `crates/slicer-runtime/tests/unit/rotated_object_world_extent_tdd.rs`, which is not a WORLD-Z item.
  - Section A commit-path tests in `live_layer_support_tdd.rs` that are not disable/blocker/enforcer decisions (`tree_support_dispatch_commits_support_material_paths`, `traditional_support_dispatch_commits_support_material_paths`, `live_support_dispatch_is_deterministic_across_repeated_runs`).
  - Every file row #24 or row #26 edits, including `crates/slicer-runtime/tests/e2e/acceptance_gate_gaps_tdd.rs` (PRECEDENCE there is RESOLVED, and #26 owns the file).
  - Guest rebuilds as packet scope.

## Depends on

- `docs/spec_packets/test-quality-remediation_24_runtime-registration-and-merges/` (draft; queue status `generated`): implementation must wait for #24 to land. #24 regenerates the `slicer-runtime` census key, removes the `support_family_routing` target and writes the first `| runtime |` ledger state. This packet edits none of #24's files and cites none of the names #24 removes. #24's disposition table and survivor map leave every file below untouched, so the before counts here equal HEAD at authoring. Step 0 re-derives them.

## Design notes

- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).<!-- snippet: wasm-staleness -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).<!-- snippet: coord-system -->
- Guest freshness is an operational precondition (queue rules). It was stale at authoring because of unrelated uncommitted edits. On `--check` exit 1, run `cargo xtask build-guests`. On exit 3, stop.
- Feature gates: no edited file carries `#![cfg(feature`. `unit`, `e2e`, `integration`, `executor` and `--lib` have no `required-features`, and the default `report` feature is on. So bare `cargo test -p slicer-runtime --test <bucket>` is feature-correct.
- **Real-planner entry.** Planner-driven tests call `slicer_runtime::run::prepare_prepass_context(mesh, config, Vec::new(), &[<repo>/modules/core-modules], true, false)`. This is the prepass prefix of `run_slice`. The pattern is already proven by `layer_range_scope_tdd::both_production_entry_points_share_range_resolution` (`crates/slicer-runtime/tests/integration/layer_range_scope_tdd.rs`).
- Fixtures must set `ObjectMesh.world_z_extent` the way the loader does. For transformed objects use `slicer_model_io::loader::object_world_z_extent(&object)`, and assert its value against the literal extent as a precondition.
- Per-object layer heights go in `ObjectMesh.config.data["layer_height"]`, which `merge_model_scopes` (`crates/slicer-runtime/src/run.rs`) ingests as `ConfigScope::Object`. Global config uses `layer_height = 0.2` and `initial_layer_print_height = 0.2`.
- **Analytic schedule oracle.** An object of height `H`, first layer `f` and layer height `h` has tops `f, f+h, f+2h, …`. A top `t_n` is kept while `t_n - 0.5·step_n < H`, where `step_0 = f` and `step_n = h` (`layer_top_zs`, `crates/slicer-config/src/resolution.rs`; canonical `generate_object_layers`, `Slicing.cpp`). Multi-object plans are the sorted union of native tops (dedup tolerance `1e-6`). An object takes a catch-up row at every union Z that is not one of its native tops and is `<= H + 1e-6`. That row has `catchup_z_bottom` equal to its previous participated Z and `effective_layer_height = z - catchup_z_bottom` (`merge_different_heights`). Literal schedules below were derived by hand from this rule. Compare with tolerance `1e-5` (the existing `assert_literal_schedule` tolerance in `layer_range_scope_tdd.rs`).
- Marker form for tests kept without a body change: `// KEEP-review (runtime-planner-fidelity): <regression input>`, on the line above `#[test]`.
- Stop conditions (never paper over them):
  - `prepare_prepass_context` returns `Err` for a floating or below-floor fixture.
  - Object-scope `layer_height` is rejected.
  - A measured value disagrees with the analytic oracle.
  - A strengthened assertion fails on HEAD production code.

  In each case, record the exact error or value under `## Deviations` and raise it to the user. Do not move a fixture onto the bed, loosen a tolerance or drop an assertion to get green.

### Disposition table and survivor map

Paths are under `crates/slicer-runtime/` unless given in full.

| Item | Disposition | Change (test-only) | Survivor / rename |
|---|---|---|---|
| WORLD-Z `translated_object_z_floor_tdd.rs` | FIX (premise FALSIFIED) | Replace the scripted runner with `prepare_prepass_context`. Replace the single open triangle with a closed 1 mm unit cube translated +10 mm in Z, `world_z_extent = Some((10.0, 11.0))`. The transform must be a real identity-diagonal matrix (`m[0] = m[5] = m[10] = m[15] = 1.0`) with `m[14] = 10.0`. `object_world_z_extent` treats an all-zero matrix as identity, so a `[0.0; 16]` base with only `m[14]` set would silently drop the translation. Assert the plan tops equal `[0.2, 0.4, 0.6, 0.8, 1.0]` and `global_layers[0].z == 0.2`, i.e. no top is `>= 10.0`. Regression input: an object height taken from `z_max` (11.0) instead of `z_max - z_min`, which yields 55 tops. Delete `ScriptedRunner` and the unused fixture fns. | rename `translated_object_z_floor_world_z_anchor` → `translated_object_plan_is_bed_relative` |
| WORLD-Z `transformed_model_world_z_tdd.rs` (3 tests) | FIX | All three go through `prepare_prepass_context`. (a) Rotation: a 1×2×1 mm box (local y ∈ [0, 2]) with the file's existing 90° X matrix (`m[6] = -1`, world z = −y). Its `world_z_extent` is `Some((-2.0, 0.0))`, so height 2 gives the 10 tops `0.2…2.0`. Regression input: height read from local vertices (1.0 mm → 5 tops). (b) Identity unit cube: tops `[0.2, 0.4, 0.6, 0.8, 1.0]`. (c) Unit cube translated +5 mm: tops equal (b) exactly, so the plan is translation-invariant. Delete `ScriptedLayerPlanningRunner` and the hand-built `LayerPlanIR` fixtures. | keep `transformed_model_world_z_through_layer_plan`, `identity_transform_world_z_matches_object_local`; rename `translated_model_world_z_offset_correctly` → `translated_model_plan_is_translation_invariant` |
| WORLD-Z `multi_object_transform_world_z_tdd.rs` (2 tests) | FIX (LCM premise FALSIFIED) | Use the same transforms (A rotated, world [-1, 0]; B +10; C +20) with per-object `layer_height` A 0.4, B 0.2, C 0.3. Two-object tops: union `[0.2, 0.4, 0.6, 0.8, 1.0]`; A native `[0.2, 0.6, 1.0]` with catch-ups at 0.4 and 0.8; B native at all 5. Three-object tops: union `[0.2, 0.4, 0.5, 0.6, 0.8, 1.0, 1.1]`; C native `[0.2, 0.5, 0.8, 1.1]`; A and B are not active at 1.1. Per object, assert the native (`is_catchup_layer == false`) Z set and each catch-up row's `catchup_z_bottom` and `effective_layer_height` per the oracle. Keep the existing `object_participation[id].len() == active-layer count` assertion. Delete the 0.4-grid quantisation check and the scripted runner. | rename `multi_object_lcm_sync_produces_world_space_z_for_both_objects` → `multi_object_plan_is_native_union_with_catchups`; `three_objects_three_transforms_lcm_world_z_correct` → `three_objects_three_transforms_plan_native_union` |
| WORLD-Z below-floor policy | RESOLVED (re-check) | The runtime has no below-floor rejection. `prepare_prepass_context` plans the world-[-1, 0] object (A) from its height, consistent with the model-io resolution in the queue block (`place_bare_mesh_on_bed`, `crates/slicer-model-io/src/loader.rs`). Pinned by A's schedule above. | — |
| PRECEDENCE `acceptance_gate_gaps_tdd.rs` local resolver | RESOLVED | `resolve_winner_for_scope` and its three tests were deleted by commit `b8822af0` (config-scope-resolution-08) along with `ModifierScope`. Only an empty "Modifier resolution precedence" section header remains, and row #26 removes it (#26 owns the file). Production precedence owners: `prepass_modifier_overlap_assigns_geometry_to_highest_priority_first` (`tests/executor/modifier_region_split_tdd.rs`), `identical_modifier_footprints_first_equal_priority_wins` (`crates/slicer-core/tests/algo_region_mapping_tdd.rs`), `scope_stack_matches_hand_authored_precedence_table` (`crates/slicer-config/tests/scope_resolution_tdd.rs`). | those three |
| PRECEDENCE `scenario_traces_tdd.rs` Scenario 1 | FIX (sync premise FALSIFIED) | Drive two closed unit cubes (A `layer_height` 0.2, B 0.3, global first layer 0.2) through `prepare_prepass_context`. Assert:<br>(1) `index` equals the position `0..n`.<br>(2) Z is strictly increasing and equals `[0.2, 0.4, 0.5, 0.6, 0.8, 1.0, 1.1]`.<br>(3) A native `[0.2, 0.4, 0.6, 0.8, 1.0]`, B native `[0.2, 0.5, 0.8, 1.1]`.<br>(4) Catch-ups are exactly A{0.5}, B{0.4, 0.6, 1.0}, each with `catchup_z_bottom < z` and `effective_layer_height == z - catchup_z_bottom`.<br>(5) Region mapping: for every active (layer, object) pair, `ctx.blackboard.region_map()` has at least one `RegionKey` with that `global_layer_index` and `object_id`. Within one `(object_id, region_id)`, every entry's `RegionPlan.stage_modules` module-id lists are identical across layers (docs/10 "no claim transitions").<br>Do not assert `is_sync_layer`. | rename → `scenario_1_mixed_heights_real_plan_has_exact_union_and_catchups` |
| SUPPORT `support_invariants_wedge_tdd.rs` | FIX + 4 retirements | Details in the sub-table below. Count 18 → 14. | see sub-table |
| SUPPORT `live_layer_support_tdd.rs` disable/blocker/enforcer | FIX | Section A builds these decisions by hand and never calls a module. Make `planner_consuming_tier::{render_plan_directly, dispatch_support_opt, traditional_support_wasm}` `pub(super)`. `render_plan_directly`'s signature is unchanged. Then:<br>(a) Disabled: `dispatch_support_opt(traditional_support_wasm(), "com.core.traditional-support", …, Some(Arc::new(SupportPlanIR::default())))` returns `None`. The empty plan is what the planner commits when `enable_support = false` (pinned by `support_disabled_produces_explicit_empty_plan`). Contrast: `plan_for_obj0("traditional", 0, 0.2)` returns `Some` with a nonempty path.<br>(b) Blocker: tree-support `TreeSupport::run_support` through `render_plan_directly(plan_for_obj0("tree", 0, 0.2), …)`. The slice's region 0 carries `PaintSemantic::SupportBlocker` `segment_annotations` on every contour edge (shape as `annotations_with` in `crates/slicer-core/tests/paint_policy.rs`). It yields zero paths, while the unpainted control yields at least one. Decision site: `PaintRegionLayerView::paint_policy_for` (`crates/slicer-sdk/src/traits.rs`), which drives the `SupportPaintPolicy::Blocked => continue` arm in `modules/core-modules/tree-support/src/lib.rs`.<br>(c) Enforcer: build `PaintRegionLayerView::new(0).with_slice_ir(..)` over the region-0 slice painted with `PaintSemantic::SupportEnforcer` on every contour edge, plus an unpainted control. Assert `paint_policy_for(&body_region_expoly()) == SupportPaintPolicy::Enforced` for the painted view and `== SupportPaintPolicy::DefaultEligible` for the control. Then assert that `render_plan_directly(plan_for_obj0("tree", 0, 0.2), …)` on the painted slice yields at least one `SupportMaterial` path. `needs_support` is not set: tree-support's `Enforced \| DefaultEligible => {}` arm ignores it, so a `needs_support` variant could not fail. | keep `disabled_or_ineligible_support_stage_commits_empty_support_ir`; rename `enforcer_forces_live_support_commit_even_when_needs_support_is_false` → `enforcer_paint_is_classified_enforced_and_renders_planned_paths`; rename `blocker_overrides_needs_support_true_at_commit_level` → `blocker_paint_suppresses_planned_tree_support_paths` |
| SUPPORT `support_disabled_no_output.rs` | FIX (absence-with-evidence) | The current fixture has a MeshIR with no objects, so it has no candidates whatever the flag. Its per-layer half commits an empty `SupportIR` from its own `NoSupportLayerRunner`. Rewrite `support_disabled_no_output()`:<br>(1) `support_wedge::prepare_wedge_context(true)` has nonempty `support_analysis().candidates` and plan entries (contrast). `prepare_wedge_context(false)` has both empty.<br>(2) Clone each context's `plan` and keep only the `Layer::Support` stage. Run `execute_per_layer_with_anchored_events(&plan, &ctx.blackboard, &ctx.layer_runner, &NoopLayerProgressSink, &ctx.wasm_handles, &[])`. Enabled has at least one `ExtrusionRole::SupportMaterial` ordered entity. Disabled has none and no anchored events. Both have equal `layers.len()`. If the executor rejects a stage-filtered plan, run the unfiltered `ctx.plan` with the same assertions and record it under Deviations.<br>Delete `NoSupportLayerRunner`. Remove the duplicate tail calls `crate::support_disabled_no_output::support_disabled_no_output();` from `tests/integration/traditional_support_family.rs` and `tests/integration/tree_support_family.rs`. They ran the same body inside unrelated tests, and the root `#[test] fn support_disabled_no_output` in `tests/integration/main.rs` still runs it. | root wrapper `support_disabled_no_output` |
| SUPPORT `support_geometry_slice_consumption_tdd.rs` bracket identity | FIX (upper-bracket premise FALSIFIED) | `execute_support_geometry` (`crates/slicer-core/src/algos/support_geometry.rs`) only queries `collect_source_geometry_at_z` with a plan layer's own `z`, from its emit loop and from `add_intermediate_model_layers`. The unaligned `Err(i)` upper-bracket branch is unreachable from this public entry. Assert identity instead: the entry keyed `{global_support_layer_index: 0, object_id: "obj-bracket", region_id: 0, variant_chain: []}` holds exactly `[small]`, and index 1 holds exactly `[big]`. A neighbour-bracket lookup would swap them. | rename `support_geometry_collect_at_unaligned_z_returns_upper_bracket` → `support_geometry_entries_carry_their_own_layer_slice` |

`support_invariants_wedge_tdd.rs` sub-table (traditional context = `prepare_wedge_context(true)`; tree context = `prepare_wedge_context_tree(true)`):

| Test | Disposition | Change |
|---|---|---|
| `support_plan_has_finite_branch_paths` | FIX | Use the tree context. Assert the structural point count is greater than 0 before the loop, all coordinates are finite, and `skeleton.wall_counts.len() == skeleton.points.len()` (the `SupportPlanSkeleton` doc invariant, `crates/slicer-ir/src/slice_ir.rs`). |
| `branch_points_match_entry_layer_z` | FIX | Traditional context, nonempty entries. Each entry's `anchor_z == slicer_ir::mm_to_units(layer_plan.global_layers[anchor_layer_index].z)`, exactly. Traditional planner: `anchor_z: mm_to_units(z)` from the grid layer (`modules/core-modules/traditional-support-planner/src/lib.rs`). Risk: the same planner later sorts rows by `anchor_z`, dedups interfaces and synthesizes intermediate or midpoint rows between a lower and an upper `anchor_z` (the `interfaces.dedup_by_key` / lower-upper bracket logic after the grid emit). On those rows `anchor_z` need not equal any grid layer's Z. If exact equality fails on the wedge, treat that as a stop condition: record the offending entries and ask. Do not relax the assertion to a tolerance or filter the rows out without approval. |
| `overhang_facets_have_wedge_layer_contacts` | FIX | At least one `SupportBody` role region has a nonempty `regions` list whose contours have at least 3 points. Today the test only checks that the role tag exists. |
| `disabled_raft_has_no_negative_entries` | FIX | Add a nonempty-entries precondition and `support_plan().raft_plan.is_none()`. |
| `build_plate_only_emits_no_to_model_branches` | FIX | Add a nonempty-entries precondition. |
| `branch_curvature_below_threshold` | FIX + rename → `structural_tree_entries_carry_paired_multi_point_skeletons` | Keep the at-least-2-points check and add the `wall_counts` pairing. "Curvature" has no IR field. |
| `merge_geometry_symmetric_for_n_branches` | FIX + rename → `every_planned_entry_carries_nonempty_body_ids` | Add a nonempty precondition and `!entry.body_ids.is_empty()` per entry. Today the `all` passes when `body_ids` is empty. |
| `branch_endpoints_are_outside_support_collision_outlines` | RETIRE | Survivor: `support_segments_stay_outside_the_model_and_within_the_build_volume` checks every skeleton point, endpoints included, against the same `model_outlines_by_layer`. Its negative control is `amended_containment_invariant_still_catches_a_routed_into_model_defect`. |
| `branch_radii_stay_within_current_bounds` | RETIRE | `SupportPlanSkeleton` has no radius field. Its finite check is the vacuous traditional loop. Survivor: `support_plan_has_finite_branch_paths`. |
| `branch_points_carry_finite_nonnegative_dist_to_top_mm` | RETIRE | `SupportPlanEntry` has no dist-to-top field. Its `anchor_z >= 0` duplicates the old body of `branch_points_match_entry_layer_z`, whose exact equality with a positive layer Z implies it. Survivor: `branch_points_match_entry_layer_z`. |
| `support_branch_widths_widen_monotonically_toward_the_plate` | RETIRE | No width field. Its body duplicates the skeleton-length check. Survivor: `structural_tree_entries_carry_paired_multi_point_skeletons`. |
| `support_disabled_produces_explicit_empty_plan`, `enabled_raft_config_is_emitted_as_raft_plan`, `disabled_raft_config_has_no_raft_plan`, `support_columns_are_contiguous_and_step_down_through_every_layer`, `support_segments_stay_outside_the_model_and_within_the_build_volume`, `amended_containment_invariant_still_catches_a_routed_into_model_defect`, `wedge_support_plan_is_byte_deterministic_across_repeated_runs` | KEEP-review | Markers only. Each already pins an exact value, a nonempty population or a negative control. |

Expected static `#[test]` counts (before = HEAD at authoring; #24 does not touch these files; Step 0 re-derives):

| File | before | after |
|---|---|---|
| `tests/integration/support_invariants_wedge_tdd.rs` | 18 | 14 |
| `tests/unit/translated_object_z_floor_tdd.rs` | 1 | 1 |
| `tests/unit/transformed_model_world_z_tdd.rs` | 3 | 3 |
| `tests/unit/multi_object_transform_world_z_tdd.rs` | 2 | 2 |
| `tests/e2e/scenario_traces_tdd.rs` | 11 | 11 |
| `tests/executor/live_layer_support_tdd.rs` | 13 | 13 |
| `tests/executor/support_geometry_slice_consumption_tdd.rs` | 8 | 8 |
| `tests/integration/support_disabled_no_output.rs` | 0 | 0 |
| `tests/integration/traditional_support_family.rs`, `tests/integration/tree_support_family.rs` | 1, 1 | 1, 1 |

Census delta: −4 `#[test]` (`integration` bucket only). This amends the plan's census-neutral note for #25 (`### Remaining crate waves (approved 2026-11-26)`), and the change is recorded in the §7 `| runtime |` ledger row of `docs/specs/test-quality-remediation-plan.md` (AC-10). Test target count: unchanged (22 after #24).

## Acceptance criteria

- **AC-1** WORLD-Z runs the real planner. `cargo test -p slicer-runtime --test unit -- translated_object_z_floor_tdd:: transformed_model_world_z_tdd:: multi_object_transform_world_z_tdd::` reports `6 passed`. `rg -n 'impl PrepassStageRunner for' crates/slicer-runtime/tests/unit/translated_object_z_floor_tdd.rs crates/slicer-runtime/tests/unit/transformed_model_world_z_tdd.rs crates/slicer-runtime/tests/unit/multi_object_transform_world_z_tdd.rs` has no match. Each file calls `prepare_prepass_context`.
- **AC-2** The literal schedules hold. `translated_object_plan_is_bed_relative` pins `[0.2, 0.4, 0.6, 0.8, 1.0]`. `transformed_model_world_z_through_layer_plan` pins 10 tops ending at `2.0`. `translated_model_plan_is_translation_invariant` pins equality with the identity schedule. The two multi-object tests pin the native-union Z lists and catch-up sets in the disposition table. Each passes under `cargo test -p slicer-runtime --test unit -- --exact <file_module>::<name>` (e.g. `translated_object_z_floor_tdd::translated_object_plan_is_bed_relative`).
- **AC-N1** Counterfactual: temporarily set the translated fixture's `world_z_extent` to `Some((0.0, 11.0))`, which mimics a `z_max`-as-height regression. `translated_object_plan_is_bed_relative` then fails on the schedule-length assertion. Revert after recording the failure line in `## Deviations`. The committed tree carries no counterfactual.
- **AC-3** `cargo test -p slicer-runtime --test e2e -- --exact scenario_traces_tdd::scenario_1_mixed_heights_real_plan_has_exact_union_and_catchups` reports `1 passed`. The test contains no `is_sync_layer` assertion and no hand-built `Vec<GlobalLayer>`.
- **AC-4** `cargo test -p slicer-runtime --test integration -- support_invariants_wedge_tdd::` reports `14 passed`. The after `-- --list` roster lacks the 4 retired names and contains the 2 renamed ones. Every loop over plan entries or skeleton points is preceded by a nonempty assertion in the same test.
- **AC-5** `cargo test -p slicer-runtime --test executor -- live_layer_support_tdd::` reports `13 passed`. `blocker_paint_suppresses_planned_tree_support_paths` asserts zero paths painted and at least 1 path unpainted. `disabled_or_ineligible_support_stage_commits_empty_support_ir` calls `dispatch_support_opt`. `enforcer_paint_is_classified_enforced_and_renders_planned_paths` asserts `Enforced` for the painted view, `DefaultEligible` for the unpainted control, and at least 1 `SupportMaterial` path on the painted render. It fails if the enforcer annotation is dropped or misclassified. None of the three tests calls `apply_for_test`, and `rg -n 'set_needs_support' crates/slicer-runtime/tests/executor/live_layer_support_tdd.rs` has no match.
- **AC-6** `cargo test -p slicer-runtime --test integration -- --exact support_disabled_no_output` reports `1 passed`. The function asserts a nonempty enabled-context candidate set and at least 1 `SupportMaterial` entity before its disabled-context absence assertions. `rg -n 'NoSupportLayerRunner|support_disabled_no_output::support_disabled_no_output\(\)' crates/slicer-runtime/tests/integration/traditional_support_family.rs crates/slicer-runtime/tests/integration/tree_support_family.rs crates/slicer-runtime/tests/integration/support_disabled_no_output.rs` has no match.
- **AC-7** `cargo test -p slicer-runtime --test executor -- --exact support_geometry_slice_consumption_tdd::support_geometry_entries_carry_their_own_layer_slice` reports `1 passed`. It asserts exact `Vec<ExPolygon>` equality for layer index 0 (`small`) and 1 (`big`).
- **AC-8** KEEP-review markers: `rg -c 'KEEP-review \(runtime-planner-fidelity\)' crates/slicer-runtime/tests/integration/support_invariants_wedge_tdd.rs` prints `7`.
- **AC-9** Census unchanged and consistent. The `slicer-runtime` array regenerated from `cargo metadata --no-deps --format-version 1` equals the committed array, which #24 already refreshed (22 targets; the 4 `property_*` entries carry `"property_testing"`). `git diff --stat docs/specs/test-quality-remediation-census.json` is empty after the refresh.
- **AC-10** Ledger: `rg -n '^\| runtime \| .*runtime-planner-fidelity' docs/specs/test-quality-remediation-plan.md` matches exactly one line, and `rg -c '^\| runtime \|' docs/specs/test-quality-remediation-plan.md` prints `1`.
- **AC-11** `cargo xtask check-test-quality --report crates/slicer-runtime` reports `0 finding(s)`.

## Verification

- `cargo xtask build-guests --check` (exit 0 required; exit 1 → `cargo xtask build-guests`, then re-check; exit 3 → stop)
- `set -o pipefail; mkdir -p target; cargo test -p slicer-runtime --test unit -- translated_object_z_floor_tdd:: transformed_model_world_z_tdd:: multi_object_transform_world_z_tdd:: 2>&1 | tee target/test-output.log`
- `set -o pipefail; cargo test -p slicer-runtime --test e2e -- scenario_traces_tdd:: 2>&1 | tee target/test-output.log`
- `set -o pipefail; cargo test -p slicer-runtime --test integration -- support_invariants_wedge_tdd:: support_disabled_no_output traditional_support_family:: tree_support_family:: 2>&1 | tee target/test-output.log`
- `set -o pipefail; cargo test -p slicer-runtime --test executor -- live_layer_support_tdd:: support_geometry_slice_consumption_tdd:: 2>&1 | tee target/test-output.log`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-runtime` (0 unwaived findings)

## Docs impact

none: the edits are test-only and change no IR, WIT, scheduler, manifest, host-service or SDK contract. The census JSON and the §7 row are in-scope artifacts, checked by AC-9 and AC-10. docs/22 §2.3 keeps `support_plan_has_finite_branch_paths` as its historical example; refreshing it belongs to the final wave (row #28).

## Open questions

- [FWD] Floating-object slicing gap (production, not this packet). `PrePass::Slice` slices world-space geometry (`object_world_mesh`, `crates/slicer-core/src/algos/prepass_slice.rs`) at bed-relative plan Z. A 3MF object authored above or below the plate (3MF is excluded from `place_bare_mesh_on_bed`) is therefore planned at `0.2…H` but sliced where it has no geometry. This was found by reading the source, not measured. Canonical applies `ModelObject::ensure_on_bed` (`Model.cpp`) to every CLI-loaded object. This needs a production packet, after the canonical slicing offset is verified against an OrcaSlicer checkout. The WORLD-Z tests here pin only the planning contract and assert nothing about slices of floating objects.
- [FWD] docs/10 Scenario Trace 1 drift. The normative trace expects sync markers at 0.60 and 1.20 and "B inactive at 0.40". Production never sets `is_sync_layer`, and it gives B a catch-up at every non-native union plane up to its height. Resolve this in a docs or production packet.
- [FWD] `merge_different_heights` credits a native plane its full schedule step even after a catch-up row has covered part of that band. In the Scenario 1 fixture, B's native 0.5 is credited 0.3 after a 0.2→0.4 catch-up. This was derived from the source, not measured. This packet does not pin native effective heights beyond the first layer.
- [FWD] `crates/slicer-core/src/algos/support_geometry.rs` `collect_source_geometry_at_z`'s unaligned upper-bracket branch is unreachable from `execute_support_geometry`. It needs either a slicer-core inline test or removal, in a slicer-core follow-up.

## Deviations

### Packet corrections

1. **Stale test-target count in the packet.** The spec, AC-9 and Step 7 said "21" `slicer-runtime` test targets after #24. The committed census key and #24's ledger row both record **22** (verified: `docs/specs/test-quality-remediation-census.json` `slicer-runtime` array length 22). Corrected to 22 in the spec, AC-9 and the plan. No code or acceptance-criterion change: AC-9 still requires the regenerated array to equal the committed one.

### Step 0 baseline

- `git rev-parse HEAD`: `9c6a6bf19bec0511566fca99bb8e625d89546fc0`; `git status --short`: clean.
- `cargo xtask build-guests --check`: exit 0 (fresh).
- Before `-- --list` rosters: `target/tqr25-{unit,e2e,integration,executor}-before.list`; test-name lines 86 / 185 / 383 / 243.
- Static `#[test]` counts (all match the spec table): `support_invariants_wedge_tdd.rs` 18, `translated_object_z_floor_tdd.rs` 1, `transformed_model_world_z_tdd.rs` 3, `multi_object_transform_world_z_tdd.rs` 2, `scenario_traces_tdd.rs` 11, `live_layer_support_tdd.rs` 13, `support_geometry_slice_consumption_tdd.rs` 8, `support_disabled_no_output.rs` 0 (root wrapper in `tests/integration/main.rs`), `traditional_support_family.rs` 1, `tree_support_family.rs` 1.
- Census `slicer-runtime` key: 22 targets, four `property_*` entries with `property_testing`.

### AC-N1 counterfactual (ran, then reverted)

With the translated fixture's `world_z_extent` temporarily changed to `Some((0.0, 11.0))`, `translated_object_plan_is_bed_relative` failed exactly on the schedule-length assertion:

```
thread 'translated_object_z_floor_tdd::translated_object_plan_is_bed_relative' panicked at crates\slicer-runtime\tests\unit\translated_object_z_floor_tdd.rs:132:5:
assertion `left == right` failed: translated object plan: schedule length must match the literal fixture schedule; got [0.2, 0.4, ... 11.0], expected [0.2, 0.4, 0.6, 0.8, 1.0]
  left: 55
  right: 5
```

The edit was reverted; the committed tree contains no counterfactual and the exact test is green (55-vs-5 evidence in `target/tqr25-step1-n1.log`). Line numbers in that quote are as captured before the later `rustfmt` pass (the assertion is the `schedule length must match the literal fixture schedule` check inside `translated_object_plan_is_bed_relative`; it now sits at `translated_object_z_floor_tdd.rs:130`).

### Step 7 after-rosters and artifacts

- After `-- --list` rosters: `target/tqr25-{unit,e2e,integration,executor}-after.list`; test-name lines 86 / 185 / 379 / 243 (integration −4, every other bucket unchanged).
- Roster diff: `unit` = 4 renames; `e2e` = 1 rename; `executor` = 3 renames; `integration` = 4 removals + 2 renames. No other differences.
- Census: regenerated the `slicer-runtime` array from `cargo metadata --no-deps --format-version 1`; it equals the committed array exactly (22 / 22 targets, `required` lists included) and `git diff --stat docs/specs/test-quality-remediation-census.json` is empty.
- Ledger: the single `| runtime |` row now records #24 + #25 done and #26 open (AC-10); `rg -c '^\| runtime \|'` prints 1.
- Step 5 fallback: the stage-filtered plan (`per_layer_stages` retained to `Layer::Support`) was accepted, so the unfiltered `ctx.plan` fallback was not used.
- Formatting: `rustfmt` wanted one line reflow in `support_invariants_wedge_tdd.rs` (a step-3 edit); applied and the file is `rustfmt --check` clean.
- Per-file `#[test]` counts after: 14 / 1 / 3 / 2 / 11 / 13 / 8 / 0 / 1 / 1, matching the spec's after table.

### Review round 1 fixes (spec-review verdict: CHANGES REQUESTED)

1. **Non-manifold cube fixture (medium).** The `unit_cube_its` `+Y` face used vertices `2,6,5` / `2,5,3`; vertex 5 is at y = 0, so the y = 1 face was missing and edges `(5,6)`, `(6,7)`, `(3,5)`, `(3,7)` had the wrong incidence. The index list predates this packet (it is HEAD's fixture in `transformed_model_world_z_tdd.rs`), but the disposition row asks for a closed cube, so all three copies now use the closed winding `2,3,7,2,7,6`. Verified per file: 12 triangles, 18 undirected edges, every edge appears exactly twice.
2. **Native effective heights pinned beyond the first layer (medium).** The multi-object tests asserted `(z, effective_layer_height)` for every native row, including the 0.4 / 0.3 credits `merge_different_heights` gives a native plane even after a catch-up row covered part of that band — the behaviour the Open questions section records as an unmeasured `[FWD]` and that this packet says it does not pin. The tests now assert the native Z set only; catch-up `catchup_z_bottom` / `effective_layer_height` stay pinned.
3. **Ledger rename count (low).** The §7 row said "4 removals + 7 renames"; the rosters show 10 renames (unit 4, e2e 1, executor 3, integration 2). Corrected.
4. **Stale line pin in the AC-N1 quote (low).** The quote keeps the captured text; a following sentence now names the assertion and notes the pre-format line location.
5. **Decorative anchored-events absence (docs/22, test-quality).** `support_disabled_no_output` asserted the disabled run emits no anchored events while the enabled run emits none either. It now asserts the enabled run's emptiness too and states in a comment that the property is structural, not a contrast (the enabled/disabled distinction is the entity counts).

### AC-2 exact-run evidence

AC-2 requires each named test to pass under `--exact`. All six were run individually on the final tree and each printed `1 passed; 0 failed`:

- `translated_object_z_floor_tdd::translated_object_plan_is_bed_relative`
- `transformed_model_world_z_tdd::transformed_model_world_z_through_layer_plan`
- `transformed_model_world_z_tdd::identity_transform_world_z_matches_object_local`
- `transformed_model_world_z_tdd::translated_model_plan_is_translation_invariant`
- `multi_object_transform_world_z_tdd::multi_object_plan_is_native_union_with_catchups`
- `multi_object_transform_world_z_tdd::three_objects_three_transforms_plan_native_union`

### Residual test-quality notes (recorded; not packet defects)

- `build_plate_only_emits_no_to_model_branches` stays a weak test and cannot be made contrast-falsifiable within this packet's disposition. `support_on_build_plate_only` is read only by `tree-support-planner` (`from_config` and its MST-prune, collision-escape and floor-detection passes in `modules/core-modules/tree-support-planner/src/lib.rs`), while this fixture selects the traditional family, whose planner reads no such key. `decline_reason == Some(Blocked)` is produced from `candidate.blocked` (paint blockers), which is never set on this unpainted wedge. On the tree family the flag can change which entries and skeletons are emitted, so a test-only contrast (tree wedge with vs without the flag) is possible in principle, but the fixture's to-model contact population is unmeasured and the disposition scopes this test to a nonempty precondition. Recorded as a test-quality note, not an AC failure.
- `support_disabled_no_output`'s enabled-run anchored-event emptiness is an incidental fixture property (both runs are structurally 0); the in-code comment states that, and the enabled/disabled distinction is carried by the `SupportMaterial` entity counts (2158 vs 0).
- The two extra assertions in `translated_object_plan_is_bed_relative` (`tops[0] == 0.2`, every top `< 10.0`) are implied by the exact schedule; they are spec-mandated and retained.
- The four `[FWD]` items in Open questions are outside this packet's In-scope file list: the floating-object slicing gap and the docs/10 Scenario Trace 1 drift are production/docs work that Scope excludes by name; the slicer-core `collect_source_geometry_at_z` item offers "a slicer-core inline test or removal", so one option is test-only but `slicer-core` is not in scope here; the `merge_different_heights` double-credit needs a production decision. The §7 `| runtime |` row records all four for the owning packets; none is an acceptance criterion here.

### Post-closure FWD wave

The four `[FWD]` items under Open questions are closed by the FWD-closure wave
that followed this packet (production and docs; recorded in the §7 `| runtime |`
row of `docs/specs/test-quality-remediation-plan.md`):

1. **Floating-object slicing gap.** The planner height is now the world top
   (`world_z_extent.1`), so plan and `PrePass::Slice` share one world frame;
   non-project 3MF objects drop onto the bed per object. This packet's WORLD-Z
   tests were rewritten to that contract
   (`translated_object_plan_and_slices_share_the_world_frame`,
   `translated_model_plan_reaches_the_world_top`).
2. **docs/10 Scenario Trace 1 drift** and 3. **`merge_different_heights`
   double-credit.** The planner implements the docs/01 LCM sync model and sets
   `is_sync_layer` (new WIT field); docs/01 and docs/10 describe it. The
   Scenario 1 and multi-object tests now pin every row, including native
   effective heights, plus a tiling check that no band is credited twice.
4. **Unreachable upper-bracket branch.** Kept and pinned by slicer-core inline
   `algos::support_geometry::tests`.
