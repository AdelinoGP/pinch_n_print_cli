# Implementation Plan: infill-gap-fill

## Ordering and gates

- **Packet 60.** `orca-feature-gaps_60_prepass-slice-postprocess-seams` must be `implemented` before Step 3. Steps 1–2 may land earlier.
- **Load gate.** Until Step 3 lands, Step 4's module cannot be loaded alongside `infill-linker`: the pair forms an `IrWriteRead` 2-cycle and loading fails with `LiveModuleLoadError::Cycle`. So Step 4 lands only after Step 3.
- **Every step leaves the tree compiling.**
- **Test-first.** Write each AC test first and watch it fail for the stated reason before making it pass (`docs/22_test_quality.md` §4).
- **Guest staleness.** Run `cargo xtask build-guests --check; echo "exit=$?"` before interpreting any guest, dispatch or e2e failure. Judge by the exit code: 0 fresh, 1 stale, 3 infrastructure error.
- **Test output.** Every `cargo test` tees to `target/test-output.log`. Guard every narrow run with `rg 'test result: ok\. [1-9]'`.
- **Do not touch the legacy `_12` directory.** `docs/spec_packets/orca-feature-gaps_12_infill-pattern-holder-mapping/` is being re-authored concurrently.

## Step 1: Open-polyline offset helper in `slicer-core`

- **Objective.** Port canonical `offset(const Polyline&, delta)` with its defaults (`jtSquare`, miter limit 0, `etOpenButt`) followed by a union. Canonical `ExtrusionPath::polygons_covered_by_spacing` uses this to compute the coverage that gap fill subtracts.
- **Surface.** `crates/slicer-core/src/polygon_ops.rs`:
  - Add `pub fn offset_open_polylines(polylines: &[Vec<Point2>], delta_mm: f64) -> Vec<ExPolygon>`.
  - Use `clipper2_rust` (vendored, ungated) with `JoinType::Square` and `EndType::Butt`. Union the result and return `ExPolygon`s, using the same path→`ExPolygon` assembly as `offset2_ex`.
  - Keep it ungated, outside `host-algos`, so guests can use it.
  - Add `#[cfg(test)]` unit tests for AC-11, with the area derivation in the test comment.
- **Fallout.** `slicer-core` is a dependency of every guest, so every guest goes stale. Rebuild with `cargo xtask build-guests`.
- **Verify.**
  - `mkdir -p target && cargo test -p slicer-core --lib offset_open_polylines 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - Then `cargo test -p slicer-core --features host-algos --no-fail-fast 2>&1 | tee target/test-output.log`. Confirm the binary count matches the pre-change run (AGENTS.md § Feature-gated test files).
- **Done when.** AC-11 is green without `host-algos`, and the `host-algos` suite is unchanged.

## Step 2: Four `perimeter-region-view` accessors (additive WIT)

- **Objective.** Give `Layer::InfillPostProcess` consumers the slice region's `z`, `effective_layer_height` and shell indices (D3).
- **Surface.** Follow the existing `raft-fill` accessor end to end. Commit `c49f3410` is the precedent; read its diff for the full site list.
  - **WIT.** `crates/slicer-schema/wit/deps/ir-types.wit`, `resource perimeter-region-view`: add `z: func() -> f32;`, `effective-layer-height: func() -> f32;`, `top-shell-index: func() -> option<u8>;` and `bottom-shell-index: func() -> option<u8>;`. Keep `slicer:ir-handles@1.0.0`, since the change is additive.
  - **Host data and accessors.** In `crates/slicer-wasm-host/src/host.rs`:
    - `PerimeterRegionData` gains `z: f32`, `effective_layer_height: f32`, `top_shell_index: Option<u8>` and `bottom_shell_index: Option<u8>`.
    - Add the four `Host…PerimeterRegionView` accessor impls next to the `raft_fill` accessor. Each pushes `"SliceIR"` to `runtime_reads`, because the values are SliceIR-sourced, as the bucket fields already are.
  - **WASM-leg enrichment.** In `crates/slicer-wasm-host/src/dispatch.rs`:
    - `push_infill_postprocess_regions` gains a `layer_z: f32` parameter.
    - Its caller, `dispatch_layer_call`, already holds `layer_z` (the current `SliceIR.z`, passed to `sliced_region_to_data_with_prepared` for slice views) and passes it through.
    - Set `data.z = layer_z`, and copy `effective_layer_height`, `top_shell_index` and `bottom_shell_index` from the matching `SlicedRegion` beside the bucket copies. `SlicedRegion` has no `z` field.
  - **Native-leg enrichment.** In `crates/slicer-wasm-host/src/marshal/native.rs` `native_infill_postprocess_regions` / `set_enriched_fields`:
    - Compute `layer_z = input.slice.filter(|slice| slice.global_layer_index == layer_index).map_or(0.0, |slice| slice.z)`. This is the expression the native layer-request builder in the same file already uses.
    - Set it and the three `SlicedRegion` values through the new setters.
    - **Fix an existing gap here.** `set_enriched_fields` today copies `sparse_infill_area`, `top_solid_fill`, `bottom_solid_fill`, `bridge_areas` and `raft_fill`, but never calls `view.set_internal_solid_fill(region.internal_solid_fill.clone())`. As a result the internal-solid bucket is always empty on the native leg, and D5's `internal_solid_fill` row would produce nothing natively. Add the call beside `set_top_solid_fill`.
  - **Default constructors.** `crates/slicer-wasm-host/src/marshal/in_.rs` `perimeter_region_to_data` and the default `PerimeterRegionData` in `dispatch.rs` initialise the new fields to `0.0` / `None`.
  - **SDK view.** `crates/slicer-sdk/src/views.rs` `PerimeterRegionView`: add the four private fields, getters (`z()`, `effective_layer_height()`, `top_shell_index()`, `bottom_shell_index()`) and `set_*` setters. `from_ir` uses the defaults.
  - **Macro shims.** `crates/slicer-macros/src/lib.rs` has two generated view adapters that set `raft_fill`:
    - `__slicer_adapt_perimeter_regions` (the `PerimeterRegionView` adapter, which already calls `set_raft_fill` and `set_internal_solid_fill`) adds calls to the four new setters from the new WIT accessors;
    - `__slicer_adapt_slice_regions` (the `SliceRegionView` adapter) needs no change, because it already calls `set_z`, `set_effective_layer_height`, `set_top_shell_index` and `set_bottom_shell_index`.

    Confirm both adapters after editing.
  - **Test builder.** `crates/slicer-sdk/src/test_support/fixtures.rs` `PerimeterRegionViewBuilder` gains:
    - `z`, `effective_layer_height`, `top_shell_index` and `bottom_shell_index` setters;
    - an `internal_solid_fill` setter, which is missing today;
    - a `config(ConfigView)` setter, which goes through `PerimeterRegionView::set_config`.
- **New contract.** The four WIT functions above. There are no IR schema changes.
- **Fallout.**
  - `cargo xtask check-literals`: `PerimeterRegionData` / `PerimeterRegionView` literals in tests need `..` rest. Find them with `rg -n 'PerimeterRegionData \{' crates --type rust`.
  - `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs`: update any accessor list it pins.
  - Rebuild every guest with `cargo xtask build-guests`. All guests importing `slicer:ir-handles` go stale.
- **Verify.**
  - **AC-N3, native leg.** Extend `crates/slicer-wasm-host/tests/contract/infill_postprocess_view_identity_tdd.rs` with the AC-N3 fixture values, including a non-empty `internal_solid_fill`. Run `cargo test -p slicer-wasm-host --test contract -- infill_postprocess_view_identity 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`.
  - **AC-N3, WASM leg and leg agreement.**
    - Extend the test guest `crates/slicer-wasm-host/test-guests/sdk-infill-postprocess-view-guest/src/lib.rs` so its observation record includes `z`, `effective_layer_height`, `top_shell_index`, `bottom_shell_index` and `internal_solid_fill`.
    - Rebuild it with `cargo xtask build-guests`. Its `.component.wasm` sits beside the source.
    - Extend `actual_sdk_infill_postprocess_guest_and_native_observe_donor_projection` (`crates/slicer-wasm-host/tests/contract/sdk_view_transport_parity_tdd.rs`) to assert that the WASM observation equals the native one and the fixture's non-default values.
    - Run `cargo test -p slicer-wasm-host --test contract -- actual_sdk_infill_postprocess_guest_and_native_observe_donor_projection 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`.
  - `cargo test -p slicer-runtime --test contract -- wit_drift`.
  - `cargo xtask build-guests --check; echo "exit=$?"` (expect 0).
- **Done when.** AC-N3 is green on both legs, the drift test is green, and the guests are fresh.

## Step 3: Admit `Layer::InfillPostProcess` to the self-cycle exemption

- **Objective.** Let `infill-linker` and `infill-gap-fill`, which both read and write `InfillIR`, load together, with the order set by `compatibility.after`.
- **Surface.**
  - `crates/slicer-scheduler/src/dag.rs`: add (`Layer::InfillPostProcess`, `InfillIR`) to packet 60's named same-stage read-modify-write predicate. Re-derive its name and shape from the file; do not add a second hard-coded stage list. Packet 60 requires the predicate to apply consistently in `build_intra_stage_dag`, `build_global_dag` and `compute_serial_edges_for_stage` (the last one is in `crates/slicer-scheduler/src/instrumentation.rs`), so cover all three.
  - Check that `validate_write_conflicts` (`crates/slicer-scheduler/src/validation.rs`) accepts the pair once the `after` edge orders it: the field is read by the later module and reachable. If packet 60 changed that pass, follow its rule.
- **Tests.** New `crates/slicer-scheduler/tests/contract/infill_postprocess_ordering_tdd.rs`, registered with a `mod` line in `crates/slicer-scheduler/tests/contract/main.rs`:
  - **AC-7.** Build both modules from synthetic manifests now, with the exact `[stage]` / `[ir-access]` / `after` of D2. Switch to reading the real manifests once Step 4 adds `infill-gap-fill.toml`, using `discover_core_manifests`-style parsing from `core_module_ir_access_contract_tdd.rs`.
  - **AC-N2** (a) and (b).
- **ADR.** Append the `## Amendment` to `docs/adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md` (Docs impact).
- **Verify.** `cargo test -p slicer-scheduler --test scheduler_contract -- infill_postprocess_ordering 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`. Then run the full `cargo test -p slicer-scheduler --test scheduler_unit` so packet 60's AC-9 scoping test stays green.
- **Done when.** AC-7 and AC-N2 are green against synthetic manifests, and the packet 60 tests are unchanged.

## Step 4: `infill-gap-fill` module skeleton, keys and padding twin

- **Objective.** Create the module with its manifest and config reads. It is inert (verbatim re-emit) at every value until Step 5. In the same step, delete the `gap_fill_target` padding twin (S4).
- **Surface.**
  - **New `modules/core-modules/infill-gap-fill/`.** Model each piece on `infill-linker`:
    - `Cargo.toml`: deps `slicer-sdk`, `slicer-schema`, `slicer-ir`, `slicer-core`; dev-dep `slicer-sdk` with features `["test"]`; `wit-bindgen` for `wasm32`; `[lints] workspace = true`.
    - `wit-guest/Cargo.toml` with its own `[workspace]` sentinel, plus `wit-guest/src/lib.rs`.
    - `src/lib.rs`, carrying the `docs/ORCASLICER_ATTRIBUTION.md` porting header.
    - `infill-gap-fill.toml`.
  - **Manifest.**
    - D2 sections, plus `[compatibility] min-host-version` / `min-ir-schema` / `max-ir-schema` copied from `infill-linker.toml`.
    - `[hints] layer-parallel-safe = true`.
    - `[config.schema.gap_fill_target]`: `type = "enum"`, `values = ["everywhere", "topbottom", "nowhere"]`, `default = "nowhere"`, `denied_scopes = ["tool"]`, `display = "Apply gap fill"`, `group = "Strength"`.
    - `[config.schema.filter_out_gap_fill]`: copied verbatim from `classic-perimeters.toml`.
    - `[config.schema.infill_overlap]`: copied verbatim from `infill-linker.toml`. `from_config` reads it with `require_float`; it sizes the D4.3 clip band.
    - `[config.schema.line_width]`, `initial_layer_line_width`, `top_surface_line_width`, `internal_solid_infill_line_width`: copied verbatim from `rectilinear-infill.toml`.
  - **`src/lib.rs` `InfillGapFill`.**
    - `#[slicer_module] impl LayerModule`.
    - `from_config` reads `gap_fill_target` through a `GapFillTarget` enum parse. An unknown string becomes a fatal `ModuleError` naming the value and the three accepted values (AC-N1). It also reads `filter_out_gap_fill` with `require_float`.
    - It builds a `RoleWidthContext` from the four width keys `RectilinearInfill::from_config` (`modules/core-modules/rectilinear-infill/src/lib.rs`) reads.
      - It reads no `nozzle_diameter`, and does not copy the fixed `0.4` (ticket 239). Host expansion delivers absolute widths (D4.4).
      - Each width is read by a small helper. It accepts `Float`, `Int` and `FloatOrPercent { is_percent: false }`.
      - It rejects `FloatOrPercent { is_percent: true }`, `Percent` and percent-suffixed `String` with a fatal `ModuleError` naming the key (AC-N4).
      - `0.0` stays the auto sentinel. A resolved role width `≤ 0` is fatal.
    - `run_infill_postprocess` re-emits `prior_infill` verbatim per region: `begin_region`, then `push_sparse_path` / `push_solid_path` / `push_ironing_path` in order.
    - Per-region config overrides `gap_fill_target` / `filter_out_gap_fill` through `PerimeterRegionView::config`, falling back to the module config.
  - **Registration.**
    - Root `Cargo.toml` `[workspace].members`.
    - `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}`: an `infill-gap-fill` feature, a `manifest_const!` entry, and an entry in the module table beside `infill-linker` (`"com.core.infill-gap-fill"`, `"integrated://infill-gap-fill"`, `Layer`), plus every `cfg(not(feature = "infill-linker"))` list that enumerates features.
    - `crates/pnp-cli/Cargo.toml`: `integrated-infill-gap-fill`, so `xtask/src/dist.rs` validates.
  - **Padding twin.** Delete `("gap_fill_target", "nowhere")` from `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`). Re-check that `CONFIG_BLOCK_ACCEPTED_TARGET` still holds: the key is now emitted from the registry, so the accepted-pair count is unchanged.
  - **Ordering test.** Switch `infill_postprocess_ordering_tdd.rs` (Step 3) to the real manifests.
- **Fallout.**
  - Find hand-maintained core-module rosters and module counts in tests and update them: `rg -n 'com\.core\.infill-linker|infill-linker' crates/*/tests xtask --type rust`.
  - `cargo xtask build-guests` builds the new guest, and in-tree `infill-gap-fill.wasm` is staged (gitignored).
  - `cargo xtask gen-config-docs` regenerates `docs/15_config_keys_reference.md`.
- **Verify.**
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- rejects_unknown_target 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- reemits_prior_verbatim` (the `nowhere` half of AC-6)
  - `cargo test -p slicer-config --test registry_census_tdd -- gap_fill_target` (AC-10 registry shape; add the test to that file, using its `assembled_real_registry()`)
  - `cargo test -p slicer-config --test resolver_validation_tdd -- gap_fill_target_resolves_default_and_object_scope` (AC-10 default and Object scope through `resolve_scope_stack`; follow that file's existing `resolve_scope_stack` calls)
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- unexpanded_percent_width_is_fatal` (AC-N4)
  - `cargo test -p slicer-scheduler --test scheduler_contract`
  - `cargo test -p slicer-runtime --test e2e -- wedge_per_region_config_delivery_structural_canary`
  - `cargo xtask build-guests --check; echo "exit=$?"`
- **Done when.**
  - AC-N1, AC-10, AC-7 (real manifests) and the `nowhere` half of AC-6 are green.
  - The canary is green.
  - A default-config slice of `resources/regression_wedge.stl` is byte-identical to the pre-step build, apart from the CONFIG_BLOCK line ordering of `gap_fill_target`, if any. Record `git rev-parse HEAD`, the dirty files and the build flags for both runs (README gotcha 9).

## Step 5: Gap-fill algorithm

- **Objective.** Implement D4 and D5 in `modules/core-modules/infill-gap-fill/src/lib.rs`. Split into private submodules (`classify`, `coverage`, `band`, `emit`) if the file grows.
- **Surface.**
  - **Group classification (D5).** Map `top_shell_index` / `bottom_shell_index` to roles exactly as `solid_fill_role` does. Merge all `InternalSolidInfill` buckets of a region into one group. Exclude bridges and sparse.
  - **Clip-based per-`E` coverage (D4.2 and D4.3).** Coverage needs the whole layer, so compute it per object **before** emitting any region.
    - Collect every prior solid path of every region of that object, grouped by path role.
    - For each ExPolygon `E` of each group, compute `b = max(0, (infill_overlap − 0.5) · line_width_E)`.
      - `infill_overlap` is the module-config value read in `from_config`.
      - `line_width_E` is the `line_width` of `E`'s region (region config first, as `orchestrate_infill` reads it).
    - Clip every same-role path of the object to `E ⊕ b` with `slicer_core::polygon_ops::clip_polylines`. Use `offset_with_miter_limit` (`Miter`, `3.0`) for `⊕ b`, skipped when `b = 0`.
    - Offset each clipped piece with `slicer_core::polygon_ops::offset_open_polylines`. The delta is `0.5 · line_width_to_spacing(w, h)`, where `w` is the source path's width (`clip_polylines` returns bare `Point2` lists, so carry the width across; assert it is uniform along the source path). `h` is `E`'s region `effective_layer_height`.
    - Group the pieces by delta, then union into `C_E`.
    - Never assign a whole segment to one `E` by its midpoint, and never build a region-wide coverage.
  - **Per-`E` skip (D4.3).** Skip `E` when no clipped piece has positive length inside `E` itself; a piece only in the `b` band does not count.
  - **Band (D4.4).** Uses `opening_ex` / `offset2_ex` (`OffsetJoinType::Miter`, miter limit `3.0`) and `difference_ex`. Define `const INSET_OVERLAP_TOLERANCE: f64 = 0.4;` locally, citing `libslic3r.h`.
  - **Simplify and medial axis (D4.5).** `slicer_sdk::contour_resolution::douglas_peucker(gap, 12.5)`, then `slicer_sdk::host::medial_axis(gap, min, max)`. Log a warning on `Err`, as `classic-perimeters` does.
  - **Length filter (D4.6).**
  - **Emission (D4.7).** A private port of `thick_polyline_to_extrusion_paths_2`: read the oracle function in full through a subagent, and confirm the port's `ThickPolyline` width is full thickness in mm (the `slicer_core::medial_axis` docs). Width uses `slicer_core::flow::flow_to_width`. Stamp `z = view.z()`. Push GapFill paths after the region's re-emitted solid paths.
  - **Target gating** uses the D5 table.
- **Tests.** `modules/core-modules/infill-gap-fill/tests/infill_gap_fill_tdd.rs` covers AC-1 to AC-6 and AC-12 to AC-15. AC-15's regions in both cases share one `run_infill_postprocess` call; set B's `wall_source_region_id = Some(1)` with `PerimeterRegionViewBuilder::wall_source_region_id`. In case 2, build `E_A` as an `ExPolygon` with one hole. Multi-region fixtures in AC-2 and AC-5 are translated to be spatially disjoint, as those ACs specify.
  - Build the fixtures with `PerimeterRegionViewBuilder` (Step 2 setters), `InfillRegion` priors and `InfillOutputBuilder`.
  - Hand-derive every expected value in the test comments, citing `Fill::_create_gap_fill` / `thick_polyline_to_extrusion_paths_2`.
  - Before any loop over output paths, assert the path count is nonzero (§2.3).
- **Verify.** `cargo test -p infill-gap-fill 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`, then `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`.
- **Done when.**
  - AC-1 to AC-6, AC-12 to AC-15 and AC-N4 are green.
  - Each AC was watched red against a deliberately broken variant. Record those runs in the closure notes. The variants:
    - no coverage subtraction (AC-1);
    - a wrong `min` factor (AC-12: the `W = 0.050` / `0.036` pair) and a wrong `max` factor (AC-12: the `W = 0.700` / `0.730` pair);
    - the `stInternalSolid` gate dropped (AC-2);
    - no `h·(1 − π/4)` term (AC-4);
    - region-wide coverage with an `E ∩ C` skip (AC-14 case 1);
    - region-wide coverage with a no-segment skip (AC-14 case 2: width `0.435840` instead of `0.454380`);
    - coverage taken only from the region's own paths (AC-15 case 1: a spine at `y ≈ 0.020730`, inside A's merged line);
    - midpoint assignment instead of clipping (AC-15 case 2: midpoint assignment yields a spine inside A's line, at `x ≈ 2.839` crossing `[2,3] × [4.826460, 5.173540]`; and AC-15 case 1: `E_A` emits 0 paths);
    - `b` hardcoded to `0` instead of read from `infill_overlap` (AC-13 at `1.0`: width `0.184380` instead of `0.105840`);
    - a percent width accepted instead of rejected (AC-N4);
    - the internal-solid role reading `top_surface_line_width` (AC-12).

## Step 6: Runtime chain and end-to-end proof

- **Objective.** Prove AC-8 and AC-9 through the real dispatch and the real CLI.
- **Surface.**
  - **AC-8.** In `crates/slicer-runtime/tests/contract/infill_postprocess_contract_tdd.rs`:
    - Add `fn gap_fill_bundle()`, modelled on `linker_bundle()`, loading `modules/core-modules/infill-gap-fill/infill-gap-fill.wasm`. Fail loudly with the `cargo xtask build-guests` hint when the file is missing.
    - Add `infill_gap_fill_chain_nowhere_is_identity` and `infill_gap_fill_chain_everywhere_appends_gap_fill`. They run the linker bundle and then the gap-fill bundle on one `DispatchFixtureHarness` arena.
    - If the harness cannot dispatch two bundles against one arena, extend it minimally (a second-dispatch helper) in `crates/slicer-runtime/tests/common/dispatch_fixture.rs`.
  - **AC-9.** New `crates/slicer-runtime/tests/e2e/gap_fill_target_e2e_tdd.rs`, with `mod gap_fill_target_e2e_tdd;` in `crates/slicer-runtime/tests/e2e/main.rs`:
    - Write the M1 star-prism ASCII STL deterministically into the test's artifact directory, using `test_artifact_path` from `crates/slicer-runtime/tests/common/slicer_cache.rs`.
    - Slice it with `pnp_cli_bin()`, following `infill_overlap_changes_gcode_tdd.rs`. The JSON config sets `wall_generator = "arachne"`, `top_shell_layers = 4`, `bottom_shell_layers = 4` and `gap_fill_target`.
    - Split the G-code by layer-change markers and classify `;TYPE:` labels per layer.
- **Verify.**
  - `cargo test -p slicer-runtime --test contract -- infill_gap_fill_chain 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-runtime --test e2e -- gap_fill_target_e2e 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **Done when.** AC-8 and AC-9 are green, and each `≥ 1` population assertion is non-vacuous.

## Step 7: Docs and ADR-0028 amendment

- **Objective.** Land the Docs impact list.
- **Surface.**
  - ADR-0028 `## Amendment`.
  - `docs/03_wit_and_manifest.md`: claim row and accessor bullet.
  - `docs/01_system_architecture.md`: stage block and Stage I/O row.
  - `docs/04_host_scheduler.md`: exemption list.
  - `docs/02_ir_schemas.md`: padding example list.
  - `docs/15_config_keys_reference.md`: regenerated.
- **Verify.** Each Docs-impact `rg` check, and `cargo xtask gen-config-docs --check`.
- **Done when.** All checks pass.

## Step 8: Closure gates and Rule 8 differential (at `/swarm` closure)

- **Objective.** Run the full packet verification and the live differential.
- **Surface.**
  - Every command in `packet.spec.md` § Verification. Dispatch `cargo xtask test --summary --workspace` to a sub-agent with a `FACT pass/fail` return, only after every narrow command is green.
  - The Rule 8 differential in `packet.spec.md` § OrcaSlicer references (M1–M3, the case list, per-layer comparison):
    - Generate the models and run both slicers from a closure script under `target/rule8-gap-fill/`.
    - Paste the table, the installed Orca version and the oracle HEAD into the closure record.
    - File a ticket for any unexplained disagreement. If the installed binary and the oracle disagree, record both and file a ticket.
- **Done when.** Every gate is green, and the differential table is recorded with every row explained or ticketed.
