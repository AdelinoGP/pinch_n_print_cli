# Implementation Plan: infill-pattern-holder-mapping

## Ordering and shared rules

Re-derive these ledger facts at the point of use, and never quote them from this plan:

- the module count asserted in `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs`;
- `HOST_RUNTIME_KEYS.len()` as pinned in `crates/slicer-config/tests/registry_census_tdd.rs`;
- the current `slicer-integrated-modules` feature and registry tables;
- the next free `DEV-` ID (none is expected).

Every step leaves the tree compiling. Steps 1–3 change no default output, because every holder defaults to `rectilinear-infill`, which now holds five claims.

The SDK edit in Step 2 feeds every guest. Before interpreting any guest, dispatch or e2e failure, run `cargo xtask build-guests --check` and judge it by exit code: `0` fresh, `1` stale (rebuild), `3` infrastructure error.

Tee every `cargo test` to `target/test-output.log`, read results from the file, and guard against zero-test greens with `rg 'test result: ok\. [1-9]' target/test-output.log`.

Before writing the AC-5, AC-6 and AC-7 arithmetic, read the canonical functions named in `packet.spec.md` § OrcaSlicer references through a subagent. Test comments cite the oracle function for every hand-derived constant (`docs/22_test_quality.md` §4).

## Step 1: Internal-solid holder key and claim in host and scheduler

- Objective: register the `internal_solid_fill_holder` extension key and the `claim:internal-solid-fill` claim. Make claim resolution and startup validation honour both.
- Surface:
  - `crates/slicer-ir/src/resolved_config.rs`:
    - Add `pub const DEFAULT_INTERNAL_SOLID_FILL_HOLDER: &str = "rectilinear-infill";`.
    - Append one `HostRuntimeKey` row to `HOST_RUNTIME_KEYS`: key `internal_solid_fill_holder`, `field_type "string"`, `SCOPE_PRINT`, default `Some(DEFAULT_INTERNAL_SOLID_FILL_HOLDER)`, `selector: false`, `denied_scopes: &[]`. Its `HostKeyMeta` carries `display`, `group = "Infill"` and a `description` naming canonical `group_fills`' `internal_solid_infill_pattern` selection.
    - Add `impl ResolvedConfig { pub fn internal_solid_fill_holder(&self) -> &str }`. It reads `extensions["internal_solid_fill_holder"]` as `ConfigValue::String` and falls back to the constant. Mirror `ResolvedConfig::resolution`.
  - `crates/slicer-scheduler/src/validation.rs`:
    - `FILL_CLAIM_IDS` gains `"claim:internal-solid-fill"`.
    - `FillHolders` gains `pub internal_solid: &'a str`, and `holder_for` gets the arm.
    - Update the doc comments that say "four".
  - `crates/slicer-wasm-host/src/selection.rs` (the `FillHolders { … }` literal in layer selection): set `internal_solid: resolved.internal_solid_fill_holder()`.
  - `crates/slicer-runtime/src/run.rs` `configured_fill_holders`: push `("claim:internal-solid-fill", config.internal_solid_fill_holder())` for the default config and for each scoped config. Holders borrow from the configs, so the lifetimes already fit. Extend its unit test `configured_fill_holders_include_scoped_overrides` with an object-scoped bad holder.
  - `crates/slicer-scheduler/tests/integration/claim_holder_validation_tdd.rs`: add the two AC-N1 validator cases.
  - New `crates/slicer-config/tests/fill_holder_axis_registry_tdd.rs` (standalone binary): AC-1 and AC-N3. It builds the real registry with a local `real_registry()` modelled on `crates/slicer-config/tests/resolved_config_view_tdd.rs` (`real_manifest_entries` + `assemble_registry(…, &HostChannels::from_live())`) and resolves through `resolve_scope_stack`. The `solid_infill_direction` and `ModuleDefaultForHostKey` assertions are added in Step 7, once both new manifests exist.
  - `docs/config/host-keys.toml`: one row for the key.
  - `crates/slicer-gcode/src/serialize.rs` `ORCA_CONFIG_REJECTED_KEYS`: insert `"internal_solid_fill_holder"` in sorted position. Update the constant's doc comment: "Five of them are PnP's own `*_fill_holder`/`infill_type` plumbing" becomes six. Re-derive any total it states from the list length; do not quote a count. This lands in the same step as the key, because the e2e canary compares the emitted block's rejected set with this list exactly.
  - `crates/slicer-ir/src/resolved_config.rs`: in the `fill_authored_coloring` doc comment, note that a module holding only `claim:internal-solid-fill` is granted only when that claim is listed.
  - `crates/slicer-wasm-host/tests/contract/authored_coloring_grant_and_strip_tdd.rs`: add the AC-12 cases.
- Fallout:
  - Every `FillHolders { … }` literal: `crates/slicer-runtime/tests/integration/multi_infill_holder_dispatch_tdd.rs` (three sites), `crates/slicer-scheduler/tests/common/property_scheduler_claims.rs`, and `crates/slicer-scheduler/tests/common/property_scheduler_contracts/selection_controls.rs`. Also update the `SelectionFillHolders` model in `property_scheduler_claims.rs`.
  - `FILL_CLAIM_IDS` roster pins. Each is a documented catalog pin (`docs/22_test_quality.md` §2.4 legitimate form); keep it, widen it to five, and keep or add its waiver naming the pinned catalog:
    - `models::EXPECTED_FILL_CLAIM_IDS` (`crates/slicer-scheduler/tests/common/property_scheduler_claims.rs`): `[&str; 4]` becomes `[&str; 5]` with `"claim:internal-solid-fill"`. Extend the `ClaimMode::FillGlobalMultiplicity` / `FillGlobalAbsent` / `FillRegionDuplicate` case arrays indexed `[0]..[3]` to `[4]`.
    - `scheduler_claim_scope_and_exception_controls` (`crates/slicer-scheduler/tests/common/property_scheduler_contracts/claims_controls.rs`), whose message reads "FILL_CLAIM_IDS must be exactly the four documented configured fill ids".
    - The roster test in `crates/slicer-runtime/tests/integration/multi_infill_holder_dispatch_tdd.rs` ("exactly the four packet-37 fill-role claims").
    - `CONFIGURED_FILL_IDS` and its assert "FILL_CLAIM_IDS must remain exactly the four configured fill ids" in `scheduler_claim_selection_and_pairing_controls` (`crates/slicer-scheduler/tests/common/property_scheduler_contracts/selection_controls.rs`). Add `INTERNAL_SOLID_FILL` and widen it to five. This is separate from that file's `FillHolders` literal.
    - The message "FILL_CLAIM_IDS must be exactly the four documented configured fill ids" in `assert_fill_catalog` (`crates/slicer-scheduler/tests/common/property_scheduler_claims.rs`).
    - The remaining "four" wording, one item per site:
      - `claims_controls.rs`'s message "the four-role fill setup must be complete in the {fill} multiplicity witness";
      - `property_scheduler_claims.rs`'s "four-role fill setup" doc comments (on the `ClaimCase` fields and the observation-budget doc), its `expect("four fills fit u64")`, its `expect("the fixed four-role fill setup always names a holder")`, and the `EXPECTED_FILL_CLAIM_IDS` doc "The four configured fill-role ids";
      - the `FILL_CLAIM_IDS` doc in `crates/slicer-scheduler/src/validation.rs` ("The four configured fill-role claim IDs").

      Reword each to "five", or to a count-free form.
    - The `validate_claim_ids` doc comment in `crates/slicer-scheduler/src/manifest.rs` ("`FILL_CLAIM_IDS` defines the four interchangeable roles (top, bottom, bridge, sparse)").
    - `crates/slicer-scheduler/tests/contract/claim_transition_matrix_tdd.rs`: both hard-coded `for fill in ["claim:top-fill", …, "claim:sparse-fill"]` loops that seed global fill holders. Iterate `FILL_CLAIM_IDS` instead. Without that, `validate_claim_conflicts`' fill-coverage pass reports `MissingDependency { module: "fill-role-claim:claim:internal-solid-fill", .. }` and both tests fail on an unrelated witness.
    - `docs/testing/properties.md` § H-CLAIMS ("Exactly the four `FILL_CLAIM_IDS`").
  - The `HOST_RUNTIME_KEYS.len()` pin and any index-addressed rows in `crates/slicer-config/tests/registry_census_tdd.rs`. Append the row at the end so the existing indices hold.
  - `rectilinear-infill.toml` and `gyroid-infill.toml` gain `"claim:internal-solid-fill"` in `holds` here. Otherwise the default `internal_solid_fill_holder` fails validation with `ClaimHolderDoesNotDeclareClaim`. Their emission gating changes in Step 3.
  - The `loaded(...)` claim arrays for rectilinear in `crates/slicer-scheduler/src/execution_plan.rs`' test module.
- Verify:
  - `cargo test -p slicer-config --test fill_holder_axis_registry_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-config --test registry_census_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-scheduler --test scheduler_integration claim_holder_validation 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-scheduler --test scheduler_contract claim_transition_matrix 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --lib configured_fill_holders 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test integration multi_infill_holder_dispatch 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-wasm-host --test contract authored_coloring_grant_and_strip 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-gcode --lib 2>&1 | tee target/test-output.log` (the `serialize` unit test that every rejected key is absent from the Orca reference snapshot, and the sorted/duplicate-free check)
  - `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log` (the CONFIG_BLOCK canary: rejected set equals the list)
  - `cargo test -p slicer-runtime --test integration gcode_header_thumbnail_config_blocks 2>&1 | tee target/test-output.log` (the legacy projection emits no rejected key missing from `ORCA_CONFIG_REJECTED_KEYS`)
  - `cargo test -p slicer-runtime --test unit host_keys_doc_lock 2>&1 | tee target/test-output.log` (`docs/config/host-keys.toml` stays locked to `HOST_RUNTIME_KEYS`)
  - `cargo check -p slicer-scheduler --features property_testing --all-targets`. The property targets declare `required-features = ["property_testing"]` in `crates/slicer-scheduler/Cargo.toml`, so without the feature they silently compile to nothing (AGENTS.md §Feature-gated test files). Run them through the registry lane: `cargo xtask test --summary --properties --tier routine`.
- Done when: AC-1 (holder part), AC-2, AC-12 and AC-N1 pass, the CONFIG_BLOCK canary is green, and the default config validates.

## Step 2: Role-to-claim mapping in the SDK

- Objective: make `InternalSolidInfill` emission depend on `claim:internal-solid-fill`.
- Surface: `crates/slicer-sdk/src/views.rs` `SliceRegionView::should_emit`. Add the arm `ExtrusionRole::InternalSolidInfill => "claim:internal-solid-fill"`. New `crates/slicer-sdk/tests/should_emit_internal_solid_fill_claim_tdd.rs` (AC-3), modelled on `should_emit_raft_fill_claim_tdd.rs`.
- Fallout: grep every `should_emit(` call in `modules/` and `crates/*/src`. Today only `rectilinear-infill` and `gyroid-infill` emit the role, and both are fixed in Step 3, which must land in the same commit as this step so the tree never ships unemitted internal solid. All guests become stale (SDK edit), so run `cargo xtask build-guests`.
- Verify: `cargo test -p slicer-sdk --test should_emit_internal_solid_fill_claim_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-3 passes.

## Step 3: Gate the internal-solid emission in rectilinear and gyroid

- Objective: route every `InternalSolidInfill` path through the new claim in the two existing holders.
- Surface:
  - `modules/core-modules/rectilinear-infill/src/lib.rs` `RectilinearInfill::run_infill`:
    - For the top and bottom arms, compute `role = solid_fill_role(..)` before the gate and gate on `region.should_emit(role.clone())`.
    - Gate the `internal_solid_fill()` arm on `should_emit(ExtrusionRole::InternalSolidInfill)`.
    - Delete the obsolete "always allowed" comments.
  - `modules/core-modules/gyroid-infill/src/lib.rs` `GyroidInfill::run_infill`: in the `emit_polys` calls, pass the emitted role as `gate_role` for the top, bottom and internal buckets, and drop the `TopSolidInfill` gate on the internal bucket.
  - New `modules/core-modules/rectilinear-infill/tests/internal_solid_claim_gating_tdd.rs` and a new `internal_solid_claim_*` test in `modules/core-modules/gyroid-infill/tests/gyroid_infill_tdd.rs` (AC-4), each with a non-empty-population assertion before any loop.
- Fallout:
  - Tests that build views with `held_claims` of the four old claims and expect internal-solid output: `crates/slicer-runtime/tests/integration/infill_partitioned_input_tdd.rs`, `crates/slicer-wasm-host/tests/contract/infill_holder_resolution_painted_region_tdd.rs`, and rectilinear's `top_bottom_fill_tdd.rs`. Find them with `rg 'InternalSolidInfill' --glob '**/tests/**'`.
  - Rebuild the rectilinear and gyroid guests.
- Verify:
  - `cargo test -p rectilinear-infill 2>&1 | tee target/test-output.log`
  - `cargo test -p gyroid-infill 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test integration infill_partitioned_input 2>&1 | tee target/test-output.log`
  - `cargo xtask build-guests --check; echo "exit=$?"`
- Done when: AC-4 passes, and the existing rectilinear and gyroid suites are green with no expected-value edits other than held-claim fixtures.

## Step 4: `slicer_core::fill_lines` kernel

- Objective: port canonical `fill_surface_by_lines`' line placement and its monotonic branch as an ungated, pure geometry kernel.
- Surface:
  - New `crates/slicer-core/src/fill_lines.rs` with the OrcaSlicer porting header, and `pub mod fill_lines;` in `crates/slicer-core/src/lib.rs`. It is ungated (no `#[cfg(feature = "host-algos")]`).
  - Port the helpers listed in `packet.spec.md` § `slicer_core::fill_lines` from `Fill/FillRectilinear.cpp` / `Fill/FillBase.cpp`. Use `slicer_core::polygon_ops::{offset, …}` for `ExPolygonWithOffset`. Coordinates are port units (`i64`). Canonical `SCALED_EPSILON` is exactly 1 unit, and `_adjust_solid_spacing`'s `EPSILON` is exactly 1 unit (see `SOLID_SPACING_EPSILON_UNITS` in `modules/core-modules/rectilinear-infill/src/lib.rs`).
  - Move `Mt19937_64` out of `modules/core-modules/lightning-infill/src/kernel/tree_node.rs` into `slicer_core` as an ungated `pub` type. Re-point lightning to it, and keep its seed-zero vector test.
  - Add `#[cfg(test)] mod tests` for AC-5, including the reversed-chain negative control.
- New contract (crate API consumed by queue rows #2, #4 and #5):
  - `#[derive(Debug, Clone, Copy, Default)] pub struct LinesParams { pub spacing_units: i64, pub density: f64, pub angle_rad: f64, pub reference: Point2, pub monotonic: bool, pub dont_connect: bool, pub dont_adjust: bool }`. `Default` exists so test literals use `..LinesParams::default()` (`docs/21_data_defaults_and_fixtures.md`; the type is watched). Production literals stay exhaustive.
  - `pub struct LinesOutput { pub polylines: Vec<Vec<Point2>>, pub spacing_units: i64 }`
  - `pub fn fill_surface_by_lines(expoly: &ExPolygon, params: &LinesParams) -> LinesOutput`

  `angle_rad` is the final `_infill_direction` angle *excluding* the `+π/2`, which the kernel applies. `spacing_units` in the output is the possibly adjusted spacing. Non-monotonic inputs return raw vertical segments spanning `OUTER_LOW..OUTER_HIGH` of the `ExPolygonWithOffset` outer polygon, the canonical `−(0.5 − 0.45)·spacing` offset in flow spacing. That is **not** the linker's boundary: the linker clips at `(infill_overlap − 0.5)·line_width/density`, so the effective clip is their intersection, recorded against [ticket 254](../../specs/orca-feature-gap/issues/254-infill-linker-sparse-spacing-vs-canonical-flow-spacing.md). There is no `traverse_graph_generate_polylines`: ADR-0025 leaves connection to the linker. Queue row #2 adds `pattern_shift` and `horiz_move` fields.
- Fallout: every guest depends on `slicer-core`, so all guests go stale. Rebuild them.
- Verify:
  - `cargo test -p slicer-core --lib fill_lines 2>&1 | tee target/test-output.log` (deliberately without `host-algos`)
  - `cargo test -p lightning-infill 2>&1 | tee target/test-output.log`
- Done when: AC-5 passes. Perturbing the precedence check (reverse the chain) fails it, and perturbing the hand-derived line count by one fails it.

## Step 4b: Production native mesh source

- Objective: make `slicer_sdk::host::object_bounds` (and the two sibling mesh queries) answer from `MeshIR` under native (integrated/hybrid) layer dispatch, exactly as the WASM host services do. Without this step every new module in this packet and in queue row #2 returns `HostUnavailable` natively.
- Surface:
  - `crates/slicer-sdk/src/host.rs`: add `#[cfg(not(target_arch = "wasm32"))] #[must_use] pub fn install_mesh_source_guard(source: Box<dyn MeshSource>) -> MeshSourceGuard` and `pub struct MeshSourceGuard`. The function swaps `source` into `MESH_SOURCE` and keeps the previous value; `impl Drop for MeshSourceGuard` restores it. Update the `MeshSource` doc ("production embedders install…") to name it. `host::test_support` is unchanged.
  - `crates/slicer-wasm-host/src/host.rs`: add `pub struct NativeMeshSource { pub mesh: Arc<MeshIR> }` with `impl slicer_sdk::host::MeshSource`. Each method looks up the object by id in `mesh.objects` and delegates to the existing `raycast_z_down_against`, `surface_normal_at_against` and `object_bounds_against`. Re-export it from the crate root.
  - `crates/slicer-wasm-host/src/dispatch.rs` `WasmRuntimeDispatcher::run_layer_stage`: in the `native_entry` branch, bind `let mesh_guard = slicer_sdk::host::install_mesh_source_guard(Box::new(NativeMeshSource { mesh: Arc::clone(&input.mesh) }));` immediately before `let response = if let Some((binding, owner)) = prepared { … } else { … };`. That covers both native legs: the prepared `binding.with_native_plan(owner, |frozen_entry| … frozen_entry(&request))` and the ordinary `entry(&request)`. It also covers every early `return` inside them. Call `drop(mesh_guard)` right after `response` is bound, so the commit and marshal code after it never runs with the install. Grep the other `native_entry` branches (prepass, finalization, postpass) and leave them unchanged unless an in-tree native module there calls a mesh query today (`rg 'host::(object_bounds|raycast_z_down|surface_normal_at)' modules`).
  - New `crates/slicer-wasm-host/tests/contract/native_mesh_source_tdd.rs` (AC-10, first half) plus its `mod` line in `crates/slicer-wasm-host/tests/contract/main.rs`. The binary is aggregated.
- Fallout: `slicer-sdk` edit, so all guests go stale (non-wasm code, but the fingerprint covers the crate). Rebuild.
- Verify:
  - `cargo test -p slicer-wasm-host --test contract native_mesh_source 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-sdk --test host_wrappers_tdd 2>&1 | tee target/test-output.log` (`object_bounds_returns_host_unavailable_without_source` must stay green: the installer is scoped)
- Done when: AC-10's first half passes.

## Step 5: `monotonic-infill` module

- Objective: ship the monotonic solid holder for top, bottom and internal solid.
- Surface:
  - New crate `modules/core-modules/monotonic-infill/`:
    - `Cargo.toml`, modelled on `modules/core-modules/gyroid-infill/Cargo.toml` without the property feature;
    - `src/lib.rs` with the porting header;
    - `monotonic-infill.toml`;
    - `wit-guest/{Cargo.toml,src/lib.rs}`, modelled on `gyroid-infill/wit-guest/`;
    - `tests/monotonic_infill_tdd.rs`.
  - `monotonic-infill.toml`:
    - `[stage] Layer::Infill`, `reads = ["SliceIR"]`, `writes = ["InfillIR"]`;
    - `holds = ["claim:top-fill", "claim:bottom-fill", "claim:internal-solid-fill"]`;
    - `[config.schema]`: `solid_infill_direction` (`float`, `default = 45.0`, `min = 0.0`, `max = 360.0`, `group = "Infill"`, `description` naming `group_fills` / `calculate_infill_rotation_angle`); `line_width` (host key: no `default`); `top_surface_line_width`, `internal_solid_infill_line_width`, `initial_layer_line_width` (copy rectilinear's tables exactly); `nozzle_diameter` (copy `wave-overhangs.toml`'s table; omit `default` if it is already a host key).
  - `MonotonicInfill::from_config` reads the keys with `require_*`. `nozzle_diameter` feeds `RoleWidthContext.nozzle_diameter`, so there is no hardcoded `0.4` (ticket 239).
  - `MonotonicInfill::run_infill`:
    - For each region, resolve the object-bbox centre once per object via `slicer_sdk::host::object_bounds`. On `HostUnavailable`, return `ModuleError::fatal(ERR_OBJECT_BOUNDS_UNAVAILABLE, …)` (`fatal = true`; module-local named constant). Never fall back silently to the region bbox; a non-fatal error would be committed as a degraded success with no fill.
    - For each role and polygon set in `packet.spec.md`, compute `angle = deg2rad(solid_infill_direction) + if layer_index odd { π/2 } else { 0 }`.
    - Call `slicer_core::fill_lines::fill_surface_by_lines` with `monotonic: true`, `dont_connect: false`, `dont_adjust: false`, and density `1.0`.
    - Emit each polyline as `ExtrusionPath3D` with the role, width `flow_to_width(units_to_mm(out.spacing_units), layer_height)`, and one `OrderLockAllocator` tag per expolygon. Push via `push_solid_path`.
  - Confirm `layer_index` matches canonical `Layer::id()` (raft-inclusive) before relying on its parity. If it differs, derive the raft-inclusive id and say so in a code comment.
  - Tests (AC-6): use `slicer_sdk::test_support::mock_host::MockHost::with_object_bounds`.
- Fallout:
  - Declaring `solid_infill_direction` makes it a registry key. In this same step, delete `("solid_infill_direction", "45")` from `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`), unless ticket 221 already did. Otherwise the e2e canary "padding rows must not name a registry key" fails. The key is Orca-known, so it moves from padding to the registry-emitted set and the accepted-pair count is unchanged. Check the `serialize` unit tests for any assertion naming the row (`rg -n 'solid_infill_direction' crates/slicer-gcode`).
  - Registration is Step 7.
- Verify:
  - `cargo test -p monotonic-infill --test monotonic_infill_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-gcode --lib 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log` (padding/registry disjointness)
- Done when: AC-6 passes and the CONFIG_BLOCK canary is green.

## Step 6: `crosshatch-infill` module

- Objective: ship the crosshatch sparse holder.
- Surface:
  - New crate `modules/core-modules/crosshatch-infill/`, with the same file set as Step 5 and the test file `tests/crosshatch_infill_tdd.rs`.
  - `crosshatch-infill.toml`:
    - `holds = ["claim:sparse-fill"]`;
    - `[config.schema]`: `sparse_infill_density`, `infill_direction` and `line_width` (host keys: no `default`; type as the host declares, `float`); `sparse_infill_line_width` and `initial_layer_line_width` (copy rectilinear's tables); `nozzle_diameter` (as Step 5).
  - `CrossHatchInfill::run_infill`:
    - For each region with `should_emit(SparseInfill)`, take `region_density` from `slicer_sdk::config_resolution::resolve_percent_float` and the sparse width from `resolve_role_width(SparseInfill, layer_index == 0, …)`.
    - Spacing is `line_width_to_spacing(width, layer_height)`. Canonical uses flow spacing, not the raw width.
    - Inset each sparse expolygon by `−0.5·spacing` (`slicer_core::polygon_ops::offset_with_miter_limit`, Miter, limit 3; canonical `Fill::fill_surface` → `offset_ex` defaults), and run the rest per inset expolygon.
    - Implement `generate_infill_layers`, `generate_repeat_pattern`, `generate_transform_pattern` and `generate_one_cycle` module-locally, at canonical 1 nm scale as `packet.spec.md` specifies, anchored at the object-bbox centre.
    - Clip to the inset expolygon with `slicer_core::polygon_ops::clip_polylines`, drop polylines shorter than `0.8·s_flow` (canonical `minlength`), rotate back, and emit raw `SparseInfill` paths with `order_lock: None`.
  - Tests (AC-7): hand-derive band boundaries in the test from the oracle formulas. Cite `generate_infill_layers` in the comments.
- Verify: `cargo test -p crosshatch-infill --test crosshatch_infill_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-7 passes.

## Step 7: Registration, claim-scope and e2e coverage

- Objective: load both modules in every edition and prove dispatch end to end.
- Surface:
  - Root `Cargo.toml` `[workspace] members` (two entries).
  - `crates/slicer-integrated-modules/Cargo.toml`: two optional deps and features.
  - `crates/slicer-integrated-modules/src/lib.rs`: the `manifest_const!` and `integrated_registry!` entries and the `#[cfg(not(feature = …))]` arms, following the `wave-overhangs` entries.
  - `crates/pnp-cli/Cargo.toml`: two `integrated-<name>` passthrough features (required by `xtask/src/dist.rs` `verify_integrated_feature_coverage`).
  - `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs`: count +2. Re-derive the value by running the test, and update its history comment.
  - `crates/slicer-runtime/tests/contract/native_infill_claim_resolution_tdd.rs`: AC-N2 arms and AC-10's dispatch half.
    - Extend `native_sparse_count`'s `with_native_entry` match with the two new native entries, adding `slicer-runtime` dev-deps on the new crates if needed.
    - Its `Blackboard::new(Arc::new(MeshIR::default()))` has no objects, so the new modules' `object_bounds` would fail. Seed a `MeshIR` whose object id matches the fixture region's `object_id` for the new-module arms. Keep a lacking-object arm for AC-10's negative case.
  - New `crates/slicer-runtime/tests/e2e/internal_solid_holder_axis_e2e_tdd.rs` (AC-9), plus `mod internal_solid_holder_axis_e2e_tdd;` in `crates/slicer-runtime/tests/e2e/main.rs`. The binary is aggregated, so an unregistered file compiles to zero tests. Model the config and slice helpers on `wave_overhang_bridge_fill_e2e_tdd.rs`.
  - ADR-0056 Decision 4 parity gate (AC-11):
    - new `crates/slicer-runtime/tests/contract/integrated_parity_monotonic_infill_tdd.rs` and `integrated_parity_crosshatch_infill_tdd.rs`, modelled on `integrated_parity_rectilinear_infill_tdd.rs` (`run_integrated_parity`, `IntegratedParitySpec`, `assert_parity_structural`);
    - a `mod` line for each in `crates/slicer-runtime/tests/contract/main.rs`;
    - fixture `MeshIR` seeded with the region's object off the origin;
    - in `integrated_parity_monotonic_infill_tdd.rs`, an explicit order-lock check beside `assert_parity_structural`. `compare_segment` (`crates/slicer-runtime/tests/common/parity_invariants.rs`) compares only point count, role and points, so the test checks three things itself: every solid path on both legs is `Some(order_lock)`; the index partition by lock value is identical across native and WASM (tags are compared as equivalence classes, never raw values, because the host remaps them); and order within each group is identical;
    - `wasm_path` set to `modules/core-modules/<name>/<name>.wasm`, so `cargo xtask build-guests` must have produced it. A stale or missing guest is this step's problem, per AGENTS.md §Guest WASM Staleness.
  - `crates/slicer-config/tests/fill_holder_axis_registry_tdd.rs`: add the `solid_infill_direction` default and out-of-range arms (AC-1) and the no-`ModuleDefaultForHostKey` arm for both new modules (AC-8).
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"` (expect `0`)
  - `cargo test -p slicer-scheduler --test scheduler_integration manifest_ingestion 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract native_infill_claim_resolution 2>&1 | tee target/test-output.log` (AC-N2, AC-10 dispatch half)
  - `cargo test -p slicer-runtime --test contract integrated_parity_monotonic_infill 2>&1 | tee target/test-output.log` and `cargo test -p slicer-runtime --test contract integrated_parity_crosshatch_infill 2>&1 | tee target/test-output.log` (AC-11)
  - `cargo test -p slicer-runtime --test e2e internal_solid_holder_axis 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log` (AC-N4)
  - `cargo test -p slicer-config --test fill_holder_axis_registry_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-1, AC-8, AC-9, AC-10, AC-11, AC-N2, AC-N3 and AC-N4 pass. If an e2e baseline moves under default config, stop: default identity is broken. Record `git rev-parse HEAD` plus the dirty state for any baseline comparison (README gotcha 9).

## Step 8: Docs and closure

- Objective: land the docs and ADR addenda, regenerate the config reference, and run the gates.
- Surface: every bullet in `packet.spec.md` § Docs impact. Run `cargo xtask gen-config-docs`. The generated deviations block may gain the `solid_infill_direction` row only if its manifest default differs from canonical, which it should not. Diff the block and explain any change.
- Verify:
  - each § Docs impact `rg -q` check
  - `cargo xtask gen-config-docs --check`
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality --report`
- Done when: all gates are green. The Rule 8 differential (`packet.spec.md` § Rule 8 plan) runs at `/swarm` closure and its table goes into the closure record.
