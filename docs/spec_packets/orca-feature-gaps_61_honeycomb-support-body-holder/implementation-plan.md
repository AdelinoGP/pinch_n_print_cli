# Implementation Plan: orca-feature-gaps_61_honeycomb-support-body-holder

Re-derive these ledger facts at claim time and do not freeze them from this plan:
- `HOST_RUNTIME_KEYS.len()` in `crates/slicer-config/tests/registry_census_tdd.rs`;
- the `crates/slicer-integrated-modules` feature/module tables;
- the infill-linker test binary count;
- the next free `DEV-` ID (none is expected).

Every step leaves the tree compiling. Steps 1 and 2a change no behaviour. Step 4 intentionally fixes the default rectilinear support body angle on odd layers from alternating `+90°` to canonical constant `support_angle` (recorded below). Run `cargo xtask build-guests --check` (judge by exit code: 0 fresh, 1 stale, 3 infra error) before interpreting any guest or dispatch failure.

## Step 0: Preflight facts

- Objective: verify all pre-existing symbols and test aggregators before editing.
- Surface:
  - `crates/slicer-ir/src/resolved_config.rs` `HOST_RUNTIME_KEYS`;
  - `crates/slicer-scheduler/src/execution_plan.rs` `dedup_same_claim_modules_typed`, `module_claims_match_active_region`, `select_support_family`;
  - `crates/slicer-scheduler/src/validation.rs` `FILL_CLAIM_IDS`, `validate_claim_conflicts`, `validate_startup_dag_with_configured_holders`, `module_id_matches_holder`;
  - `crates/slicer-wasm-host/src/dispatch.rs` `module_receives_slice_region`, `crates/slicer-wasm-host/src/selection.rs` `support_carrier_regions`, `crates/slicer-wasm-host/src/binding.rs` `LayerStageInput`;
  - `crates/slicer-runtime/src/run.rs` `configured_fill_holders`, `crates/slicer-runtime/src/layer_executor.rs` `LayerStageCommit::AnchoredEvents` and `LayerStageCommit::SupportPostProcess`;
  - `crates/slicer-schema/wit/deps/ir-types.wit`, `crates/slicer-schema/wit/deps/layer-support-postprocess/layer-support-postprocess.wit`, `crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit`;
  - `modules/core-modules/traditional-support/src/lib.rs` `TraditionalSupport::{fill_expolygon, pitches_mm, run_support}`, `modules/core-modules/traditional-support-planner/src/lib.rs`, `modules/core-modules/support-surface-ironing/src/lib.rs`.
- Verify: `rg -n 'pub const HOST_RUNTIME_KEYS|fn dedup_same_claim_modules_typed|fn module_claims_match_active_region|fn support_carrier_regions|fn configured_fill_holders' crates`
- Done when: every symbol resolves at its cited crate-qualified path.

## Step 1: Extract `crates/slicer-path-connect` from `infill-linker`

- Objective: let `infill-linker` and `support-linker` share canonical `BoundaryInfillGraph` / `chain_or_connect_infill` without module-to-module dependencies and without coupling `slicer-core` (and every non-linker guest) to linking code (ADR-0025).
- Surface:
  - New workspace crate `crates/slicer-path-connect/` (`Cargo.toml`, `src/lib.rs`, `src/graph.rs`, `src/connect.rs`), depending **only** on `slicer-ir` (no `slicer-core`, no `slicer-sdk`). Add to root `Cargo.toml` `[workspace].members`.
  - `git mv modules/core-modules/infill-linker/src/graph.rs crates/slicer-path-connect/src/graph.rs` and `git mv modules/core-modules/infill-linker/src/connect.rs crates/slicer-path-connect/src/connect.rs`. Keep both files' OrcaSlicer attribution headers. Do not read either moved file in full; locate edits with `rg -n 'fn from_config|ModuleError|crate::' crates/slicer-path-connect/src`.
  - In `crates/slicer-path-connect/src/connect.rs`: change `AnchorParams::from_config` error type from `slicer_sdk::error::ModuleError` to `slicer_ir::ConfigReadError` (dropping `.map_err(ModuleError::from)`), and re-point `crate::graph::` uses to `crate::graph::` (valid in the new crate root). Export `pub mod graph; pub mod connect; pub use connect::*; pub use graph::*;` in `crates/slicer-path-connect/src/lib.rs`.
  - In `modules/core-modules/infill-linker/Cargo.toml`: add `slicer-path-connect = { path = "../../../crates/slicer-path-connect" }`. Replace `modules/core-modules/infill-linker/src/{connect,graph}.rs` with `pub use slicer_path_connect::{connect,graph}::*;` re-export shims so `orchestrate.rs`, `property_tests.rs`, and `tests/{connect,anchor_length,graph}_tdd.rs` compile unchanged.
- Fallout: `#[cfg(test)] mod il3_equivalence_tests` inside `connect.rs` now runs under `cargo test -p slicer-path-connect`. Confirm `slicer-core/Cargo.toml` does NOT depend on `slicer-path-connect`.
- Verify:
  - `cargo test -p slicer-path-connect 2>&1 | tee target/test-output.log`, then `rg '^test result' target/test-output.log`;
  - `cargo test -p infill-linker --test connect_tdd --test anchor_length_tdd --test graph_tdd 2>&1 | tee target/test-output.log`, then `rg -c 'test result: ok\. [1-9]' target/test-output.log | rg -x 3`;
  - `cargo xtask build-guests --check; echo "exit=$?"` (rebuild `infill-linker` if stale).
- Done when: `slicer-path-connect` and all `infill-linker` tests pass unchanged and `slicer-core` has no edge to `slicer-path-connect`.

## Step 2: Add ungated `support_fill` and `fill_honeycomb` kernels in `slicer-core`

- Objective: share the rectilinear scan-fill/pitch helper across traditional support crates and provide a pure, pattern-general honeycomb kernel usable by both traditional support and future sparse-infill modules.
- Surface:
  - `crates/slicer-core/src/support_fill.rs` (new, ungated): move `collect_edges`, `rotate_point`, the scan loop, and centroid fallback out of `TraditionalSupport::fill_expolygon`, exposing `fill_rectilinear` and `support_pitches` (`SupportPitches`) built on `slicer_core::support_regularize` and `slicer_core::flow::line_width_to_spacing`. Have `modules/core-modules/traditional-support/src/lib.rs` delegate `pitches_mm` and `fill_expolygon` to it (keeping its local interface contour fallback and private wrapper names so `M-TRADITIONAL-SCAN` stays intact).
  - `crates/slicer-core/src/fill_honeycomb.rs` (new, ungated, OrcaSlicer attribution header citing `Fill/FillHoneycomb.cpp` and `Fill/FillBase.cpp`):
    - Pure kernel `pub fn fill_honeycomb(expoly: &ExPolygon, spacing_units: i64, density: f64, base_angle_rad: f64) -> Vec<Vec<Point2>>`.
    - Computes `theta = base_angle_rad + std::f64::consts::FRAC_PI_2`, canonical `CacheData` constants (`distance = min_spacing / density`, `hex_side`, `hex_width`, `pattern_height`, `y_short`, `x_offset`, `y_offset`, `hex_center`) with `as i64` truncation matching canonical `coord_t` casts, rotates bbox by `+theta` around `hex_center`, grid-aligns `min` to `(hex_width, pattern_height)` with floor semantics matching canonical `align_to_grid` (verify `align_to_grid` via subagent on `OrcaSlicerDocumented`), performs the two-half-column zig-zag walk with reverse/swap, rotates polylines back by `-theta`, removes exact collinear interior points, and clips to `expoly` via `slicer_core::polygon_ops::PreparedPolylineClip`.
    - Does **not** inset `expoly` and does **not** link polylines (callers choose their own inset/overlap and linker).
    - `#[cfg(test)] mod tests` with hand-derived canonical assertions: `directions` (AC-1), `pitch_and_angle` (AC-2, including `density = 1.0` negative control), and `world_aligned_and_conservation` (AC-3).
  - `crates/slicer-core/src/lib.rs`: export `pub mod support_fill;` and `pub mod fill_honeycomb;` (both ungated).
- New contract: `slicer_core::fill_honeycomb::fill_honeycomb(expoly: &ExPolygon, spacing_units: i64, density: f64, base_angle_rad: f64) -> Vec<Vec<Point2>>` and `slicer_core::support_fill::{fill_rectilinear, support_pitches, SupportPitches}`.
- Verify:
  - `cargo test -p slicer-core --lib fill_honeycomb 2>&1 | tee target/test-output.log` (without `--features host-algos` to prove guest-target compilation);
  - `cargo test -p slicer-core --lib support_fill 2>&1 | tee target/test-output.log`;
  - `cargo test -p traditional-support --test traditional_support_tdd 2>&1 | tee target/test-output.log`.
- Done when: all three suites pass without `host-algos`, and perturbing any expected direction/pitch constant by one cell fails the corresponding unit test.

## Step 3: Land the ADR-0076 `claim:support-base-fill` / `support_base_fill_holder` seam and anchor accumulation

- Objective: wire holder-only support-base selection through `HOST_RUNTIME_KEYS`, undeclare `support_base_pattern`, filter both sliced and free-air carrier regions by the selected holder, validate configured holders at startup, and accumulate anchored event collections across `Layer::Support` writers.
- Surface:
  - `crates/slicer-ir/src/resolved_config.rs` `HOST_RUNTIME_KEYS`: add `support_base_fill_holder` (`field_type: "string"`, `scope: SCOPE_PRINT`, `default: Some("traditional-support-body")`, `meta: HostKeyMeta { omit_from_config_block: true, display: Some("Support Base Fill Holder"), group: Some("Support"), ..HostKeyMeta::NONE }`, `selector: false`, `denied_scopes: &[]`), plus helper `ResolvedConfig::support_base_fill_holder(&self) -> &str` reading `extensions["support_base_fill_holder"]` with default `"traditional-support-body"`.
  - `modules/core-modules/traditional-support-planner/traditional-support-planner.toml` and `src/lib.rs`: undeclare `[config.schema.support_base_pattern]`, remove `support_base_pattern` from `SupportPlanner::from_config`, and stop stamping `traditional-base-pattern:<value>` onto `SupportPlanEntry::capabilities` (ADR-0076 Decision #4).
  - `crates/slicer-scheduler/src/validation.rs`: exempt `"claim:support-base-fill"` in `validate_claim_conflicts` (`FAMILY_SCOPED_SUPPORT_CLAIMS` or a dedicated `SUPPORT_FILL_CLAIM_IDS` constant shared with `execution_plan.rs`).
  - `crates/slicer-scheduler/src/execution_plan.rs`:
    - Skip `"claim:support-base-fill"` in `dedup_same_claim_modules_typed` (same exemption as `FILL_CLAIM_IDS` and `support-family:`).
    - Add `pub fn module_matches_active_region(module_id: &str, claims: &[String], region: &ActiveRegion) -> bool` (keeping `module_claims_match_active_region` for callers that have no module ID or delegating): checks `support-family:<id>` **and**, when `claims` contains `"claim:support-base-fill"`, requires `module_id_matches_holder(module_id, region.resolved_config.support_base_fill_holder())`.
  - `crates/slicer-wasm-host/src/dispatch.rs` `module_receives_slice_region` and `crates/slicer-wasm-host/src/selection.rs` `support_carrier_regions`: pass `module_id` and `region_map` (or layer `active_regions`) so both sliced regions and free-air carrier regions are routed only to the selected `claim:support-base-fill` holder.
  - `crates/slicer-runtime/src/run.rs` `configured_fill_holders`: append `("claim:support-base-fill", config.support_base_fill_holder())` for every distinct effective config (global default + `targets.values()`) where `enable_support == true` and `select_support_family(...) == "traditional"`, feeding the existing `validate_startup_dag_with_configured_holders`.
  - `crates/slicer-runtime/src/layer_executor.rs` `apply` (`LayerStageCommit::AnchoredEvents` arm): take `arena.take_anchored_event_collections()` and extend with incoming collections before `arena.set_anchored_event_collections(...)` so multiple `Layer::Support` writers preserve all off-grid anchored batches.
- New contract:
  - `HOST_RUNTIME_KEYS` row `support_base_fill_holder` (`string`, `SCOPE_PRINT`, default `"traditional-support-body"`, `omit_from_config_block: true`, `denied_scopes: &[]`).
  - Claim ID `"claim:support-base-fill"` exempted from global single-winner dedup/conflict and resolved per region via `support_base_fill_holder`.
- Fallout:
  - `crates/slicer-config/tests/registry_census_tdd.rs` (`HOST_RUNTIME_KEYS.len()` assertion — re-derive current count) and `crates/slicer-config/tests/scope_eligibility_tdd.rs`;
  - `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` and `docs/config/host-keys.toml`;
  - `modules/core-modules/traditional-support-planner/tests/{traditional_family_tdd,agg_rasterizer_tdd}.rs` and `src/property_tests.rs` (remove `support_base_pattern` fixture requirement and `traditional-base-pattern` capability assertion);
  - `crates/slicer-runtime/tests/executor/live_layer_support_tdd.rs` (drop `support_base_pattern` from required-key maps; keep `orca-matched-config.json` as an ADR-0076 undeclared-key ingestion witness);
  - `crates/slicer-scheduler/tests/integration/claim_holder_validation_tdd.rs`: add unit cases for `claim:support-base-fill` matching, missing holder (`UnmatchedClaimHolder`), and non-holding module (`ClaimHolderDoesNotDeclareClaim`).
  - `crates/slicer-runtime/tests/executor/anchored_support_collections_tdd.rs` (new, registered in `tests/executor/main.rs`): assert two `SupportWithAnchoredEvents` commits accumulate in commit order (`anchored_collections_accumulate_across_support_modules`).
- Verify:
  - `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd 2>&1 | tee target/test-output.log`;
  - `cargo test -p slicer-scheduler --test integration -- claim_holder_validation 2>&1 | tee target/test-output.log`;
  - `cargo test -p traditional-support-planner 2>&1 | tee target/test-output.log`;
  - `cargo test -p slicer-runtime --test executor -- anchored_collections_accumulate_across_support_modules 2>&1 | tee target/test-output.log`.
- Done when: `support_base_pattern` is undeclared everywhere, `support_base_fill_holder` validates through the existing holder channel, and anchor accumulation passes.

## Step 4: Split `traditional-support-body` and add pure `traditional-support-body-honeycomb`

- Objective: remove `SupportBody` emission from `traditional-support` and ship both `claim:support-base-fill` holders as shallow raw-geometry emitters.
- Surface:
  - `modules/core-modules/traditional-support/src/lib.rs`: skip `SupportPlanRole::SupportBody` before filling; keep `regularize_entry_roles`, `TopInterface`, `BaseInterface`, `BottomInterface`, and `RaftRelated`.
  - New crate `modules/core-modules/traditional-support-body/` (`Cargo.toml` with `[[test]] name = "body_fill_tdd"`, `traditional-support-body.toml`, `src/lib.rs`, `wit-guest/Cargo.toml`, `tests/body_fill_tdd.rs`):
    - Manifest: `[stage] id = "Layer::Support"`, `[claims].holds = ["support-family:traditional", "claim:support-base-fill"]` (no `support-generator`), `[ir-access] reads = ["SliceIR", "PaintRegionIR", "SupportPlanIR"]`, `writes = ["SupportIR"]`, `[config.schema]` rows copied from `traditional-support.toml` for exactly the keys read (never `support_base_pattern`).
    - Emits raw `SupportPlanRole::SupportBody` scan-fill lines via `slicer_core::support_fill::fill_rectilinear` at constant `support_angle` (canonical parity fix: odd layers no longer add `90°`; record before/after measurement on a 10 mm square at `support_angle = 60`, `support_base_pattern_spacing = 2.5`, `line_width = 0.4`, `layer_height = 0.2`) and builds off-grid `OrderedEventCollection` on off-grid entries.
  - New crate `modules/core-modules/traditional-support-body-honeycomb/` (`Cargo.toml` with `[[test]] name = "honeycomb_body_tdd"`, `traditional-support-body-honeycomb.toml`, `src/lib.rs`, `wit-guest/Cargo.toml`, `tests/honeycomb_body_tdd.rs`):
    - Same manifest shape, claims `["support-family:traditional", "claim:support-base-fill"]`, IR access, and config rows as `traditional-support-body`.
    - For each `SupportPlanRole::SupportBody` region (after `regularize_entry_roles`), computes `s = line_width_to_spacing(line_width, layer_height)` (mm), `density = (s / (support_base_pattern_spacing + s)).min(1.0)`, applies `closing_ex` (`slicer_core::polygon_ops::closing_ex`, mm) + half-spacing inset (`slicer_core::polygon_ops::offset(..., -0.5 * s, ...)` — note `offset` takes `delta_mm: f32`, not scaled units), calls `slicer_core::fill_honeycomb::fill_honeycomb` with `mm_to_units(s)`, and emits raw open `ExtrusionPath3D` paths (`ExtrusionRole::SupportMaterial`, neutral `speed_factor = 1.0`, `line_width`) — **no** inline linking and **no** `fill_rectilinear` fallback on layer 0 (bed flange is ticket 242).
  - Workspace registration: root `Cargo.toml` members, `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}`, and `crates/pnp-cli/Cargo.toml` (`integrated-traditional-support-body`, `integrated-traditional-support-body-honeycomb`) so `xtask/src/dist.rs` validates.
- Fallout:
  - Move body-path assertions from `modules/core-modules/traditional-support/tests/traditional_support_tdd.rs` into `traditional-support-body/tests/body_fill_tdd.rs` (re-pinning constant angle); keep interface/raft tests on `traditional-support`.
  - Update `crates/slicer-runtime/tests/executor/live_layer_support_tdd.rs`, `crates/slicer-runtime/tests/contract/integrated_parity_traditional_support_tdd.rs`, and `crates/slicer-runtime/tests/common/slicer_cache.rs` (`TreeSupportFiltered` strips `traditional-support-body*` alongside `traditional-support` if needed) so body-path assertions target the selected body holder while interface/raft assertions stay on `traditional-support`.
- Verify:
  - `cargo test -p traditional-support --test traditional_support_tdd 2>&1 | tee target/test-output.log`;
  - `cargo test -p traditional-support-body --test body_fill_tdd 2>&1 | tee target/test-output.log`;
  - `cargo test -p traditional-support-body-honeycomb --test honeycomb_body_tdd 2>&1 | tee target/test-output.log`;
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`.
- Done when: AC-5 and AC-6 pass and all rebuilt guests are fresh.

## Step 5: Bump `slicer:layer-support-postprocess` WIT to `@2.0.0` (ADR-0028 Option 1b symmetry)

- Objective: let `Layer::SupportPostProcess` modules read prior `SupportIR` and `SupportPlanIR` across both WASM and native legs while keeping `SupportOutputBuilder` write-only.
- Surface:
  - `crates/slicer-schema/wit/deps/ir-types.wit`: add `enum support-role { support-body, top-interface, bottom-interface, raft, ironing }` and `record prior-support-entry` (`family-id`, `body-id`, `demand-ids`, `object-id`, `region-id`, `role`, `paths`, `variant-chain`) mirroring `prior-infill-region`.
  - `crates/slicer-schema/wit/deps/layer-support-postprocess/layer-support-postprocess.wit`: bump package to `slicer:layer-support-postprocess@2.0.0`, import `slicer:support-queries/support-queries@1.0.0` in `support-postprocess-module`, and update `run` signature.
  - `crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit`: update `include slicer:layer-support-postprocess/support-postprocess-module@2.0.0;`.
  - `crates/slicer-schema/src/lib.rs`: update `STAGES` entry for `Layer::SupportPostProcess` to `wit_package: "slicer:layer-support-postprocess@2.0.0"`.
  - `crates/slicer-sdk/src/views.rs`: add `SupportPlanView` exposing `support_plan_entries_for(object_id, region_id, variant_chain)` and `raft_plan()` (same contract as `PaintRegionLayerView::support_plan_entries_for`, without paint data). Update `LayerModule::run_support_postprocess` (`crates/slicer-sdk/src/traits.rs`) to accept `prior_support: &[slicer_ir::SupportEntry]` and `support_queries: &SupportPlanView`. Add `pub prior_support: Option<Vec<slicer_ir::SupportEntry>>` to `NativeLayerRequest` (`crates/slicer-sdk/src/native.rs`).
  - `crates/slicer-macros/src/lib.rs`: update native dispatch arm and WASM `build_layer_support_postprocess_glue` to adapt `prior-support` and `support-queries` into `Vec<SupportEntry>` and `SupportPlanView`.
  - `crates/slicer-wasm-host/src/binding.rs`: add `pub support: Option<&'a SupportIR>` to `LayerStageInput`.
  - `crates/slicer-wasm-host/src/dispatch.rs` and `crates/slicer-wasm-host/src/marshal/native.rs`: marshal `input.support` → `prior-support` and `input.support_plan` → `support-queries` for `"Layer::SupportPostProcess"` on both WASM and native legs.
  - `crates/slicer-runtime/src/layer_executor.rs`: populate `LayerStageInput.support` from `arena.support()` when `stage.stage_id == "Layer::SupportPostProcess"` (`None` otherwise), mirroring `infill`.
  - Update existing `Layer::SupportPostProcess` consumers: `modules/core-modules/support-surface-ironing/src/lib.rs` (new parameters; keep empty no-op when `support_ironing == false` and forward `prior_support` entries when `support_ironing == true`) and `crates/slicer-wasm-host/test-guests/dispatch-layer-support-postprocess-guest/src/lib.rs`.
- New contract:
  ```wit
  package slicer:layer-support-postprocess@2.0.0;

  interface support-postprocess {
      use slicer:ir-handles/ir-handles@1.0.0.{layer-idx, slice-region-view,
          prior-support-entry, support-output-builder};
      use slicer:support-queries/support-queries@1.0.0.{support-query-view};
      use slicer:config/config-types.{config-view};
      use slicer:common/module-errors.{module-error};

      run: func(layer-index: layer-idx, regions: list<slice-region-view>,
          prior-support: list<prior-support-entry>,
          support-queries: own<support-query-view>,
          output: support-output-builder,
          config: config-view) -> result<_, module-error>;
  }
  ```
- Fallout:
  - `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` (package version assertion);
  - `modules/core-modules/support-surface-ironing/tests/{ironing_tdd,slicer_module_binding_tdd}.rs` (update `@1.0.0` export string to `@2.0.0` and test `prior_support` pass-through for AC-10);
  - `crates/slicer-macros/tests/{slicer_module_tdd,all_worlds_glue_tdd}.rs`;
  - `crates/slicer-wasm-host/tests/contract/{support_identity_layer_dispatch_tdd,anchored_events_both_legs_tdd}.rs` and any `LayerStageInput` / `NativeLayerRequest` struct literals (`cargo xtask check-literals`);
  - `wasm-tools component wit crates/slicer-schema/wit` must resolve all worlds cleanly (including `prepared-support-postprocess-module`).
- Verify:
  - `wasm-tools component wit crates/slicer-schema/wit > /dev/null`;
  - `cargo check --workspace --all-targets`;
  - `cargo test -p slicer-runtime --test contract -- wit_drift_detection 2>&1 | tee target/test-output.log`;
  - `cargo test -p support-surface-ironing --test ironing_tdd --test slicer_module_binding_tdd 2>&1 | tee target/test-output.log`;
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`.
- Done when: `@2.0.0` resolves, WASM + native legs pass `prior_support` and `support_queries`, AC-10 passes, and all guests are fresh.

## Step 6: Add `modules/core-modules/support-linker` (`Layer::SupportPostProcess`)

- Objective: connect traditional support body paths along their half-spacing-inset `SupportPlanIR` boundary in a dedicated post-process linker module (ADR-0025).
- Surface:
  - New crate `modules/core-modules/support-linker/` (`Cargo.toml` depending on `slicer-path-connect`, `slicer-core`, `slicer-ir`, `slicer-sdk`, `slicer-schema`; `[[test]] name = "support_linker_tdd"`; `support-linker.toml`; `src/lib.rs`; `wit-guest/Cargo.toml`; `tests/support_linker_tdd.rs`):
    - Manifest: `[module] id = "com.core.support-linker"`, `[stage] id = "Layer::SupportPostProcess"`, `[claims] holds = ["claim:support-link"]`, `[ir-access] reads = ["SupportIR", "SupportPlanIR"]`, `writes = ["SupportIR"]`, `[config.schema]` declaring `line_width`, `support_line_width`, `nozzle_diameter`, `layer_height` (exact keys needed to compute `s = line_width_to_spacing(...)` for the `-0.5 * s` boundary inset).
    - `run_support_postprocess`:
      - If `prior_support.is_empty()`, return `Ok(())` without writing (arena untouched).
      - For each `SupportEntry` in `prior_support`: call `output.begin_region(&entry.object_id, entry.region_id, &entry.variant_chain)`.
      - If `entry.family_id == "traditional"` && `entry.role == SupportRole::SupportBody`: split `ExtrusionRole::SupportMaterial` paths from any other paths (e.g., `ExtrusionRole::Ironing`). Lookup matching `SupportPlanEntry` via `support_queries.support_plan_entries_for(...)`, collect `SupportPlanRole::SupportBody` polygons, compute `closing_ex` + `-0.5 * s` inset, build `slicer_path_connect::BoundaryInfillGraph::new(&inset)`, run `slicer_path_connect::chain_or_connect_infill(body_paths, &graph, AnchorParams::solid())`, and push the linked paths via `output.push_support_path` (pushing any non-body paths verbatim).
      - For every other entry (`TopInterface`, `BottomInterface`, `Raft`, non-traditional families): forward every path verbatim via `push_interface_path` / `push_base_interface_path` / `push_raft_path` / `push_support_path`.
  - `modules/core-modules/support-surface-ironing/support-surface-ironing.toml`: add `requires = ["com.core.support-linker"]` under `[compatibility]` so `support-linker` always runs before `support-surface-ironing` within `Layer::SupportPostProcess`.
  - Workspace registration: root `Cargo.toml`, `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}`, `crates/pnp-cli/Cargo.toml` (`integrated-support-linker`).
  - `tests/support_linker_tdd.rs` covering AC-7: multi-cell raw honeycomb walls shrink in path count after boundary linking; `TopInterface`, `BottomInterface`, `Raft`, and `tree` entries pass through unchanged; empty `prior_support` produces zero writes.
- Verify:
  - `cargo test -p support-linker --test support_linker_tdd 2>&1 | tee target/test-output.log`;
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`.
- Done when: AC-7 passes and `support-linker.wasm` builds fresh.

## Step 7: End-to-end dispatch, isolation, and validation tests

- Objective: prove end-to-end ADR-0076 holder selection, free-air carrier isolation, `support-linker` connection, undeclared `support_base_pattern` drop, and fatal holder validation.
- Surface:
  - `crates/slicer-runtime/tests/integration/support_base_fill_holder_dispatch.rs` (new standalone binary, add `[[test]] name = "support_base_fill_holder_dispatch"` in `crates/slicer-runtime/Cargo.toml`):
    - `holder_manifests` (AC-4): loads the real core-module set and verifies `traditional-support-body`, `traditional-support-body-honeycomb`, and `support-linker` manifests/claims.
    - `honeycomb_end_to_end` (AC-8): `pnp_cli slice` with `enable_support = true` and `support_base_fill_holder = "traditional-support-body-honeycomb"` exits 0, routes both sliced and free-air carrier regions only to the honeycomb holder, runs `support-linker`, and emits linked honeycomb support G-code (verifying 60°/120° wall directions and connected path count).
    - `invalid_holder_validation` (AC-N1): unknown holder fails with `UnmatchedClaimHolder`, non-holding module (`traditional-support`) fails with `ClaimHolderDoesNotDeclareClaim`, and both are skipped when `enable_support = false` or `support_family = "tree"`.
    - `per_region_holder_isolation` (AC-N2): mixed print with one region on `traditional-support-body` and one on `traditional-support-body-honeycomb` isolates both sliced regions and free-air carrier regions.
    - `undeclared_enum_key_is_ignored` (AC-N3): passing `support_base_pattern = "honeycomb"` in raw config is silently dropped and leaves default holder selection unchanged.
- Verify: `cargo test -p slicer-runtime --test support_base_fill_holder_dispatch 2>&1 | tee target/test-output.log`, then `rg '^test result' target/test-output.log`.
- Done when: AC-4, AC-8, AC-N1, AC-N2, and AC-N3 all pass.

## Step 8: Docs, ADRs, closure gates, and Rule 8 live differential

- Objective: land the normative doc/ADR updates, verify every workspace gate, and record the live OrcaSlicer differential.
- Surface:
  - `docs/adr/0025-infill-linker-as-raw-emit-post-pass.md` § Amendments (support raw-emit → `Layer::SupportPostProcess` linker + `crates/slicer-path-connect`);
  - `docs/adr/0059-support-families-and-anchored-entities.md` § Amendments (Ruling 5: `claim:support-base-fill`, `support_base_fill_holder`, `claim:support-link`, linking ticket 242 for the shared bed flange);
  - `docs/00_project_overview.md` (Code Map: `slicer-path-connect`);
  - `docs/01_system_architecture.md` (Stage I/O Contract: `Layer::SupportPostProcess` reads `SupportIR`, `SupportPlanIR`);
  - `docs/03_wit_and_manifest.md` (Known claim IDs, Support-family claims, `slicer:layer-support-postprocess@2.0.0`);
  - `docs/04_host_scheduler.md` (Global claim conflicts, per-region support holder routing + carrier regions, startup holder validation);
  - `docs/config/host-keys.toml` and `docs/15_config_keys_reference.md` (`cargo xtask gen-config-docs`).
- Verify:
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality --report`
  - `cargo xtask gen-config-docs`
  - `cargo xtask build-guests --check; echo "exit=$?"` (expect 0)
  - AC-N3 grep check (`! rg -q 'config\.schema\.support_base_pattern\]' modules/core-modules/`).
- Done when: every gate is green and the Rule 8 differential table (`packet.spec.md` § OrcaSlicer references) is pasted into the closure record; any per-case mismatch outside ticket 242's layer-0 flange is filed as a ticket (Rule 9).
