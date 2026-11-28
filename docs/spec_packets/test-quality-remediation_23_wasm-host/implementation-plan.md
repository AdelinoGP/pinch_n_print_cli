# Implementation Plan: test-quality-remediation_23_wasm-host

Every step is test-only. Each test command starts with `set -o pipefail; mkdir -p target` and tees to `target/test-output.log`; read findings from the log and never re-run a test just to see more output. Run `cargo xtask build-guests --check` before the first test run and again after any rebuild, and judge it by exit code (see `packet.spec.md` Design notes). Leave the user's uncommitted edit to `crates/slicer-wasm-host/tests/integration/lightning_oracle_tdd.rs` alone.

## Step 1: Freshness gate and baseline capture

- Objective: establish fresh guests and the before-rosters every later count is reconciled against.
- Surface: none edited.
- Verify:
  - `cargo xtask build-guests --check`. Exit 0 → continue. Exit 1 → `cargo xtask build-guests` (use `--force` if a test then panics `guest artifact is stale`), then re-check. Exit 3 → stop; this is an infrastructure error.
  - Capture each roster to its own file, each through `tee`: `cargo test -p slicer-wasm-host --test contract -- --list 2>&1 | tee target/test-output.log`, then copy the log to `target/tqr23-before-contract.log`. Do the same for `--test integration`, `--test unit` and `--lib`.
  - Count `#[test]` occurrences in every file listed in the spec's per-file table.
- Done when: the four baseline totals are recorded. If they differ from the spec's authoring baseline (197 / 22 / 33 / 103), use the re-captured values; the deltas stay the same.

## Step 2: Remove the contract forwarding wrappers (REG)

- Objective: stop the `contract` binary from registering 8 owner bodies twice.
- Surface:
  - `crates/slicer-wasm-host/tests/contract/main.rs`: delete the 8 `#[test]` wrapper fns `exact_z_support_query`, `layer_planning_v2_accepts_matching_five_field_object_configs`, `layer_planning_v2_adapter_carries_every_field_without_config_lookup`, `layer_planning_v2_rejects_mismatched_or_omitted_configs`, `layer_zs_round_trip_through_wit_record`, `support_decline_contract`, `support_plan_validation` and `support_plan_structural_contract`. Keep every `mod` line.
  - The owner fns are `pub fn`; keep them unchanged. Downgrading `pub` to private is optional, provided no `dead_code` warning results.
- Verify: AC-1 and AC-2 commands.
- Done when: AC-1 grep prints `0`, the list is baseline − 8 (AC-1's baseline − 10 total is checked at closure, after Step 5), and AC-2 reports `8 passed`.

## Step 3: Merge the extrusion-role twins (§2)

- Objective: keep one role test that covers every builtin tag in both directions.
- Surface:
  - `crates/slicer-wasm-host/src/marshal/leaf.rs` `tests::extrusion_role_round_trip_recovers_builtin_roles`: iterate over `(slicer_ir::ExtrusionRole, &str)` pairs for PrimeTower, Skirt, Brim and InternalSolidInfill with their `BUILTIN_EXTRUSION_ROLE_*_TAG`. For each pair, assert `assert!(matches!(ir_to_wit_extrusion_role(&role), ExtrusionRole::Custom(ref t) if t == tag), ..)` (the bindgen WIT `ExtrusionRole` has no `PartialEq`, so `assert_eq!` does not compile), and that `convert_extrusion_role` on that value recovers `role`. Keep the existing InternalSolidInfill rationale comment.
  - `crates/slicer-wasm-host/src/host.rs`: delete `#[cfg(test)] mod layer_role_tests` and nothing else.
- Verify: AC-3 commands. Then `cargo test -p slicer-wasm-host --lib -- --list 2>&1 | tee target/test-output.log` must total baseline − 1.
- Done when: AC-3 holds.

## Step 4: Trim and strengthen the instance tests (BRITTLE)

- Objective: retire the two subsumed probes and give the text-transform call a value oracle.
- Surface (`crates/slicer-wasm-host/tests/integration/wasm_instance_tdd.rs`):
  - Delete `engine_creates_successfully` and `host_state_preserves_module_id`. Update the module doc's carve-out list, which names `engine_creates_*`.
  - `call_text_transform_invokes_real_function`: replace the `is_ok()` assert with `assert_eq!(result.expect(..), "")`, with a comment saying the WAT writes ptr 16 at offset 0 and len 0 at offset 4, so the lifted string is empty.
  - Put a `// test-quality: compile witness — sole compile check of WasmEngine::compile_component on a valid component` waiver above `compile_minimal_component_succeeds`.
  - Put a `// test-quality: void-export call witness — WasmInstance::call_void_export resolves a present export without ExportNotFound/trap` waiver above `call_void_export_invokes_real_function`.
- Verify: AC-4 command.
- Done when: `9 passed`; both retired names are absent from `--list`.

## Step 5: Re-point the clip tests at the WIT host service (CROSS)

- Objective: test the surface this crate owns (the WIT conversion and the `ir_clip_op` mapping) with geometrically valid oracles.
- Surface (`crates/slicer-wasm-host/tests/contract/host_services_tdd.rs`):
  - Replace `clip_union_merges_overlapping_squares`, `clip_intersection_produces_overlap_region` and `clip_difference_removes_overlap` with one test, `clip_polygons_host_service_maps_each_operation_to_exact_area_and_bounds`.
  - Build the two 10 mm squares as WIT `slicer_wasm_host::host::ExPolygon` with i64 `Point2` (subject at x 0..100000, clip at x 50000..150000, y 0..100000). For each `hs::ClipOperation` (alias `slicer_wasm_host::host::layer::slicer::common::host_services as hs`), call `hs::Host::clip_polygons(&mut ctx, subject, clip, op)` on a `HostExecutionContextBuilder` context.
  - For each op, assert the component count, the net area (shoelace over contour minus holes, in i128 or f64 units²) and the contour bounds against the analytic table in the spec, with a failure message that names the op.
  - Strengthen `clip_with_empty_clip_set_returns_subject` with `assert_eq!` on area `10_000_000_000` and the subject bounds.
  - Leave `clip_result_changes_when_clip_polygon_moves` and the offset, simplify, mesh, timing and log tests untouched.
- Verify: AC-5 command, then AC-N2: swap the two rows' expected bounds, see the test fail, revert, and see it pass.
- Done when: AC-5 and AC-N2 hold. Re-listing `contract` gives baseline − 10.

## Step 6: Give the production smoke test dispatch evidence (BRITTLE)

- Objective: prove that the file-loaded `classic-perimeters.wasm`, bound through the `slicer_wasm_host::host::LayerModule` alias, actually runs and emits walls.
- Surface (`crates/slicer-wasm-host/tests/contract/production_guest_smoke_tdd.rs` `production_classic_perimeters_instantiates_with_layer_linker`):
  - Keep the instantiation and replace `result.is_ok()` with `.expect(..)` on the bindings.
  - Before instantiating, push onto the store's `HostExecutionContext`:
    - a config view: `push_config_view(config_view_to_data(&cfg))`, where `cfg` comes from the grounded classic-perimeters read set in `crates/slicer-wasm-host/tests/contract/shared_selection_dispatch_tdd.rs` `config`. Make `config`/`resolved` `pub(crate)` if you reuse them.
    - `set_default_config_fields(config_view_to_data(&cfg).fields)` (production dispatch does this; `region.config()` reads it).
    - one slice region: `push_slice_region(sliced_region_to_data(&region, z, claims, None, layer_index))` for a 10 mm square `slicer_ir::SlicedRegion` built with FRU, with `z` pinned inside the builder envelope (0.0, 1.0), for example 0.2.
    - `push_paint_region_layer_view(PaintRegionLayerData::default())`.
    - `push_perimeter_output_builder()`.
  - Call `bindings.slicer_layer_perimeters_perimeters().call_run(&mut store, layer_index, &[region], paint, output, config)`. Mirror the owned-handle form used by `crates/slicer-wasm-host/src/dispatch.rs` for `"Layer::Perimeters"`: `Resource::new_own(r.rep())`.
  - Assert the call returned `Ok(Ok(_))`. Then assert that `convert_perimeter_output(store.data().perimeter_output(), layer_index)` gives at least one region with non-empty `walls`, that every wall has points, and that every point lies within the square's mm bounds.
- Verify: AC-6 command, after `cargo xtask build-guests --check` exits 0.
- Done when: AC-6 holds. If the public API cannot supply the host state the guest needs, follow the `[FWD]` in the spec; never fall back to `is_ok()`.

## Step 7: Repair or retire the raycast scenarios (RAY)

- Objective: replace no-mesh, `println!`-accepting tests with real-mesh hits, using the spec's survivor map.
- Surface (`crates/slicer-wasm-host/tests/unit/macro_mesh_raycast_z_down_tdd.rs`): rewrite the file.
  - New module doc. Import `crate::common::{assert_close, ctx_with_mesh, flat_plate_object, identity_transform, mesh_fixture, sloped_triangle_object}` and `slicer_wasm_host::host::layer::slicer::common::host_services as hs`.
  - Delete the six RETIRE tests and the three `#[allow(dead_code)]` mesh helpers.
  - `raycast_z_down_sloped_surface_interpolates_z`: on `sloped_triangle_object`, ray (2.0, 5.0, 20.0) must return `.expect(hit)` and then `assert_close(z, 5.0, ..)`.
  - `raycast_z_down_multi_object_scopes_hit_to_requested_object`: put plates `plate-bottom` (local_z 0.0) and `plate-top` (local_z 10.0) in one mesh. From (5,5,50), `plate-bottom` must give 0.0 and `plate-top` must give 10.0.
  - `raycast_z_down_start_at_surface_returns_surface_z`: flat plate z=0 with `start_z = 0.0` must give `Some(0.0)`. Add a comment citing `raycast_z_down_against`'s inclusive epsilon and naming the below-start contrast survivor `raycast_miss_returns_none_across_all_worlds`.
  - No `println!` and no `match` arm that accepts `None`.
- Verify: AC-7 commands, then AC-N1 (mesh-less context fails, revert, green).
- Done when: AC-7 and AC-N1 hold. The `unit` list totals baseline − 6.

## Step 8: Mark the foreign-language probes (CROSS KEEP)

- Objective: record that the two `#[ignore]` probes are opt-in tooling, not correctness coverage.
- Surface (`crates/slicer-wasm-host/tests/integration/foreign_language_feasibility_tdd.rs`): above `foreign_language_text_postprocess_component` and `foreign_language_text_postprocess_perf`, add `// test-quality: opt-in probe — #[ignore] + PNP_FOREIGN_COMPONENT gate; foreign-language feasibility tooling, not correctness coverage`. Change no body.
- Verify: AC-8 command.
- Done when: both are still listed, and the integration total is baseline − 2.

## Step 9: Census key and ledger row

- Objective: record the wave.
- Surface:
  - `docs/specs/test-quality-remediation-census.json`: regenerate only the `slicer-wasm-host` array from `cargo metadata --no-deps --format-version 1` (test-kind targets, `required-features` → `required`), keeping the file's existing entry shape and ordering style.
  - `docs/specs/test-quality-remediation-plan.md` §7: replace the `| wasm-host | open | — | — | — | — |` row with one concise `| wasm-host | done | … |` row. It covers: the 8 contract wrappers removed; `layer_role_tests` merged into `marshal::leaf::tests::extrusion_role_round_trip_recovers_builtin_roles`; `engine_creates_successfully` and `host_state_preserves_module_id` retired; the clip tests merged into the WIT-service test; smoke dispatch evidence added; RAY 6 retired and 3 repaired, with survivors in this packet. Validation: the spec's Verification test command. Gap: the `ir_clip_polygons` production-dead follow-up; ACCOUNTING and `cross_family_body_overlap` stay at rows #26/#24.
- Verify: AC-9 (`git diff docs/specs/test-quality-remediation-census.json` touches only that key) and AC-10 grep.
- Done when: both ACs hold.

## Step 10: Gates

- Verify, in order: every command in the spec's Verification section. Reconcile the four list totals against Step 1 (contract −10, integration −2, unit −6, lib −1). Any other drift is a reconciliation failure until explained.
- Done when: every gate is clean, `check-test-quality --report` over the touched paths prints `0 finding(s)`, and the counts reconcile.
