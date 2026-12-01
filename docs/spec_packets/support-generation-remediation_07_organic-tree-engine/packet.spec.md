---
packet: support-generation-remediation_07_organic-tree-engine
status: draft
---

# Organic Tree Support Engine (`TreeSupport3D` + `TreeModelVolumes`)

## Goal

Port OrcaSlicer's canonical organic tree support engine (`TreeSupport3D` and `TreeModelVolumes`) into `com.core.tree-support-planner` so `support_style = "default"` / `"organic"` (and tree-family `"grid"` / `"snug"`) run the organic engine instead of the `DEV-156` Strong alias, closing `DEV-156` and `TASK-441`.

## Why

Today `com.core.tree-support-planner` (`modules/core-modules/tree-support-planner/src/lib.rs`) implements only OrcaSlicer's classic `TreeSupport.cpp` (`drop_nodes`) engine. Because canonical `SupportParameters::SupportParameters` maps `support_style = "default"` (plus mismatched `"grid"`/`"snug"` on tree support types) to `smsTreeOrganic`, Pinch 'n Print currently aliases every canonically organic request to classic **Strong** and emits a once-per-slice code-1005 warning for explicit `"organic"` (`DEV-156` in `docs/DEVIATION_LOG.md`).

That substitution leaves the default tree-support experience structurally divergent from OrcaSlicer: no radius-bucketed `TreeModelVolumes` collision/avoidance/wall-restriction/placeable caches, no top-down influence-area growth with slow/fast-safe/fast avoidance modes and deterministic spatial merging, no bottom-up node anchoring with gracious to-model landing, no 3D collision-aware branch smoothing and tube-mesh slicing, and no organic parameter surface (`tree_support_branch_angle_organic`, `tree_support_angle_slow`, `tree_support_branch_diameter_organic`, `tree_support_branch_distance_organic`, `tree_support_tip_diameter`, `tree_support_top_rate`) — carrying forward the `G-26` tip-count/ramp and column-collapse deltas recorded in `docs/specs/_OLD/support-parity-gap-register.md`.

Implementing the organic engine as a modular submodule tree (`modules/core-modules/tree-support-planner/src/organic/`) behind the canonical `support_style` fork emits the exact existing `SupportPlanIR` 2.3.0 structural contract (`SupportBody`, `TopInterface`, `BaseInterface`, `BottomInterface`, `SupportPlanSkeleton`), requiring no WIT or IR schema bump while retiring `DEV-156` in one coherent slice.

## Scope

- In:
  - Add `slicer-core` as a direct wasm32-compatible dependency of `modules/core-modules/tree-support-planner/Cargo.toml` (matching `modules/core-modules/tree-support/Cargo.toml`) to reuse `slicer_core::slice_mesh_ex`, `slicer_core::smooth_outward_ex`, and `slicer_core::polygon_ops`.
  - Declare and consume the six canonical organic planner config keys on `modules/core-modules/tree-support-planner/tree-support-planner.toml`: `tree_support_branch_angle_organic`, `tree_support_angle_slow`, `tree_support_branch_diameter_organic`, `tree_support_branch_distance_organic`, `tree_support_tip_diameter`, and `tree_support_top_rate`, plus shared organic-consumed keys `support_bottom_z_distance` and `support_interface_spacing`.
  - Port canonical `TreeSupportMeshGroupSettings` / `TreeSupportSettings` (`TreeSupportCommon.hpp`), `TreeModelVolumes` (`TreeModelVolumes.hpp/.cpp`), and `TreeSupport3D` (`TreeSupport3D.hpp/.cpp`: `generate_initial_areas`, `create_layer_pathing`, `merge_influence_areas`, `create_nodes_from_area`, `organic_smooth_branches_avoid_collisions`, `extrude_branch` + mid-layer `slice_mesh_ex`, `recover_pending_branch_roofs`, `bottom_contacts` projection) under `modules/core-modules/tree-support-planner/src/organic/`.
  - Add `TreeSupportStyle::Organic`, align `TreeSupportStyle::from_config` and `resolve_tree_style` with canonical `SupportParameters::SupportParameters`, fork `SupportPlanner::run_support_geometry_with_analysis` between organic (`Organic`) and classic (`Slim | Strong | Hybrid`), and retire `organic_substitution_requested` and the code-1005 warning.
  - Preserve full PnP prepass contracts: `SupportAnalysisView` default-deny `family_assignments`, ordered `variant_chain` identity (ADR-0073), foreign `support_territory` keepout (DEV-165), `print_plane_occupancy` exact-Z collision safety (`ExactZQueryService`), `RaftPlan` emission, `SupportPlanSkeleton.wall_counts` auto-double-wall signaling (`tree_support_wall_count == 0` with `> 5.0 mm` diameter or `print_z > 100.0 mm`), deterministic output across runs, and native-vs-WASM parity (ADR-0056).
  - Port OrcaSlicer's four organic tree assertions from `OrcaSlicerDocumented/tests/fff_print/test_support_material.cpp` (with AGPLv3 attribution headers per `docs/ORCASLICER_ATTRIBUTION.md`) and satisfy the inherent `pnp_cli visual-debug` gate from `docs/specs/support-generation-remediation-plan.md`.
  - Close `DEV-156` in `docs/DEVIATION_LOG.md`, regenerate `docs/15_config_keys_reference.md`, and update `docs/02_ir_schemas.md`, `docs/07_implementation_status.md`, and `docs/specs/support-generation-remediation-plan.md`.
- Out:
  - Classic tree-support brim keys (`tree_support_auto_brim`, `tree_support_brim_width`): in canonical OrcaSlicer these are classic-only (`TreeSupport::draw_circles`), not organic; organic relies on trunk widening (`bp_radius = 3.75 mm`, i.e. 7.5 mm diameter) and raft first-layer expansion. Draft packet `docs/spec_packets/298-organic-tree-support-keys/` is not modified or superseded by this packet; its P72/Phase 2 re-authoring can dissolve/re-scope to classic-only brims after this packet lands.
  - OpenVDB smoothing (`TREE_SUPPORT_ORGANIC_NUDGE_NEW` is canonical's active non-VDB path; OpenVDB is disabled upstream and unavailable in wasm32).
  - Cross-object mesh grouping in `group_meshes` (`#if 0` upstream; one group per object matches canonical).
  - `SupportPlanIR` schema bumps, WIT contract changes, new modules, or new claims (`SupportPlanIR` stays `2.3.0`; `com.core.tree-support-planner` and `com.core.tree-support` keep existing claims).
  - `support_base_pattern` holder selection (tracked separately by wayfinder ticket 135) and `tree_support_with_infill` (unused in canonical `PrintObjectConfig`).
  - `PrintObject::validate` GUI-minimum cross-checks for tip vs branch diameter (tracked by wayfinder ticket 124; the planner clamps canonically instead of rejecting valid profiles).

## Depends on

- `docs/spec_packets/_OLD/238c-support-renderer-flow-interfaces.md` (`implemented`, plan queue row #4): provides the `tree-support` renderer's hollow concentric walls (`SupportPlanSkeleton.wall_counts` consumption in `modules/core-modules/tree-support/src/lib.rs`), canonical flow-derived body/interface densities, `slicer_core::support_regularize::regularize_entry_roles`, and `SupportPlanRole::{TopInterface, BaseInterface, BottomInterface}` handling. All required exports are live on HEAD.

## Design notes

### Architecture and module layout

- **No WIT/IR bump:** Organic output fits the existing `SupportPlanIR` 2.3.0 structural contract (`crates/slicer-ir/src/slice_ir.rs`). `SupportPlanEntry.roles` carries `SupportBody`, `TopInterface`, `BaseInterface`, and `BottomInterface`; `SupportPlanEntry.skeleton` carries per-layer organic node centers (`points`) and per-node extra wall counts (`wall_counts`) consumed by `TreeSupport::run_support` (`modules/core-modules/tree-support/src/lib.rs` `skeleton_wall_count`).
- **Submodule decomposition:** Keep `modules/core-modules/tree-support-planner/src/lib.rs` focused on the module trait binding, config parsing, style fork, and classic `TreeSupport.cpp` engine. Place the organic engine under `modules/core-modules/tree-support-planner/src/organic/`:
  - `mod.rs` — top-level `plan_organic_tree` entrypoint, per-object orchestration, `SupportPlanEntry` + `SupportPlanSkeleton` assembly.
  - `settings.rs` — `OrganicMeshGroupSettings` and `OrganicTreeSettings` (canonical `TreeSupportMeshGroupSettings` / `TreeSupportSettings`).
  - `volumes.rs` — `TreeModelVolumes` (`AvoidanceType::{Slow, FastSafe, Fast}`, `ceil_radius` bucketing, collision, holefree collision, placeables, bottom-up avoidance, wall restrictions, foreign-territory keepout).
  - `initial_areas.rs` — `InterfacePlacer` / `RichInterfacePlacer`, overhang roof vs regular split, `sample_overhang_area`, guide-line tip spacing (`connect_length`), spatial-hash tip deduplication.
  - `pathing.rs` — `SupportElement`, `SupportElementState`, `AreaIncreaseSettings`, `create_layer_pathing`, `increase_areas_one_layer`, `increase_single_area`, `safe_offset_inc`, deterministic spatial-indexed `merge_influence_areas`, and bottom-up `create_nodes_from_area`.
  - `draw.rs` — `organic_draw_branches`, `organic_smooth_branches_avoid_collisions`, `Tree`/`Branch` extraction, `extrude_branch` 3D tube meshing (`IndexedTriangleSet`), mid-layer slicing via `slicer_core::slice_mesh_ex`, exact-Z/collision/bed/territory clipping, `bottom_contacts` projection, `recover_pending_branch_roofs`, `slicer_core::smooth_outward_ex` + simplification.
- **Canonical style routing (retiring `DEV-156`):**
  - `TreeSupportStyle` gains `Organic`.
  - When `config_family_is_tree(config)` is false, `TreeSupportStyle::from_config` returns `Default` (`resolve_tree_style` -> `"default"`).
  - When `config_family_is_tree(config)` is true, `"tree_slim"` -> `Slim` (`"tree_slim"`), `"tree_strong"` -> `Strong` (`"tree_strong"`), `"tree_hybrid"` -> `Hybrid` (`"tree_hybrid"`), and `"default"` / `"organic"` / `"grid"` / `"snug"` / absent -> `Organic` (`"organic"`).
  - Remove `organic_substitution_requested` and the code-1005 `Warn` block in `SupportPlanner::run_support_geometry_with_analysis`.
  - Classic styles (`Slim`, `Strong`, `Hybrid`) continue executing the existing `TreeSupport.cpp` path unchanged.
- **WASM compatibility and determinism:**
  - Guests cannot spawn threads (ADR-0049). Replace canonical `tbb::parallel_for` / `tbb::task_group` loops with deterministic ordered loops inside the guest, offloading multi-layer/multi-radius Clipper2 offset and boolean work to the host rayon pool via `slicer_sdk::host_batch::{batch_offset, clip_polygons_batch, offset_polygons_batch}` (which returns results in exact input order on both native and wasm32).
  - Replace canonical `AABBTreeIndirect` parallel merge reduction with deterministic spatial partitioning (sorted fixed-size buckets) so native and WASM produce byte-identical `SupportPlanIR`.
  - `slicer_core::slice_mesh_ex` and `slicer_core::smooth_outward_ex` are already ungated (no `host-algos` feature) and wasm32-safe.
  - Because `modules/core-modules/tree-support-planner/Cargo.toml` adds `slicer-core`, run `cargo xtask build-guests --sync-locks` and `cargo xtask build-guests` before guest-dispatch tests.
- **Organic bottom-interface and wall-count semantics:**
  - Per canonical `SupportCommon.cpp::generate_interface_layers`, organic `bottom_contacts` are projection seeds (not directly extruded), so `support_interface_bottom_layers` is **not** decremented by 1 when generating `SupportPlanRole::BottomInterface` layers.
  - When `tree_support_wall_count == 0` (canonical auto), `SupportPlanSkeleton.wall_counts` sets extra wall count `1` (giving 2 total walls with `TreeSupport`'s `wall_loops = max(1, 0) = 1`) for branch nodes whose cross-sectional area exceeds `0.25 * pi * (5.0 mm)^2` or whose `print_z > 100.0 mm`, and `0` otherwise. For `tree_support_wall_count >= 1`, `wall_counts` carries `0` so `TreeSupport` renders the exact configured wall count.
- **Uniform vs independent layer height:**
  - Canonical `TreeSupport3D` plans on the object's layer stack (plus raft prefix layers) rather than synthesizing off-grid intermediate support heights. `anchor_layer_index` and `anchor_z` match the object `LayerPlanView` plane for each organic layer (preserving `anchor_z` exact-Z validation against `SupportAnalysisView::print_plane_occupancy`).
- **Existing test fallout:**
  - Flipping `support_style = "default"` (and unset `support_style`) on tree families from classic `Strong` to `Organic` affects tests in `modules/core-modules/tree-support-planner/tests/` and `crates/slicer-runtime/tests/` that previously left `support_style` unset while asserting classic `drop_nodes` mechanics (`tree_support_branch_diameter`, `smooth_branches`, classic contact sampling). Tests pinning classic-engine invariants must explicitly pass `support_style = "tree_strong"` (or `"tree_slim"`), whereas family-level tests (`tree_support_family`, `integrated_parity_support_planner_native_matches_wasm`, `support_family_closure`, `branch_landing_on_model_emits_bottom_interface`) must pass under default organic.
- **Manifest schema alignment:**
  - `support_bottom_z_distance` (`float`, default `0.2`, `min = 0.0`) matches `crates/slicer-ir/src/resolved_config.rs` and `docs/config/host-keys.toml`.
  - `support_interface_spacing` (`float`, default `0.4`, `min = 0.0`, `max = 2.0`) matches `modules/core-modules/tree-support/tree-support.toml` byte-identically.
  - `tree_support_top_rate` uses `type = "percent"`, `default = "30%"`, `min = 5.0`, `max = 100.0` (matching canonical `coPercent` and `support-surface-ironing.toml`'s percent schema, while reading the raw percent magnitude cleanly from `ConfigValue::Percent` / `Float` / `Int`).
  - Every `tree_support_*_organic` / `tree_support_angle_slow` / `tree_support_tip_diameter` default matches `docs/ORCA_CONFIG_REFERENCE.md` so `cargo xtask gen-config-docs` introduces zero unintentional default-deviation rows.
- **AGPLv3 attribution:** Every new file under `modules/core-modules/tree-support-planner/src/organic/` (and any ported OrcaSlicer test file) MUST open with the standard porting header from `docs/ORCASLICER_ATTRIBUTION.md` naming the exact upstream C++ source path.
- <!-- snippet: parity-evidence -->
  Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.
- <!-- snippet: wasm-staleness -->
  - Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).
- <!-- snippet: coord-system -->
  - Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number.

- `OrcaSlicerDocumented/src/libslic3r/Support/SupportParameters.hpp` `SupportParameters::SupportParameters`: `support_style` normalization (`default`/`grid`/`snug` on tree -> `smsTreeOrganic`; tree styles on normal -> `smsDefault` -> `smsGrid`) and `tree_branch_diameter_double_wall_area_scaled` derivation from `tree_support_wall_count` (`0` -> 5.0 mm circle area, `1` -> max double, `>1` -> `0.1`).
- `OrcaSlicerDocumented/src/libslic3r/Support/TreeSupport.cpp` `TreeSupport::generate`: immediate fork to `generate_tree_support_3D` when `support_style == smsTreeOrganic`; classic styles (`tree_slim`, `tree_strong`, `tree_hybrid`) stay on `drop_nodes` / `smooth_nodes` / `draw_circles`.
- `OrcaSlicerDocumented/src/libslic3r/Support/TreeSupportCommon.hpp` `TreeSupportMeshGroupSettings`, `TreeSupportSettings`, `TreeSupportSettings::getRadius`, `recommendedMinRadius`, `getEffectiveDTT`, `support_element_radius`, `support_element_collision_radius`, `InterfacePlacer`: organic settings derivation (`maximum_move_distance`, `maximum_move_distance_slow`, `tip_layers`, `branch_radius_increase_per_layer`, `bp_radius = 3.75 mm`, `xy_min_distance`, clamps `angle_slow < angle` and `tip_diameter <= branch_diameter`).
- `OrcaSlicerDocumented/src/libslic3r/Support/TreeModelVolumes.hpp` & `TreeModelVolumes.cpp` `TreeModelVolumes::precalculate`, `ceilRadius`, `calculateCollision`, `calculateCollisionHolefree`, `calculatePlaceables`, `calculateAvoidance`, `calculateWallRestrictions`: radius quantization (linear up to `1.5 mm`, exponential `1.5x` above), `AvoidanceType::{Slow, FastSafe, Fast}` bottom-up erosion, wall-restriction anti-tunneling, and placeable-on-model areas.
- `OrcaSlicerDocumented/src/libslic3r/Support/TreeSupport3D.hpp` & `TreeSupport3D.cpp` `generate_tree_support_3D`, `generate_support_areas`, `generate_initial_areas`, `sample_overhang_area`, `RichInterfacePlacer::add_points_along_lines`, `create_layer_pathing`, `increase_areas_one_layer`, `increase_single_area`, `safe_offset_inc`, `merge_influence_areas`, `merge_influence_areas_two_elements`, `create_nodes_from_area`, `set_to_model_contact_to_model_gracious`, `organic_draw_branches`, `organic_smooth_branches_avoid_collisions`, `extrude_branch`, `recover_pending_branch_roofs`: full organic pipeline (OpenVDB path and `#if 0` cross-object grouping intentionally not borrowed).
- `OrcaSlicerDocumented/src/libslic3r/Support/SupportCommon.cpp` `generate_interface_layers`, `generate_support_toolpaths`: `organic_tree` `bottom_contacts` projection without decrementing `num_bottom_interface_layers`, and `print_z > 100.0 mm` forced double wall.
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: canonical types, defaults, and ranges for `tree_support_branch_angle_organic` (`40.0`, `0..60`), `tree_support_angle_slow` (`25.0`, `10..85`), `tree_support_branch_diameter_organic` (`2.0`, `1..10`), `tree_support_branch_distance_organic` (`1.0`, `1..10`), `tree_support_tip_diameter` (`0.8`, `0.1..100`), `tree_support_top_rate` (`30%`, `5..35`).
- `OrcaSlicerDocumented/tests/fff_print/test_support_material.cpp`: four organic test scenarios (base+interface generation on overhang, top interface layer count matching config, forced model-contact bottom interface on `support_capital`, and bottom interface spacing density contrast).

## Acceptance criteria

- **AC-1** `modules/core-modules/tree-support-planner/tree-support-planner.toml` declares `tree_support_branch_angle_organic` (`float`, default `40.0`), `tree_support_angle_slow` (`float`, default `25.0`), `tree_support_branch_diameter_organic` (`float`, default `2.0`), `tree_support_branch_distance_organic` (`float`, default `1.0`), `tree_support_tip_diameter` (`float`, default `0.8`), `tree_support_top_rate` (`percent`, default `"30%"`), `support_bottom_z_distance` (`float`, default `0.2`), and `support_interface_spacing` (`float`, default `0.4`), and `cargo xtask gen-config-docs --check` passes after regenerating `docs/15_config_keys_reference.md`. `cargo xtask gen-config-docs --check 2>&1 | tee target/test-output.log`
- **AC-2** `resolve_tree_style` returns `"organic"` for `support_style` in `{"default", "organic", "grid", "snug"}` (and when absent) on tree families (`"tree(auto)"`, `"tree(manual)"`, or absent `support_type`), returns `"tree_slim"` / `"tree_strong"` / `"tree_hybrid"` for explicit classic styles, and `SupportPlanner::run_support_geometry_with_analysis` emits zero code-1005 warnings for `"organic"` and `"default"`. `cargo test -p tree-support-planner --test tree_style_styles_tdd 2>&1 | tee target/test-output.log`
- **AC-3** `TreeModelVolumes` quantizes radii via canonical `ceil_radius` (linear below `1.5 mm`, exponential factor `1.5` above), computes collision, holefree collision, model-placeable areas, bottom-up `{Slow, FastSafe, Fast}` avoidance, wall restrictions preventing thin-wall tunneling, and foreign `support_territory` keepouts (`DEV-165`), with zero branch overlap against model collision volumes. `cargo test -p tree-support-planner --test organic_tree_volumes_tdd 2>&1 | tee target/test-output.log`
- **AC-4** Organic `TreeSupportSettings` + `generate_initial_areas` + `create_layer_pathing` + `organic_draw_branches` drive distinct, measurable branch geometry from every declared organic key (`tree_support_branch_angle_organic`, `tree_support_angle_slow`, `tree_support_branch_diameter_organic`, `tree_support_branch_distance_organic`, `tree_support_tip_diameter`, `tree_support_top_rate`, `tree_support_branch_diameter_angle`), including tip-to-branch radius ramping (`min_radius` -> `branch_radius` over `tip_layers`), deterministic multi-branch merging without TBB nondeterminism, 3D collision-avoiding smoothing + tube-mesh slicing via `slicer_core::slice_mesh_ex`, and `SupportPlanSkeleton.wall_counts` setting extra wall `1` for `tree_support_wall_count == 0` when branch diameter exceeds `5.0 mm` or `print_z > 100.0 mm`. `cargo test -p tree-support-planner --test organic_tree_engine_tdd 2>&1 | tee target/test-output.log`
- **AC-5** Ported canonical assertions from `OrcaSlicerDocumented/tests/fff_print/test_support_material.cpp` pass for `support_type = "tree(auto)"` with `support_style = "organic"` (and `"default"`): (a) overhang fixture produces non-empty `SupportBody` and `TopInterface` roles, (b) top interface layer count equals configured `support_interface_top_layers = 4`, (c) forced model-contact `support_capital` fixture with `top = 0, bottom = 6` produces non-empty `BottomInterface` without decrementing the bottom layer count by 1, and (d) `support_bottom_interface_spacing = 0.0` produces `> 1.5x` bottom-interface extrusion length vs `4.0` through the `tree-support` renderer. `cargo test -p slicer-runtime --test integration -- organic_tree_e2e_tdd 2>&1 | tee target/test-output.log`
- **AC-6** Classic tree styles (`"tree_slim"`, `"tree_strong"`, `"tree_hybrid"`) remain routed to the classic `TreeSupport.cpp` engine and pass all existing classic-style unit/integration assertions, while default tree runs pass host `SupportPlanIR` exact-Z validation (`ExactZQueryService`), full-origin `variant_chain` identity, and `support_family_closure` invariants. `cargo test -p slicer-runtime --test integration -- tree_support_family 2>&1 | tee target/test-output.log`
- **AC-7** Organic `com.core.tree-support-planner` is byte-deterministic across repeated runs and produces structurally identical `SupportPlanIR` across native and live WASM dispatch after rebuilding guests (`cargo xtask build-guests --check` exits `0`). `cargo test -p slicer-runtime --test contract -- integrated_parity_support_planner_native_matches_wasm --exact 2>&1 | tee target/test-output.log`
- **AC-8** Visual-debug inherent gate (`docs/specs/support-generation-remediation-plan.md`): `pnp_cli visual-debug` succeeds on `crates/slicer-runtime/tests/fixtures/support-family/SupportTest.stl` with `support_type = "tree(auto)"` and `support_style = "organic"`, emitting deterministic PNGs and a `manifest.json` whose `PrePass::SupportGeometry`, `Layer::Support`, and `PostPass::GCodeEmit` taps (plus silhouette side view) record non-empty `SupportMaterial` and `SupportInterface` roles rising from the build plate with zero model penetration. `cargo test -p pnp-cli --test visual_debug_organic_tree_tdd 2>&1 | tee target/test-output.log`
- **AC-N1** Non-tree support types (`support_type = "normal(auto)"`, `"normal(manual)"`) resolve `resolve_tree_style` to `"default"` and never execute the organic tree engine even when `support_style = "organic"`, and zero code-1005 diagnostics are ever emitted by `tree-support-planner`. `cargo test -p tree-support-planner --test tree_style_styles_tdd -- non_tree_family_resolves_default_for_every_style --exact 2>&1 | tee target/test-output.log`
- **AC-N2** With `support_on_build_plate_only = true`, an overhang whose only reachable landing is on the model produces zero model-resting branches; blocked `SupportAnalysisCandidate` regions (`blocked = true`) emit structured `SupportPlanDeclineReason::Blocked` entries with zero support polygons; foreign non-tree `support_territory` is never overlapped by emitted organic roles. `cargo test -p tree-support-planner --test organic_tree_engine_tdd -- negative_constraints 2>&1 | tee target/test-output.log`
- **AC-N3** Boundary/degenerate organic configs (`tree_support_angle_slow >= tree_support_branch_angle_organic`, `tree_support_tip_diameter > tree_support_branch_diameter_organic`) clamp canonically without panicking or emitting zero/negative-radius polygons; `enable_support = false` or an overhang-free mesh emits zero `SupportPlanEntry` rows; exceeding `support_max_branches_per_layer` emits the per-layer code-1001 warning. `cargo test -p tree-support-planner --test organic_tree_engine_tdd -- negative_config_clamps_and_empty 2>&1 | tee target/test-output.log`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (must exit `0` after `--sync-locks` + `build-guests`)
- `cargo test -p tree-support-planner 2>&1 | tee target/test-output.log`
- `cargo test -p tree-support 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- organic_tree_e2e_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- tree_support_family 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- integrated_parity_support_planner_native_matches_wasm --exact 2>&1 | tee target/test-output.log`
- `cargo test -p pnp-cli --test visual_debug_organic_tree_tdd 2>&1 | tee target/test-output.log`

## Docs impact

- `docs/DEVIATION_LOG.md` — close row `DEV-156` (organic engine implemented, Strong alias and code-1005 Warn retired). Check: `rg -q 'DEV-156.*Closed' docs/DEVIATION_LOG.md`
- `docs/15_config_keys_reference.md` — regenerated via `cargo xtask gen-config-docs` to include the six organic keys plus `support_bottom_z_distance` and `support_interface_spacing` under `tree-support-planner`. Check: `cargo xtask gen-config-docs --check && rg -q 'tree_support_branch_angle_organic' docs/15_config_keys_reference.md`
- `docs/02_ir_schemas.md` § IR 9b — SupportPlanIR — update producer note to reflect both classic (`TreeSupport.cpp`) and organic (`TreeSupport3D.cpp`) engines in `com.core.tree-support-planner`. Check: `rg -q 'TreeSupport3D' docs/02_ir_schemas.md`
- `docs/07_implementation_status.md` — record `TASK-441` completion and update the `DEV-156` summary bullet. Check: `rg -q 'TASK-441' docs/07_implementation_status.md`
- `docs/specs/support-generation-remediation-plan.md` § Packet Queue — mark row 7 `implemented` at closure. Check: `rg -q '\| 7 \| organic-tree-engine \|.*\| implemented \|' docs/specs/support-generation-remediation-plan.md`

## Open questions

- `[FWD]` **Release-build timing budget on Benchy/base supports-on:** `TreeModelVolumes::precalculate` + `organic_draw_branches` tube meshing/slicing is heavier than classic `drop_nodes` on complex meshes. The implementer should batch Clipper2 calls through `slicer_sdk::host_batch` and verify acceptable `PrePass::SupportGeometry` latency on `SupportTest.stl` (and avoid regressing `integrated_parity_support_planner_native_matches_wasm` or `diagnostics_tdd` runtime bounds). If a follow-up optimization pass is needed (e.g. spatial-grid collision tiling like `collision_tile_index.rs`), record measured timings in `## Deviations` rather than weakening canonical geometry.
- `[FWD]` **`tree_support_top_rate` manifest upper bound:** canonical `PrintConfig.cpp` declares `min = 5`, `max_literal = 35` (`coPercent`). Confirm during Step 1 whether `ConfigBoundsIndex` tests or real Orca 3MF fixtures under `resources/` author `tree_support_top_rate` above `35%`; keep `min = 5.0`, `max = 100.0` (with canonical clamping/interpretation) if real fixtures exceed 35%, or `max = 35.0` if no fixture exceeds it, matching `docs/ORCA_CONFIG_REFERENCE.md`.
