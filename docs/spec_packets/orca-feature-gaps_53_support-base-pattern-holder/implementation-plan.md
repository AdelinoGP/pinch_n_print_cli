# Implementation Plan: orca-feature-gaps_53_support-base-pattern-holder

Ledger facts to re-derive at claim time: the next free sequential number for the `orca-feature-gaps_` prefix (the 52 pre-2026-11 drafts keep `01`–`52` through ticket 157), the next free `DEV-` id (none is expected for this packet), the current support test file set, and the `crates/slicer-integrated-modules` feature table. Do not freeze any of them from this plan.

Every step leaves the tree compiling. Steps 1–3 are behaviour-preserving; Step 4 intentionally changes the default `rectilinear` body angle and says how it is measured. Run `cargo xtask build-guests --check` (judge by exit code) before interpreting any guest or support-dispatch failure after a module edit.

## Step 0: Preflight facts

- Objective: confirm the symbols and test homes this plan treats as pre-existing.
- Surface:
  - `modules/core-modules/traditional-support/src/lib.rs`: confirm `TraditionalSupport::{from_config, run_support, fill_expolygon, pitches_mm}`, the `SupportBody` arm and the off-grid `AnchoredEntity` batch.
  - `crates/slicer-scheduler/src/execution_plan.rs`: confirm `module_claims_match_active_region`, `select_support_family`, `dedup_same_claim_modules_typed`'s skip list.
  - `crates/slicer-runtime/src/layer_executor.rs`: confirm `LayerStageCommit::Support` / `SupportWithAnchoredEvents`, `apply`, `apply_for_test`.
  - `crates/slicer-runtime/tests/integration/main.rs`, `tests/executor/main.rs`, `tests/contract/main.rs`: confirm the aggregation points for the new tests.
  - `crates/slicer-runtime/tests/e2e/modifier_support_territory_e2e_tdd.rs`: the `pnp_cli_locator::pnp_cli_bin` + `Command` slice pattern the new dispatch test copies.
- Verify: `rg -n 'module_claims_match_active_region|set_anchored_event_collection|SupportBody' crates/slicer-scheduler/src crates/slicer-runtime/src modules/core-modules/traditional-support/src`
- Done when: every cited symbol resolves and every named test binary exists.

## Step 1: Extract the scan kernel and support pitches into `slicer-core`

- Objective: one pure fill kernel and one pitch calculation for the renderer and both future holders; no behaviour change.
- Surface:
  - `crates/slicer-core/src/support_fill.rs` (new): move `collect_edges`, `rotate_point`, the scan loop and the centroid fallback out of `TraditionalSupport::fill_expolygon`. New contract:
    - `pub fn fill_rectilinear(expoly: &slicer_ir::ExPolygon, line_spacing: i64, cos_a: f64, sin_a: f64, z: f32, speed_factor: f32, path_width: f32) -> Vec<slicer_ir::ExtrusionPath3D>`
    - `pub struct SupportPitches { interface_width_mm: f32, interface_flow_spacing_mm: f32, body_pitch_mm: f32, top_interface_pitch_mm: f32, bottom_interface_pitch_mm: f32 }`
    - `pub fn support_pitches(line_width: f32, layer_height: f32, base_pattern_spacing_mm: f32, interface_flow_percent: f32, top_interface_spacing_mm: f32, bottom_interface_spacing_mm: f32) -> Result<SupportPitches, slicer_core::flow::NegativeSpacingError>`, using the existing `support_regularize::{body_density, interface_density, bottom_interface_density, resolved_interface_flow_ratio}` and `flow::line_width_to_spacing`.
  - `crates/slicer-core/src/lib.rs`: `pub mod support_fill;`.
  - `modules/core-modules/traditional-support/src/lib.rs`: `pitches_mm` delegates to `support_pitches` and maps the error to `ModuleError::non_fatal(333, ...)`; `fill_expolygon` calls `fill_rectilinear` and keeps its interface-only contour fallback (the `if interface && paths.is_empty()` branch) local.
- Fallout: none. The private method and the `property_testing` SUT keep their names, so `proptest-openrscad_14`'s `M-TRADITIONAL-SCAN` continues to target the wrapper.
- Verify: `cargo test -p traditional-support --test traditional_support_tdd 2>&1 | tee target/test-output.log`; `cargo test -p slicer-core --features host-algos --lib support_fill 2>&1 | tee target/test-output.log`
- Done when: the renderer suite is byte-identical and the kernel has its own square/hole/rotated/centroid-fallback unit tests.

## Step 2: Add the pattern dimension to per-region support dispatch

- Objective: route a pattern-claim holder only to regions whose resolved `support_base_pattern` matches.
- Surface:
  - `crates/slicer-scheduler/src/execution_plan.rs` `module_claims_match_active_region`: collect `support-family:<id>` matches and `traditional-base-pattern:<value>` matches separately; return `family_ok && pattern_ok`, where each dimension is vacuously true when the module declares no claim for it. Read the value from `region.resolved_config.extensions["support_base_pattern"]` (`ConfigValue::String`), defaulting to `"rectilinear"` when absent. Leave the existing family resolution untouched.
  - `crates/slicer-runtime/tests/integration/support_family_closure.rs`: add pattern-matching unit cases (family-only module stays pattern-agnostic; matching pattern true; non-matching pattern false; tree family false).
- New contract: none public beyond the existing `module_claims_match_active_region` behaviour.
- Fallout: none; no existing module declares a `traditional-base-pattern:` claim until Step 4.
- Verify: `cargo test -p slicer-runtime --test integration -- support_family_closure 2>&1 | tee target/test-output.log`
- Done when: the four unit cases pass and every existing family-dispatch test is unchanged.

## Step 3: Accumulate anchored event collections across modules

- Objective: keep both the renderer's interface anchors and a holder's body anchors in one layer.
- Surface:
  - `crates/slicer-runtime/src/layer_executor.rs` `apply`'s `LayerStageCommit::AnchoredEvents` arm: after `commit_ordered_event_collections(&mut collections)` and before `set_anchored_event_collections`, take the arena's existing collections and extend them with the incoming ones instead of replacing. Keep sorting per collection.
  - `crates/slicer-runtime/tests/executor/anchored_support_collections_tdd.rs` (new) + `mod anchored_support_collections_tdd;` in `tests/executor/main.rs`: apply two `SupportWithAnchoredEvents` commits (distinct collections) through the existing `apply_for_test` helper and assert both survive, in commit order.
- Fallout: single-writer paths keep the same result; `set_anchored_event_collections` keeps its replace contract for callers outside this arm.
- Verify: `cargo test -p slicer-runtime --test executor -- anchored_collections_accumulate_across_support_modules 2>&1 | tee target/test-output.log`
- Done when: the two-collection test fails before the change and passes after.

## Step 4: Add the line holder and remove body emission from the renderer

- Objective: `default` / `rectilinear` / `hollow` / `lightning` produce canonical constant-angle body lines from a claim holder; the renderer keeps interface and raft.
- Surface:
  - `modules/core-modules/traditional-support-body/` (new crate): `Cargo.toml` (with `[[test]] name = "body_fill_tdd"`), `src/lib.rs` (porting header per `docs/ORCASLICER_ATTRIBUTION.md`, `#[slicer_module] impl LayerModule`, config reads for `enable_support`, `support_angle`, `support_base_pattern_spacing`, `line_width`, `support_line_width`, `nozzle_diameter`, `layer_height`, `support_interface_flow`, `support_interface_spacing`, `support_bottom_interface_spacing`, `support_style`), `traditional-support-body.toml`, `wit-guest/Cargo.toml`, `tests/body_fill_tdd.rs`.
  - Manifest: `[stage] id = "Layer::Support"`; `[claims].holds = ["support-family:traditional", "traditional-base-pattern:default", "traditional-base-pattern:rectilinear", "traditional-base-pattern:hollow", "traditional-base-pattern:lightning"]`; `[ir-access] reads = ["SliceIR", "PaintRegionIR", "SupportPlanIR"]`, `writes = ["SupportIR"]`; `[config.schema]` rows copied from `traditional-support.toml` for exactly the keys read.
  - `src/lib.rs` loop: copy the renderer's plan-entry traversal, call `slicer_core::support_regularize::regularize_entry_roles`, skip every role except `SupportPlanRole::SupportBody`, call `support_fill::fill_rectilinear` with `mm_to_units(pitches.body_pitch_mm)`, `cos/sin(support_angle)` (no layer rotation), `speed_factor = 1.0`, `line_width`; on the off-grid branch build one `OrderedEventCollection` exactly as the renderer does.
  - `modules/core-modules/traditional-support/src/lib.rs`: skip `SupportPlanRole::SupportBody` before `fill_expolygon`; keep the `RaftRelated` arm (it still uses `line_spacing`), the interface roles and `regularize_entry_roles`.
  - `Cargo.toml` (workspace root): add `modules/core-modules/traditional-support-body`.
  - `crates/slicer-integrated-modules/Cargo.toml` + `src/lib.rs`: optional dependency `traditional-support-body`, feature `traditional-support-body`, manifest const, table entry, feature-gated re-export; `crates/pnp-cli/Cargo.toml`: `integrated-traditional-support-body = ["slicer-integrated-modules/traditional-support-body"]`; `xtask/src/dist.rs` derives one `integrated-<name>` feature per module, so the passthrough is required for the dist plan to validate.
  - Tests: move the body-path tests from `modules/core-modules/traditional-support/tests/traditional_support_tdd.rs` (`single_region_generates_support`, `extrusion_role_is_support_material`, `speed_factor_is_neutral_for_host_owned_speed`, `base_spacing_affects_line_count`, `alternating_angle`, `support_line_width_non_default_drives_extruded_width`, `zero_base_and_interface_spacing_clamp_to_solid_pitch`, `configured_support_speeds_emit_exact_feedrates`, `opposite_family_plan_is_rejected`, `empty_regions_no_output`, `disabled_support_no_output`) into `body_fill_tdd.rs`, re-pinned for the constant angle; leave the interface and `two_point_ring_*` tests in the renderer. Update `modules/core-modules/traditional-support/tests/traditional_family_tdd.rs`, `crates/slicer-runtime/tests/contract/integrated_parity_traditional_support_tdd.rs`, `crates/slicer-runtime/tests/executor/live_layer_support_tdd.rs`, and any other test asserting `TraditionalSupport::run_support().support_paths()` so body assertions run the selected holder and interface/raft assertions stay on the renderer.
- Fallout / measurement: the `rectilinear` default changes on odd layers from `support_angle + 90°` to `support_angle`. Record before/after on a 10 mm square, `support_angle = 60`, `support_base_pattern_spacing = 2.5`, `line_width = 0.4`, `layer_height = 0.2`: layer 0 / layer 1 body path angles. Re-pin the moved `alternating_angle` test as constant for the line holder; the grid holder's test (Step 5) owns alternation.
- Verify: `cargo test -p traditional-support-body --test body_fill_tdd 2>&1 | tee target/test-output.log`; `cargo test -p traditional-support --test traditional_support_tdd 2>&1 | tee target/test-output.log`; `cargo xtask build-guests --check; echo "exit=$?"`
- Done when: the line holder emits body for all four claims, the renderer emits none, and the measured default angle is constant.

## Step 5: Add the grid holder

- Objective: `rectilinear-grid` selects the canonical per-layer alternating-angle line holder.
- Surface:
  - `modules/core-modules/traditional-support-body-grid/` (new crate, copied from Step 4's module, with `[[test]] name = "grid_fill_tdd"`): the only behavioural difference is `angle = support_angle + if layer_index % 2 == 0 { 0.0 } else { 90.0 }`; `[claims].holds = ["support-family:traditional", "traditional-base-pattern:rectilinear-grid"]`; the same config rows and IR access.
  - Workspace root + `crates/slicer-integrated-modules` + `crates/pnp-cli` registration, mirroring Step 4.
  - `tests/grid_fill_tdd.rs`: layer 0 vs layer 1 body angles differ by 90°; the pitch/count assertions from AC-3; a `default`-pattern run through the *grid* module's `run_support` is not reachable by dispatch (covered by Step 2's unit test, not by the module).
- Verify: `cargo test -p traditional-support-body-grid --test grid_fill_tdd 2>&1 | tee target/test-output.log`
- Done when: layer 0 / layer 1 body paths are perpendicular and the other values still resolve to the Step 4 holder.

## Step 6: Fatal validation for an unmatched traditional base-pattern holder

- Objective: a configured traditional pattern with no loaded holder fails startup instead of producing interface-only support.
- Surface:
  - `crates/slicer-scheduler/src/validation.rs`: add `SchedulerError::UnmatchedSupportBasePatternHolder { pattern: String, candidates: Vec<ModuleId> }`, its `Display` arm, and `pub fn validate_support_base_pattern_holders(modules: &[LoadedModule], patterns: &[String]) -> Vec<SchedulerError>`. A holder is a module with `stage() == "Layer::Support"` whose claims contain `support-family:traditional` **and** `traditional-base-pattern:<pattern>`. `candidates` lists the modules holding any `traditional-base-pattern:` claim.
  - `crates/slicer-runtime/src/run.rs`: `fn effective_support_base_patterns(default: &ResolvedConfig, targets: &BTreeMap<String, ResolvedConfig>) -> Vec<String>` next to `configured_fill_holders`; include only configs where `extensions["enable_support"] == Bool(true)` and `select_support_family(extensions["support_family"], support_type.family_claim())` is `"traditional"`; read `extensions["support_base_pattern"]` (default `"rectilinear"`). Call `validate_support_base_pattern_holders(&dag_modules, &patterns)` beside `validate_startup_dag_with_configured_holders` and emit a fatal `VALIDATION_CLAIM_HOLDER_CODE` event.
  - `crates/slicer-runtime/tests/integration/support_base_pattern_dispatch.rs` (new standalone binary; add `[[test]] name = "support_base_pattern_dispatch"` to `crates/slicer-runtime/Cargo.toml`): (a) load the real core-module set and assert AC-1's claims; (b) `pnp_cli slice` on `resources/support_test_modifier_normal_in_tree.3mf` with `enable_support = true`, `support_family = "traditional"`, `support_base_pattern = "honeycomb"` fails with the new error code/message; (c) the same slice with `support_base_pattern = "rectilinear"` succeeds; (d) `enable_support = false` and a tree-family config with `honeycomb` both succeed; (e) a per-region override to `rectilinear-grid` makes the slice contain both the constant-angle and the alternating-angle body schedules, while a Step 2 dispatch unit case proves each region selects only its own holder.
  - `crates/slicer-scheduler/tests/integration/claim_holder_validation_tdd.rs`: unit cases for the new validator with synthetic `LoadedModule`s (matching holder, missing holder, wrong stage, missing family claim, duplicate candidates).
- Fallout: `SchedulerError` gains a variant; grep exhaustive matches (`rg 'SchedulerError::' crates --type rust`) and add any test that destructures every variant.
- Verify: `cargo test -p slicer-scheduler --test integration -- claim_holder_validation 2>&1 | tee target/test-output.log`; `cargo test -p slicer-runtime --test support_base_pattern_dispatch 2>&1 | tee target/test-output.log`
- Done when: honeycomb is fatal only for an enabled traditional slice, and the default pattern still slices.

## Step 7: Docs, ADR, and closure gates

- Objective: land the normative record and the full gate set.
- Surface:
  - `docs/adr/0059-support-families-and-anchored-entities.md` § Amendments: Ruling 5 (pattern-scoped body writers, the `traditional-base-pattern:<value>` claim, the fatal unmatched-pattern rule).
  - `docs/03_wit_and_manifest.md` § Support-family claims: the new namespace and holder contract.
  - `docs/04_host_scheduler.md` § Support-generator selection / Planner-Renderer Pairing: the third writer role and the per-region pattern filter.
  - `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs`; expect no diff unless a copied row changes a generated value.
- Verify:
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality --report`
  - `cargo xtask gen-config-docs` (no diff)
  - `cargo xtask build-guests --check; echo "exit=$?"` (expect 0; rebuild with `cargo xtask build-guests` if stale and re-run the dispatch test)
- Done when: every command is green, the honeycomb follow-on ticket is filed and linked from this packet's ticket, and the measured default-angle change is recorded in the ticket's answer.
