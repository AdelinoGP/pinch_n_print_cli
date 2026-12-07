---
packet: test-quality-remediation_23_wasm-host
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (queue row #23; task ids wasm-host/REG, wasm-host/§2, wasm-host/BRITTLE, wasm-host/CROSS, runtime/RAY relocated)
---

# Test-quality remediation 23: slicer-wasm-host wave

## Goal

Every `slicer-wasm-host` item in plan §5.10, plus the relocated §5.11 RAY item, has a grounded disposition. The double-registering contract wrappers and the duplicate role test are gone. The clip, smoke, instance and raycast tests now assert values that a production defect would change, and each retired test names the test that still covers it.

## Why

The plan's §5.10 wave and the relocated RAY item (`macro_mesh_raycast_z_down_tdd` lives in `crates/slicer-wasm-host/tests/unit/`) form one crate wave under the "Remaining crate waves (approved 2026-11-26)" rules. Grounding against the tree (HEAD `8821b30f`, with uncommitted user edits elsewhere) found these gaps:

- **REG:** `crates/slicer-wasm-host/tests/contract/main.rs` holds **8** `#[test]` forwarding wrappers, not 4. Each one calls an owner fn that is already `#[test]` in its own submodule, so the `contract` binary runs those 8 bodies twice. The authoring `-- --list` shows both the bare name and the `module::name` form for each.
- **§2 role twins:** `crates/slicer-wasm-host/src/host.rs` `layer_role_tests::ir_to_wit_extrusion_role_preserves_reserved_builtin_roles` checks only the outbound tag, for PrimeTower, Skirt and Brim. Its twin is **`crates/slicer-wasm-host/src/marshal/leaf.rs` `tests::extrusion_role_round_trip_recovers_builtin_roles`**, which round-trips PrimeTower, Skirt and InternalSolidInfill. The plan named the twin as `finalization_impls`, but `finalization_impls` contains no role test: packet 115 (`25d107ff`) deleted the lossy finalization converter and added the `leaf.rs` test. Neither twin covers all four builtin tags in both directions.
- **BRITTLE:** in `crates/slicer-wasm-host/tests/integration/wasm_instance_tdd.rs`, `engine_creates_successfully` asserts only that a `Debug` string is non-empty, and `WasmEngine`'s `Debug` impl always prints `"WasmEngine"`. `host_state_preserves_module_id` is subsumed because `WasmInstance::module_id` (`crates/slicer-wasm-host/src/instance.rs`) reads `HostState::module_id` through the store. `crates/slicer-wasm-host/tests/contract/production_guest_smoke_tdd.rs` `production_classic_perimeters_instantiates_with_layer_linker` asserts only `instantiate(..).is_ok()`.
- **CROSS:** in `crates/slicer-wasm-host/tests/contract/host_services_tdd.rs`, the clip tests (`clip_union_merges_overlapping_squares`, `clip_intersection_produces_overlap_region`, `clip_difference_removes_overlap`) call `slicer_wasm_host::host::ir_clip_polygons`. That is a pure pass-through to `slicer_core::polygon_ops::clip_polygons`, whose geometry is already pinned exactly by `crates/slicer-core/tests/polygon_ops_tdd.rs` `boolean_ops_produce_expected_presence_for_overlapping_squares` (same squares: area plus bounds). So the clip tests never reach the surface this crate owns: the WIT host service `hs::Host::clip_polygons` (`crates/slicer-wasm-host/src/host.rs`, `impl hs::Host for HostExecutionContext`), with its WIT↔IR conversion and the `ir_clip_op` op mapping. The union's `>= 6` vertex assertion is not geometrically valid: a union of the two squares is a 15×10 mm rectangle, which is legitimately 4 vertices, and `>= 6` holds only because collinear points happen to survive. (The intersection's `== 4` is valid but weaker than area plus bounds; the difference test asserts only non-emptiness.)
- **RAY:** `crates/slicer-wasm-host/tests/unit/macro_mesh_raycast_z_down_tdd.rs` has 9 tests. All of them use `HostExecutionContextBuilder` with no mesh installed, so every call returns `Ok(None)`. Six of them accept `None` through a `println!` arm, and one accepts world Z `10.0` **or** local Z `0.0`. Not one of them can fail on a raycast defect.

## Scope

- In: `crates/slicer-wasm-host/tests/contract/main.rs`, `crates/slicer-wasm-host/src/host.rs` (`#[cfg(test)] mod layer_role_tests` only), `crates/slicer-wasm-host/src/marshal/leaf.rs` (`#[cfg(test)] mod tests` only), `crates/slicer-wasm-host/tests/integration/wasm_instance_tdd.rs`, `crates/slicer-wasm-host/tests/integration/foreign_language_feasibility_tdd.rs` (markers only), `crates/slicer-wasm-host/tests/contract/host_services_tdd.rs` (clip section only), `crates/slicer-wasm-host/tests/contract/production_guest_smoke_tdd.rs`, `crates/slicer-wasm-host/tests/unit/macro_mesh_raycast_z_down_tdd.rs`. Also, in `crates/slicer-wasm-host/tests/contract/shared_selection_dispatch_tdd.rs`, the visibility of the `config` and `resolved` fixture helpers may change to `pub(crate)`, with no body change. Plus the `slicer-wasm-host` key of `docs/specs/test-quality-remediation-census.json` and the `wasm-host` row of plan §7.
- Out: §5.10 ACCOUNTING `wasm_instance_pool_tdd` (in `slicer-runtime`, row #26). §5.10 CROSS `cross_family_body_overlap` (in `crates/slicer-runtime/tests/integration/support_family_routing.rs`, row #24). `crates/slicer-runtime/tests/contract/macro_all_worlds_roundtrip_tdd.rs` `extrusion_role_builtin_tags_roundtrip` (runtime-owned). Any production code: no edit outside `#[cfg(test)]` modules and `tests/`. Rebuilding guests is an operational precondition, not packet scope. The user's uncommitted edit to `crates/slicer-wasm-host/tests/integration/lightning_oracle_tdd.rs` stays untouched.

## Depends on

None. Prior exports: none.

## Design notes

<!-- snippet: wasm-staleness -->
- Guest WASM: the edited `contract` target loads the in-tree `modules/core-modules/classic-perimeters/classic-perimeters.wasm`. Before any `contract`, `integration` or `unit` run, run `cargo xtask build-guests --check` and judge it by exit code: 0 fresh, 1 stale, 3 infrastructure error. On exit 1, run `cargo xtask build-guests` (or `--force` if the in-tree copy lags), then re-run `--check` until it exits 0. On 2026-11-27, `--check` exited 1 (60 `STALE:` lines) because of uncommitted user edits. Do not read any guest-test failure until the check exits 0 (AGENTS.md §Guest WASM Staleness).
- Feature gates: no edited file is feature-gated. The `contract` modules gated on `preparation-test-fixtures` are untouched. `property_prepass` (`required-features = ["property_testing"]`) is untouched. Plain `-p slicer-wasm-host` runs therefore compile every edited test.
- Struct-literal gate: new test literals of watched types (for example `slicer_ir::SlicedRegion` in the smoke test) use `..Default::default()` FRU, or carry an `// exhaustive:` waiver (`docs/21_data_defaults_and_fixtures.md`).

### Dispositions (grounded)

| Plan item | Disposition | Evidence / action |
|---|---|---|
| REG: 8 wrappers in `tests/contract/main.rs` | FIX | Delete all 8 wrapper fns. The owners stay `#[test]` in `exact_z_support_query`, `prepass_layer_planning_v2_tdd` (4), `support_decline_contract`, `support_plan_validation` and `support_plan_structural_contract`. Owner bodies are unchanged. No live script, CI file or doc runs a bare-name `--exact` filter; the only hit is an archived `docs/specs/_OLD/perf-vs-orca/...` log that uses substring matching, which still matches. The canonical `--exact` filters become `<module>::<name>`. |
| §2 typed-config boundary batch | KEEP-review | `tests/contract/typed_config_boundary_tdd.rs` (5 tests) checks subnormal, NaN/Inf and list collapse at the config boundary. Each case names its regression input. No edit. |
| §2 role twins | FIX (merge) | The survivor is `marshal::leaf::tests::extrusion_role_round_trip_recovers_builtin_roles`. It is extended to cover all four builtin roles (PrimeTower, Skirt, Brim, InternalSolidInfill). For each role it asserts that `ir_to_wit_extrusion_role` emits `ExtrusionRole::Custom(<BUILTIN_EXTRUSION_ROLE_*_TAG>)` exactly (via `assert!(matches!(wit, ExtrusionRole::Custom(ref t) if t == tag), ..)`; the bindgen WIT `ExtrusionRole` has no `PartialEq`), and that `convert_extrusion_role` recovers the IR role. `host::layer_role_tests` is then deleted. The premise "twin in `finalization_impls`" is FALSIFIED; finalization commit-path coverage stays in `tests/contract/finalization_role_round_trip_tdd.rs` `finalization_role_round_trip` (distinct path, KEEP). |
| BRITTLE `engine_creates_successfully` | RETIRE | Survivor: `compile_minimal_component_succeeds` (same `WasmEngine::new()`, compiles a component, so the component model is enabled). |
| BRITTLE `host_state_preserves_module_id` | RETIRE | Survivors: `instantiate_preserves_module_id` and `instantiate_with_explicit_linker_preserves_module_id`, which reach `HostState::module_id` through `WasmInstance::module_id`. |
| BRITTLE structured error/compile/propagation | KEEP-review | `compile_invalid_bytes_returns_error`, `compile_empty_bytes_returns_error`, `error_display_is_meaningful` and `call_void_export_missing_export_returns_error` assert the error variant and field values. No edit. |
| BRITTLE success-only instance calls | FIX / KEEP-review | `call_text_transform_invokes_real_function` gets a value assertion: the WAT fixture returns a zero-length string, so the result must equal `""`. This catches a host that echoes the input `"; some gcode\n"`. `call_void_export_invokes_real_function` stays success-only: a void export has no value, and the regression it catches is a present export reported as `ExportNotFound` or trapping. It gets a `// test-quality:` waiver. `compile_minimal_component_succeeds` gets a compile-witness waiver naming `WasmEngine::compile_component`. |
| BRITTLE edge-case empty/missing/ownership probes | KEEP-review | `tests/contract/infill_postprocess_empty_commit_tdd.rs` (6), `tests/unit/support_plan_ownership_tdd.rs` (4) and `host_services_tdd::raycast_returns_none_when_mesh_not_wired` each assert exact commit shapes, trespass verdicts or values. No edit. |
| BRITTLE smoke test | FIX | `production_classic_perimeters_instantiates_with_layer_linker` gains dispatch evidence (AC-6). Its unique surface is the `slicer_wasm_host::host::LayerModule` re-export alias plus a file-loaded artifact. `tests/contract/shared_selection_dispatch_tdd.rs` `merged_sources_and_multiple_roles` already covers the production runner path, through `host::layer_perimeters::LayerModule` in `crates/slicer-wasm-host/src/dispatch.rs`. |
| CROSS clip tests | FIX | Merge the three clip tests into one table-driven test, `clip_polygons_host_service_maps_each_operation_to_exact_area_and_bounds`. It drives the WIT service `hs::Host::clip_polygons` (`slicer_wasm_host::host::layer::slicer::common::host_services`) for all four `hs::ClipOperation` arms on the 10 mm squares at x=0 and x=5 mm. Expected values are derived analytically and match the core survivor: Union area 15e9 units² over 1 component, bounds (0,0)–(150000,100000). Intersection 5e9 / 1 / (50000,0)–(100000,100000). Difference 5e9 / 1 / (0,0)–(50000,100000). Xor 10e9 / 2 / (0,0)–(150000,100000). Bounds tell apart a swapped Intersection↔Difference mapping, which has the same area. The union's `>= 6` vertex assert is dropped as geometrically invalid (a valid union may have 4 vertices). The intersection's valid `== 4` is subsumed by exact count, area and bounds. `clip_with_empty_clip_set_returns_subject` (KEEP-review, empty-input probe) is strengthened to require area 1e10 and the subject's bounds. `clip_result_changes_when_clip_polygon_moves` stays as is. Pure-geometry survivor: `slicer-core` `polygon_ops_tdd::boolean_ops_produce_expected_presence_for_overlapping_squares`. |
| CROSS foreign-language probe | KEEP | `foreign_language_text_postprocess_component` and `foreign_language_text_postprocess_perf` are `#[ignore]` and need `PNP_FOREIGN_COMPONENT`, so they are opt-in tooling. Each gets a `// test-quality: opt-in probe` waiver naming that gate. They are not counted as correctness coverage. |
| CROSS `cross_family_body_overlap` | relocated | Row #24 (`slicer-runtime`). |
| ACCOUNTING `wasm_instance_pool_tdd` | relocated | Row #26 (`slicer-runtime`). |
| RAY (relocated) | FIX | Survivor map below. 6 tests retire and 3 are repaired against real meshes. |

### RAY survivor map (`tests/unit/macro_mesh_raycast_z_down_tdd.rs`)

All four `raycast_z_down_*_tdd` survivors in `tests/unit/` install a real `MeshIR` through `crate::common::ctx_with_mesh` and run on all four host-service worlds.

| Old test | Disposition | Surviving coverage |
|---|---|---|
| `raycast_z_down_returns_world_z_above_flat_surface` | RETIRE | `raycast_z_down_hit_tdd::raycast_hit_returns_some_world_z_across_all_worlds` (same flat plate z=0, ray (5,5) from 10, requires `Some(0.0)`) |
| `raycast_z_down_returns_none_when_miss` | RETIRE | `host_services_tdd::raycast_returns_none_when_mesh_not_wired` (identical no-mesh `Ok(None)` contract); `raycast_z_down_miss_tdd::raycast_miss_returns_none_across_all_worlds` (real-mesh miss); `raycast_z_down_invalid_object_tdd::raycast_invalid_object_returns_object_not_found_across_all_worlds` (unknown object with mesh present gives `OBJECT_NOT_FOUND`) |
| `raycast_z_down_sloped_surface_interpolates_z` | REPAIR | Same name. Mesh `common::sloped_triangle_object("slope", identity_transform())` (plane z = y); ray (2.0, 5.0) from 20.0 must hit `Some(5.0)` via `assert_close` |
| `raycast_z_down_multi_object_bottom_surface` + `raycast_z_down_multi_object_top_surface` | REPAIR (merged, union of cases) | `raycast_z_down_multi_object_scopes_hit_to_requested_object`: one mesh with `flat_plate_object("plate-bottom", 0.0, ..)` and `flat_plate_object("plate-top", 10.0, ..)` overlapping in XY. Ray (5,5) from 50 gives `plate-bottom` → `Some(0.0)` (not 10.0) and `plate-top` → `Some(10.0)` |
| `raycast_z_down_exposed_via_wit_boundary_for_macro_modules` | RETIRE | Success-only. The hit, miss, invalid-object and transformed survivors call the same `layer::slicer::common::host_services::Host::raycast_z_down` and require values |
| `raycast_z_down_returns_world_space_z_not_local` | RETIRE | `raycast_z_down_transformed_object_tdd::raycast_transformed_object_returns_world_space_z_across_all_worlds` (translated plate; accepts world Z 10.0 only) |
| `raycast_z_down_start_at_surface_returns_surface_z` | REPAIR (boundary witness) | Same name. Flat plate z=0, ray (5,5) with `start_z = 0.0` must return `Some(0.0)`, pinning the inclusive `hit_z <= start_z + MESH_QUERY_EPSILON` rule in `raycast_z_down_against` (`crates/slicer-wasm-host/src/host.rs`). The contrast (start below the surface gives `None`) is `raycast_miss_returns_none_across_all_worlds` |
| `raycast_z_down_is_deterministic` | RETIRE | Every exact-value pin above (`assert_close` at 1e-4) fails on a nondeterministic result. `raycast_z_down_against` is a pure fold over an ordered index list |

The dead `flat_plate_mesh`, `sloped_mesh` and `multi_object_mesh` helpers and the stale module doc (it cites `slicer-runtime`) are removed. The repaired tests use the `crate::common` fixtures.

### Count reconciliation (authoring baseline, HEAD `8821b30f`; re-capture in Step 1)

| Target (`-p slicer-wasm-host`) | before | delta | after |
|---|---|---|---|
| `--test contract -- --list` | 197 | −8 wrappers, −2 clip merge | 187 |
| `--test integration -- --list` | 22 | −2 | 20 |
| `--test unit -- --list` | 33 | −6 | 27 |
| `--lib -- --list` | 103 | −1 | 102 |

| Edited file | `#[test]` before | after |
|---|---|---|
| `tests/contract/main.rs` | 8 | 0 |
| `tests/contract/host_services_tdd.rs` | 16 | 14 |
| `tests/contract/production_guest_smoke_tdd.rs` | 1 | 1 |
| `tests/integration/wasm_instance_tdd.rs` | 11 | 9 |
| `tests/integration/foreign_language_feasibility_tdd.rs` | 2 | 2 |
| `tests/unit/macro_mesh_raycast_z_down_tdd.rs` | 9 | 3 |
| `src/host.rs` | 9 | 8 |
| `src/marshal/leaf.rs` | 1 | 1 |

Census targets: `docs/specs/test-quality-remediation-census.json` `slicer-wasm-host` lists 5 targets. `cargo metadata --no-deps` reports 6 (the existing `property_prepass` target with `required: ["property_testing"]`, which the census was missing). This packet adds or removes no target. The refresh makes it 5 → 6.

## Acceptance criteria

All test commands start with `set -o pipefail; mkdir -p target`, and run only after `cargo xtask build-guests --check` exits 0.

- **AC-1** The `contract` roster has no bare wrapper and keeps every owner. `cargo test -p slicer-wasm-host --test contract -- --list 2>&1 | tee target/test-output.log`. Then `grep -cE '^(exact_z_support_query|layer_planning_v2_accepts_matching_five_field_object_configs|layer_planning_v2_adapter_carries_every_field_without_config_lookup|layer_planning_v2_rejects_mismatched_or_omitted_configs|layer_zs_round_trip_through_wit_record|support_decline_contract|support_plan_validation|support_plan_structural_contract): test$' target/test-output.log` prints `0`, and, at closure (after Step 5), the list total equals the Step 1 baseline minus 10 (minus 8 after Step 2 alone).
- **AC-2** The 8 owner bodies still run, once each. `cargo test -p slicer-wasm-host --test contract -- --exact exact_z_support_query::exact_z_support_query prepass_layer_planning_v2_tdd::layer_planning_v2_accepts_matching_five_field_object_configs prepass_layer_planning_v2_tdd::layer_planning_v2_adapter_carries_every_field_without_config_lookup prepass_layer_planning_v2_tdd::layer_planning_v2_rejects_mismatched_or_omitted_configs prepass_layer_planning_v2_tdd::layer_zs_round_trip_through_wit_record support_decline_contract::support_decline_contract support_plan_validation::support_plan_validation support_plan_structural_contract::support_plan_structural_contract 2>&1 | tee target/test-output.log` reports `test result: ok. 8 passed`.
- **AC-3** One role test covers all four builtin tags in both directions. `cargo test -p slicer-wasm-host --lib -- --exact marshal::leaf::tests::extrusion_role_round_trip_recovers_builtin_roles 2>&1 | tee target/test-output.log` reports `1 passed`. The body names `BUILTIN_EXTRUSION_ROLE_PRIME_TOWER_TAG`, `_SKIRT_TAG`, `_BRIM_TAG` and `_INTERNAL_SOLID_TAG` in `assert!(matches!(wit, ExtrusionRole::Custom(ref t) if t == tag), ..)` assertions (no `assert_eq!`: the WIT `ExtrusionRole` has no `PartialEq`). A `--lib -- --list` grep for `layer_role_tests` prints `0`.
- **AC-4** `cargo test -p slicer-wasm-host --test integration -- wasm_instance_tdd:: 2>&1 | tee target/test-output.log` reports `9 passed`. `engine_creates_successfully` and `host_state_preserves_module_id` are absent from `--list`. `call_text_transform_invokes_real_function` asserts the returned text equals `""`.
- **AC-5** `cargo test -p slicer-wasm-host --test contract -- --exact host_services_tdd::clip_polygons_host_service_maps_each_operation_to_exact_area_and_bounds host_services_tdd::clip_with_empty_clip_set_returns_subject 2>&1 | tee target/test-output.log` reports `2 passed`. The merged test calls `hs::Host::clip_polygons` for `Union`, `Intersection`, `Difference` and `Xor`, and asserts the exact component count, area and bounds tabled in Design notes. The old `clip_union_merges_overlapping_squares`, `clip_intersection_produces_overlap_region` and `clip_difference_removes_overlap` are absent from `--list`.
- **AC-6** `cargo test -p slicer-wasm-host --test contract -- --exact production_guest_smoke_tdd::production_classic_perimeters_instantiates_with_layer_linker 2>&1 | tee target/test-output.log` reports `1 passed`. The test instantiates through `slicer_wasm_host::host::LayerModule` and then calls `slicer_layer_perimeters_perimeters().call_run` on one 10 mm square slice region at a z inside the builder envelope (0.0, 1.0), with `set_default_config_fields(config_view_to_data(&cfg).fields)` applied. It asserts that the guest returned `Ok(Ok(_))`, that `convert_perimeter_output(ctx.perimeter_output(), ..)` yields at least one region with a non-empty `walls` list and non-empty wall points, and that every wall point lies inside the square's bounds.
- **AC-7** `cargo test -p slicer-wasm-host --test unit -- macro_mesh_raycast_z_down_tdd:: 2>&1 | tee target/test-output.log` reports `3 passed`: `raycast_z_down_sloped_surface_interpolates_z`, `raycast_z_down_multi_object_scopes_hit_to_requested_object` and `raycast_z_down_start_at_surface_returns_surface_z`. Each uses `ctx_with_mesh` and unwraps the hit with `.expect(..)`, and the file contains no `println!`. The four RAY survivors in the map pass: `cargo test -p slicer-wasm-host --test unit -- raycast_z_down_hit_tdd:: raycast_z_down_miss_tdd:: raycast_z_down_invalid_object_tdd:: raycast_z_down_transformed_object_tdd:: 2>&1 | tee target/test-output.log` reports `4 passed`.
- **AC-N1** Negative control for the repaired raycast tests. Temporarily replace the `ctx_with_mesh(..)` context in `raycast_z_down_sloped_surface_interpolates_z` with a mesh-less `HostExecutionContextBuilder::new(..).build()` and run AC-7: the test must FAIL. Revert, then re-run AC-7 green. Record both results in the packet's `## Deviations` (or the closure notes).
- **AC-N2** Negative control for the clip op mapping. Temporarily swap the `Intersection` and `Difference` rows' expected bounds in the AC-5 table and run AC-5: it must FAIL. Revert, then re-run green.
- **AC-8** Both foreign-language probes carry a `// test-quality: opt-in probe` waiver naming `#[ignore]` and `PNP_FOREIGN_COMPONENT`. `cargo test -p slicer-wasm-host --test integration -- --list 2>&1 | tee target/test-output.log` still lists both, and the total equals the Step 1 baseline minus 2.
- **AC-9** Census: `docs/specs/test-quality-remediation-census.json` key `slicer-wasm-host` equals the `cargo metadata --no-deps --format-version 1` test targets of `slicer-wasm-host`: 6 entries, including `{"target": "property_prepass", "required": ["property_testing"]}`. No other key changes (`git diff` touches only that key).
- **AC-10** Ledger: `grep -E '^\| wasm-host \| done \|' docs/specs/test-quality-remediation-plan.md` matches one row. The row names the retired or changed symbols, the surviving coverage, the validation command and the remaining gap (`ir_clip_polygons` follow-up, below).

## Verification

- `cargo xtask build-guests --check` (exit 0 required; on exit 1 rebuild per Design notes; exit 3 is an infrastructure error, not clean)
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-wasm-host/tests/contract/main.rs crates/slicer-wasm-host/tests/contract/host_services_tdd.rs crates/slicer-wasm-host/tests/contract/production_guest_smoke_tdd.rs crates/slicer-wasm-host/tests/contract/shared_selection_dispatch_tdd.rs crates/slicer-wasm-host/tests/integration/wasm_instance_tdd.rs crates/slicer-wasm-host/tests/integration/foreign_language_feasibility_tdd.rs crates/slicer-wasm-host/tests/unit/macro_mesh_raycast_z_down_tdd.rs crates/slicer-wasm-host/src/host.rs crates/slicer-wasm-host/src/marshal/leaf.rs` reports `0 finding(s)`
- `set -o pipefail; mkdir -p target; cargo test -p slicer-wasm-host --test contract --test integration --test unit --lib 2>&1 | tee target/test-output.log`, with all four binaries `ok`, and the AC-1, AC-4, AC-7 and AC-8 list totals reconciled against the Step 1 baseline (lib −1)

## Docs impact

none. The edits are test-only and change no IR, WIT, scheduler, manifest, host-service or SDK contract. The ledger row and census key are program records, covered by AC-9 and AC-10.

## Open questions

- [FWD] AC-6 fixture: if `call_run` on the `host::LayerModule` alias needs config keys, follow the grounded classic-perimeters read set in `tests/contract/shared_selection_dispatch_tdd.rs` (`resolved` / `config`); exposing those two helpers `pub(crate)` is in scope. If the guest cannot produce walls from the public `HostExecutionContext` API alone (`push_config_view`, `set_default_config_fields(config_view_to_data(&cfg).fields)`, `push_slice_region` with `sliced_region_to_data` at a z inside the builder envelope (0.0, 1.0), `push_paint_region_layer_view` with `PaintRegionLayerData::default()`, `push_perimeter_output_builder`), record the missing host state as a deviation. Do not weaken AC-6 to `is_ok()`.
- [FWD] Follow-up, not this packet: after AC-5, `slicer_wasm_host::host::ir_clip_polygons` keeps two test-only callers (`clip_with_empty_clip_set_returns_subject` and `clip_result_changes_when_clip_polygon_moves`) and no production caller. Whether to delete that production pub fn is a production change outside this test-only packet.

## Deviations

- **Baseline re-capture (Step 1).** Authored at `8821b30f`; implemented at `6d100417` with a clean tree and fresh guests (`cargo xtask build-guests --check` exit 0). Re-captured rosters: `contract` 222 (not 197), `integration` 22, `unit` 33, `lib` 104 (not 103). The planned deltas held exactly: contract −10 → 212, integration −2 → 20, unit −6 → 27, lib −1 → 103. `src/host.rs` carried 10 `#[test]` at baseline (not 9); deleting `layer_role_tests` still removed exactly one. Provenance: `target/tqr23-baseline-meta.txt` and `target/tqr23-before-*.log`.
- **AC-N1 negative control (executed).** Replacing `ctx_with_mesh(..)` in `raycast_z_down_sloped_surface_interpolates_z` with a mesh-less `HostExecutionContextBuilder::new(..).build()` made the test FAIL at `sloped raycast should hit the triangle` (exit 101). Reverting to `ctx_with_mesh` restored `3 passed`. Evidence: `target/test-output-ac-n1.log`.
- **AC-N2 negative control (executed).** Swapping the `Intersection` and `Difference` expected bounds made `clip_polygons_host_service_maps_each_operation_to_exact_area_and_bounds` FAIL on `Intersection: contour bounds` (actual `(50000, 0, 100000, 100000)` vs swapped `(0, 0, 50000, 100000)`, exit 101). Reverting restored `2 passed`. Evidence: `target/test-output-ac-n2.log`.
- **AC-6 fixture.** The public host API supplied all state the production guest needed (`push_config_view`, `set_default_config_fields`, `push_slice_region`, `push_paint_region_layer_view`, `push_perimeter_output_builder`); no missing host state and no weakening to `is_ok()`. The guest returned `Ok(Ok(_))` and emitted wall points inside the 10 mm square.
- **Ledger/docs.** `docs/07_implementation_status.md` has no row for this packet, so there is no docs/07 delta. The plan §7 `wasm-host` row and the `slicer-wasm-host` census key are the program records (AC-9, AC-10).
