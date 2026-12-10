# Implementation Plan: infill-pattern-specific-keys

## Ordering and shared rules

- Do not start until `docs/spec_packets/orca-feature-gaps_12_infill-pattern-holder-mapping/packet.spec.md` reads `status: implemented`. This plan extends its `slicer_core::fill_lines` kernel and its registry-test helper.
- Re-derive these ledger facts at the point of use: the module count asserted in `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs`, the integrated-module tables, and the next free `DEV-` ID (none is expected).
- Every step leaves the tree compiling.
- Run `cargo xtask build-guests --check` (exit code: `0` fresh, `1` stale, `3` infrastructure) before interpreting any guest or dispatch failure.
- Tee every `cargo test` to `target/test-output.log` and guard it with `rg 'test result: ok\. [1-9]' target/test-output.log`.
- Read each canonical function in `packet.spec.md` § OrcaSlicer references through a subagent before writing its port. Test comments cite the oracle function for every hand-derived value.

## Step 1: Remove the non-canonical shift from `rectilinear-infill` (X2 / ticket 236)

- Objective: delete the shift that canonical never applies to rectilinear or solid fill, before any module declares `infill_shift_step` with the canonical `0.4` default.
- Surface:
  - `modules/core-modules/rectilinear-infill/rectilinear-infill.toml`: delete `[config.schema.infill_shift_step]`.
  - `modules/core-modules/rectilinear-infill/src/lib.rs`:
    - In `RectilinearInfill`, delete the `infill_shift_step` field and its `require_float` read in `from_config`.
    - In `run_infill`, delete `x_shift_units` and its comment, and pass `0` as `x_shift` at every `scan_expolygon` call.
    - Keep `scan_expolygon`'s `x_shift` parameter, because `src/property_tests.rs` exercises it.
    - In the `#[cfg(test)]` config map, delete the `infill_shift_step` insert.
  - `modules/core-modules/rectilinear-infill/tests/rectilinear_raw_emit_tdd.rs`:
    - `pattern_shift_interleaves_layers`: its second half (layer 0 with `infill_shift_step = 1.0` mm via `make_config_with_shift`, asserting endpoints move by `mm_to_units(1.0)`) pins the non-canonical behaviour this step removes. **Invert** it into a new test `infill_shift_step_does_not_shift_rectilinear` (AC-9). With the key authored at `1.0` and at `0.4`, `SparseInfill` and `TopSolidInfill` endpoints on `layer_index` 4 and 5 equal the unauthored run exactly. Cite canonical `Layer::make_fills`' CrossZag/LockedZag-only gate in its comment.
    - Keep the first half (layer-subset interleave) unchanged in `pattern_shift_interleaves_layers`, and correct its doc comment.
    - Keep `make_config_with_shift` for the inverted test, and drop the `infill_shift_step` line from `baseline_config`.
- Fallout: config fixtures that still seed the key are harmless, but stale. Delete them in:
  - `modules/core-modules/rectilinear-infill/tests/{bridge_infill_emission_tdd,rectilinear_infill_edge_cases_tdd,rectilinear_infill_tdd,top_bottom_fill_tdd}.rs` and `rectilinear_raw_emit_tdd.rs`'s `baseline_config`;
  - `crates/slicer-runtime/tests/contract/{integrated_parity_rectilinear_infill_tdd,native_infill_claim_resolution_tdd}.rs`;
  - `crates/slicer-runtime/tests/integration/infill_partitioned_input_tdd.rs`;
  - `crates/slicer-wasm-host/tests/contract/{infill_holder_resolution_painted_region_tdd,source_identity_repair_tdd,variant_identity_delivery_tdd}.rs`.

  Find them with `rg -n 'infill_shift_step' crates modules`. Rebuild the rectilinear guest.
- Verify:
  - `cargo test -p rectilinear-infill 2>&1 | tee target/test-output.log`
  - `cargo check -p rectilinear-infill --features property_testing --all-targets`, then the registry lane `cargo xtask test --summary --properties --tier routine`. `src/property_tests.rs` is gated on `property_testing`, so a bare run compiles it out (AGENTS.md §Property tests).
  - `cargo xtask build-guests --check; echo "exit=$?"`
- Done when: AC-9 passes, `pattern_shift_interleaves_layers`' first half is green unchanged, and every other rectilinear test is green with only the listed seeding lines removed.

## Step 2: Extend `slicer_core::fill_lines`

- Objective: add the line generators the three patterns need, ported verbatim.
- Surface: `crates/slicer-core/src/fill_lines.rs` (created by packet 12).
  - Add `make_fill_lines`.
  - Add a `fill_surface_by_multilines` line generator that returns raw lines and does not connect them.
  - Add `LinesParams` fields `pattern_shift_units: i64`, `horiz_move_nm: f32`, `locked_zag: bool` and `consistent_pattern: Option<BoundingBox2>` (the object bbox, used for `extended_object_bounding_box` alignment), each zero / `false` / `None` under packet 12's `#[derive(Default)]`.
  - Factor the `gap_line` arm into the private helper `fn apply_horiz_move(x0: i64, n_vlines: usize, horiz_move_units: f64, line_spacing: i64) -> (i64, usize)`, and test it in `fill_lines.rs`' `mod tests` (AC-1). `horiz_move_units` is canonical's f32 nanometre value divided by 100. `gap_line` truncation is scale-invariant.
  - When `consistent_pattern` is `Some(bbox)`, build the extended bbox in the port's world frame: centre it at `c = bbox.center()`, merge it with its transpose, scale it by √2 about the origin, then translate it by `c.rotated(−angle)` into the rotated polygon frame. Do not copy canonical's origin-centred shortcut (`packet.spec.md` § Shared kernel arithmetic). AC-1's third case, an object at `(40, 60)` with `angle = π`, pins this.
  - Add the `gap_line` arm to `fill_surface_by_lines`.

  `packet.spec.md` § Shared kernel arithmetic gives every formula. Add `#[cfg(test)]` cases for AC-1.
- New contract: `pub fn fill_surface_by_multilines(expoly: &ExPolygon, spacing_units: i64, density: f64, multiline: u32, base_angle_rad: f64, reference: Point2, sweeps: &[(f64 /* angle_base */, i64 /* pattern_shift_units */)]) -> Vec<Vec<Point2>>`. Here `base_angle_rad` excludes the `_infill_direction` `+π/2`, which the function applies.
- Fallout:
  - Every `LinesParams { … }` literal gains the four fields (`rg -n 'LinesParams \{' crates modules`). From packet 12 these are:
    - the production literal in `MonotonicInfill::run_infill` (`modules/core-modules/monotonic-infill/src/lib.rs`). Production literals stay exhaustive, so set `pattern_shift_units: 0`, `horiz_move_nm: 0.0`, `locked_zag: false`, and `consistent_pattern: None` explicitly (canonical monotonic is not `has_consistent_pattern`);
    - the test literals in `crates/slicer-core/src/fill_lines.rs` `mod tests` and in `modules/core-modules/monotonic-infill/tests/monotonic_infill_tdd.rs`. These use `..LinesParams::default()` and need no edit if they already do; fix any exhaustive one (`cargo xtask check-literals` flags watched-type test literals without `..`).
  - Every guest goes stale, because it depends on `slicer-core`. Packet 12's `fill_lines` tests must stay green with no expected-value change.
- Verify: `cargo test -p slicer-core --lib fill_lines 2>&1 | tee target/test-output.log` (no `host-algos`)
- Done when: AC-1 passes and packet 12's AC-5 tests are untouched and green.

## Step 3: `lateral-lattice-infill`

- Objective: ship the lattice sparse holder.
- Surface:
  - New crate `modules/core-modules/lateral-lattice-infill/`, modelled on packet 12's `crosshatch-infill`: `Cargo.toml`, `src/lib.rs` with the porting header, `lateral-lattice-infill.toml`, `wit-guest/`, and `tests/lateral_lattice_infill_tdd.rs`.
  - The manifest holds `["claim:sparse-fill"]` and declares the two angle keys plus the base keys per `packet.spec.md` § Keys. The host keys carry no `default`.
  - `run_infill`:
    - Per region with `should_emit(SparseInfill)`, take the density from `resolve_percent_float`, the width from `resolve_role_width`, and the spacing from `line_width_to_spacing`.
    - Clip lines to the `−0.5·spacing` contraction (canonical `fill_surface_by_multilines`), per `packet.spec.md` § Shared kernel arithmetic.
    - Use `print_z` per packet 12's `z()` finding, and the reference point at the object-bbox centre (`slicer_sdk::host::object_bounds`; `HostUnavailable` is a `ModuleError`).
    - Call `fill_surface_by_multilines` with sweeps `[(π/2, mm_to_units(tan(a1)·print_z)), (π/2, mm_to_units(tan(a2)·print_z))]`.
    - Reverse each polyline when `layer_index` is odd, and emit raw `SparseInfill` paths.
- Verify: `cargo test -p lateral-lattice-infill --test lateral_lattice_infill_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-2 passes.

## Step 4: `lateral-honeycomb-infill`

- Objective: ship the lateral honeycomb sparse holder.
- Surface: new crate `modules/core-modules/lateral-honeycomb-infill/`, with the same shape as Step 3 and the test file `tests/lateral_honeycomb_infill_tdd.rs`. Implement the single/double classification and the density rescale with `f32` locals as `packet.spec.md` specifies, then call `fill_surface_by_multilines`. Reverse on odd `layer_index`.
- Verify: `cargo test -p lateral-honeycomb-infill --test lateral_honeycomb_infill_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-3 passes.

## Step 5: `locked-zag-infill`

- Objective: ship the locked-zag sparse holder with canonical skin/skeleton zones, widths, shift and mirror.
- Surface:
  - New crate `modules/core-modules/locked-zag-infill/` with the test file `tests/locked_zag_infill_tdd.rs`. The manifest declares the eight locked-zag keys in `packet.spec.md` § Keys plus the base keys.
  - `from_config` / `run_infill`:
    - Widths come through `require_abs_value(key, nozzle_mm)`, with the plain-`0` auto arm `1.125·nozzle`.
    - Zones use `slicer_core::polygon_ops::offset_with_miter_limit(…, Miter, 3.0, …)`, `difference` and `intersection`.
    - The skeleton is drawn with `locked_zag: true` and `horiz_move_nm: 0.0`. The skin is drawn with `horiz_move_nm` from the `Layer::make_fills` formula.
    - Both use `consistent_pattern: Some(object bbox)` and `angle = deg2rad(infill_direction) + layer_angle(layer_index)`.
    - The `symmetric_infill_y_axis` mirror (`x ↦ 2·cx − x`) is applied to the expolygon before filling and to every output point after.
    - Emit both zones as `SparseInfill` at their own widths.
  - Confirm `layer_index` parity matches canonical raft-inclusive `Layer::id()`, as packet 12 Step 5 does.
  - Implement the lock-region clip exactly as `packet.spec.md` § Per-module algorithm steps 2–8: unmirrored `L`, mirrored `S`, mirror-back before the `L` clip.
  - Tests use `slicer_sdk::test_support::mock_host::MockHost::with_object_bounds`. The AC-4 and AC-7 fixtures use the off-origin object bbox `[30, 50] × [45, 65]` (`cx ≠ cy`) and run at both `layer_index` parities. Expected counts and extents are hand-derived in test comments from the extended-bbox grid, citing `FillRectilinear::fill_surface_by_lines`.
- Verify: `cargo test -p locked-zag-infill --test locked_zag_infill_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-4, AC-5, AC-6, AC-7 and AC-8 pass.

## Step 6: Registration, registry and claim-scope coverage

- Objective: load the three modules in every edition and prove their registry and claim contracts.
- Surface:
  - Root `Cargo.toml` members.
  - `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}`, following packet 12's entries.
  - `crates/pnp-cli/Cargo.toml`: three `integrated-<name>` features.
  - `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs`: count +3. Re-derive the value by running the test, and extend its history comment.
  - `crates/slicer-runtime/tests/contract/native_infill_claim_resolution_tdd.rs`, for AC-N2:
    - add a multi-role fixture (sparse, depth-0 top, bottom, internal-solid and bridge polygons all non-empty);
    - generalise `native_sparse_count` into a per-role counter whose resolved config sets `sparse_fill_holder` to the module under test, instead of the hard-coded `"rectilinear-infill"`. It sets the other four holders (`top_fill_holder`, `bottom_fill_holder`, `bridge_fill_holder`, and the `internal_solid_fill_holder` extension) explicitly to `"rectilinear-infill"`;
    - add arms for the three new modules and the `rectilinear-infill` control, with native entries and dev-deps as packet 12 added. Keep the existing two tests' behaviour.
  - ADR-0056 Decision 4 (AC-12): new `crates/slicer-runtime/tests/contract/integrated_parity_{lateral_lattice_infill,lateral_honeycomb_infill,locked_zag_infill}_tdd.rs`, modelled on packet 12's parity tests, with `mod` lines in `crates/slicer-runtime/tests/contract/main.rs` and an off-origin `MeshIR`. They need the built `.wasm` artifacts. The arms reuse packet 12's `MeshIR` fixture seeded with the region's object id, so `object_bounds` resolves through `NativeMeshSource` during native dispatch.
  - New standalone `crates/slicer-config/tests/infill_pattern_keys_registry_tdd.rs` (AC-10, AC-N1), reusing the real-registry construction from packet 12's `fill_holder_axis_registry_tdd.rs`. Keep the "declared by `locked-zag-infill` only" assertion for `infill_shift_step`: it is what stops a future module from silently re-defaulting rectilinear-family fills.
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"` (expect `0`)
  - `cargo test -p slicer-scheduler --test scheduler_integration manifest_ingestion 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract native_infill_claim_resolution 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract integrated_parity_lateral_lattice_infill 2>&1 | tee target/test-output.log` (repeat for `integrated_parity_lateral_honeycomb_infill` and `integrated_parity_locked_zag_infill`)
  - `cargo test -p slicer-config --test infill_pattern_keys_registry_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-10, AC-11, AC-12, AC-N1 and AC-N2 pass.

## Step 7: Docs and closure

- Objective: regenerate the config reference, land the doc edits, and run the gates.
- Surface: `cargo xtask gen-config-docs`, then the edits in `packet.spec.md` § Docs impact. Diff the generated deviations block: the only expected change is the removal of the `infill_shift_step` row, with no new rows. Explain any other change.
- Verify:
  - the § Docs impact checks
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality --report`
- Done when: all gates are green. The Rule 8 differential (`packet.spec.md` § Rule 8 plan, including case 10 for ticket 236) runs at `/swarm` closure and its table goes into the closure record.
