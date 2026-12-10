# Implementation Plan: organic-tree-engine

Build the organic engine incrementally behind the existing classic `TreeSupportStyle` dispatch in Steps 1–5 so every intermediate commit compiles cleanly and passes existing tree-support suites, then switch canonical `support_style` routing and retire `DEV-156` in Step 6, and close runtime/WASM parity, visual-debug evidence, and documentation in Step 7.

All new files under `modules/core-modules/tree-support-planner/src/organic/` (and any test porting OrcaSlicer assertions) MUST include the AGPLv3 porting header from `docs/ORCASLICER_ATTRIBUTION.md`. Every `cargo test` command tees combined output to `target/test-output.log` (AGENTS.md §Test Discipline).

## Step 1: Add `slicer-core` dep, organic config schema, and `OrganicTreeSettings`

- Objective: give `tree-support-planner` wasm32-safe access to `slicer_core::slice_mesh_ex` / `smooth_outward_ex` / `polygon_ops`, declare the organic config keys in its manifest, and port `TreeSupportMeshGroupSettings` + `TreeSupportSettings` (`TreeSupportCommon.hpp`).
- Surface:
  - `modules/core-modules/tree-support-planner/Cargo.toml`: add `slicer-core = { path = "../../../crates/slicer-core" }` under `[dependencies]` (matching `modules/core-modules/tree-support/Cargo.toml`).
  - `modules/core-modules/tree-support-planner/tree-support-planner.toml`: add `[config.schema.*]` stanzas for `tree_support_branch_angle_organic`, `tree_support_angle_slow`, `tree_support_branch_diameter_organic`, `tree_support_branch_distance_organic`, `tree_support_tip_diameter`, `tree_support_top_rate`, `support_bottom_z_distance`, and `support_interface_spacing`.
  - `modules/core-modules/tree-support-planner/src/organic/mod.rs` (new): declare submodules (`settings`, later `volumes`, `initial_areas`, `pathing`, `draw`) and shared constants (canonical constants divided by 100 for 100 nm units per `docs/08_coordinate_system.md`).
  - `modules/core-modules/tree-support-planner/src/organic/settings.rs` (new): port `TreeSupportMeshGroupSettings`, `TreeSupportSettings`, `InterfacePreference`, `get_radius`, `recommended_min_radius`, `get_effective_dtt`, `support_element_radius`, `support_element_collision_radius`, and `double_wall_area_threshold_units2` (from `SupportParameters.hpp`). Read `tree_support_top_rate` via percent-magnitude helper accepting `ConfigValue::Percent` (plus float/int fallback for unit fixtures). Enforce canonical constructor clamps (`angle_slow < branch_angle_organic`, `tip_diameter <= branch_diameter_organic`).
  - `modules/core-modules/tree-support-planner/src/lib.rs` `SupportPlanner` / `SupportPlanner::from_config`: store parsed `organic_config: organic::settings::OrganicConfig` on `SupportPlanner` without changing `TreeSupportStyle` routing yet.
- New contract:
  - Manifest keys added to `modules/core-modules/tree-support-planner/tree-support-planner.toml`:
    - `tree_support_branch_angle_organic`: `type = "float"`, `default = 40.0`, `min = 0.0`, `max = 60.0`
    - `tree_support_angle_slow`: `type = "float"`, `default = 25.0`, `min = 10.0`, `max = 85.0`
    - `tree_support_branch_diameter_organic`: `type = "float"`, `default = 2.0`, `min = 1.0`, `max = 10.0`
    - `tree_support_branch_distance_organic`: `type = "float"`, `default = 1.0`, `min = 1.0`, `max = 10.0`
    - `tree_support_tip_diameter`: `type = "float"`, `default = 0.8`, `min = 0.1`, `max = 100.0`
    - `tree_support_top_rate`: `type = "percent"`, `default = "30%"`, `min = 5.0`, `max = 100.0` (or `35.0` per `[FWD]` check)
    - `support_bottom_z_distance`: `type = "float"`, `default = 0.2`, `min = 0.0` (matching `docs/config/host-keys.toml`)
    - `support_interface_spacing`: `type = "float"`, `default = 0.4`, `min = 0.0`, `max = 2.0` (matching `modules/core-modules/tree-support/tree-support.toml`)
- Fallout:
  - Update all three `SupportPlanner { ... }` struct-literal construction sites in `modules/core-modules/tree-support-planner/src/lib.rs` (`SupportPlanner::from_config`, `default_planner`, and the inline test literal). No external crate constructs `SupportPlanner` by literal.
  - Check `crates/slicer-runtime/tests/integration/manifest_default_reconcile_tdd.rs` and `docs/15_config_keys_reference.md` after manifest edits.
- Verify: `cargo test -p tree-support-planner --lib organic::settings 2>&1 | tee target/test-output.log` and `cargo xtask check-literals`
- Done when: `tree-support-planner` compiles on native and `wasm32-unknown-unknown` (via `cargo xtask build-guests --sync-locks && cargo xtask build-guests`), unit tests pin `OrganicTreeSettings` clamps/radii/thresholds, and `check-literals` passes.

## Step 2: Port `TreeModelVolumes` collision, avoidance, placeables, and wall restrictions

- Objective: implement canonical `TreeModelVolumes` (`TreeModelVolumes.hpp/.cpp`) with radius bucketing, multi-mode bottom-up avoidance, wall-restriction anti-tunneling, and PnP foreign-territory keepout.
- Surface:
  - `modules/core-modules/tree-support-planner/src/organic/volumes.rs` (new):
    - `AvoidanceType` (`Slow`, `FastSafe`, `Fast`) and `ceil_radius(radius_units, min_xy_dist)` (linear up to `1.5 mm`, exponential factor `1.5` above, `m_current_min_xy_dist_delta = xy_distance - xy_min_distance`).
    - `TreeModelVolumes::new` ingesting `LayerPlanView`, `SupportGeometryView`, `SupportAnalysisView` (`candidates` where `blocked == true` as `anti_overhang`, `support_territory` for non-tree families as `foreign_territory` per DEV-165, `print_plane_occupancy`, `baseline_feasible_envelope` / bed bounds).
    - `precalculate` + cached getters: `get_collision`, `get_collision_holefree`, `get_placeable_areas`, `get_avoidance(radius, layer, avoidance_type, to_model, min_xy_dist)`, `get_wall_restriction`, and `get_collision_lower_bound_area`.
    - Batch multi-layer/multi-radius offsets and clips via `slicer_sdk::host_batch::{batch_offset, clip_polygons_batch, offset_polygons_batch}` so wasm32 executes Clipper2 natively on the host pool in deterministic input order.
  - `modules/core-modules/tree-support-planner/tests/organic_tree_volumes_tdd.rs` (new integration test target, auto-discovered by Cargo): test `ceil_radius` bucketing monotonicity, collision Z-window union (`[-z_bot..+z_top]`), holefree narrow-gap removal, placeable-on-model inset, bottom-up `{Slow, FastSafe, Fast}` avoidance reachability, wall-restriction anti-tunneling across thin walls, and foreign-territory keepout.
- Verify: `cargo test -p tree-support-planner --test organic_tree_volumes_tdd 2>&1 | tee target/test-output.log`
- Done when: all `organic_tree_volumes_tdd` invariants pass with zero model-collision penetration and deterministic cache outputs.

## Step 3: Port overhang roof/regular sampling and tip seeding (`initial_areas.rs`)

- Objective: port `InterfacePlacer`, `RichInterfacePlacer`, `generate_initial_areas`, and `sample_overhang_area` (`TreeSupport3D.cpp`, `TreeSupportCommon.hpp`) grounded on PnP's `SupportAnalysisView::candidates` contract.
- Surface:
  - `modules/core-modules/tree-support-planner/src/organic/initial_areas.rs` (new):
    - Build per-layer overhang sets from `SupportAnalysisView::candidates` owned by `"tree"` (via `SupportAnalysisView::family_of` on full `(object_id, region_id, variant_chain)`), emitting `SupportPlanDeclineReason::Blocked` for `blocked == true` candidates and falling back to legacy mesh projection only when `candidates` is empty (preserving `diagnostics_tdd::analysis_contact_makes_legacy_mesh_projection_unreachable`).
    - Port `InterfacePlacer::add_roofs` (stacking up to `support_interface_top_layers` downward, splitting overhangs into `overhang_roofs` vs `overhang_regular` by `minimum_roof_area`) and `connect_length` derivation from `tree_support_top_rate` and `min_radius`.
    - Port guide-line sampling (`sample_overhang_area`, `ensure_maximum_distance_polyline`) using `support_interface_spacing` for roofs and `tree_support_branch_distance_organic` for regular overhangs, plus spatial-hash deduplication in `RichInterfacePlacer::add_points_along_lines`.
    - Seed initial `SupportElement` + `SupportElementState` records (including `0.01 mm` base circle `influence_area`, `to_buildplate`, `to_model_gracious`, `can_use_safe_radius`, `use_min_xy_dist`, `supports_roof`, `dont_move_until`, `missing_roof_layers`, `roof_recovery_dtt`, `skip_ovalisation`, and `demand_ids`) into `move_bounds[insert_layer]`.
  - `modules/core-modules/tree-support-planner/tests/organic_tree_engine_tdd.rs` (new integration test target, auto-discovered by Cargo): add `initial_areas_*` tests verifying roof/regular split, `tree_support_top_rate` and `tree_support_branch_distance_organic` tip-density sensitivity, spatial deduplication, and blocked-candidate handling.
- Verify: `cargo test -p tree-support-planner --test organic_tree_engine_tdd -- initial_areas 2>&1 | tee target/test-output.log`
- Done when: initial area and tip seeding tests pass and preserve full `demand_ids` and `variant_chain` provenance.

## Step 4: Port top-down influence-area pathing, deterministic merging, and bottom-up node placement (`pathing.rs`)

- Objective: port `create_layer_pathing`, `increase_areas_one_layer`, `increase_single_area`, `merge_influence_areas`, and `create_nodes_from_area` (`TreeSupport3D.cpp`) with deterministic merging and PnP branch-cap / build-plate-only constraints.
- Surface:
  - `modules/core-modules/tree-support-planner/src/organic/pathing.rs` (new):
    - `SupportElementState` (`propagate_down`), `AreaIncreaseSettings` priority ladder (`Slow` -> `FastSafe` -> `Fast`, radius growth on/off, regular vs `min_xy_dist`, 1.5x overspeed fallback, `verylost` marking).
    - `increase_single_area` + `safe_offset_inc` (respecting `get_wall_restriction`, subtracting avoidance/collision, advancing `effective_radius_height` and `elephant_foot_increases` toward `recommended_min_radius`).
    - Deterministic `merge_influence_areas` using sorted spatial buckets of size 4 and pairwise `merge_influence_areas_two_elements` (enforcing `to_model_gracious` / `use_min_xy_dist` compatibility, `max_to_model_radius_increase`, `min_dtt_to_model`, `intersect_small_with_bigger`, and `demand_ids` union).
    - Bottom-up `create_nodes_from_area`: layer-0 center anchoring (`move_inside_if_outside`), upward center propagation (`set_points_on_areas`), orphan `to_buildplate` and short to-model stub pruning (`distance_to_top < min_dtt_to_model`), gracious (`set_to_model_contact_to_model_gracious`) and simple (`set_to_model_contact_simple`) model landings, and `support_on_build_plate_only` filtering.
    - Enforce `support_max_branches_per_layer` with the existing per-layer code-1001 `Warn` diagnostic contract when capped.
  - Extend `modules/core-modules/tree-support-planner/tests/organic_tree_engine_tdd.rs` with `pathing_*` and `negative_constraints_*` tests (branch merging, angle/slow-angle convergence contrast, gracious model landing vs `support_on_build_plate_only = true`, thin-wall avoidance, and determinism across runs).
- Verify: `cargo test -p tree-support-planner --test organic_tree_engine_tdd -- pathing 2>&1 | tee target/test-output.log`
- Done when: top-down pathing, merging, and bottom-up anchoring produce deterministic node graphs satisfying build-plate-only and avoidance invariants.

## Step 5: Port 3D collision-aware smoothing, tube meshing, mid-layer slicing, and `SupportPlanIR` emission (`draw.rs` + `mod.rs`)

- Objective: port `organic_draw_branches` (`TreeSupport3D.cpp`), emit `SupportPlanEntry` records with role regions and `SupportPlanSkeleton`, and enforce exact-Z + foreign-territory cleanliness.
- Surface:
  - `modules/core-modules/tree-support-planner/src/organic/draw.rs` (new):
    - `organic_smooth_branches_avoid_collisions` (`TREE_SUPPORT_ORGANIC_NUDGE_NEW`): per-layer segment index over `get_collision_lower_bound_area`, up to 100 deterministic iterations of 3D collision-sphere nudging (`max_nudge_collision_avoidance = 0.5 mm`, `collision_extra_gap = 0.1 mm`) + weighted Laplacian smoothing (`smoothing_factor = 0.5`, `max_nudge_smoothing = 0.2 mm`) clamped by `limit_candidate_to_linked_layers`.
    - Extract `Tree` / `Branch` chains and triangulate each branch via `extrude_branch` (`discretize_circle`, `triangulate_strip`, `triangulate_fan` with flat cylindrical layer-0 foot and hemispherical caps) into `slicer_ir::IndexedTriangleSet`.
    - Slice each branch mesh at mid-layer Z (`layer_sample_z`) via `slicer_core::slice_mesh_ex`; clip against `get_collision(0, layer, true)`, `print_plane_occupancy`, `foreign_keepout`, and bed bounds.
    - Build `bottom_contacts` (gracious/non-gracious projection seeds) and generate `BottomInterface` bands without decrementing `support_interface_bottom_layers` by 1 (matching canonical `SupportCommon.cpp::generate_interface_layers`); promote `missing_roof_layers` via `recover_pending_branch_roofs`; populate `BaseInterface` when `num_top_base_interface_layers > 0`.
    - Union per-layer body polygons, apply `slicer_core::smooth_outward_ex(..., mm_to_units(support_line_width_mm))` and simplify, subtract interface areas (`TopInterface`, `BaseInterface`, `BottomInterface`) from `SupportBody`.
  - `modules/core-modules/tree-support-planner/src/organic/mod.rs`: assemble `SupportPlanEntry` per `(global_layer_index, object_id, region_id, variant_chain)` with `family_id = "tree"`, `anchor_layer_index`, `anchor_z`, `roles`, `demand_ids`, `body_ids`, `provenance`, and `SupportPlanSkeleton { points, wall_counts }` (setting extra wall `1` when `tree_support_wall_count == 0` and cross-sectional area `> 0.25 * pi * (5.0 mm)^2` or `print_z > 100.0 mm`).
  - Extend `modules/core-modules/tree-support-planner/tests/organic_tree_engine_tdd.rs` with `draw_*` and `negative_config_clamps_and_empty` tests (tube slicing non-degeneracy, tip-to-branch radius taper, auto double-wall `wall_counts`, bottom-interface band count without off-by-one decrement, parameter clamps, and empty/disabled inputs).
- Verify: `cargo test -p tree-support-planner --test organic_tree_engine_tdd 2>&1 | tee target/test-output.log`
- Done when: all unit and integration tests in `organic_tree_engine_tdd` pass and emitted entries satisfy exact-Z non-penetration and `SupportPlanIR` 2.3.0 invariants.

## Step 6: Switch canonical `support_style` routing, retire `DEV-156`, and reconcile test fallout

- Objective: connect `TreeSupportStyle::Organic` in `SupportPlanner::run_support_geometry_with_analysis`, retire `organic_substitution_requested` and code-1005 warnings, reconcile classic-only test fixtures, and rebuild guest WASM artifacts.
- Surface:
  - `modules/core-modules/tree-support-planner/src/lib.rs`:
    - Add `TreeSupportStyle::Organic`; update `TreeSupportStyle::from_config` (`default`/`organic`/`grid`/`snug`/absent on tree -> `Organic`; explicit `tree_slim`/`tree_strong`/`tree_hybrid` preserved; non-tree -> `Default`) and `resolve_tree_style` (`Organic` -> `"organic"`).
    - Delete `organic_substitution_requested` (field and `pub fn`) and remove the code-1005 `Warn` block from `SupportPlanner::run_support_geometry_with_analysis`.
    - Fork `SupportPlanner::run_support_geometry_with_analysis`: dispatch `TreeSupportStyle::Organic` to `organic::plan_organic_tree(...)` and keep `Slim | Strong | Hybrid` on the existing classic path.
  - `modules/core-modules/tree-support-planner/tests/tree_style_styles_tdd.rs`: replace `canonically_organic_styles_alias_to_strong_on_tree_family` and `organic_substitution_warns_only_for_explicit_organic_on_tree_family` with canonical assertions verifying `"organic"` resolution and zero code-1005 warnings.
  - `crates/slicer-runtime/tests/integration/organic_tree_e2e_tdd.rs` (new, registered via `mod organic_tree_e2e_tdd;` in `crates/slicer-runtime/tests/integration/main.rs`): port the four canonical organic assertions from `OrcaSlicerDocumented/tests/fff_print/test_support_material.cpp` (with AGPLv3 attribution header), driving `tree-support-planner` + `tree-support` through the live runtime path (overhang base+interface, top interface count = 4, `support_capital` model-contact bottom interface with `top=0, bottom=6`, and bottom interface spacing `0.0` vs `4.0` extrusion length `> 1.5x`).
- Fallout:
  - Reconcile existing tests that leave `support_style` unset while pinning classic `drop_nodes` behaviour (`modules/core-modules/tree-support-planner/tests/{orca_parity_tdd,tree_family_tdd,diagnostics_tdd,smooth_nodes_tdd,to_buildplate_tdd,multi_neighbour_mst_tdd,wall_clearance_tdd}.rs` and `crates/slicer-runtime/tests/{integration/support_family_closure,integration/tree_support_family,executor/support_config_surface_tdd,executor/tree_support_top_gap_variable_height_tdd}.rs`): pass explicit `support_style = "tree_strong"` (or `"tree_slim"`) ONLY on tests explicitly asserting classic `drop_nodes` / `tree_support_branch_diameter` mechanics, and ensure family-level tests pass on default organic.
  - Update `SupportPlanner` literal sites in `modules/core-modules/tree-support-planner/src/lib.rs` to remove `organic_substitution_requested`.
  - Sync guest lockfiles and rebuild guests (`cargo xtask build-guests --sync-locks && cargo xtask build-guests`).
- Verify: `cargo test -p tree-support-planner 2>&1 | tee target/test-output.log` and `cargo test -p tree-support 2>&1 | tee target/test-output.log` and `cargo xtask build-guests --check` (exit `0`)
- Done when: `tree-support-planner` and `tree-support` test suites are green, zero code-1005 warnings exist, and guest freshness exits `0`.

## Step 7: Runtime/WASM parity, visual-debug inherent gate, docs closure, and repository gates

- Objective: prove native/WASM parity and end-to-end G-code emission, satisfy the visual-debug inherent gate from `docs/specs/support-generation-remediation-plan.md`, and close all documentation and deviation ledgers.
- Surface:
  - `crates/pnp-cli/tests/visual_debug_organic_tree_tdd.rs` (new integration test target, auto-discovered by Cargo): run `pnp_cli visual-debug` on `crates/slicer-runtime/tests/fixtures/support-family/SupportTest.stl` with `support_type = "tree(auto)"`, `support_style = "organic"` (capturing `PrePass::SupportGeometry`, `Layer::Support`, `PostPass::GCodeEmit`, plus silhouette side view), asserting bundle creation, `manifest.json` integrity, non-empty `SupportMaterial` and `SupportInterface` roles, and zero penetration warnings/errors; also inspect rendered PNGs during implementation.
  - `docs/DEVIATION_LOG.md`: close `DEV-156` with implementation evidence.
  - `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs`.
  - `docs/02_ir_schemas.md`: update § IR 9b producer note to mention both classic (`TreeSupport.cpp`) and organic (`TreeSupport3D.cpp`) engines.
  - `docs/07_implementation_status.md`: record `TASK-441` closure and update `DEV-156` status line.
  - `docs/specs/support-generation-remediation-plan.md`: mark queue row 7 `implemented`.
- Verify:
  - `cargo test -p slicer-runtime --test integration -- organic_tree_e2e_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test integration -- tree_support_family 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract -- integrated_parity_support_planner_tdd::integrated_parity_support_planner_native_matches_wasm --exact 2>&1 | tee target/test-output.log`
  - `cargo test -p pnp-cli --test visual_debug_organic_tree_tdd 2>&1 | tee target/test-output.log`
  - `cargo build --workspace && cargo check --workspace --all-targets && cargo clippy --workspace --all-targets -- -D warnings && cargo xtask check-literals && cargo xtask check-fmt && cargo xtask check-test-quality --report && cargo xtask gen-config-docs --check && cargo xtask build-guests --check`
- Done when: every AC (`AC-1`–`AC-8`, `AC-N1`–`AC-N3`), native/WASM parity, visual-debug bundle inspection, doc checks, and workspace lint/literal/fmt/guest gates pass cleanly.
