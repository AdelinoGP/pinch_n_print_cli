# Test-Quality Remediation Plan

**Status:** complete (all crate waves and the final wave landed; enforce mode on).
**Prepared:** 2026-09-09 from `tmp/test_audit_consolidated.md` (M1–M5, gitignored
and perishable — this file is self-contained and replaces it as the evidence
home). **Companion docs:** `docs/22_test_quality.md` (authoring standard),
`docs/adr/0064-existing-tests-retire-if-unjustified.md` (retirement standard),
`docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md` (enforcement
rollout), CONTEXT.md (vocabulary).

---

## 1. Program goal and non-negotiables

Two goals, one program:

1. **Execute the audit:** every work item below reaches a disposition (FIX,
   KEEP with evidence, DEFER with the blocking question), and every FIX is
   implemented with its survivor map and verification command recorded.
2. **Raise the authoring floor:** `docs/22_test_quality.md` + the
   `check-test-quality` gate (report mode now, enforce mode at program close)
   + AGENTS.md/doc-index/CONTEXT.md hooks make the false-green patterns
   detectable and the legitimate weak forms explicit.

Non-negotiables, inherited from `AGENTS.md` and binding on every wave:

- **Canonical parity supremacy.** Self-captured baselines may stay red; parity
  families (audit §7) are protected and only ever strengthened. Never loosen a
  tolerance or alter production output to make a test pass.
- **Census reconciliation.** Every retirement/merge is an accounted delta
  against the Wave-0 census. A binary-count drop between two runs is a
  reconciliation failure until explained.
- **Feature-correct invocations.** 41 of the 329 census targets are
  feature-gated (`slicer-core` 19 × `host-algos` [1 × also
  `voronoi-panic-regression`], `slicer-sdk` 21 × `test` [self dev-dep], `pnp-cli`
  1 × `integrated-classic-perimeters`). A narrow run without the feature is
  blind; verify against `docs/specs/test-quality-remediation-census.json`.
- **Freshness gate.** Wave 0 fixed staleness (47 guests rebuilt, lockfiles
  synced 2026-09-09, `cargo xtask build-guests --check` exit 0). Any wave
  failing guest/component/module-dispatch tests re-runs `--check` before
  attributing the failure.
- **Symbol-cited evidence.** Every claim in this file cites crate-qualified
  symbols. Re-derive before acting; the audit itself demonstrated symbol drift
  (`slice_ir_schema_version_is_4_8` was actually `slice_ir_schema_version_is_4_9`).
- **Log discipline.** Every test command tees to `target/test-output.log`;
  findings are read from the log, never by re-running.

## 2. Wave 0 — census baseline (recorded)

**Freshness:** fixed in this session. `--sync-locks` synced 43 guest lockfiles
(4 root-workspace members correctly skipped: `sdk-finalization-guest`,
`sdk-layer-infill-guest`, `sdk-postpass-text-guest`, `sdk-prepass-guest`);
47 guests rebuilt; final `--check` returned exit 0.

**Discovery census (this session, from `cargo metadata --no-deps`):**
35 workspace members carry test targets; 9 members carry none
(`slicer-integrated-modules`, `pnp-cli-locator`, `witness`, `raft-default`,
`sdk-finalization-guest`, `sdk-layer-infill-guest`, `sdk-postpass-text-guest`,
`sdk-prepass-guest`, `xtask`). Full machine-readable manifest, committed at
`docs/specs/test-quality-remediation-census.json` (crate →
[{target, required-features}]; regenerate any time from `cargo metadata --no-deps --format-version 1`,
whose test targets already carry `required-features`; no `[[test]]`-stanza
parse is needed). Each crate-wave packet regenerates only its own crate keys;
the final packet regenerates the whole file. Totals at plan time (per-target counts, not executed
tests):

| Crate | test targets | gated |
|---|---|---|
| slicer-core | 86 | 19 `host-algos` (1 also `voronoi-panic-regression`) |
| slicer-sdk | 28 | 21 `test` |
| pnp-cli | 23 | 1 `integrated-classic-perimeters` |
| slicer-ir | 20 | — |
| slicer-gcode | 14 | — |
| slicer-model-io | 13 | — |
| slicer-runtime | 17 | — |
| pnp-cli (total) | 23 | — |
| slicer-macros | 7 | — |
| slicer-scheduler | 7 | — |
| slicer-wasm-host | 5 | — |
| slicer-helpers | 4 | — |
| slicer-schema | 1 | — |
| 22 modules/core-modules guests | 84 | — |
| **Total** | **329** | **41** |

Note: the audit's `support_family_routing` registration finding (REG) means the
runtime census above (17) may already double-count one file — Wave 1 for
slicer-runtime resolves it and records the correction in the ledger.

**Execution census (deferred, per-crate):** per-test-fn `-- --list` counts are
captured at the start of each crate's wave and reconciled at its close. The
discovery census (above, committed) is the durable anchor; the per-target
execution census is wave-local evidence teed to `target/test-output.log`.

## 3. Wave A (this wave): docs + gate in report mode — **complete**

| # | Deliverable | Status |
|---|---|---|
| A1 | Guest freshness exit 0 | **done** |
| A2 | Discovery census manifest | **done** (`docs/specs/test-quality-remediation-census.json`) |
| A3 | `CONTEXT.md` terms | **done** (6 taxonomy terms + Test-quality gate + Earn-their-keep review) |
| A4 | `docs/22_test_quality.md` | **done** |
| A5 | ADR-0064, ADR-0065 | **done** |
| A6 | AGENTS.md Test Discipline hook, doc-index entry | **done** |
| A7 | `cargo xtask check-test-quality` (R1/R3/R6/R8 mechanical + R2/R4/R5/R7 review-guided, report mode, waivers, `xtask/src/test.rs` preflight hook + `TEST_QUALITY_ENFORCED` const) | **done** |
| A8 | Gate self-test fixtures in `xtask` (each rule's detect + waive + false-positive-avoidance case) | **done** (11 tests in `xtask/src/check_test_quality.rs`) |
| A9 | `check-literals`-style CLI: `check-test-quality [--report] [PATHS...]`, USAGE text | **done** |

**Wave A exit (met):** gate findings print and exit 0 in report mode; `cargo
test -p xtask` 143/143; `cargo clippy -p xtask --all-targets -- -D warnings`
clean; the preflight runs the gate in report mode without blocking
(`cargo xtask test` verified the full pipeline: check-literals →
check-test-quality → guest freshness → pnp_cli rebuild → tests).
**Recorded:** gate reports 12 findings in 7 files — all real
audit-confirmed patterns (2× `assert!(true)` in `slicer-macros/tests/module_test_tdd.rs`,
5 silent fixture-skips, 3 ungated sleeps, 1 duplicate role-twin in
`slicer-wasm-host/src/host.rs`), now the first work of each owning crate wave.
False-positive calibrations made during A7: field-vs-local name shadowing
(`.object_id == object_id` is meaningful — right-ident `.`-prefix suppression),
absence-of-output helpers (`assert_no_bundle_written`'s `if !exists { return }`
is negative-path control flow — R3 fires only inside `#[test]` fns), and
`std::thread::sleep` as `Expr::Call` (associated function, not method call).
Rules R2/R4/R5/R7 remain review-guided (their syntactic detection needs
per-fn body analysis that the first crate waves will calibrate); the doc table
in `docs/22_test_quality.md` records implementation status per rule.

## 4. Crate waves (order and per-wave contract)

Order: foundation-up, cross-crate items travel with their primary crate.

```
slicer-core → slicer-ir → slicer-model-io → slicer-gcode → slicer-helpers →
slicer-schema → slicer-macros → slicer-sdk → slicer-scheduler →
slicer-wasm-host → slicer-runtime → pnp-cli → final wave (PARITY + promotion)
```

Each crate wave's **exit gate**:

1. `cargo xtask build-guests --check` exit 0 (only if guest tests were touched).
2. Narrow feature-correct test runs for every touched target (§6 patterns),
   before/after counts reconciled against the census.
3. `cargo check --workspace --all-targets` clean.
4. `cargo clippy --workspace --all-targets -- -D warnings` clean.
5. `cargo xtask check-literals` clean.
6. `cargo xtask check-test-quality` report-mode findings for this crate = 0
   (fixed or waived with reasons).
7. Ledger row updated: state, retired/changed symbols, surviving coverage,
   validation command, remaining gap.

## 5. Work items by crate

Item IDs are the audit's (§4–§6 of `tmp/test_audit_consolidated.md`, which
sections 5.1–5.12 below supersede as evidence home). Each item's disposition is
FIX / KEEP-review (earn-their-keep pass required before any retirement) / DEFER.
Symbols quoted from the audit were spot-verified during consolidation; every
wave re-verifies its own items against disk before editing (audit §8 protocol).

### 5.1 Wave: slicer-core (19 gated targets → run `--features host-algos`)

| ID | Item | Disposition |
|---|---|---|
| DUP-CORE | algorithm-overlap merges: `bridge_false_site_gating_tdd.rs` `fully_supported_candidate_rejected_zero_bridge_area` → `solid_underneath_span_produces_no_bridge_area`; `algo_region_mapping_tdd.rs` chain/cross-product pairs; `support_overhang_detection_tdd.rs` coplanar step; `algo_support_geometry_tdd.rs` ↔ `support_geometry.rs` inline twins; `wall_sequence_reorder_tdd.rs` ↔ `perimeter_utils.rs`; `flow.rs` ↔ `tests/flow_tdd.rs` (canonical spacing/threshold/error/roundtrip matrix); `segment_path_preserves_requested_endpoints` fold; `point_to_segment_distance_squared_matches` review; `beading_factory.rs` threshold propagation | FIX (merge preserving union of cases) |
| DUP-CORE-strengthen | `bridging_angle_is_deterministic` (independent angle), `flow_correction_stays_positive_for_vertical_input` (finite fallback), `triangle_intersect.rs` crossing endpoints, `polygon_ops_tdd.rs` boolean geometry distinction, `wider_bead_spacing_is_larger_than_canonical` oracle review | FIX |
| RETIRE | `clip_operation_variants_are_distinct` (`polygon_ops.rs`), `slice_closing_radius_zero_is_noop` (`triangle_mesh_slicer_tdd.rs`), `flow.rs` inline-vs-test consolidation rows | FIX (earn-their-keep each) |
| PAINT | `paint_segmentation/mod.rs` 3 vacuous drivers; `voronoi_prune.rs` `prune_one_arc_preserves_border_nodes`; `voronoi_graph.rs` `from_colored_lines_twin_propagation_is_question_mark`; dependency probes (`vertex_color_get_set_round_trip`, `edge_is_primary_callable`, `boostvoronoi_supports_line_segment_sites`) | FIX (probes: KEEP-review) |
| BRITTLE | timing gates: `mesh_analysis.rs` `compute_xy_footprint_is_fast_for_thousands_of_disjoint_facets`, `overhang_annotation.rs` `annotate_overhangs_is_fast_for_many_stacked_layers`, `algo_prepass_slice_tdd.rs` `prepass_slice_caches_bottom_surface_footprint_across_layers` | KEEP-review (move to benchmark or deterministic accounting; do not drop a perf guard without replacement) |
| CROSS | SDK simplify/offset/raycast/bounds wrappers vs core (KEEP distinct implementations) | KEEP-review |
| PARITY | additive strengthening (beding side table radius boundary, transitions perpendicular foot, rib-split geometry, node distances, dumbbell topology, odd-cap boundary, junction reachability, module fallback, postprocess order divergence fixture) | FIX (additive; never remove exact pins) |

### 5.2 Wave: slicer-ir

| ID | Item | Disposition |
|---|---|---|
| RETIRE | `test_infill_type`, `slice_ir_schema_version_is_one_one_zero`, review `test_types_ids` compiled uses (`ir_tests.rs`); `flat_layer_contract_remains_unchanged` (`ir_validation_tdd.rs`) | FIX |
| SCHED/IR | schema-pin consolidation (`schema_version_is_current`, `slice_ir_schema_version_is_4_9`, `bridge_detector_schema_versions_are_constant_sourced`); `material_boundary_widening_tdd.rs` roundtrip vs segments; `paint_value_hash_tdd.rs` consistency; `slice_ir.rs` `get_abs_value_*`/`get_float_on_*` parameterization; `fill_holder_cli_binding_tdd.rs` short-name vs CLI binding | FIX |
| SCHED | `entity_id_invariants_tdd.rs` merge monotonic+collision (preserve `assert_not_impl_any!`), repair `unique_per_layer_and_resolvable` | FIX |

### 5.3 Wave: slicer-model-io

| ID | Item | Disposition |
|---|---|---|
| DUP-MODEL | `world_z_canonical_surface_tdd.rs` ↔ `loader.rs` inline twins; `threemf_project_settings_extraction_tdd.rs` fixture-skippable duplicate; writer roundtrip consolidation; `paint_studio_output_tdd.rs` strengthening | FIX |
| PAINT | `model_loader_tdd.rs` `support_enforcer_and_multi_layer_paint_from_real_3mf_fixture_documented_gap`: retire-or-implement, intent must move to a durable tracker | FIX |
| RETIRE | `pipeline_config_accepts_mesh_ir` (verify compile witness first) | KEEP-review |
| WORLD-Z | locate `identity_object_at_z_zero_passes` / `object_above_floor_is_valid` / `large_negative_z_translation_is_rejected` successors (file absent); re-derive floor policy vs `docs/08_coordinate_system.md` | FIX (locate-first) |

### 5.4 Wave: slicer-gcode (+ DUP-GCODE)

| ID | Item | Disposition |
|---|---|---|
| DUP-GCODE | `gcode_relative_extrusion_tdd.rs` rejects→positive pairs; `gcode_flavor_dialect_tdd.rs` `default_is_marlin`; `finalization_aware_travel_tdd.rs` wipe-tower order; `m73.rs` density fallback; `thumbnail_formats_tdd.rs` tag/framing | FIX |
| EMISSION | `gcode_feedrate_emission_tdd.rs` `rejects_only_retract_speed` / `rejects_stale_f_window`: drive the real emitter or shared oracle + corruption negative control | FIX |
| §2 twin | remove `emit.rs` duplicate of `base_interface_role_maps_to_support_interface_marker` (crate-root owner in `lib.rs` retained, `--exact` acceptance comment preserved); review `default_gcode_emitter_stores_slicer_version` | FIX |

### 5.5 Wave: slicer-helpers

| ID | Item | Disposition |
|---|---|---|
| RETIRE | `smoke_named_mesh_construction`, `smoke_step_warning_variants` (`src/lib.rs`); trim `smoke_all_types_accessible` self-equality; `decimate.rs` `dp_zero_tolerance_is_identity` + `dp_non_positive_tolerance_is_identity` merge | FIX |
| DUP | `decimate_conflict_config_error` (tests) vs `build_errors_when_both_targets_set` (lib) — keep library rejection + separate CLI conflict coverage | FIX |

### 5.6 Wave: slicer-schema (+ FRESH-adjacent stage table)

| ID | Item | Disposition |
|---|---|---|
| BRITTLE | `stage_table_has_one_entry_per_routed_export` (`src/lib.rs`): keep ABI/export contract, add coverage/uniqueness derivation | FIX |

### 5.7 Wave: slicer-macros

| ID | Item | Disposition |
|---|---|---|
| MACRO | `module_test_tdd.rs` policy assertions → real rejected-input compile tests; repair `test_14_state_isolation`; real panic-hook evidence for `test_06*`; review decorative fixtures; `variant_chain_boundary_tdd.rs` `custom_variant_chain_is_skipped_without_panicking` → correct production boundary (resolve §2 direction first); `finalization_mutation_roundtrip_tdd.rs` `drain_back_forwards_merge_ops` source-grep replacement; `binding_surface_tdd.rs` determinism trim (preserve export-name pin), associated-const review | FIX |
| BRITTLE | `all_worlds_glue_tdd.rs` / `postpass_text_glue_tdd.rs` migration guards (preserve all-world delegation/typed-config/WIT/registration/flat-vertex/placeholder-shim exclusion; strengthen `macro_inline_wit_configures_typed_config_view_resource`) | KEEP-review |

### 5.8 Wave: slicer-sdk (21 gated targets → self dev-dep `test` feature)

| ID | Item | Disposition |
|---|---|---|
| SDK | view-contract groupings (`layer_module_tdd.rs` 12–22), constructor-vs-catchup pairs (`prepass_module_tdd.rs`), payload conversion (`postpass_module_tdd.rs`), `finalization_module_tdd.rs` accessors, `finalization_builder_tdd.rs` merge (preserve `speed_profiles.is_empty()` distinction), tool-change consolidation, config-view builder table, view-builder settables incl. last-write-wins, perimeter builder both IDs, argument-threading reviews | FIX (never drop a covered field or input variant) |
| RETIRE | `test_support_fixture_bases_tdd.rs` FRU-overridden-field assertions; `test_support_output_capture_tdd.rs` debug_impl trio (keep capture/reset/drain + Default witness); `test_support_print_entity_tdd.rs` namespace-distinct (preserve export witness) | FIX |
| §2 | `_a_first_install_leaves_mesh_source_dirty` retire, `_b_second_test_sees_cleared_state_after_reset` keep | FIX |
| Prelude | preserve `test_07/test_30/test_15/test_15b/test_14/test_14b` prelude witnesses; review `test_32_multiple_implementations_coexist`, `smoke.rs` `prelude_reexports_are_available`; coordinate-system constant pin | KEEP-review |
| Migration guards | `closure_api_is_fully_removed`, `contour_points_api_is_fully_removed` | KEEP until compile-fail equivalents exist |
| CROSS | host wrappers vs wasm-host simplify: KEEP both | KEEP-review |

### 5.9 Wave: slicer-scheduler

| ID | Item | Disposition |
|---|---|---|
| SCHED | `manifest.rs` builder parameterization; `execution_plan.rs` support_type family (retain unknown fallback + candidates-vs-selection distinction); `stage_canon_seam_support_tdd.rs` parameterize; `stage_order_tdd.rs` rename→ordering assertion; `stage_order.rs` coverage/uniqueness derivation; `execution_plan_tdd.rs` boundary merge; `config_bounds_enforcement_tdd.rs` two-route retention; `validation.rs` fold; `dag_cli.rs` merge | FIX |
| BRITTLE | `manifest_ingestion_tdd.rs` roster → derived discovery + fixture classification; `config_resolution_tdd.rs` explicit-config; `module_manifest_tdd.rs` arc tolerance (verify canonical before loosening); `execution_plan_tdd.rs` error-display word-disjunction review | FIX / KEEP-review |

### 5.10 Wave: slicer-wasm-host

| ID | Item | Disposition |
|---|---|---|
| REG (travels here) | retire 4 forwarding wrappers in `tests/contract/main.rs` (owners in their own files; preserve bodies; fix `--exact` filters) | FIX |
| §2 | typed-config boundary batch KEEP (verified); role-twins in `host.rs` merge (`layer_role_tests` / `finalization_impls` twins), retain all builtin tags | FIX |
| BRITTLE | instance/engine tests trims (`engine_creates_successfully` Debug proxy, `host_state_preserves_module_id` review); keep structured error/compile/propagation coverage; edge-case empty/missing/ownership probes KEEP-review; `production_classic_perimeters_instantiates_with_layer_linker` add dispatch evidence | FIX / KEEP-review |
| CROSS | clip trio ↔ `polygon_ops.rs` (verify vertex assertions' geometric validity; prefer area/bounds/shape); `cross_family_body_overlap` REVIEW (different object scopes); foreign-language probe KEEP as opt-in tooling | KEEP-review |
| ACCOUNTING | `wasm_instance_pool_tdd.rs` serialized-pools synchronization | FIX |

### 5.11 Wave: slicer-runtime (heaviest; REG + FRESH + RAY + WORLD-Z + PRECEDENCE + SUPPORT + EMISSION + DISPATCH + DUP-RUNTIME + ACCOUNTING + macro-CLI-adjacent items)

| ID | Item | Disposition |
|---|---|---|
| REG | `support_family_routing` registration merge (check packet/CI/script consumers first); discovery before/after capture | FIX |
| FRESH | `guest_fixture_freshness_tdd.rs`: replace mtime checks with the xtask exit-contract authority or retire once the gated entry point owns it; retire obsolete-script path; replace substring checks; update remediation messages; preserve `all_guest_component_files_exist` / `guest_components_are_valid_wasm_components` | FIX |
| RAY | `macro_mesh_raycast_z_down_tdd.rs`: repair or map each scenario to real-mesh owners; require hits; transformed-fixture world-space-only acceptance; miss contract; boundary witness; scenario-to-survivor map before deletion | FIX |
| WORLD-Z | `translated_object_z_floor_tdd.rs`, `transformed_model_world_z_tdd.rs`, `multi_object_transform_world_z_tdd.rs`: drive the real planner; independent Z bounds; preserve identity/translation/multi-object cases; re-check below-floor policy | FIX |
| PRECEDENCE | `acceptance_gate_gaps_tdd.rs` production resolver; `scenario_traces_tdd.rs` real planning + region mapping | FIX |
| SUPPORT | `support_invariants_wedge_tdd.rs` nonempty populations + named-field checks; `live_layer_support_tdd.rs` real disable/blocker decisions; `support_disabled_no_output.rs` absence-with-evidence; `support_geometry_slice_consumption_tdd.rs` bracket identity | FIX |
| EMISSION | `cube_painted_overrides_e2e_tdd.rs` semantic-effect comparison; seam-plan vs emitted start; `required_event_set_is_present_for_a_minimal_run` from real events; `medial_axis_err_produces_warn_log` real failure; `e2e_with_layers`/`e2e_output_to_file` (pnp-cli file, travels here per primary-crate rule? **No — pnp-cli wave**) | FIX (CLI rows deferred) |
| DISPATCH | duplicate-key reach; non-vacuous prepass commits; pathopt ordered/identity inspection; per-region shape; native parity content; `dag_validation_tdd.rs` injected-fallback removal + literal inventory strengthen; `path_ordering_tdd.rs` reconciliation; `runtime_wiring_tdd.rs` tier-shape evidence; `layer_slice_tdd.rs` missing-fixture pass | FIX |
| DUP-RUNTIME | the §5 merge inventory (dispatch_* pairs, config-view rows, identity trio, lightning views, version pin, cube clusters, executor pairs, diagnostic roundtrip, gcode header/skirt rows, `painted_3mf_fixture_is_committed` fold, default-slice cluster, 3MF cluster) | FIX (case-matrix preserving) |
| ACCOUNTING | `allocator.rs` LIFO/attribution; `progress_instrumentation.rs` timing; `slicer_report_html_tdd.rs` duration vs stopwatch | FIX |
| BRITTLE | `no_linker_module_degraded_raw_output` re-derivation; `run_slice_against_wedge_returns_nonempty_gcode` stale-grep removal; four protected pending-contract tests (provenance check before touching) | FIX / KEEP-review |
| RETIRE | `slice_run_options_default_tdd.rs` FRU row; `layer_executor.rs` self-equality; `instrumentation.rs` noop; `slice_end_to_end_tdd.rs` `no_un_routed_prepass_modules_remain`; `paint_region_transport_widening_tdd.rs` docs-task grep | FIX |
| REVIEW | progress-event constructor matrix; `region_map_cap_exceeded_named_contributor`; `region_key_hash_and_eq...` precise claim; `pnp_cli_freshness_tdd` helper tests; `native_adapter_tdd` family coverage; `illegal_label_rejected` parser witness; wasm engine rows; empty-view defaults; IR sentinel semantics; CLI smoke rows; macro helper-only cases; `missing_fixture_returns_error` | KEEP-review (earn-their-keep) |

### 5.12 Wave: pnp-cli (and final wave)

| ID | Item | Disposition |
|---|---|---|
| EMISSION | `e2e_integration_tdd.rs` `e2e_with_layers` / `e2e_output_to_file` production-entry-point assertions | FIX |
| BRITTLE | `visual_debug_typed_tap_capture_tdd.rs` brace counting → structured evidence (read `docs/19_visual_debug.md` first); `module_search_path_tdd.rs` controlled paths; `support_preview_tdd.rs` explicit assumptions; `integrated_provenance_tdd.rs` scope review | FIX / KEEP-review |
| CROSS | `e2e_model_load_error` merge-or-strengthen; renderer/bundle determinism KEEP; AC/N1/N2 boundary keep-per-boundary | FIX / KEEP-review |
| DUP-MACRO-CLI-HELPERS | `module_new.rs` template-vs-compiled distinction; `helpers_cmd.rs` parameterize | FIX |
| RETIRE | `visual_debug_intermediate_renderer_tdd.rs` final alias comparison removal | FIX |
| FINAL WAVE | PARITY additive strengthening (audit §7 table; Arachne fixtures/oracles; never weaken exact pins); enforce-mode promotion (`TEST_QUALITY_ENFORCED` → true; preflight-blocking; `cargo xtask test --summary --workspace` acceptance via subagent FACT protocol); census reconciliation + ledger closure | FIX |

## 6. Verification command patterns (per crate wave)

Baseline (from §2 census + `Cargo.toml` stanzas; re-derive per wave):

```bash
set -o pipefail
mkdir -p target
# runtime buckets
cargo test -p slicer-runtime --test <bucket> -- TEST_FILTER --nocapture 2>&1 | tee target/test-output.log
# feature-gated crates — feature-correct invocations ONLY:
cargo test -p slicer-core --features host-algos --test flow_tdd 2>&1 | tee target/test-output.log
cargo test -p slicer-sdk --features test --test finalization_builder_tdd 2>&1 | tee target/test-output.log
cargo test -p pnp-cli --features integrated-classic-perimeters --test integrated_provenance_tdd 2>&1 | tee target/test-output.log
# scheduler buckets are scheduler_unit / scheduler_contract / scheduler_integration
```

Registration/filter verification uses `-- --list` on the same target; a
zero-match `--exact` run is failure, not success. Never re-run to see more
output — read the log. Gate commands: §4 list. Whole-suite runs (only at
program close) go through `cargo xtask test --summary --workspace` dispatched
to a subagent returning `FACT pass/fail`.

## 7. Ledger (progress record; rows store re-derivable facts, never frozen counts)

| Wave | State | Retired/changed symbols | Surviving/new coverage | Validation | Remaining gap |
|---|---|---|---|---|---|
| 0 | done | guest lockfiles re-synced (43), 47 guests rebuilt | `cargo xtask build-guests --check` exit 0 | `cargo xtask build-guests --check` | none (freshness) |
| 0 | done | — | discovery census manifest | `cargo metadata` + Cargo.toml stanza parse | committed at `docs/specs/test-quality-remediation-census.json` |
| A | done (A1–A9) | new `xtask/src/check_test_quality.rs`; preflight hook in `xtask/src/test.rs`; USAGE in `xtask/src/main.rs`; census committed at `docs/specs/test-quality-remediation-census.json` | 11 gate self-tests; report-mode findings = the 12 audit-confirmed patterns above | `cargo test -p xtask` 143/143; clippy `-D warnings` clean; `cargo check --workspace --all-targets` clean; `cargo xtask test --summary --workspace` **VERDICT: PASS** (758 test binaries, 0 failed) | burn down 12 findings per owning crate wave |
| core | authored (rows #1, #3–#14; implementation ledger per packet) — formerly partial (core-beading-threshold-review, core-strengthen, core-retire, core-paint, core-brittle, core-cross, core-parity) | `core-flow-consolidation`; deleted the inline `tests` module and `#[test]` registrations in `crates/slicer-core/src/flow.rs`; consolidated survivors in `crates/slicer-core/tests/flow_tdd.rs` (`flow_tdd`); `core-bridge-dup-merge`: `fully_supported_candidate_rejected_zero_bridge_area` merged into the identical survivor `solid_underneath_span_produces_no_bridge_area`; surviving test home `bridge_false_site_gating_tdd`; `core-region-mapping-dup-merges`: `region_mapping_enumerate_chains` and `region_mapping_cross_product_entry_count` absorbed by `region_mapping_two_semantics_produces_cross_product_cardinality` in `algo_region_mapping_tdd`; `core-support-dup-merges`: changed support overhang and support geometry cases `coplanar_step_does_not_hide_the_contact`, `overhang_is_detected_once_at_the_step_layer`, `support_geometry_emits_for_2_layer_fixture`, and `build_emit_schedule_two_objects_per_object_semantics`; `core-wall-sequence-dup-merges`: absorbed inline twins `inner_outer_is_canonical_no_reorder`, `outer_inner_reverses`, `inner_outer_inner_sandwich`; migrated `inner_outer_inner_with_two_walls_swaps_outer_and_first_inner`; `core-geometry-dup-review`: deleted inline `segment_path_preserves_requested_endpoints` (folded into the six-case roster survivor `segment_path_never_emits_segments_longer_than_requested_limit_for_known_cases`) and absorbed inline `closest_point_on_segment_midpoint` into `point_to_segment_distance_squared_matches`  ; core-beading-threshold-review: KEEP; all three threshold tests kept, not merged or deleted; contrasting case is additive; core-strengthen: strengthened five named weak-oracle cases: `bridging_angle_is_deterministic`, `flow_correction_stays_positive_for_vertical_input`, `triangle_crossing_two_edges`, `triangle_crossing_one_edge_vertex_on_plane`, `boolean_ops_produce_expected_presence_for_overlapping_squares`; wider-bead oracle remains owned by `core-flow-consolidation`; core-retire: retired `clip_operation_variants_are_distinct` and `slice_closing_radius_zero_is_noop`; re-homed replacement `prepass_slice_closing_radius_gate_applies_only_when_positive`; core-paint: strengthened `driver_v2_empty_mesh_returns_input_slice_ir`, `driver_v2_no_paint_data_short_circuits`, and `driver_v2_empty_region_map_short_circuits` with nonempty-input guards and unchanged-path equality; replaced the no-panic ending of `prune_one_arc_preserves_border_nodes` with exact `deleted == true` plus empty-`arc_indices` pins; strengthened `from_colored_lines_twin_propagation_is_question_mark` with a nonempty diagram and added `from_colored_lines_invalid_input_returns_err_without_panic` pinning `Err(MmuGraphError::CoordinateOverflow(2147483648))`; probes closed with `vertex_color_get_set_round_trip` and `edge_is_primary_callable` retained and `boostvoronoi_supports_line_segment_sites` kept as a waived compile witness; no test renamed and no production code changed; core-brittle: KEEP-review of the three timing guards; all three retained with exact rationale markers (118s Benchy incremental-union regression → compute_xy_footprint_is_fast_for_thousands_of_disjoint_facets; O(layers) sweep → annotate_overhangs_is_fast_for_many_stacked_layers; ~28s per-layer footprint recomputation → prepass_slice_caches_bottom_surface_footprint_across_layers); thresholds from_secs(3), from_secs(1), and cached_elapsed * 3 < uncached_elapsed * 2 unchanged; criterion-bench migration (benches/polygon_ops.rs) evaluated and rejected (different surface, non-failing harness, no gate runs cargo bench); deterministic call-count accounting rejected (would require production instrumentation, out of test-only scope); no test renamed, added, or removed and no production code changed; core-cross: KEEP-review of the SDK/core offset, simplify, and raycast/bounds wrapper families; no test retired, renamed, or re-homed and no production code changed. Reviewed/kept SDK wrapper tests (crates/slicer-sdk/tests/host_wrappers_tdd.rs): raycast_and_normal_route_through_installed_mesh_source, raycast_returns_none_without_source_documented_signal, object_bounds_returns_host_unavailable_without_source, offset_polygons_shrinks_and_grows, simplify_polygon_drops_collinear_vertices, simplify_polygon_short_input_returned_as_is. Reviewed/kept SDK batch wrapper tests (crates/slicer-sdk/src/host_batch.rs): batch_offset_keeps_results_aligned_with_inputs, batch_forms_agree_with_the_singular_forms. New delegate-contract test added: `offset_polygons_with_miter_limit_clamps_sharp_miter_corners`, the sole cover of the Some(miter_limit) delegation arm to `slicer_core::polygon_ops::offset_with_miter_limit`. Reviewed/kept core counterparts: bounds_match_unit_cube_vertex_extrema, positive_z_raycast_from_below_hits_cube_bottom_face_first, raycast_all_hits_returns_sorted_entry_and_exit_intersections (crates/slicer-core/tests/aabb_tree_tdd.rs), offset_round_trip_preserves_hole_nesting, expolygons_simplify_preserves_square (crates/slicer-core/src/polygon_ops.rs `mod tests`). Each retained test carries an earn-their-keep `KEEP-review (core-cross)` marker naming its thin-delegate or distinct-implementation conclusion. SDK offset wrappers are NOT distinct implementations (thin delegates to core `polygon_ops::offset`), so no duplicate-implementation claim is made and no wrapper-vs-core equality pin was added (self-referential oracle); SDK `simplify_polygon` (inline collinear drop) vs core `expolygons_simplify` (RDP) and the SDK MeshSource raycast/bounds route vs core `AabbTree` are genuinely distinct and both sides are retained. ; the parity packet is additive-only: no symbol was retired, renamed, or re-homed by it, and its only change to pre-existing test code is the replacement of the placeholder line `let _ = max_deviation_x; // placeholder for the tighter test below` in `crates/slicer-core/tests/arachne_construction_insert_node_rib_split.rs` (`apply_transitions_split_position_coincides_on_both_sides`) with a real assertion. | `flow_tdd`: canonical and wider-bead spacing oracle; `width_below_layer_height_still_has_positive_spacing`; `spacing_errors_at_the_canonical_threshold`; zero/negative-width, actionable-error, round-trip, monotonicity, and flow-to-width survivors; bridge ratio/factor/degenerate-fallback cases; role-width precedence and fallback matrices; `unsupported_span_retains_bridge_area`; `ungated_candidates_cannot_silently_return`; `existing_empty_lower_layer_retains_bridge_area`; `region_mapping_two_semantics_produces_cross_product_cardinality` exact cardinality and six-chain coverage; `region_mapping_chains_ordered_by_aggregated_region_split_canonical_order` canonical-order witness; surviving support overhang/support geometry coverage: `overhang_is_detected_once_at_the_step_layer`, `emits_for_2_layer_fixture`, `build_emit_schedule_two_objects_per_object_semantics`, and `empty_plan_produces_empty_support`; `wall_sequence_reorder_tdd` (ungated): `inner_outer_canonical_order`, `outer_inner_reversed_order`, `inner_outer_inner_sandwich_order` with loop-type plus per-slot identity assertions; `inner_outer_inner_with_two_walls_swaps_outer_and_first_inner` N==2 sandwich; `empty_walls_is_noop`; `single_wall_unchanged_for_all_modes`; `geometry_helpers_tdd`: six-case segment_path union including the preserved `(2.0, 0.75)` endpoint tuple with exact unit-equality endpoint witnesses and per-chord cap/non-degeneracy asserts; consolidated `point_to_segment_distance_squared_matches`: dual-API wrapper+delegate calls with two independent `25_000_000.0_f64` oracles plus projection and wrapper-delegate `assert_eq!` witnesses  ; core-beading-threshold-review: beading_factory_passes_split_middle_thresholds; beading_factory_threshold_propagates_through_full_stack; beading_factory_threshold_clamp_bounds_are_canonical; retained default-width .99/.99 case plus additive 3000/5000/4000 case asserting split 0.20 and add 0.75; core-strengthen: `bridging_angle_is_deterministic` pins finite 90.0 degrees; `flow_correction_stays_positive_for_vertical_input` pins finite exactly 1.0; `triangle_crossing_two_edges` pins unordered Point2::from_mm(5.0,0.0) and Point2::from_mm(2.5,5.0); `triangle_crossing_one_edge_vertex_on_plane` pins unordered Point2::from_mm(0.0,0.0) and Point2::from_mm(7.5,5.0); `boolean_ops_produce_expected_presence_for_overlapping_squares` pins union area 15_000_000_000 bounds (0,0)-(15,10) mm components=1, intersection area 5_000_000_000 bounds (5,0)-(10,10) components=1, difference area 5_000_000_000 bounds (0,0)-(5,10) components=1, xor area 10_000_000_000 bounds (0,0)-(15,10) components=2, plus `shape_signature` pairwise distinctness; core-retire: re-homed replacement `prepass_slice_closing_radius_gate_applies_only_when_positive` to `crates/slicer-core/tests/algo_prepass_slice_tdd.rs`; retained `slice_closing_radius_fuses_gap_within_two_r`; function-count deltas: `crates/slicer-core/src/polygon_ops.rs` 21->20, `crates/slicer-core/tests/triangle_mesh_slicer_tdd.rs` 12->11, `crates/slicer-core/tests/algo_prepass_slice_tdd.rs` 6->7; core-paint: `driver_v2_empty_mesh_returns_input_slice_ir`, `driver_v2_no_paint_data_short_circuits` and `driver_v2_empty_region_map_short_circuits` pin nonempty inputs plus `polygons`/len/region-count equality; `prune_one_arc_preserves_border_nodes` pins `deleted == true`, both endpoints empty `arc_indices`, and node survival; `from_colored_lines_twin_propagation_is_question_mark` pins the valid-input `Ok` (`is_ok()`) with a nonempty-diagram witness, paired with `from_colored_lines_invalid_input_returns_err_without_panic`, which pins the exact typed `CoordinateOverflow(2147483648)` an `is_err`-swallowing or panicking implementation would fail to produce.; probe oracles retained: `vertex_color_get_set_round_trip` pins a `42`/`0` colour round-trip with original-diagram isolation; `edge_is_primary_callable` pins the `is_primary` edge witness; `boostvoronoi_supports_line_segment_sites` is a waived compile witness; core-brittle survivors: compute_xy_footprint_is_fast_for_thousands_of_disjoint_facets keeps FACET_COUNT: usize = 1200 with a live assert_eq!(footprint.len(), FACET_COUNT) and the from_secs(3) guard; annotate_overhangs_is_fast_for_many_stacked_layers keeps CUBE_COUNT: usize = 1200 with a live assert!(result.is_empty()) and the from_secs(1) guard; prepass_slice_caches_bottom_surface_footprint_across_layers keeps the live cached_elapsed * 3 < uncached_elapsed * 2 ratio guard on 800-facet, 20-layer inputs (self-normalizing 1.5x minimum vs ~3.5x debug / ~2.3x release); core-cross survivors: raycast_and_normal_route_through_installed_mesh_source; raycast_returns_none_without_source_documented_signal; object_bounds_returns_host_unavailable_without_source; offset_polygons_shrinks_and_grows; offset_polygons_with_miter_limit_clamps_sharp_miter_corners; simplify_polygon_drops_collinear_vertices; simplify_polygon_short_input_returned_as_is; batch_offset_keeps_results_aligned_with_inputs; batch_forms_agree_with_the_singular_forms; bounds_match_unit_cube_vertex_extrema; positive_z_raycast_from_below_hits_cube_bottom_face_first; raycast_all_hits_returns_sorted_entry_and_exit_intersections; offset_round_trip_preserves_hole_nesting; expolygons_simplify_preserves_square; each retained test carries a `KEEP-review (core-cross)` marker naming its regression input; the new miter-limit test pins `assert_ne` on the `+1.0` outward clamped-vs-default contour and a strict point-count increase, with the `1.2` limit the only value that clamps below the `1/sin(45deg)` approx 1.414 corner ratio (core default `2.0` does not clamp), and the live anchored `assert_ne!` is the load-bearing assertion. ; core-parity packet (additive-only; ten new `#[test]` functions across nine files, nothing retired): `get_nearest_beding_includes_vertex_at_exact_radius_boundary` (vertex at the exact `1000`-unit radius boundary, `edge_len <= radius_units` inclusion, plus the `999.5` just-outside and `0.0` zero-radius probes; oracle `exact_radius_boundary`); `apply_transitions_diagonal_source_mid_r_and_foot_sentinels` (diagonal source, shared mid node pinned to `mid_r == 750_000.0` units, twin-crossing foot sentinels `distance_to_boundary == 0.0` / `bead_count == None`, oracle `mid_r`); `apply_transitions_split_topology_exact_counts_and_cross_twin_patch` (exact `3`-vertex / `6`-edge split topology, `4` `EXTRA_VD` ribs in `2` pairs plus `2` `NORMAL` fragments, cross-twin links intact, oracle `cross_twin`); `f5_invariant_node_distances_match_rib_geometry_and_boundary` (L-shape `93` valid `EXTRA_VD` rib pairs, `95` total, `2` dangling stubs; per-vertex `distance_to_boundary` pins); `dumbbell_wide_gap_not_dissolved_pins_exact_ring_topology` (`1.5mm` `> 0.4` `max_dist` gap pinned to the measured `21`-junction closed ring, oracle `single_closed_ring`); `dumbbell_narrow_gap_dissolves_to_single_closed_ring` (`0.3` mm gap dissolves to one closed `13`-junction ring); `limited_inserts_single_centre_sentinel_at_cap_boundary` (at-cap odd case `24000.0` / `6`, oracle `centre_sentinel`, single centre sentinel at index `3`); `chain_junctions_land_at_documented_interpolated_positions` (chain reachability at measured `1.25mm` / `8.75mm`, oracle `1.25mm` and `8.75mm`); `arachne_params_absent_keys_fall_back_to_defaults_per_key` (empty `ConfigView`, per-key fallback; default `initial_layer_min_bead_width == 0.34`, oracle `0.34`); `canonical_remove_small_first_keeps_line_simplify_first_drops_it` (canonical order keeps, swapped order drops; oracle `remove_small`). Oracle tokens also include `unwrap_or`. THREE MEASURED DIVERGENCES this packet found and deliberately pinned as measured truth with in-file divergence comments (test-only; no production change was made for any of them): (a) F3 junction reachability: on the `make_f3_target_graph` fixture the emitted chain's three junctions are x = `1.25`, `1.25`, `8.75` mm, i.e. e0's junction is emitted twice and the shared middle vertex v1's junction is never reached, contradicting the file's documented interpolation claim (`t = 0.75`, expected merge near `5` mm); (b) F5 node distances: of `95` `EXTRA_VD` rib pairs, `93` have valid endpoints and `2` are dangling non-reciprocal stubs; all `93` valid pairs match the perpendicular-to-infinite-source-line definition, and `2` pairs carry a `1.0524414244282525`-unit quantization delta versus an integer-coordinate Euclidean endpoint oracle (implementation is self-consistent under the correct definition); (c) dumbbell topology: the `1.5` mm (`> 0.4` mm `max_dist`) wide gap measures a single closed inset-0 ring with `21` junctions, not the fragmented outer wall the canonical not-dissolved claim predicts; the `0.3` mm narrow gap measures one closed ring with `13` junctions.  | cargo test -p slicer-core --features host-algos --test geometry_helpers_tdd (AC-2/AC-4); `cargo test -p slicer-core --features host-algos --test bridge_false_site_gating_tdd` PASS (five named tests); `cargo test -p slicer-core --features host-algos --test flow_tdd -- --nocapture` PASS (`target/packet01-ac-1.log`, `target/packet01-ac-2.log`, `target/packet01-ac-3.log`, `target/packet01-ac-4.log`, `target/packet01-ac-5.log`, `target/packet01-ac-6.log`, `target/packet01-ac-N1.log`, `target/packet01-flow-verification.log`); `cargo build --workspace` PASS (`target/packet01-build.log`); `cargo check --workspace --all-targets` PASS (`target/packet01-check.log`); `cargo clippy --workspace --all-targets -- -D warnings` PASS (`target/packet01-clippy.log`); `cargo xtask check-literals` PASS (`target/packet01-check-literals.log`); `cargo xtask check-test-quality --report crates/slicer-core/src/flow.rs crates/slicer-core/tests/flow_tdd.rs` PASS (`target/packet01-quality-gate.log`); region-mapping `cargo test`, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo xtask check-literals`, and `check-test-quality` validations recorded; support overhang/support geometry `cargo test` PASS (feature-correct 18-test and 3-test targets); `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report` PASS; wall sequence (ungated): `cargo test -p slicer-core --test wall_sequence_reorder_tdd` PASS (6-test target); `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report` PASS  ; core-beading-threshold-review: `cargo test -p slicer-core --features host-algos --test beading_factory`; full beading_factory target 8 passed, 0 failed; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask check-literals`; `cargo xtask check-test-quality --report`; `cargo test -p slicer-core --features host-algos --test polygon_ops_tdd -- --exact boolean_ops_produce_expected_presence_for_overlapping_squares`; core-retire validation: `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd -- --exact prepass_slice_closing_radius_gate_applies_only_when_positive`; core-paint: `cargo test -p slicer-core --features host-algos --lib prune_one_arc_preserves_border_nodes` PASS; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report crates/slicer-core/src/algos/paint_segmentation/` PASS; core-brittle validation: `cargo test -p slicer-core --features host-algos --lib compute_xy_footprint_is_fast_for_thousands_of_disjoint_facets` PASS; `cargo test -p slicer-core --features host-algos --lib annotate_overhangs_is_fast_for_many_stacked_layers` PASS; `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd -- --exact prepass_slice_caches_bottom_surface_footprint_across_layers` PASS; core-cross validation: `cargo test -p slicer-sdk --features test --test host_wrappers_tdd -- offset_polygons_with_miter_limit_clamps_sharp_miter_corners` PASS; `cargo test -p slicer-sdk --features test --lib batch_offset_keeps_results_aligned_with_inputs` PASS; `cargo test -p slicer-sdk --features test --lib batch_forms_agree_with_the_singular_forms` PASS; `cargo test -p slicer-sdk --features test --test host_wrappers_tdd -- simplify_polygon` PASS (2 tests); `cargo test -p slicer-sdk --features test --test host_wrappers_tdd -- raycast` PASS (2 tests); `cargo test -p slicer-sdk --features test --test host_wrappers_tdd -- object_bounds` PASS; `cargo test -p slicer-core --features host-algos --test aabb_tree_tdd` PASS (6 tests); `cargo test -p slicer-core --features host-algos --lib offset_round_trip_preserves_hole_nesting` PASS; `cargo test -p slicer-core --features host-algos --lib expolygons_simplify_preserves_square` PASS; bare-run twelve-test roster witness (self dev-dependency satisfies the `test` feature; no cargo rejection is available) and zero-match-filter `0 passed` non-vacuity control; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report` PASS; `cargo xtask build-guests --check` PASS. core-parity packet validation: `cargo test -p slicer-core --features host-algos --test arachne_postprocess_order` PASS (representative; all ten new tests run individually with the exact filter and pass); `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask check-literals`; `cargo xtask check-test-quality --report` (all five required gate tokens recorded; each new test executed green with `--features host-algos`).  | core wave partial: this packet closed the two §5.1 DUP-CORE geometry items; remaining core-wave items stay open: beading (row #8), strengthen, retire, paint, brittle, cross, parity ; core-beading-threshold-review (superseding the row #8 mention above): beading (row #8) is covered by this packet; core-strengthen remains open; core-strengthen (this packet): the five named weak-oracle cases now carry independent analytic or numeric oracles; remaining core-wave gap: census-target-scope; parity-packet measured divergences (test-only baselines, no production change; tracked open): F3 junction reachability — the emitted 3-junction chain on the make_f3_target_graph fixture is x = 1.25, 1.25, 8.75 mm, so e0's junction is emitted twice and the shared middle vertex's junction is never reached (contradicts the file's documented t = 0.75 interpolation); F5 node distances — 2 of 95 EXTRA_VD rib pairs are dangling non-reciprocal stubs and 2 pairs carry a 1.0524414244282525-unit quantization delta versus an integer-coordinate Euclidean endpoint oracle (the implementation matches the perpendicular-to-infinite-source-line definition); dumbbell topology — the 1.5 mm wide gap (pad bead counts 7 vs 8, differ by exactly 1, so canonical's strict < 0.4 mm dissolution rule does NOT apply) measures a single closed inset-0 ring with 21 junctions instead of the fragmented outer wall |
| ir | done | `test-quality-remediation_15_ir` (test-only): retired `tests::test_infill_type`, `slice_ir_schema_version_is_one_one_zero`, `slice_ir_schema_version_is_4_10`, `schema_version_is_current`, `exterior_surface_and_interior_unchanged`, `flat_layer_contract_remains_unchanged`, `fill_holder_short_name_is_accepted`; merged `three_transition_polygon_carries_three_segments`, `new_material_boundary_roundtrips`, `empty_segments_is_valid` into `material_boundary_segments_roundtrip_postcard`; merged `id_gen_no_collision_under_contention` into `id_gen_is_strictly_monotonic`; replaced the `paint_value_hash_*` tests with `paint_value_eq_is_bitwise_and_hash_agrees` and `paint_value_distinct_variants_are_unequal`; parameterized `config_value_percent_tests` (`crates/slicer-ir/src/slice_ir.rs`); narrowed `tests::test_types_ids` to a waived `BridgeRegionId`/`OverhangRegionId` compile witness; strengthened `fill_holders_apply_from_cli_string_values`, `unique_per_layer_and_resolvable`, `old_single_tool_shape_deserializes_via_migration`; census `slicer-ir` key gained `property_ir`, `property_ir_contracts`, `region_map_versioned_decode_tdd` | `bridge_detector_schema_versions_are_constant_sourced` is the sole `CURRENT_SLICE_IR_SCHEMA_VERSION` literal pin; `get_abs_value_percent_resolves_against_positive_base`, `get_abs_value_exact_cases`, `get_float_cases`, `get_int_still_reads_int_and_rejects_float`; `tests::test_wall_boundary_type`; `frozen_region_map_3_0_0_fixture_decodes_unchanged_with_absent_extension_default`; `dangling_travel_anchor_rejected`; scheduler `module_id_matches_holder_wave_overhangs`; file-scope `assert_not_impl_any!` on `LayerEntityIdGen`; new `segments`-over-`adjacent_tool` precedence case | `cargo test -p slicer-ir --no-fail-fast` PASS; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-test-quality --report crates/slicer-ir` no findings; `cargo xtask build-guests --check` exit 0; `cargo xtask check-literals` PASS (after separate `..` rest fixes in `sample_2x2_config` and `make_extrusion_entity`) | `property_ir` and `property_ir_contracts` (`property_testing`) not in scope |
| model-io | done | `test-quality-remediation_16_model-io` (test-only): retired the inline `object_world_z_extent_identity_matches_raw_vertices`, `object_world_z_extent_applies_translation`, `object_world_z_extent_zero_matrix_treated_as_identity` (`crates/slicer-model-io/src/loader.rs` `mod tests`); moved `object_world_z_extent_applies_rotation_about_x`, `object_world_z_extent_applies_scale`, `object_world_z_extent_empty_mesh_is_none` to `world_z_canonical_surface_tdd` as `rotation_about_x_collapses_world_z_extent_to_none`, `z_scale_doubles_world_z_extent`, `empty_mesh_has_no_world_z_extent`; retired the inline `read_3mf_project_settings_returns_authored_palette`, `read_3mf_project_settings_extracts_thumbnails_key`, `read_3mf_project_settings_extracts_extruder_colour_independently`; folded `threemf_writer_roundtrip_preserves_triangle_count` and deleted the `threemf_writer_roundtrip_tdd` target; retired `pipeline_config_accepts_mesh_ir` and the ignored `support_enforcer_and_multi_layer_paint_from_real_3mf_fixture_documented_gap`; strengthened `paint_string_accepts_studio_output`; added `paint_string_rejects_corrupted_studio_output`, `paint_split_children_follow_canonical_layout` and `support_enforcer_paint_from_real_3mf_fixture`; turned six silent fixture skips into asserts (`threemf_sidecar_classification_tdd`, `mod_cilindrical_modifier_infill_density_tdd`); deleted the uncalled `object_world_z_extent_from_mesh_and_transform`; fixed two-nibble leaf states (18+) in the TriangleSelector decoder (`paint_extended_states_read_the_second_nibble`, `decode_paint_hex_state_reads_second_extension_nibble`); widened gate rule R3 to logged fixture skips and converted the skips it found in `slicer-runtime`; raised the `paint_color` limit to 32 states and made dominant-state ties deterministic (`load_3mf_paint_color_accepts_up_to_32_states`, `load_3mf_paint_color_rejects_state_33`, `decode_paint_hex_state_breaks_ties_by_lowest_state`); WORLD-Z resolved (no below-floor rejection policy); census `slicer-model-io` key regenerated from `cargo metadata` | `world_z_canonical_surface_tdd` (world-Z union, including `identity_transform_world_z_equals_vertex_z`, `full_vertex_span_covered_by_world_z_extent`, `z_translation_shifts_world_z_extent`, `negative_z_translation_gives_negative_world_z`, `zero_matrix_treated_as_identity_canonical_surface`); exact-value `cube_4color_fixture_extracts_full_palette_thumbnails_and_extruder_colour`, `extract_extruder_colour_independently`, `extracts_thumbnails_key_as_string`; `roundtrip_single_solid_exact` (`tetrahedron` and `flat_triangle` rows); `load_stl_binary_cube`, `load_model_produces_mesh_ir`; `support_enforcer_paint_from_real_3mf_fixture` (real-file arm), `load_3mf_extracts_support_facets` (synthetic multi-layer arm); WORLD-Z successors `bed_placement_tdd`, `printable_height_tdd` | `cargo test -p slicer-model-io --no-fail-fast` | no real exported multi-layer paint 3MF fixture; tracked by the `// GAP:` block in `model_loader_tdd.rs`; no real-file SupportBlocker paint test (synthetic coverage only, `load_3mf_extracts_support_facets`) |
| gcode | done | `test-quality-remediation_17_gcode` (test edits, plus deletion of one uncalled getter): retired `rejects_m82_in_relative_mode`, `rejects_xyzf_drift_across_modes`, `default_is_marlin`, `filament_stats_block_falls_back_to_first_density_for_missing_tools`, `rendered_thumbnail_format_tag_png`, `emit::tests::base_interface_role_maps_to_support_interface_marker`, `emit::tests::default_gcode_emitter_stores_slicer_version`; merged `rejects_m83_or_deltas_in_absolute_mode` into `absolute_mode_when_flag_false`, `rejects_monotonic_e_run` into `e_values_are_per_move_deltas` (strengthened to exact successive differences), `reconciliation_preserves_model_extrusion_entity_order_with_wipe_tower` into `reconciliation_preserves_model_extrusion_entity_order`; rewrote `rejects_only_retract_speed` and `rejects_stale_f_window` to drive `DefaultGCodeEmitter` and apply an F-clearing corruption control (`passes_distinct_feedrate_contract`, `max_moves_without_f`, `clear_move_feedrates`); deleted the `DefaultGCodeEmitter::slicer_version` getter (`crates/slicer-gcode/src/emit.rs`; its only caller was the retired test, the field is kept); census `slicer-gcode` key regenerated from `cargo metadata`; cold-review follow-up (no test added or removed) strengthened `rejects_only_retract_speed` (real retract/unretract speeds), `module_supplied_f_wins` (non-default F), `f_token_within_200_lines` (> 200 Moves), the travel-reconciliation anchors and witnesses (distinct entity ids, exact travel moves), `order_lock_tool_rotation_preserves_block` (lock spanning two tools), `no_reflip_colpic` and `colpic_512_cap_dims` (canonical run-stream oracle), `stealth_q_s_mirrors_p_r` and `xyzf_unchanged_across_modes` (exact line counts), `config_str_roundtrip` (both directions), `serialize_thumbnail_block_single_png_entry_framing` (`encode_base64` RFC 4648 vectors), renamed `brim_geometry_changes_first_model_travel_transition` to `skirt_geometry_changes_first_model_travel_transition` (its fixture is `Skirt`), and dropped strictly implied asserts | survivor map in `docs/spec_packets/test-quality-remediation_17_gcode/packet.spec.md` (§Survivor map): `default_is_relative_m83`, `absolute_mode_when_flag_false`, `e_values_are_per_move_deltas`, `xyzf_unchanged_across_modes`; `flavor_parses_five_config_strings`, `unknown_flavor_falls_back_to_marlin`; `reconciliation_preserves_model_extrusion_entity_order`, `wipe_tower_geometry_is_included_in_travel_reconciliation`; `filament_stats_block_two_tools_with_density`; `serialize_thumbnail_block_single_png_entry_framing`, `thumbnail_format_tag_strings`, `serialize_thumbnail_block_multi_entry_ordering`; crate-root `base_interface_role_maps_to_support_interface_marker` (`crates/slicer-gcode/src/lib.rs`); `emit_empty_layers_produces_minimal_gcode_ir` (emitted `slicer_version` metadata) | `cargo test -p slicer-gcode --no-fail-fast` PASS; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report` over the seven touched source files no findings | gate calibration: `check-test-quality` does not detect a predicate run over test-built input (R7, review-guided); dispositioned by `test-quality-remediation_28_final-promotion`. The three production defects found at closure (ColPic header and palette, Brim travel reconciliation, retract speed units) were fixed in a follow-up (packet Deviations) |
| helpers | done | `test-quality-remediation_18_helpers-schema` (tests and doc comments only): retired `smoke_named_mesh_construction`, `smoke_step_warning_variants`, `dp_zero_tolerance_is_identity`, `decimate_conflict_config_error`; trimmed `smoke_all_types_accessible` (`StepLengthUnit` self-equality and `RepairWarning` construct-and-match lines); added `import_step_multiple_components_warning_counts_solids`, `import_step_single_solid_emits_no_multiple_components`, `import_step_unit_inch_scales_by_25_4`, `import_step_unit_micrometre_scales_by_0_001` (`import_step_tdd`); added `repair_disjoint_cubes_warns_multiple_components` (`repair_tdd`); tightened `decimate_conflicting_targets_clap_error` (`crates/pnp-cli/tests/helpers_cli.rs`) to clap's exit code and conflict message; follow-up (production changes): STEP import orders meshes by entity id, fills `NamedMesh::name`, emits `StepWarning::UnsupportedSchema` for AP242 headers and accepts doubled apostrophes (tests listed in `docs/13_slicer_helpers_crate.md`); added the R1 `assert_eq!` path self-comparison check (`xtask/src/check_test_quality.rs`, from row #28) and retired its one residual hit `test_layer_stage_output_equality` (from row #24); census `slicer-helpers` key regenerated from `cargo metadata` | survivor map in the packet; `dp_non_positive_tolerance_is_identity`, `build_errors_when_both_targets_set`, the trimmed `smoke_all_types_accessible`, the `import_step_tdd` behaviours above | `cargo test -p slicer-helpers --no-fail-fast` PASS; `H-HELPERS-SPLIT` routine tier PASS; `cargo test -p xtask` PASS; `cargo test -p pnp-cli --test helpers_cli` PASS; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report` over the touched Rust files no findings | `pnp_cli mesh import` does not write `NamedMesh::name` into its outputs; AP242 is detected from the header only and no real AP242 export is a fixture |
| schema | done | `test-quality-remediation_18_helpers-schema`: replaced the `STAGES.len() == 17` pin in `stage_table_has_one_entry_per_routed_export` (`crates/slicer-schema/src/lib.rs`) with derived checks (`wit_dir`/`wit_package` pairing, uniqueness, tier coverage, `wit/deps` package coverage with three asserted exclusions, `package` declaration equality, `VALID_STAGES` set mirror); fixed the stale `STAGES`, `VALID_STAGES` and `stage_and_world_lookups_are_consistent` comments; derived the stage rosters of `macro_stage_package_names_are_canonical`, `host_bindgen_uses_canonical_stage_package_names` and `canonical_stage_package_files_exist_on_disk` (`crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs`) from `slicer_schema::STAGES`; corrected the stale per-stage migration wording in the `StageSpec` field docs, the per-stage lookup docs and the lookup test comments; census `slicer-schema` key regenerated from `cargo metadata` | the derived stage-table test; the derived `wit_drift_detection_tdd` rosters | `cargo test -p slicer-schema --no-fail-fast` PASS; `cargo test -p slicer-runtime --test contract wit_drift_detection_tdd` PASS; scratch-package and version-mismatch negative controls observed red; `cargo xtask build-guests --check` exit 0 | none |
| macros | done | `test-quality-remediation_19_macros` (test wave plus gap closures; see the packet Deviations): retired `test_10_async_function_handling`, `test_08_generated_test_compiles_and_runs`, `test_09_multiple_tests_coexist`, `test_11_setup_teardown_order` (with their fixtures), `test_14_fn_b_reads_state`, `typed_schema_exports_are_deterministic_across_invocations`, and `custom_variant_chain_is_skipped_without_panicking` (file `variant_chain_boundary_tdd.rs` deleted); repaired `test_06_macro_generates_panic_handler` (child-process observation of the hook's drain output) and `test_14_state_isolation` (teardown guard during unwinding); trimmed `test_fn_body_preservation`; waived `test_13_result_return_type_supported`; dropped the `std::ptr::eq` assertion in `typed_schema_associated_const_is_identical_to_accessor`; merged `macro_layer_stages_each_delegate_to_their_sdk_trait_method` and `macro_prepass_stages_each_delegate_to_their_sdk_trait_method` into `macro_routes_supported_stages_into_trait_methods`, derived from `slicer_schema::STAGES`; added `delivered_worlds_match_wit_backed_stage_table` and the `Layer::AnchoredEvents` row; replaced the trivially true `config.wit` disjunctions and the dead `ConfigValue` disjunct in `postpass_text_glue_tdd`; census `slicer-macros` key regenerated from `cargo metadata`. Gap closures: `#[module_test]` rejects unsupported signatures and attribute arguments; guest-to-host `PaintValue::Custom` is a fatal code-12 error on the wasm and native legs through `slicer_sdk::paint_wire`; the delegation guard is scoped per leg; stage and world rosters derive from `STAGES`; the stage-to-glue mapping and the `#[slicer_module]` compile errors have native tests; the body, setup and reset meta-tests use thread-local flags; retired `test_14_module_state_initialized`, `test_07_valid_impl_compiles_and_runs`, `test_09_result_types_handled_correctly`, `test_01_macro_applies_to_layer_module_impl` and `smoke_uses_placeholder_macros` (file `smoke.rs` deleted); repaired `host_bindgen_paths_target_shared_root`, `support_chain_reaches_planners_renderers_and_output`, `paint_stroke_vertices_move_with_item_transform` and the `preparation-test-fixtures` compile error | survivor map and Deviations in the packet | `cargo test -p slicer-macros --no-fail-fast` PASS; `custom_paint_guest_output_fatal_tdd` PASS | `drain_back_forwards_merge_ops` relocated to row #26. Follow-up gap closures (2026-12-04): native host-to-guest views degrade `Custom` to `ToolIndex(0)` like wasm (`native_host_view_custom_paint_tdd`); the wasm perimeter drain sends the resolved seam (`resolved_seam_reaches_commit_on_both_legs`); `set-segment-annotations` crosses both legs and merges into `SlicedRegion.segment_annotations` (`slice_postprocess_polygons_and_path_z_keys`); finalization `region-key` carries `variant-chain` at `@1.2.0` (`finalization_region_chain_tdd`); non-color paint uses `is_subdivided` (`non_color_paint_uses_root_subdivision_check_not_length`); the preparation fixtures load the committed `plain-layer-perimeters.component.wasm` |
| sdk | done (rows #20 sdk-module-contracts, #21 sdk-builders-and-test-support) | `test-quality-remediation_20_sdk-module-contracts` (test-only): merged `test_12_slice_region_view_object_id`…`test_18_slice_region_view_has_nonplanar` into `slice_region_view_accessors_return_each_set_field` and `test_19_perimeter_region_view_object_id`…`test_22_perimeter_region_view_infill_areas` into `perimeter_region_view_accessors_return_each_set_field`; merged the eight layer `*_signature_matches_wit` tests into `layer_module_stage_signatures_match_wit` (`AllStagesLayerModule`); retired `test_32_multiple_implementations_coexist`; merged prepass `test_03`/`test_03b`/`test_05`, `test_04`/`test_04b`/`test_06`, `test_07`/`test_07b`/`test_08`/`test_08b`/`test_09` into `mesh_analysis_output_preserves_pushed_facet_annotations`, `mesh_analysis_output_preserves_pushed_surface_groups` and `layer_plan_output_preserves_pushed_layer_proposals`, and `test_10`/`test_11` into `prepass_module_stage_signatures_match_wit` (`AllStagesPrepassModule`); merged postpass `test_02`, `test_03`, `test_05`…`test_11b` into `gcode_output_builder_converts_every_push_payload` and `test_12`/`test_13` into `postpass_module_stage_signatures_match_wit` (`AllStagesPostpassModule`); strengthened `test_04_gcode_move_cmd_has_required_fields` and finalization `test_03_layer_collection_view_accessors`/`test_04_finalization_output_builder_push_entity`/`test_05_finalization_output_builder_insert_synthetic`; trimmed `smoke::prelude_reexports_are_available`; census `slicer-sdk` key regenerated from `cargo metadata`; `test-quality-remediation_21_sdk-builders-and-test-support` (test-only): retired the `modify_entity_by_id_applies` twin (survivor `modify_entity_set_speed_factor_applies`), `tool_change_threads_after_entity_index_and_tool_index`, `tool_change_threads_from_tool_explicitly`, `tool_change_round_trip_varies_anchor`, `tool_change_round_trips_nonzero_from_tool`, the eight config-view single-variant tests and `overwrite_same_key`/`overwrite_bool_with_string`, the eight slice-region setter `*_round_trip` tests plus `full_setter_chain_threads_all_seven_fields`, `is_bridge_setter_is_idempotent` and `bridge_orientation_deg_last_write_wins`, the five slice-region builder `builder_sets_*` tests, the two perimeter `builder_sets_object_id`/`builder_sets_region_id` tests, the three `*_base_composes_with_struct_update` tests, the three capture `*_debug_impl` tests, `loop_type_namespace_distinct_from_extrusion_role` and `_a_first_install_leaves_mesh_source_dirty`; merged into `tool_change_threads_every_argument_into_its_field` (all four original argument tuples), `each_setter_stores_its_config_value_variant` (now including `float_or_percent`), `last_write_wins_across_variants`, `setter_chain_threads_all_eight_settable_fields`, `repeated_setter_calls_last_write_wins`, `builder_threads_every_scalar_setter` and `builder_sets_object_id_and_region_id`; strengthened `add_tool_change_preserves_insertion_order`, `unset_setters_leave_other_fields_at_default` (closing the `internal_bridge_areas` hole), `builder_add_polygon_adds_to_polygons`, `builder_add_infill_area_adds_independently` and `infill_areas_default_to_polygons_when_none_added` to exact equality; waived the `closure_api_is_fully_removed` and `contour_points_api_is_fully_removed` migration guards and the `all_captures_implement_default` compile witness; marked `simplify_polygon_drops_collinear_vertices`/`simplify_polygon_short_input_returned_as_is` KEEP-review against the wasm-host `simplify_polygon_collinear` twin; post-closure FWD wave (same packet, user-requested): added `remaining_setters_round_trip_exact_values` in both view-builder files, the `sdk_native_simplify_polygon_matches_wasm_host_collinear_drop` cross-crate pin in the wasm-host crate's unit tests, a production-driven `sdk_paint_region_entry_carries_expolygon_view`, a WIT-derived `test_02_facet_class_enum_has_all_variants`, `prepass_stage_overrides_write_outputs`/`support_geometry_defaults_error_and_analysis_delegates`, and non-empty default-method emptiness in `test_35_layer_module_defaults_do_not_panic`/`test_12_default_implementations_exist`/`test_14_default_implementations_exist`/`test_06_default_run_finalization_does_not_panic` | exact builder/view readbacks (`slice_region_view_accessors_return_each_set_field`, `perimeter_region_view_accessors_return_each_set_field`, `mesh_analysis_output_preserves_pushed_facet_annotations`, `mesh_analysis_output_preserves_pushed_surface_groups`, `layer_plan_output_preserves_pushed_layer_proposals`, `gcode_output_builder_converts_every_push_payload`, `test_03_layer_collection_view_accessors`, `test_04_finalization_output_builder_push_entity`, `test_05_finalization_output_builder_insert_synthetic`); waived per-world compile witnesses (`layer_module_stage_signatures_match_wit`, `prepass_module_stage_signatures_match_wit`, `postpass_module_stage_signatures_match_wit`, finalization `test_02_run_finalization_signature_matches_wit`, `test_30_prelude_exports_all_types`, prepass `test_14_prelude_exports_all_prepass_types`/`test_14b_prelude_types_are_constructible`, postpass `test_15_prelude_exports_all_postpass_types`/`test_15b_prelude_types_are_constructible`, finalization `test_07_prelude_exports_all_finalization_types`); `smoke::prelude_reexports_are_available` keeps the sole ungated `SCALING_FACTOR` pin; exact builder and fixture readbacks with `assert_eq!` on whole vectors and structs (`setter_chain_threads_all_eight_settable_fields` pins all eight settable fields with the four `Vec` fields pairwise different; the `internal_bridge_areas` default and isolation probes; the `FloatOrPercent` rows; all four `tool_change` inputs including `(11, 3, 7)`); one `all_captures_implement_default` Default witness; `paint_region_transport_widening_tdd` no longer claims a `transport_widened` gate and both of its modules run unconditionally; SDK-native `simplify_polygon` kept as a separate implementation from the wasm-host copy; closure-wave coverage: exact readbacks for every remaining `SliceRegionViewBuilder` setter and `PerimeterRegionViewBuilder::raft_fill`/`add_seam_candidate`; a differential pin of the two `simplify_polygon` copies plus a literal expected output; the `FacetClass` roster derived from the canonical WIT `enum facet-class`; all four prepass stage overrides observed, plus the default `run_support_geometry` error and default analysis delegation; every module default (no-op, error and delegating) proven to leave non-empty input and output builders untouched | `cargo test -p slicer-sdk --features test --test layer_module_tdd --test prepass_module_tdd --test postpass_module_tdd --test finalization_module_tdd --test smoke` PASS; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report` over the five edited test files, no findings; `cargo test -p slicer-sdk --features test --test finalization_builder_tdd --test test_support_tool_change_tdd --test test_support_layer_collection_fixture_builder_tdd --test test_support_config_view_builder_tdd --test test_support_slice_region_view_builder_setters_tdd --test test_support_slice_region_view_builder_tdd --test test_support_perimeter_region_view_builder_tdd --test test_support_fixture_bases_tdd --test test_support_output_capture_tdd --test test_support_print_entity_tdd --test test_support_mock_host_isolation_tdd --test paint_region_transport_widening_tdd --test host_wrappers_tdd` PASS, with the `-- --list` retired-name sweep clean and no retired name listed; `cargo xtask check-test-quality --report` over #21's thirteen files, no findings; post-closure FWD wave: `cargo test -p slicer-sdk --features test --test test_support_slice_region_view_builder_setters_tdd --test test_support_perimeter_region_view_builder_tdd --test paint_region_transport_widening_tdd --test prepass_module_tdd --test layer_module_tdd --test postpass_module_tdd --test finalization_module_tdd` PASS; `cargo test -p slicer-wasm-host --lib sdk_native_simplify_polygon_matches_wasm_host_collinear_drop` PASS; `cargo xtask check-test-quality --report` over the closure-wave files, no findings | none (all six `[FWD]` items from #21 and #20 were closed by the post-closure FWD wave; see the Retired/changed and validation cells) |
| scheduler | done | `test-quality-remediation_22_scheduler` (test-only): retired the six `support_type_*_support_holder` tests (`crates/slicer-scheduler/src/execution_plan.rs` `dedup_tests`) into `support_type_family_table_retains_both_holders_and_selects_family` (8 rows, including `Some("bogus")` → `traditional` and the additive `support_family` rows; candidates and selection asserted separately, with the kept set strengthened from `len() == 2` to the exact id set); retired `prepass_seam_planning_module_is_not_unknown_stage`, `prepass_support_geometry_module_is_not_unknown_stage`, `layer_paint_region_annotation_module_is_not_unknown_stage` into `previously_dropped_stages_pass_stage_id_validation`, and strengthened `genuinely_unknown_stage_is_still_rejected` to pin `UnknownStage { module, declared_stage }`; retired `layer_index_at_budget_boundary_is_rejected`, `layer_index_just_below_budget_is_accepted`, `layer_index_zero_is_accepted`, `layer_index_u32_max_is_rejected_with_budget_error` into `layer_index_budget_boundaries` (4 rows, exact payloads); retired `region_map_exceeding_cap_is_rejected`, `region_map_at_cap_is_accepted`, `region_map_cap_reports_exact_computed_entry_count` into `region_map_cap_boundaries` (one `DEFAULT_REGION_MAP_CAP` map extended in place to cap+1 and cap+7; the old `entry_count > cap` strengthened to exact equality); replaced the `reduce`/`increase` and `reduce`/`raise`/`split` disjunctions in `error_display_includes_layer_budget_remediation` and `error_display_includes_region_map_remediation` with full remediation-clause pins; folded a warnings-only `is_valid()` contrast plus per-diagnostic `pass`/`level` pins into `validation::tests::report_groups_errors_and_warnings_by_severity`; parameterized the four `manifest::tests` `LoadedModuleBuilder` sites through one `builder` helper and made `placeholder_wasm(true)` observable; renamed `core_modules_all_have_placeholder_wasm_flag_set` to `core_modules_ship_real_component_wasm` (component-preamble + artifact-length + zero-placeholder-warning oracle replacing the `NON_PLACEHOLDER` roster that listed two deleted modules), deleted `core_module_placeholder_warnings_include_module_ids`, and replaced the literal `24` count and six silent `is_dir()` skips in `manifest_ingestion_tdd` with `core_modules_root()` and an independent `core_module_manifest_paths` scan that derives both the loaded manifest-path set and the declared `[module].id` set; made `config_resolution_tdd` inheritance observable (per-tool `retract_length` 2.0 → 1.25, per-object `top_shell_layers` 3 → 6, plus empty-source baseline-differs controls on both legacy aliases); replaced the `dag_cli_integration` tier mirror with literal CLI tier pins and a closed tier set, the vacuous serial-edge loop with a nonempty assertion plus the measured `com.core.raft-default` → `com.core.gyroid-infill` `ir_write_read: SliceIR` edge, the logical-OR edge disjunction with a downstream `com.core.infill-linker` pin, `assert_ne!(code, Some(0))` with `Some(1)`, and `holders.len() >= 2` with the exact `claim:sparse-fill` holder set; KEEP-review markers added to the two retained `ConfigBoundsIndex` routes and the exact `perimeter_arc_tolerance` pin; census refresh from `cargo metadata` (`slicer-scheduler` 7 → 12 targets, adding `region_split_plan_tdd` and the four `property_*` targets); post-closure FWD wave (production change): `ExecutionPlanError::RegionMapCapExceeded` gains `top_contributors` (`RegionMapContributor`, `REGION_MAP_TOP_CONTRIBUTORS = 5`), its Display prints the `(object_id, region_count, layer_count)` tuples, `docs/04_host_scheduler.md` records the bound, and `tests/integration/main.rs` splits the `support_family_selection` bundle into three `#[test]` wrappers | survivor map in `docs/spec_packets/test-quality-remediation_22_scheduler/packet.spec.md`: `support_type_family_table_retains_both_holders_and_selects_family`, `support_type_preferred_module_not_among_candidates_keeps_alphabetical_default`; `previously_dropped_stages_pass_stage_id_validation`, `genuinely_unknown_stage_is_still_rejected`; `layer_index_budget_boundaries`, `region_map_cap_boundaries`, `layer_budget_check_preempts_module_binding_errors`, `layer_budget_reports_first_offending_layer_deterministically`; `core_modules_directory_is_discoverable_and_all_load`, `core_module_ids_are_unique`, `core_modules_ship_real_component_wasm`, `core_finalization_modules_have_parallel_safe_false`; `placeholder_wasm_is_detected_during_ingestion`, `real_wasm_is_not_flagged_as_placeholder`; `resolver_per_tool_overrides_global`, `resolver_per_object_overrides_global`, `legacy_first_layer_line_width_alias_resolves`, `legacy_support_overhang_angle_alias_resolves`; `dag_stages_against_core_modules_returns_known_stages`, `dag_stage_layer_infill_returns_serial_edges_with_flat_reasons`, `dag_depends_for_known_module_returns_global_edges`, `dag_claims_returns_interchangeable_for_multi_holder_claims`, both `*_exits_nonzero`; `dag_cli::tests::tier_prefix_mapping_is_correct` (inline survivor of the tier mirror); the two `manifest::tests::loaded_module_builder_*` tests (14-test module); `validation::tests::report_groups_errors_and_warnings_by_severity`; the exact `perimeter_arc_tolerance` pin and the retained `config_bounds_enforcement_tdd` routes; post-closure wave: `region_map_cap_tests::top_contributors_order_deterministically_and_truncate`, the contributor pins in `region_map_cap_boundaries` and `error_display_includes_region_map_remediation`, and the three separate `support_family_selection` / `support_family_candidates_are_retained` / `support_family_selection_two_planners_coexist` wrappers | `cargo test -p slicer-scheduler --lib --test scheduler_unit --test scheduler_integration --test scheduler_contract --test stage_order_tdd` PASS (53 / 36 / 93 / 27 / 2 tests, 0 failed); `cargo xtask build-guests --check` exit 0; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report` over the ten touched paths 0 findings (the four files changed by the post-closure wave re-ran at 0 findings) | none — both former follow-ups are closed by the packet's post-closure FWD wave (`ExecutionPlanError::RegionMapCapExceeded` now names its top contributing `(object_id, region_count, layer_count)` tuples per `docs/04_host_scheduler.md`; `support_family_selection` runs as three separate `#[test]` wrappers) |
| wasm-host | done | `test-quality-remediation_23_wasm-host` (test-only): removed the 8 `tests/contract/main.rs` forwarding wrappers; merged `host::layer_role_tests` into `marshal::leaf::tests::extrusion_role_round_trip_recovers_builtin_roles` (all four builtin tags, both directions); retired `engine_creates_successfully` and `host_state_preserves_module_id`; merged `clip_union_merges_overlapping_squares`, `clip_intersection_produces_overlap_region` and `clip_difference_removes_overlap` into `clip_polygons_host_service_maps_each_operation_to_exact_area_and_bounds` on `hs::Host::clip_polygons`; added guest dispatch evidence to `production_classic_perimeters_instantiates_with_layer_linker`; RAY retired 6 no-mesh tests and repaired 3 (`raycast_z_down_sloped_surface_interpolates_z`, `raycast_z_down_multi_object_scopes_hit_to_requested_object`, `raycast_z_down_start_at_surface_returns_surface_z`); census key gained `property_prepass` | the 8 owner tests (`exact_z_support_query`, four `prepass_layer_planning_v2_tdd`, `support_decline_contract`, `support_plan_validation`, `support_plan_structural_contract`); `extrusion_role_round_trip_recovers_builtin_roles`; the `wasm_instance_tdd` value/compile/void witnesses; `clip_with_empty_clip_set_returns_subject` and `clip_result_changes_when_clip_polygon_moves`; `raycast_z_down_hit_tdd`, `raycast_z_down_miss_tdd`, `raycast_z_down_invalid_object_tdd`, `raycast_z_down_transformed_object_tdd` | `cargo test -p slicer-wasm-host --test contract --test integration --test unit --lib` PASS; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report` over the touched paths 0 findings; `cargo xtask build-guests --check` exit 0; AC-N1/AC-N2 negative controls failed then reverted green | `ir_clip_polygons` is now test-only (production-dead follow-up); `wasm_instance_pool_tdd` stays row #26; `cross_family_body_overlap` stays row #24 |
| runtime | done (#24 runtime-registration-and-merges done; #25 runtime-planner-fidelity done; #26 runtime-emission-dispatch-accounting done); runtime wave complete | `test-quality-remediation_24_runtime-registration-and-merges` (test-only): removed the duplicate `[[test]] name = "support_family_routing"` stanza so `tests/integration/support_family_routing.rs`'s 8 tests run once under `--test integration` via `mod support_family_routing`; retired `instrumentation::tests::noop_instrumentation_compiles_and_runs` (whole module deleted; `NoopInstrumentation` keeps production call sites), `slice_run_options_default_tdd::default_supports_field_remainder_initialization`, `dispatch_protocol_tdd::missing_component_is_fatal`, `config_view_binding_tdd::{main_production_entry_path_routes_through_build_live_execution_plan, bind_module_config_view_hides_undeclared_keys_entirely, build_live_execution_plan_filters_every_module_config_view_through_bind_helper}`, `progress_events_tdd::{event_schema_version_matches_documented_version_table, helper_constructors_produce_correct_event_types}`, `cube_4color_paint_tdd::cube_4color_full_pipeline_no_panic`, `cube_fuzzy_painted_tdd::cube_fuzzy_painted_full_pipeline_no_panic`, `prepass_diagnostic_roundtrip_tdd::out_of_range_code_is_captured`, `gcode_header_thumbnail_config_blocks_tdd::{rejects_layer_count_drift, rejects_missing_sentinel_block}`, `gcode_skirt_brim_emission_tdd::rejects_no_skirt_when_required`, eight `slice_end_to_end_tdd` duplicates (`no_un_routed_prepass_modules_remain`, `slice_e2e_module_discovery_runs_on_live_path`, `slice_mvp_run_succeeds_and_writes_output`, `slice_mvp_no_canonical_placeholder_regression`, `slice_mvp_content_is_deterministic`, `wedge_gcode_contains_exact_bridge_infill_marker`, `wedge_default_emits_retract_commands`, `wedge_default_emits_unretract_commands`), `threemf_fixture_e2e_tdd::{support_blocker_config_delta_not_stamped, missing_fixture_returns_error}`, `acceptance_gate_gaps_tdd::region_key_hash_and_eq_are_deterministic_across_construction_orders`, `macro_all_worlds_roundtrip_tdd::paint_semantic_custom_empty_string_roundtrip`, and `tests/contract/paint_region_transport_widening_tdd.rs` (one doc-grep test); the merged survivors gained the deleted inputs (`bind_module_config_view_exposes_only_declared_keys` the single-key module and every `fuzzy`/`secret` absence assertion, `build_live_execution_plan_never_exposes_undeclared_keys_to_compiled_modules` the two-key module plus `get_float("density") == Some(0.25)`, the two cube `*_all_50_layers_*` tests the Z=12.5 `slice_mesh_ex` precondition, `wedge_default_retract_unretract_counts_are_equal` both `> 0` assertions, `support_enforcer_config_delta_not_stamped` per-object obj4/obj5 presence plus no-`extruder` pins, and `missing_component_is_fatal_for_all_five_stages` a real `GlobalLayer { index: 0, z: 0.2 }` for `Layer::Infill`); `extrusion_role_custom_payload_roundtrip` and `paint_semantic_custom_payload_roundtrip` now encode through `slicer_wasm_host::marshal::leaf::{ir_to_wit_extrusion_role, ir_to_wit_paint_semantic}` (the paint test loops `"com.example/texture@1"` and `""`); both `modifier_*` files import `slicer_ir::MODIFIER_FOOTPRINT_REGION_ID`; added `pnp_cli_freshness_tdd::equal_mtime_binary_is_not_stale` for the strict `newest_src_mtime > artifact_mtime` boundary; 32 `KEEP-review (runtime-reg-merges)` markers record the retained witnesses; census `slicer-runtime` key regenerated from `cargo metadata` (22 test targets, the four `property_*` entries carry `property_testing`); `test-quality-remediation_25_runtime-planner-fidelity` (test-only): put the WORLD-Z, PRECEDENCE and SUPPORT tests on the real planner/region mapper/module path. Retired the four `support_invariants_wedge_tdd` tests whose names claimed IR fields that do not exist (`branch_endpoints_are_outside_support_collision_outlines`, `branch_radii_stay_within_current_bounds`, `branch_points_carry_finite_nonnegative_dist_to_top_mm`, `support_branch_widths_widen_monotonically_toward_the_plate`); renamed `support_invariants_wedge_tdd::{branch_curvature_below_threshold -> structural_tree_entries_carry_paired_multi_point_skeletons, merge_geometry_symmetric_for_n_branches -> every_planned_entry_carries_nonempty_body_ids}`, `translated_object_z_floor_tdd::translated_object_z_floor_world_z_anchor -> translated_object_plan_is_bed_relative`, `transformed_model_world_z_tdd::translated_model_world_z_offset_correctly -> translated_model_plan_is_translation_invariant`, `multi_object_transform_world_z_tdd::{multi_object_lcm_sync_produces_world_space_z_for_both_objects -> multi_object_plan_is_native_union_with_catchups, three_objects_three_transforms_lcm_world_z_correct -> three_objects_three_transforms_plan_native_union}`, `scenario_traces_tdd::scenario_1_mixed_heights_indices_are_monotonic_and_sync_window_is_marked -> scenario_1_mixed_heights_real_plan_has_exact_union_and_catchups`, `live_layer_support_tdd::{blocker_overrides_needs_support_true_at_commit_level -> blocker_paint_suppresses_planned_tree_support_paths, enforcer_forces_live_support_commit_even_when_needs_support_is_false -> enforcer_paint_is_classified_enforced_and_renders_planned_paths}`, `support_geometry_slice_consumption_tdd::support_geometry_collect_at_unaligned_z_returns_upper_bracket -> support_geometry_entries_carry_their_own_layer_slice`; replaced the three WORLD-Z `ScriptedRunner`/`ScriptedLayerPlanningRunner` injected-plan fixtures with `prepare_prepass_context` and literal analytic schedules, rewrote Scenario 1 on two real cubes (exact union, native sets, catch-up bottoms/effective heights, per-layer region-map module lists), deleted `NoSupportLayerRunner` and the two duplicate family-file calls into `support_disabled_no_output`, and ran the `live_layer_support_tdd` disabled/blocker/enforcer decisions at `dispatch_support_opt` / `paint_policy_for` / `TreeSupport::run_support`; 7 `KEEP-review (runtime-planner-fidelity)` markers record the retained witnesses; `test-quality-remediation_26_runtime-emission-dispatch-accounting` (test-only): put the EMISSION, DISPATCH, ACCOUNTING and FRESH tests on production evidence. EMISSION: `cube_painted_overrides_e2e_tdd::paint_config_override_parses_cleanly_on_the_live_path` -> `paint_config_override_changes_painted_region_wall_loops` (keeps both cached-CLI asserts; adds an in-process `run_slice_with_collector` baseline/override pair over `resources/cube_4color.3mf` and pins a `("material", _)` variant chain resolving `wall_loops == 5` through `RegionMapIR::config_for` and `RegionPlan.paint_overrides`; measured 625 entries in both runs, 500 material-variant entries all at 5, baseline 0 at 5); `painted_fixture_parity_tdd::painted_seam_fixture_reaches_emitted_outer_wall` keeps the `(102.496, 88.628) +/- 0.5` pins and adds a `prepare_prepass_context` seam-plan comparison on the first non-raft model layer (550 entries, 2 on layer 0, min XY distance 0.035214417 mm); `acceptance_gate_gaps_tdd::required_event_set_is_present_for_a_minimal_run` now drives a real 10x10x1 mm cube through `run_slice_with_collector` and asserts the docs/09 required set off the emitted stream, constructing no `ProgressEvent` (one `PhaseStart`/`PhaseComplete` per phase, 5 `LayerStart` + 5 `LayerComplete` at indices 0..4, one `SliceStats`, `SliceComplete` last); the empty "Modifier resolution precedence" header is deleted; `medial_axis_failure_observable_tdd::medial_axis_err_produces_warn_log` deletes its own `host::log_warn`, shifts the thin-protrusion polygon by `+2_200_000_000` units in X built in units so `run_perimeters` reaches `MedialAxisError::CoordinateOverflow`, and observes the module's own log (5 thin-wall protrusions, every one Warn with `region=42 fixture=thin_wall CoordinateOverflow`). DISPATCH: `seam_plan_ir_rejects_duplicate_region_keys` reaches the duplicate-key validator on a fresh `Blackboard` (`DuplicateSeamPlanEntry { region_key }` exact) and keeps the two-commit half as the slot-once rule; `seam_plan_ir_rejects_duplicate_region_keys_within_one_ir` pins exact `DuplicateSeamPlanEntry` equality with the chain; `prepass_seam_planning_commits_seam_plan_ir` asserts the empty-input plan (`entries.is_empty()` + schema 1.1.0) and loses its DEBUG prints; `load_layer_planner_default`, `load_sdk_prepass_guest` and `load_path_optimization_default` are non-`Option` and panic with `cargo xtask build-guests`; `path_optimization_dispatch_is_deterministic`, `path_optimization_receives_real_perimeter_regions` and `path_optimization_deterministic_across_repeated_runs` inherit the marker fixture's seeded `PerimeterIR` + region-map marker config (`regions=4 entities=8`, one marker, `obj-0/0` + `obj-1/1` + `obj-2/2` identities covered); `path_optimization_emit_layer_markers_false_suppresses_output` seeds the same perimeter and pins the guest ran via its retract/unretract pair, so suppression is observed on an input that emits when true; `slice_postprocess_downstream_propagation_preserves_per_region_shape` seeds 1/2/3 polygons per region, asserts post-process region-identity equality, and asserts the support stage's 3 paths, its per-entry `(object_id, region_id)` attribution, per-path first-point `x` equal to the consumed slice's polygon counts and `z == 0.2` (the post-process guest re-emits one polygon per region, measured); `native_dispatch_matches_wasm_structurally` -> `native_dispatch_matches_wasm_content` asserts a non-empty sparse-infill precondition and full `LayerStageCommit` equality, `native_dispatch_without_component` asserts `run_native_only() == run_pair().0`, and the pair drives the guest's tagged-origin `custom_paint_case = "control"` path (the parity surface `custom_paint_guest_output_fatal_tdd` pins across both legs); `collect_dispatch_audit` is deleted from `dag_validation_tdd` and replaced with a literal `ModuleAccessAudit` marked as input to `validate_startup_dag`; `report_contract_exposes_all_fourteen_documented_validation_passes` is an exhaustive wildcard-free `DagValidationPass` -> Pass-N `match` asserting `1..=14`; `path_ordering_tdd` docs name `group_then_nearest_neighbor`'s `set_entity_order`; `core_modules_build_a_multi_tier_execution_plan` derives per-tier expectations from each `modules/core-modules/<name>/<name>.toml` `stage.id`, builds the real `ExecutionPlanRequest`/`build_execution_plan`, and asserts exact per-tier id sets (4 prepass / 15 per-layer excluding the host-injected `Layer::PaintRegionAnnotation` / 4 finalization / 1 postpass over 24 manifests; the `bindings.len()` tautology and `let _ = postpass_count` are gone). ACCOUNTING: `allocator::tests` gained `ENABLED_LOCK`, `nested_scopes_pop_in_lifo_order` pins `{30,30,30}` then `{50,100,100}`, and `push_pop_returns_default_when_disabled` drives real `GlobalAlloc::alloc`/`dealloc` (0 while disabled, `total_alloc == 64` after `enable()`); `module_complete_carries_elapsed_and_wasm_peak_kb` brackets the worker's own measured interval with an outer stopwatch (`inner.as_millis() <= elapsed_ms <= outer.as_millis()`); `collector_layer_duration_is_non_zero_after_busy_work` -> `collector_layer_duration_is_bounded_by_independent_stopwatches` (`inner_ns <= duration_ns <= outer_ns`; measured 33,306,600 <= 33,316,500 <= 33,345,400); `serialized_pools_block_other_leasers_until_release` adds a `Started` handshake before `acquire()` and a `released` `AtomicBool` reported as `(slot_index, released)` (measured blocked 104.4 ms, unblock 121 us after release). FRESH: retired `guest_fixture_freshness_tdd::guest_components_are_not_stale` (mtime) in favour of the `xtask_check_mode_reports_freshness` exit-code contract that `cargo xtask test`'s preflight owns; every `./test-guests/build-test-guests.sh` text is now `cargo xtask build-guests`; 2 `KEEP-review (runtime-emission-dispatch-accounting)` markers. macros: `finalization_mutation_roundtrip_tdd::drain_back_forwards_merge_ops` replaced its `crates/slicer-macros/src/lib.rs` source grep with a 2-layer dispatch of `finalization-mutation-roundtrip-guest`, pinning entity 1 at `0.5` on both layers and the control entity 2 at `1.0` (4 entities survive). threemf (#24 `[FWD]`): verify-only at this tree - `require_fixture` asserts every fixture is committed and `region_map_for_fixture` returns `RegionMapIR` (no `Option`, no `skip_if_missing`). | survivors: `default_is_a_quiet_empty_baseline`, `missing_component_is_fatal_for_all_five_stages`, `bind_module_config_view_exposes_only_declared_keys`, `build_live_execution_plan_never_exposes_undeclared_keys_to_compiled_modules`, `main_production_entry_path_uses_bind_module_config_view`, `baseline_schema_version_matches_documented_version_table`, `cube_4color_all_50_layers_have_layer_map_entries`, `cube_fuzzy_painted_all_50_layers_have_map_entries`, `support_geometry_diagnostic_round_trips`, `header_layer_count_matches_sliced`, `block_ordering_header_before_body_config_after`, `skirt_disabled_emits_nothing`, `slice_e2e_real_pipeline_produces_gcode`, `wedge_default_retract_unretract_counts_are_equal`, `support_enforcer_config_delta_not_stamped`, `nonexistent_file_error` (`crates/slicer-model-io/tests/model_loader_tdd.rs`), the seven `*_event_has_required_fields` constructors, the four pnp-freshness tests, the four `arachne_parity_round2` regression locks, the three CLI smoke survivors, and the wasm-host two-object `support_cross_family_scope_tdd::different_objects_choosing_different_families_both_survive_xy_overlap`; #25 survivors: `translated_object_plan_is_bed_relative`, `transformed_model_world_z_through_layer_plan`, `identity_transform_world_z_matches_object_local`, `translated_model_plan_is_translation_invariant`, `multi_object_plan_is_native_union_with_catchups`, `three_objects_three_transforms_plan_native_union`, `scenario_1_mixed_heights_real_plan_has_exact_union_and_catchups`, `support_plan_has_finite_branch_paths`, `branch_points_match_entry_layer_z`, `overhang_facets_have_wedge_layer_contacts`, `disabled_raft_has_no_negative_entries`, `build_plate_only_emits_no_to_model_branches`, `structural_tree_entries_carry_paired_multi_point_skeletons`, `every_planned_entry_carries_nonempty_body_ids`, the seven `KEEP-review` wedge witnesses (`support_disabled_produces_explicit_empty_plan`, `enabled_raft_config_is_emitted_as_raft_plan`, `disabled_raft_config_has_no_raft_plan`, `support_columns_are_contiguous_and_step_down_through_every_layer`, `support_segments_stay_outside_the_model_and_within_the_build_volume`, `amended_containment_invariant_still_catches_a_routed_into_model_defect`, `wedge_support_plan_is_byte_deterministic_across_repeated_runs`), `disabled_or_ineligible_support_stage_commits_empty_support_ir`, `blocker_paint_suppresses_planned_tree_support_paths`, `enforcer_paint_is_classified_enforced_and_renders_planned_paths`, the evidenced-absence `support_disabled_no_output` (enabled 3 candidates / 144 entries / 2158 `SupportMaterial` entities over 200 layers; disabled 0 / 0 / 0 and no anchored events), and `support_geometry_entries_carry_their_own_layer_slice`, `paint_config_override_changes_painted_region_wall_loops`, `collector_layer_duration_is_bounded_by_independent_stopwatches`, `native_dispatch_matches_wasm_content`, and `xtask_check_mode_reports_freshness` (successor of the retired `guest_components_are_not_stale`) | `cargo test -p slicer-runtime --lib` 149 PASS; `--test unit` 86 PASS; `--test contract` 309 PASS; `--test integration` 379 PASS + 4 ignored; executor filter (cube + modifier) 38 PASS; e2e filter 68 PASS; `--test arachne_parity_round2` 4 PASS; `cargo test -p slicer-wasm-host --test unit -- support_cross_family_scope_tdd::` 6 PASS; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-test-quality --report crates/slicer-runtime` 0 findings; `cargo xtask build-guests --check` exit 0; before/after `-- --list` rosters differ by exactly 27 removals + 1 addition and one fewer binary; #25: `--test unit` WORLD-Z filter 6 PASS; `--test e2e -- --exact scenario_1_mixed_heights_real_plan_has_exact_union_and_catchups` 1 PASS; `--test integration -- support_invariants_wedge_tdd::` 14 PASS, `-- --exact support_disabled_no_output` 1 PASS, family tests 2 PASS; `--test executor -- live_layer_support_tdd:: support_geometry_slice_consumption_tdd::` 13 + 8 PASS; before/after rosters differ by exactly 4 removals + 10 renames and no target-count change; census regenerates byte-identically (22 targets); `cargo xtask check-literals` PASS; `check-test-quality --report crates/slicer-runtime` 0 findings; #26: `--test contract -- dispatch_prepass_harvest_tdd:: dispatch_pathopt_tdd:: dispatch_config_tdd:: dispatch_support_output_tdd:: native_dispatch_parity_seam_tdd::` 54 PASS; `--test unit -- dag_validation_tdd:: path_ordering_tdd:: --skip overhang_classifier_manifest_dag_validation_tdd::` 18 PASS; `--lib -- report::allocator::tests:: progress_instrumentation::tests::` 19 PASS; `--test e2e -- cube_painted_overrides_e2e_tdd:: painted_fixture_parity_tdd:: acceptance_gate_gaps_tdd:: slicer_report_html_tdd:: threemf_fixture_e2e_tdd::` 39 PASS; `--test integration -- medial_axis_failure_observable_tdd:: runtime_wiring_tdd:: wasm_instance_pool_tdd::` 15 PASS; `--test executor -- finalization_mutation_roundtrip_tdd::` 3 PASS; `cargo xtask test -p slicer-runtime --test contract -- guest_fixture_freshness_tdd::` 3 PASS; AC-1's four `--exact` runs 1 PASS each; AC-N2 counterfactual failed on the 100 ms no-lease window then reverted (`target/tqr26-acn2-counterfactual.log`); before/after `-- --list` rosters differ by exactly 1 retirement + 3 renames and no target-count change (309 -> 308 contract tests); census regenerated from `cargo metadata` equals the committed key (22/22, four `property_*` with `property_testing`) with `git diff --stat` empty; `cargo xtask build-guests --check` exit 0; `cargo build --workspace` PASS; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS; `cargo xtask check-literals` PASS; `cargo xtask check-fmt` PASS; `cargo xtask check-test-quality --report crates/slicer-runtime` 0 findings | cap-ranking `[FWD]` closed by the FWD-closure wave (`region_map_cap_overflow_tdd::region_map_cap_exceeded_named_contributor` now inserts and names the smaller contributor `obj_alpha` first and pins `[("obj_zeta", 4, 1), ("obj_alpha", 3, 1)]` at cap 7); `no_linker_module_degraded_raw_output` `paths` pin still only `len() >= 2`; row #26 closed: the #24 `[FWD]` on `region_map_for_fixture` is resolved at this tree (`require_fixture` asserts; the helper returns `RegionMapIR`), and four criteria were corrected to the measured production behaviour (Deviations): the AC-8 census target count (22, not 21), AC-3's `SKIP:` count (0, not 2, because packet 16 converted both branches to always-run diagnostics), the required-event layer bound (`PerLayer` `phase_start.layer_count`, because `SliceOutcome.layer_count` over-counts CONFIG_BLOCK comments), and the medial-axis failure count (5, one per thin protrusion, not 1); the native-parity fixture additionally drives the tagged-origin path (the untagged-leg divergence is closed by the #26 FWD-closure wave below); #25 `[FWD]` items closed by the FWD-closure wave (production + docs): floating objects — the planner's object height is the world top `world_z_extent.1` (canonical `ModelObject::max_z()`, Z kept in the slicing transform), so plan and `PrePass::Slice` share one world frame (`translated_object_z_floor_tdd::translated_object_plan_and_slices_share_the_world_frame`), and `pnp_cli` drops non-project 3MF objects onto the bed per object (`ensure_objects_on_bed`, `is_project_3mf`; project 3MF keeps its authored Z as canonical's CLI does); mixed layer heights — `merge_different_heights` implements the docs/01 LCM sync model (origin = highest first-layer top, LCM in 100 nm units, own planes between syncs, one catch-up + re-base per missed sync plane, uniform host schedules sync via `syncs_as_uniform`, non-uniform schedules exempt), which removes the native double-credit, sets `is_sync_layer` through a new WIT `layer-proposal.is-sync-layer` field, and rewrites docs/01 and docs/10 Scenario Trace 1 (`scenario_1_mixed_heights_real_plan_syncs_with_one_origin_catchup`, `multi_object_transform_world_z_tdd`, `M-LAYERS-MERGE`/`M-LAYERS-SEQ` at `generator_version = 2`); `collect_source_geometry_at_z`'s upper-bracket branch is pinned by slicer-core inline `algos::support_geometry::tests`; new `[FWD]`: canonical also XY-arranges non-project 3MF (`need_arrange`), pnp drops them in Z only; #26 `[FWD]` items closed by the #26 FWD-closure wave: the native leg now resolves untagged layer-stage pushes as the wasm drain does (sticky explicit origin in drain order, else the last adapted region view: `native_untagged_origin_fallback` / `resolve_*_origins` in `crates/slicer-wasm-host/src/marshal/native.rs`, wired in `crates/slicer-wasm-host/src/dispatch.rs`), pinned by `native_dispatch_parity_seam_tdd::native_dispatch_matches_wasm_content_for_untagged_push` (two-region slice, full-commit equality; fails without the fallback) and `marshal::native::untagged_origin_tests`; `serialized_pool_only_ever_returns_slot_zero_under_repeated_acquisition` retired, its `Serialized`-mode and 16-cycle assertions merged into `wasm_instance_pool_tdd::serialized_pools_only_ever_hand_out_slot_zero`; the `GUESTS` roster is replaced by `cargo xtask build-guests --list` (68 guests: core modules and test guests); `threemf_fixture_e2e_tdd::{support_enforcer_emits_paint_regions_from_disk, support_blocker_emits_paint_regions_from_disk}` now run on `resources/cube_support_{enforcer,blocker}_modifier.3mf` (derived from `cube_cilindrical_modifier.3mf`, subtype only) and assert the exact per-edge annotations against an analytic cylinder oracle (`bridge_support_enforcers.3mf`'s modifiers never cross a contour edge, and the blocker test had sliced the enforcer object) |
| cli | done (row #27; follow-up gaps closed 2026-12-08) | `module_new::tests` retired `manifest_prepass_stage`, `manifest_postpass_stage`, `manifest_finalization_stage`, `lib_rs_default_stage`, `lib_rs_perimeter_stage`, `lib_rs_prepass_stage`, `lib_rs_postpass_stage`, `lib_rs_layer_stage_uses_layer_module_trait`, `lib_rs_prepass_stage_uses_prepass_module_trait`, `lib_rs_finalization_stage_uses_finalization_module_trait`, `lib_rs_postpass_stage_uses_postpass_module_trait`; `helpers_cmd::tests` retired `derive_indexed_output_with_extension`, `derive_indexed_output_without_extension`, `resolve_output_format_priority_explicit_first`, `resolve_output_format_falls_back_to_input_extension`; deleted the `function_body` source-grep helper; `e2e_with_layers` / `e2e_output_to_file` / `e2e_model_load_error` now spawn `pnp_cli slice` and `LayerCountEmitter` is gone | `every_generated_manifest_stage_id_matches_the_shared_schema`; `module_new_tdd` `stage_mesh_analysis` / `stage_gcode_postprocess` / `stage_layer_finalization_uses_its_per_stage_package`; `lib_rs_names_struct_and_stage_method`; `lib_rs_stage_families_use_their_sdk_trait`; `scaffold_fallthrough_stages_defect_witness`; `derive_indexed_output_cases`; `resolve_output_format_priority_ladder`; `format_from_extension_recognises_lowercase_and_uppercase`; `e2e_with_layers` (geometry-derived 20-layer oracle, measured 20), `e2e_output_to_file` (binary creates the nested parents), `e2e_model_load_error` (CLI preflight, exit 1, no output); `ordinary_slice_has_no_tap_capture` (created-path snapshot only); `missing_platform_defaults_silently_skipped` (controlled CLI dir plus platform-tier identity); 12 `support_preview_tdd` tests with `FIXTURE_LAYER_COUNT` and a non-vacuous matched-point guard; 6 `integrated_provenance_tdd` tests with `KEEP-review (pnp-cli)` markers (diagnose oracle measures the 19-module built-in tier without pinning a roster); 9 determinism pins including `overlay_bundles_are_deterministic_across_runs`' compared-PNG count > 0; `module_new_scaffold_compile_tdd` compiles one scaffold per `STAGES` row for the host and `wasm32-unknown-unknown`, including the generated tests; `capture_off_observable_tdd` asserts an ordinary `run_slice` leaves `slicer_runtime::capture_invocations` unchanged and direct per-layer/blackboard executor entries move it; `e2e_model_parse_error` takes an existing-but-unparseable model through `pnp_cli slice` and pins exit 1, `error: failed to load model`, and no output | `cargo test -p pnp-cli --test e2e_integration_tdd --test visual_debug_typed_tap_capture_tdd --test module_search_path_tdd --test support_preview_tdd --test module_new_tdd --test visual_debug_intermediate_renderer_tdd --test visual_debug_agent_determinism_tdd --test visual_debug_overlays_tdd --test visual_debug_gcode_silhouette_tdd --test visual_debug_gcode_renderer_tdd` PASS (9/10/8/12/26/16/1/8/26/14); `cargo test -p pnp-cli --features integrated-classic-perimeters --test integrated_provenance_tdd` 6 PASS; `cargo test -p pnp-cli --lib module_new::tests` 26 PASS; `cargo test -p pnp-cli --bin pnp_cli helpers_cmd::tests` 3 PASS; `cargo test -p pnp-cli --test module_new_scaffold_compile_tdd` 1 PASS (17 scaffolds, host + wasm32); `cargo test -p pnp-cli --test capture_off_observable_tdd` 1 PASS; census regenerated from `cargo metadata` (33 targets, byte-identical to that key's generated form); `cargo xtask check-test-quality --report crates/pnp-cli/src/module_new.rs crates/pnp-cli/src/helpers_cmd.rs crates/pnp-cli/tests` 0 findings; `cargo build --workspace`, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo xtask check-literals`, `cargo xtask check-fmt` PASS | no row gap remains: scaffold compile coverage is host + wasm32 for all 17 stages (including generated tests), `stage_fn_signature` now arms every stage (`run_infill` `_paint`, `run_infill_postprocess` `_prior_infill`, `run_gcode_postprocess` `GcodeCommand`, plus `Layer::AnchoredEvents` / `PrePass::SeamPlanning` / `PrePass::SupportGeometry`) and `scaffold_fallthrough_stages_defect_witness` asserts the fall-through set is empty, the scaffold manifest carries `slicer-schema`, `slicer-ir`, wasm `wit-bindgen`, and an `rlib`; integrated and external provenance are both asserted (all 19 built-in modules `integrated`, external shadowing `external`, none under `--no-integrated-modules`); the in-process capture counter and its positive control close the capture-off gap; `helpers_cmd.rs` mojibake is fixed; the CLI loader-error mapping is tested. Residual notes: `PrePass::PaintSegmentation` is host-built-in yet `module new` still scaffolds it (pre-existing; the manifest labels the missing WIT export); cosmetic mojibake remains in pre-existing comments elsewhere in the tree; it is not user-facing, and the one user-visible `unreachable!` panic string (`crates/slicer-model-io/src/loader.rs`) is fixed |
| final (PARITY + promotion) | done | `TEST_QUALITY_ENFORCED` → `true` (`xtask/src/check_test_quality.rs`); `collect_enforced_files` widened to `modules/core-modules/**` (skipping `target/`) and `xtask/src/**`, with `vendor/**` and `crates/*/test-guests/**` excluded; R1 `assert_eq!`/`debug_assert_eq!` plain-path form (landed early with #18); four new xtask self-tests now (the two R1 self-tests landed early with #18), seven xtask sleep waivers; census regenerated whole (39 added / 2 removed / 0 changed targets, each attributed) | the new enforce-mode and scope self-tests; the 143-line + 1-fn parity non-weakening check (53 strengthened, 67 moved, 17 retired-with-survivor, 6 non-TQR, 0 weakened) | `cargo xtask check-test-quality` enforce-mode exit 0 (`0 finding(s)`); `cargo test -p xtask` 246/246; workspace ceremony `cargo xtask test --summary --workspace` PASS (5,915 tests over 373 binaries + 72 lib + 69 doctests, 0 failed; census 405 → 373 runnable, 32 feature-gated, 0 unrunnable); property lane `cargo xtask test --summary --properties --tier routine --with-scad` PASS (93 targets, 0 failed) | recorded [FWD] gaps: #20 `test_02_facet_class_enum_has_all_variants` (dataflow, review-guided), #17 scaffolding negatives (R7 review-guided), #16 multi-statement `SKIP` guard (R3 widening needs calibration), CI does not run the gate; R8 duplicate reporting for nested statements is cosmetic |

## Packet Queue

The user approved the core-wave queue below and generation/preflight of its first
entry on 2026-09-09. For this batch, the user explicitly approved plan wave/item
IDs instead of `TASK-###` mappings; this plan is the packets' `backlog_source`.
Each packet remains `draft` unless separately approved for activation. Generated
packets contain `packet.spec.md`, `requirements.md`, `design.md`,
`implementation-plan.md`, and `task-map.md` under
`docs/spec_packets/<plan-prefix>_<queue-row-NN>_<slug>/` — i.e. packet
directories for this plan use the `test-quality-remediation_<NN>_<slug>` scheme
(prefix = plan file name minus `-plan`, `NN` = zero-padded queue row). The 13
core-wave dirs generated before that convention was set were renamed to it on
2026-09-11; legacy packet dirs keep their historical names.

Dependencies below serialize packet generation within the core wave; they do
not assert that preceding packets have been implemented or export new APIs.
`generated` means authored and independently `PREFLIGHT PASS`, not implemented.
The implementation progress ledger in §7 remains separate.

| # | packet slug | goal (one sentence) | task ids | depends on | status | packet dir |
|---|-------------|---------------------|----------|------------|--------|------------|
| 1 | core-flow-consolidation | Consolidate the flow tests in `flow_tdd.rs`, preserve every distinct case, and strengthen the wider-bead oracle. | core/DUP-CORE (flow); core/RETIRE (flow); core/DUP-CORE-strengthen (wider-bead) | - | generated | docs/spec_packets/_OLD/test-quality-remediation_01_core-flow-consolidation.md |
| 2 | core-dup-merges | Replaced by the bridge, region, support, wall, geometry, and beading slices in rows #3–#8. | core/DUP-CORE (excluding flow) | #1 | superseded | - |
| 3 | core-bridge-dup-merge | Merge the identical supported-bridge case while retaining the unsupported-span and ungated-candidate guards. | core/DUP-CORE (bridge) | #1 | generated | docs/spec_packets/_OLD/test-quality-remediation_03_core-bridge-dup-merge.md |
| 4 | core-region-mapping-dup-merges | Consolidate cross-product cases while preserving exact chain sets, cardinality, and ordering coverage. | core/DUP-CORE (region mapping) | #3 | generated | docs/spec_packets/_OLD/test-quality-remediation_04_core-region-mapping-dup-merges.md |
| 5 | core-support-dup-merges | Consolidate overhang and support-schedule cases while preserving exact layer, area, and schedule assertions. | core/DUP-CORE (support overhang; support geometry) | #4 | generated | docs/spec_packets/_OLD/test-quality-remediation_05_core-support-dup-merges.md |
| 6 | core-wall-sequence-dup-merges | Consolidate wall-order cases while preserving all modes and the two-wall sandwich input. | core/DUP-CORE (wall sequence) | #5 | generated | docs/spec_packets/_OLD/test-quality-remediation_06_core-wall-sequence-dup-merges.md |
| 7 | core-geometry-dup-review | Combine related distance assertions and retain the distinct endpoint witness unless a case-preserving merge is established. | core/DUP-CORE (segment path; point-to-segment distance) | #6 | generated | docs/spec_packets/_OLD/test-quality-remediation_07_core-geometry-dup-review.md |
| 8 | core-beading-threshold-review | Preserve and document the distinct default, propagation, and clamp threshold cases, adding a contrasting full-stack propagation input. | core/DUP-CORE (beading factory) | #7 | generated | docs/spec_packets/_OLD/test-quality-remediation_08_core-beading-threshold-review.md |
| 9 | core-strengthen | Strengthen the remaining core weak-oracle tests, including vertical-flow correction. | core/DUP-CORE-strengthen (excluding wider-bead) | #8 | generated | docs/spec_packets/_OLD/test-quality-remediation_09_core-strengthen.md |
| 10 | core-retire | Retire the two unfalsifiable core tests and re-home the slice-closing-radius no-op intent as a real contrast pair in the gated prepass target. | core/RETIRE (excluding flow) | #9 | generated | docs/spec_packets/_OLD/test-quality-remediation_10_core-retire.md |
| 11 | core-paint | Repair paint driver, graph, and prune assertions and justify dependency probes. | core/PAINT | #10 | generated | docs/spec_packets/_OLD/test-quality-remediation_11_core-paint.md |
| 12 | core-brittle | Replace or justify the core timing guards while preserving meaningful performance protection. | core/BRITTLE | #11 | generated | docs/spec_packets/_OLD/test-quality-remediation_12_core-brittle.md |
| 13 | core-cross | Review SDK/core wrapper coverage while retaining protection for distinct implementations. | core/CROSS | #12 | generated | docs/spec_packets/_OLD/test-quality-remediation_13_core-cross.md |
| 14 | core-parity | Add the core parity assertions named in §5.1 while preserving exact canonical pins. | core/PARITY | #13 | generated | docs/spec_packets/_OLD/test-quality-remediation_14_core-parity.md |

### Remaining crate waves (approved 2026-11-26)

Approved on 2026-11-26, replacing a draft 33-row decomposition. Granularity
is one packet per crate wave. A crate is split only along file-family seams:
SDK into module contracts and builders/test-support; runtime by work type,
so #24 carries the structural merges and #25/#26 are strengthening
(amended 2026-11-28: grounding showed both must still retire a few
unfalsifiable tests, #25 −4 and #26 −1, each with a named survivor).
These rules bind every row below:

- **Packet layout:** the v2.0 two-file packet (`packet.spec.md` +
  `implementation-plan.md`) per `docs/spec_packets/README.md`. This supersedes
  the five-file wording above for rows #15+.
- **No census-rebaseline packet:** each packet refreshes its own crate keys in
  `docs/specs/test-quality-remediation-census.json` from `cargo metadata`.
- **Guest freshness:** an operational precondition, not packet scope. Run
  `cargo xtask build-guests` before guest-touching verification; the
  2026-11-26 staleness came from uncommitted working-tree edits.
- **Ledger:** one concise §7 row per crate (state, retired/changed symbols,
  validation command, gap). Survivor maps live in the packet. ACs check the
  row with a simple anchored grep, not bespoke parsers.
- **Relocations** (item travels with the crate that owns its file): §5.11 RAY
  (`macro_mesh_raycast_z_down_tdd`, in `crates/slicer-wasm-host/tests/unit/`)
  → #23; §5.10 ACCOUNTING `wasm_instance_pool_tdd` and §5.7
  `drain_back_forwards_merge_ops` (both in `crates/slicer-runtime/tests/`) →
  #26; §5.10 `cross_family_body_overlap` (in
  `crates/slicer-runtime/tests/integration/support_family_routing.rs`) → #24.
- **Resolved on HEAD (KEEP/evidence only):** the 12 Wave-A gate findings (the
  gate reports 0); model-io WORLD-Z (no below-floor rejection policy exists:
  `place_bare_mesh_on_bed` in `crates/slicer-model-io/src/loader.rs` lifts
  meshes per `docs/08_coordinate_system.md` §Bed Placement; successors are
  `bed_placement_tdd` and `printable_height_tdd`).
  `slice_ir_schema_version_is_4_9` is now `slice_ir_schema_version_is_4_10`.
  The `transport_widened` gate in `paint_region_transport_widening_tdd.rs`
  does not exist (only stale comments remain; all 3 tests run). Each packet
  re-verifies its own items at grounding.
- **Decisions:** #19 retires `test_10_async_function_handling`, test-only.
  `#[module_test]` (`generate_module_test_impl` in
  `crates/slicer-macros/src/lib.rs`) never rejects `async fn`: it drops the
  `async` keyword and the fn inputs. No compile-fail harness or `trybuild`
  dependency is added; that macro behaviour is a recorded follow-up, not #19
  scope. #19 also retires `crates/slicer-macros/tests/variant_chain_boundary_tdd.rs`
  instead of fixing the boundary (user decision 2026-11-28): the variant-chain
  boundaries are wasm32-only, the test mirrored a local copy and exercised no
  production code. The four divergent `PaintValue::Custom` conversion sites in
  `crates/slicer-macros/src/lib.rs` are a recorded follow-up needing a test
  guest plus host dispatch evidence. #28 adds no new parity work: the audit parity table is gone and
  §5.1 PARITY was done by #14. #28 verifies only that no parity pin was
  weakened.
- **Hold released 2026-11-28 (PR #12 `feature/proptest-openrscad` merged to `master`, `fd9d5463`); formerly held:** #16 and #17
  (that branch rewrites their target files) and #28. #28 must cover the new
  `property_*` targets and decide on the `collect_enforced_files` scan gap
  (`xtask/src/check_test_quality.rs`: `modules/core-modules/*/src/**` and
  `xtask/src/**` are not scanned) before enabling enforcement.

| # | packet slug | goal (one sentence) | task ids | depends on | status | packet dir |
|---|-------------|---------------------|----------|------------|--------|------------|
| 15 | ir | Retire the unfalsifiable ir tests, put the SliceIR version pins behind one authority, and repair the hash, parameterization, binding, roundtrip and entity-id tests. | ir/RETIRE; ir/SCHED-IR; ir/SCHED | - | generated | docs/spec_packets/test-quality-remediation_15_ir/ |
| 16 | model-io | Merge the world-z twins as a union, fold the writer roundtrip, strengthen paint decoding, and move the documented gap to a durable tracker. | model-io/DUP-MODEL; model-io/PAINT; model-io/RETIRE (WORLD-Z resolved) | - (held: OpenSCAD merge) | generated | `docs/spec_packets/test-quality-remediation_16_model-io/` |
| 17 | gcode | Merge the DUP-GCODE pairs, drive the feedrate tests through the real emitter with a corruption control, and remove the `emit.rs` twin. | gcode/DUP-GCODE; gcode/EMISSION; gcode/§2 twin | - (held: OpenSCAD merge) | generated | `docs/spec_packets/test-quality-remediation_17_gcode/` |
| 18 | helpers-schema | Retire/merge the helpers smoke and decimate tests and derive stage-table coverage for all worlds instead of pinning the count. | helpers/RETIRE; helpers/DUP; schema/BRITTLE | - | generated | docs/spec_packets/test-quality-remediation_18_helpers-schema/ |
| 19 | macros | Give the module-test hooks real evidence, retire the constant async-policy test, fix the variant-chain boundary, and KEEP-review the glue guards. | macros/MACRO (excluding drain_back); macros/BRITTLE | - | generated | `docs/spec_packets/test-quality-remediation_19_macros/` |
| 20 | sdk-module-contracts | Consolidate the per-world module-trait contract tests and make the signature tests observe their arguments. | sdk/SDK (module-trait files); sdk/Prelude | - | generated | `docs/spec_packets/test-quality-remediation_20_sdk-module-contracts/` |
| 21 | sdk-builders-and-test-support | Consolidate the builder tests and retire the unfalsifiable test-support and mock-host tests while keeping the migration guards. | sdk/SDK (builders); sdk/RETIRE; sdk/§2; sdk/Migration guards; sdk/CROSS | #20 | generated | `docs/spec_packets/test-quality-remediation_21_sdk-builders-and-test-support/` |
| 22 | scheduler | Parameterize the scheduler fixture and plan tests and derive the manifest-ingestion roster from discovery. | scheduler/SCHED; scheduler/BRITTLE | - | generated | `docs/spec_packets/test-quality-remediation_22_scheduler/` |
| 23 | wasm-host | Remove the double-registering wrappers, merge the role twins, add dispatch and geometry evidence, and retire the vacuous raycast test. | wasm-host/REG; wasm-host/§2; wasm-host/BRITTLE; wasm-host/CROSS; runtime/RAY (relocated) | - | generated | docs/spec_packets/test-quality-remediation_23_wasm-host/ |
| 24 | runtime-registration-and-merges | Fix the double registration, merge the DUP-RUNTIME clusters, retire the unfalsifiable tests, and record the REVIEW verdicts. | runtime/REG; runtime/DUP-RUNTIME; runtime/RETIRE; runtime/BRITTLE; runtime/REVIEW; wasm-host/CROSS cross_family_body_overlap (relocated) | - | generated | `docs/spec_packets/test-quality-remediation_24_runtime-registration-and-merges/` |
| 25 | runtime-planner-fidelity | Drive the WORLD-Z, PRECEDENCE and SUPPORT tests through the real planner with nonempty populations. | runtime/WORLD-Z; runtime/PRECEDENCE; runtime/SUPPORT | #24 | generated | `docs/spec_packets/test-quality-remediation_25_runtime-planner-fidelity/` |
| 26 | runtime-emission-dispatch-accounting | Give the EMISSION, DISPATCH, ACCOUNTING and FRESH tests real production evidence. | runtime/EMISSION; runtime/DISPATCH; runtime/ACCOUNTING; runtime/FRESH; wasm-host/ACCOUNTING + macros drain_back (relocated) | #25 | generated | `docs/spec_packets/test-quality-remediation_26_runtime-emission-dispatch-accounting/` |
| 27 | pnp-cli | Give the CLI e2e, visual-debug, module-new and helpers tests production-entry evidence. | cli/EMISSION; cli/BRITTLE; cli/CROSS; cli/DUP-MACRO-CLI-HELPERS; cli/RETIRE | - | generated | `docs/spec_packets/test-quality-remediation_27_pnp-cli/` |
| 28 | final-promotion | Reconcile the full census, verify no parity pin was weakened, decide the scanner scope gap, and flip `TEST_QUALITY_ENFORCED` to `true`. | final/FINAL WAVE | #15–#27 (held: OpenSCAD merge) | implemented | `docs/spec_packets/test-quality-remediation_28_final-promotion/` |

The user subsequently requested the next packet and approved replacing
`core-dup-merges` with rows #3–#8 on 2026-09-09. The replacement separates
independent edit surfaces and preserves the distinct endpoint and beading
threshold witnesses rather than presuming that each audit candidate is
redundant. No `core-dup-merges` packet directory was authored. The next approved
generation target is `core-bridge-dup-merge`, after the flow packet passes
preflight: status `draft`, downstream context S, the standard five packet
documents, and test-only source scope
`crates/slicer-core/tests/bridge_false_site_gating_tdd.rs`.

### Approved first-packet boundary

`core-flow-consolidation` owns the test code in
`crates/slicer-core/src/flow.rs` and `crates/slicer-core/tests/flow_tdd.rs`.
The approved single test home is `crates/slicer-core/tests/flow_tdd.rs`, including
the distinct bridge-flow cases currently inline. Production behavior changes
and other core tests are excluded. In particular,
`flow_correction_stays_positive_for_vertical_input`
(`crates/slicer-core/src/lib.rs`) belongs to `core-strengthen`.
Its downstream context estimate is S. The whole program is L; the initial
approval covered the first packet, and the continuation approval above adds
generation of the bridge slice. Later entries remain queued for resumption.

### Resume and dependency exports

Resume at the first `pending` row whose dependencies are `generated`, rechecking
the tree and the preceding packet's exports before authoring. Reassess each
pending packet's S/M context cost during grounding and obtain approval for any
scope-changing split. Remaining design choices, including timing-guard
replacement mechanisms and dependency-probe dispositions, are resolved at that
packet's write gate rather than assumed here.

After the core queue is exhausted, decompose the remaining crate waves from
§§4–5 in their existing order and approve their packet queue. The core-wave
queue does not mark any later wave complete.

`core-flow-consolidation` passed independent `spec-review --preflight` on
2026-09-09: S0–S8, AC commands, and Doc Impact all PASS. Source verification
confirmed the full survivor-case union. Independent synthetic checks of `AC-7`
in the original packet spec (in Git history; design digest at
`docs/spec_packets/_OLD/test-quality-remediation_01_core-flow-consolidation.md`) accepted a valid
partial ledger row and rejected empty-row-plus-queue, completed-core, and
wrong-column cases. The user authorized one extra correction round beyond the
initial two-round limit to resolve the ledger-check and ownership findings;
those findings are now resolved. This is an authoring preflight result, not an
implementation acceptance result; the packet remains `draft`.

`core-bridge-dup-merge` passed independent `spec-review --preflight` on
2026-09-09 after one correction round: the round-1 S5 blocker and AC-command
finding were the author's seven-test census premise (the target file has six
`#[test]` fns pre-edit, five post-merge), corrected to 6 → 5 with `-eq 5`
assertions throughout; the round-2 re-run returned S0–S8, AC commands, and Doc
Impact all PASS with 0 blockers and 0 high findings. The packet's §5.1
premise held at authoring: `fully_supported_candidate_rejected_zero_bridge_area`
(lines 58–64 at generation time) is textually identical to the survivor
`solid_underneath_span_produces_no_bridge_area` apart from its name. This is an
authoring preflight result, not an implementation acceptance result; the packet
remains `draft`.

`core-region-mapping-dup-merges` passed independent `spec-review --preflight` on
2026-09-09 (round 1: 4 blockers / 2 highs — a falsified premise claiming the
AC-3 enumeration wording was candidate-unique when the survivor's doc comment
already carries `Verifies SET membership of the enumerated chains.`, a 14-vs-13
helper-count error, symbol paths placing `enumerate_canonical_chains` under
`crates/slicer-core/src/**` when it lives in `crates/slicer-ir/src/region_split_registry.rs`,
and a trailing-newline snippet mismatch, plus two under-proving AC commands;
round 2 re-run returned S0–S8, AC commands, and Doc Impact all PASS with 0
blockers and 0 highs). At authoring time the target file held 24 `#[test]` fns;
the packet's premise held: both absorbed tests are strict assertion subsets of
`region_mapping_two_semantics_produces_cross_product_cardinality` (one
count-only, one set-only) on an identical fixture, and only the AC-4 formula
prose `entries.len() == layers × active_regions × ∏(1 + K_i)` is candidate-unique.
This is an authoring preflight result, not an implementation acceptance result;
the packet remains `draft`.

`core-support-dup-merges` passed independent `spec-review --preflight` on
2026-09-10 after one correction round: round 1 returned 4 HIGH findings (missing
implementation-time §7 `core`-row ledger update with anchored six-column parser
AC; AC-2's RC-1 rationale grep scoped to the whole file instead of the extracted
survivor body; AC-4 assertion fragments searched globally instead of per
extracted function body; AC-N1 asserting count-plus-one-name instead of the
complete ordered 18-name roster). The round-2 re-run returned S0–S8, AC
commands, and Doc Impact all PASS with 0 blockers, 0 highs, and one low
informational finding (a stale line-count in a requirements.md context note),
corrected in place. Grounded premises: the overhang target holds 19 `#[test]`
fns pre-edit, and `coplanar_step_does_not_hide_the_contact` is a strict
assertion subset of `overhang_is_detected_once_at_the_step_layer` on the same
`pillar_then_cap()` fixture — subsumed by the exact `vec![3_usize]` layer pin
and the `2.0 * 8.0 * 4.0` expanded-back area witness — so only the RC-1
rationale comment migrates; the integration target holds 3 tests and the inline
`#[cfg(test)]` module in `crates/slicer-core/src/algos/support_geometry.rs`
holds 2 (`support_geometry_emits_for_2_layer_fixture`,
`build_emit_schedule_two_objects_per_object_semantics`), consolidated into the
integration file with `empty_plan_produces_empty_support` integration-only.
This is an authoring preflight result, not an implementation acceptance result;
the packet remains `draft`.

Dependency exports from `core-flow-consolidation`: none (no new production API).
Dependency exports from `core-bridge-dup-merge`: none (test-only merge; no new
production API; no new test files). Dependency exports from
`core-region-mapping-dup-merges`: none (test-only merge; no new production API;
no new test files). Dependency exports from `core-support-dup-merges`: none
(test-only merge; no new production API; no new test files). Dependency exports
from `core-wall-sequence-dup-merges`: none (test-only merge; no new production
API; no new test files). Dependency exports from `core-geometry-dup-review`:
none (test-only merges in existing targets; no new production API or test files).
Dependency exports from `core-beading-threshold-review`: none (test-only
strengthening in an existing target; no new production API or test files).

`core-wall-sequence-dup-merges` passed independent `spec-review --preflight` on
2026-09-10 (round 1: S0–S8, AC commands, and Doc Impact all PASS; the
authoring agent additionally ran AC-5, AC-6's gate shape, AC-2/AC-3/AC-4
extract plumbing, and AC-N1's roster/subset logic against the pre-edit tree and
corrected three command defects before commit: AC-2/AC-3 per-slot greps made
newline-robust because `outer_inner_reversed_order` splits two `assert_eq!`
calls across lines, AC-1/AC-2 `! rg` negation guards converted to explicit
`if rg -q ...; then exit 1` guards because this environment's bash 5.3 (Cygwin)
does not abort under `set -e` after a failed negated command, and AC-3's
`N == 2` doc-comment grep scoped to the extracted survivor body). Grounded
premises at authoring time: the TDD file held 5 `#[test]` fns pre-edit and the
inline module held 4 (`inner_outer_is_canonical_no_reorder`,
`outer_inner_reverses`, `inner_outer_inner_sandwich`,
`inner_outer_inner_with_two_walls_swaps_outer_and_first_inner`); the three
absorbed pairs construct the identical `[Outer(0), Inner(1), Inner(2)]`
fixture and each TDD survivor additionally asserts loop types, so each is a
strict superset; the inline module's distinct case is the N==2 sandwich swap.
The target is ungated (census `required: []`, no `required-features`), unlike
the four prior core-wave packets. This is an authoring preflight result, not an
implementation acceptance result; the packet remains `draft`.

On 2026-09-10 the user approved generation and independent preflight of
`core-geometry-dup-review` with both case-preserving folds: move the distinct
(2.0 mm, 0.75 mm) segment input into the existing integration roster with exact
endpoint checks, and consolidate the midpoint distance tests while retaining
both API calls and both independent squared-distance oracles. The approved
packet status is `draft`, downstream context S, with the standard five packet
documents.

`core-geometry-dup-review` passed independent `spec-review --preflight` on
2026-09-10 after two correction rounds: S0–S8, AC commands, and Doc Impact all
PASS. Corrections fixed the fully qualified unit-test filter, failure-status
propagation, behavioral acceptance commands, exact endpoint and projection
witnesses, and the section/column-scoped ledger checker. Independent synthetic
checks accepted a valid partial ledger row with prior content and rejected
queue-only evidence, misplaced or missing fields, invalid states, duplicate
core rows, incomplete feature flags, and incomplete remaining-gap entries.
This is an authoring preflight result; the packet remains `draft` and no Cargo
tests or implementation acceptance gates ran. The §7 implementation ledger
remains open; no source or test changes were implemented during generation.

On 2026-09-10 the user approved generation and independent preflight of
`core-beading-threshold-review`, status `draft`, downstream context S, with the
standard five packet documents. The approved scope retains all three threshold
tests and their existing inputs, records their distinct KEEP rationales, and
adds a contrasting full-stack propagation case: `min_output_width = 3000`,
`preferred_bead_width_outer = 5000`, `optimal_width = 4000`, with independent
expected split/add thresholds `0.20` and `0.75`. This additive strengthening
extends the original preserve-and-document goal with explicit user approval.
Implementation edits are confined to test code in
`crates/slicer-core/tests/beading/factory.rs` and the §7 `core` ledger row.
`core-beading-threshold-review` passed independent `spec-review --preflight` on
2026-09-10: S0–S8, AC commands, and Doc Impact all PASS. Corrections replaced
source-text pseudo-oracles with runtime behavior criteria, matched the real
suffixed §7 Ledger heading, and kept only the packet-level gates in the packet
contract while retaining the full verification matrix in `requirements.md`.
Independent synthetic checks accepted accumulated core evidence in a temporary
copy of the real plan and rejected wrong-column, missing-field, invalid-state,
queue-only, incomplete-feature, incomplete-gap, and duplicate-row cases.
The packet remains `draft`; no Cargo or implementation acceptance gates ran.

On 2026-09-10 the user approved generation and independent preflight of
`core-strengthen`, status `draft`, downstream context S, with the standard five
packet documents. The approved test-only scope keeps the existing test names
and strengthens the independent bridge-angle expectation, exact vertical-flow
fallback, analytic triangle-crossing endpoints, and boolean-operation areas,
bounds, and distinct results. Boolean assertions avoid vertex-order pins.
The four source-test surfaces are divided into implementation steps respecting
the per-step edit cap, with a separate §7 `core` ledger update. The wider-bead
oracle remains owned by `core-flow-consolidation`.

The `core-strengthen` artifacts were authored before the user paused generation
for handoff. The preflight before that pause returned `PREFLIGHT BLOCKED`:
after correcting library-test filters and replacing a synthetic-only ledger
AC with a real-state predicate, the remaining finding was that AC-5 accepted
an unrelated feature-qualified test target as validation evidence. A final
automatic correction was dispatched to bind that evidence to the packet's
actual polygon test target/filter, and the author reported it complete but
unreviewed.

`core-strengthen` passed independent `spec-review --preflight` on 2026-09-10
after one correction round: S0-S8, AC commands, and Doc Impact all PASS, 0
blockers and 0 highs at re-run. The AC-5 target-binding correction was
confirmed fixed — an unrelated feature-qualified target is now rejected — but
the corrected lookahead `(?=$|[\s;&|])` also rejected a representative command
written as a markdown code span, which is the style every existing §7
Validation cell uses; the natural in-style write-up would therefore have failed
a correct implementation. The lookahead was widened to `(?=$|[\s;&|\x60])`
(escaped so no literal backtick breaks the AC's own code span) and the prose in
all four affected packet documents was updated to say so. Re-verified after the
fix: the predicate still rejects the real unimplemented `core` row, and across
twelve synthetic controls it accepts the backticked house-style command, the
bare command, and both trailing-flag variants, while rejecting an unrelated
target, a missing `--features host-algos`, a truncated invocation, a
trailing-suffix filter name, state `done`, a dropped oracle token, a duplicate
`core` row, and a valid row placed outside the §7 span.

Grounded premises re-derived against the tree during that preflight:
`bridge_over_infill_tdd` carries an explicit `[[test]]` stanza with no
`required-features` and `polygon_ops_tdd` is auto-discovered (census records
`required: []` for both), while `algos::paint_segmentation` is
`#[cfg(feature = "host-algos")]`, so the feature is load-bearing only for the
two triangle filters and harmless elsewhere. The analytic oracles were traced
to source rather than assumed: `determine_bridging_angle` returns degrees via
`to_degrees().rem_euclid(180.0).max(0.001)` and yields exactly `90.0` for the
horizontal-anchor case; `triangle_z_intersection` produces `(5.0,0.0)`/
`(2.5,5.0)` and `(0.0,0.0)`/`(7.5,5.0)` for the two crossing fixtures;
`flow_correction(0.0,0.0,1.0)` returns exactly `1.0` through the
`planar_length <= f32::EPSILON` branch; and the four boolean areas, bounds, and
component counts follow from the two overlapping squares at 10^4 units/mm.
`shape_signature` is live, not dead — it backs
`result_order_is_deterministic_for_same_input` in the same file, a determinism
pin under `docs/22_test_quality.md` §3. This is an authoring preflight result,
not an implementation acceptance result; no Cargo test, check, or clippy gate
ran, and the packet remains `draft`.

Dependency exports from `core-strengthen`: none (test-only strengthening; no
new production API, test file, or test target).

On 2026-09-10 the user approved the `core-retire` write gate after grounding,
with status `draft` and the standard five packet documents. Three dispositions
were approved:

1. `clip_operation_variants_are_distinct`
   (inline `tests` module of `crates/slicer-core/src/polygon_ops.rs`) is
   **retired**. It is `assert_ne!(ClipOperation::Union, ClipOperation::Difference)`
   over a fieldless enum with a derived `PartialEq`, so discriminant inequality
   holds for every possible compilation and no production defect can falsify it
   (`docs/22_test_quality.md` §2.8, gate rule R1, whose legitimate-form column
   reads "none - retire instead"). Its surviving coverage is queue row #9's
   strengthened `boolean_ops_produce_expected_presence_for_overlapping_squares`,
   which pins per-operation areas, bounds, component counts, and pairwise
   distinction and therefore fails on a swapped match arm in `clip_polygons`.
   The named regression input is recorded with the retirement.

2. `slice_closing_radius_zero_is_noop`
   (`crates/slicer-core/tests/triangle_mesh_slicer_tdd.rs`) is **retired and
   re-homed**, not merely deleted. Its body sets `let r = 0.0_f32` and branches
   on `if r > 0.0`, which is statically false, so it asserts
   `polygons.clone() == polygons` and never calls `apply_slice_closing_radius`;
   deleting the real gate in `crates/slicer-core/src/algos/prepass_slice.rs`
   leaves it green. It is not salvageable as a compile witness because
   `slice_closing_radius_fuses_gap_within_two_r` in the same file already
   carries that surface. The NEG-3 intent moves to the existing
   `host-algos`-gated target `crates/slicer-core/tests/algo_prepass_slice_tdd.rs`
   (`required-features = ["host-algos"]`, census row present), which already
   drives `execute_prepass_slice_single_layer`. Rewriting in place was rejected:
   `triangle_mesh_slicer_tdd` is ungated (census `required: []`), so importing
   the gated `prepass_slice` module would break the default-feature build, and
   gating the whole file would silently compile its other tests to zero under a
   bare `cargo test -p slicer-core` — the false-green hazard AGENTS.md names.

3. The moved test is a **contrast pair**, approved over a sentinel-only move.
   The gate reads `slice_closing_radius` from `RegionMapIR` via
   `rm.config_for(&key)` and takes the `(0.0_f32, OffsetJoinType::Miter)`
   else-branch when `region_map` is `None`, so the r=0 case needs no new
   plumbing but the r>0 case requires a constructed `RegionMapIR` that no test
   in that target builds today. Sentinel-only was rejected because deleting the
   guard degrades to `apply_slice_closing_radius(raw, 0.0)`, an
   `offset(+0)`/`offset(-0)` round-trip that may be geometrically identical —
   which would have rebuilt a false green in the act of removing one. The
   contrast pair asserts both branches through the real prepass path and raises
   the packet's context cost from S to M.

Census reconciliation for this packet is **both**: reconcile now at function
granularity and flag the census scope gap. The move is a clean target-level
delta (`triangle_mesh_slicer_tdd` -1, `algo_prepass_slice_tdd` +1, both with
census rows), while the `polygon_ops.rs` retirement is invisible to the
discovery census, which enumerates integration-test targets only — the
similarly named `polygon_ops_tdd` row is a different file. The packet records
before/after `#[test]` counts for both edited files in the §7 `core` row and
names the census's target-only scope as a program-level remaining gap for the
final wave, since extending
`docs/specs/test-quality-remediation-census.json` to cover lib targets would
mutate a committed artifact every remaining wave depends on.

`core-retire` passed independent `spec-review --preflight` on 2026-09-10 after
two correction rounds, the protocol maximum. Round 1 returned 0 blockers and 2
highs, both authoring defects: the packet asserted that a bare
`cargo test -p slicer-core` would compile the gated target "to zero tests and
still print `ok`", which is the `#![cfg(feature = ...)]` mechanism, not the
`required-features` one — `algo_prepass_slice_tdd` carries no inner cfg
attribute, so Cargo skips the target outright and an explicit
`--test algo_prepass_slice_tdd` fails with `requires the features: host-algos`
(confirmed by probe); and the watched-struct analysis was wrong in both
directions, claiming `ResolvedConfig` is watched when
`docs/21_data_defaults_and_fixtures.md` §7.1 names it as a scanner blind spot
because macro-generated definitions are invisible to the syn watchlist, while
omitting `ObjectMesh` (7 named `pub` fields), which the packet's own new fixture
constructs and which would therefore have failed `cargo xtask check-literals`.

Round 2 returned 0 blockers and 1 high, disclosed by the reviewer as its own
round-1 miss rather than a regression: AC-4's `rg -q 'slice_closing_radius = 0\.0'`
pin was broken in both directions. Because `0.0` is a prefix of `0.04`, a file
containing only the positive arm satisfied it, making the criterion unfalsifiable
for the defect it named — the exact failure class this packet exists to retire —
and because it required `=`, it rejected the field-init FRU form that the
packet's own `design.md` mandates. Replaced with
`slice_closing_radius\s*[:=]\s*0\.0(_?f32)?\s*[,;]`, which accepts the
field-init, assignment, and `f32`-suffixed zero forms and rejects any
positive-only file. The round-3 verification re-derived the pin from the AC text
against 19 independent probe files plus an in-situ rustfmt-shaped test and
returned S0-S8, AC commands, and Doc Impact all PASS with 0 blockers and 0 highs.

Grounded premises re-derived during authoring: `clip_operation_variants_are_distinct`
and `slice_closing_radius_zero_is_noop` each occur exactly once under `crates/`;
the three edited sites hold 21, 12, and 6 `#[test]` fns pre-edit and 20, 11, and
7 post-edit; `execute_prepass_slice_single_layer_impl` hard-codes
`variant_chain: Vec::new()` in its lookup key and `debug_assert!(false, ...)` on
a miss, so a mismatched key panics rather than falling back; `config_for` panics
via `.expect`; `is_modifier_namespace_id` tests bit 63, so `region_id: 0` is
safe; `ResolvedConfig::default().slice_closing_radius` is `0.049`, not `0.0`, so
the gate-off arm must pin zero explicitly; and `RegionMapIR::default()`
pre-seeds `configs[0]` with that default. AC-N1 pins ordered surviving rosters
for all three edited sites, and the reviewer confirmed each against the tree in
file order and exercised three negative controls (collateral deletion, wrong
append position, retired name left behind). This is an authoring preflight
result, not an implementation acceptance result; no Cargo test, check, clippy,
or `check-literals` gate ran, and the packet remains `draft`.

A stated falsifiability limit is recorded in the packet's `design.md` rather than
papered over: the r>0 arm catches an inverted gate, a hard-coded radius, and
broken `ResolvedConfig` plumbing, but whether a pure guard deletion is caught
depends on whether Clipper's `offset(+0)`/`offset(-0)` round-trip perturbs the
contour, which is unmeasured.

Dependency exports from `core-retire`: none (test-only retirement and re-homing;
no new production API, test file, or test target; the target-scoped census in
`docs/specs/test-quality-remediation-census.json` is unchanged because no target
is added or removed).

Resume at the first eligible pending queue row, re-deriving its dependency
status and exports. The core-wave queue (#1–#14) is now fully `generated`
(except #2, `superseded` by design); the next step is decomposing the
remaining crate waves from §§4–5 in their existing order and approving their
packet queue — no rows for those waves exist yet.

`core-brittle` passed independent `spec-review --preflight` on 2026-09-10 after
two correction rounds (final re-run via an independent quick-coder reviewer
after the reviewer lane hit its usage limit; the round-3 verification it
replaced had already been scoped and aborted without findings). Round 1
returned 2 blockers and 5 highs, the load-bearing one being that
`core-retire`'s planned 7th test does not exist in the tree yet
(`core-retire` is draft, not implemented): fixed with an explicit,
name-and-shape-reconciled FORWARD-DEP on draft `core-retire`, with AC-N1
accepting the 6 current roster names optionally followed by exactly that
name. Round 2 returned 0 blockers and 5 highs (witness/assertion pins too
weak, hyphen-adjacent token acceptance, over-permissive validation
lookahead, Doc Impact form): fixed with exact input-const pins, line-anchored
live-assert pins verified to reject commented-out copies, exact mandated
`KEEP-review (core-brittle)` marker sentences unified across all five files,
a both-sides hyphen-exact `qb()`, a flags/backtick-only lookahead, and a
bullet-list Doc Impact with per-entry greps. The final re-run verified every
correction against the real tree, including live `cargo test` runs of all
three AC filters (1 passed each) and the bare-feature 0-passed control, and
returned S0–S8, AC commands, and Doc Impact all PASS. This is an authoring
preflight result, not an implementation acceptance result; the packet remains
`draft`.

Dependency exports from `core-brittle`: none (test-only rationale hardening
plus ledger row; no new production API, test file, or test target).

`core-paint` passed independent `spec-review --preflight` on 2026-09-10 after
two correction rounds. Round 1 returned 0 S-blockers and 4 highs (bare-token
waiver grep, shortened clippy/test-quality gate prefixes, seven-vs-eight and
ten-vs-nine prose conflicts). Round 2 returned 0 S-blockers and 4 new highs,
all grounded before the final correction: AC-2 now pins `deleted == true`
with both endpoints' `arc_indices` empty (verified against `delete_arc` and
`remove_nodes_with_one_arc`); AC-3 names the fixed `2_147_483_648`
(`i32::MAX + 1`) input asserting
`Err(MmuGraphError::CoordinateOverflow(2147483648))` (verified against the
`to_i32` guard, which runs before the zero-length skip, so `&[]` and
degenerate in-range segments stay `Ok`); AC-4 requires the waiver in the 8
lines immediately above the builder probe fn; the plan's `--all-targets`
blanket was scoped to check/clippy with the `--lib`/`--test` mutual-exclusion
rationale. A final focused re-review confirmed the last defect (a real
newline collapsed into the AC-4 predicate by an escape layer, now
backslash-n in all three files: each predicate compiles and fails
pre-implementation with `AssertionError`) and returned S0–S8, AC commands,
and Doc Impact all PASS. This is an authoring preflight result, not an
implementation acceptance result; the packet remains `draft`.

Dependency exports from `core-paint`: none (test-only strengthening plus one
new Err test in existing modules; no new production API, test file, or test
target).

`core-cross` passed independent `spec-review --preflight` on 2026-09-11 with
0 blockers and 0 gate-check highs on the first review (S0–S8, AC commands, and
Doc Impact all PASS; run via an independent explore-lane reviewer after the
reviewer, senior-coder, and debugger lanes hit usage limits — the author was a
separate quick-coder session). The single HIGH was prose-consistency, not a
gate failure: `design.md` and `implementation-plan.md` Step 1 said "five"
markers for `host_wrappers_tdd.rs` while AC-1/AC-3/AC-4 pin seven exact marker
lines (six on retained tests + one above the new test); corrected in place
along with the task-map note, with no remaining `five marker`/`6 markers`
prose in the packet. Grounded premises: the plan's "distinct implementations"
premise was refined during write-gate grounding — SDK offset wrappers
(`host.rs` `offset_polygons`/`offset_polygons_with_miter_limit` via
`offset_polygons_with_optional_miter_limit`, `host_batch.rs`
`offset_polygons_batch`) delegate to core `polygon_ops::offset` /
`offset_with_miter_limit` on native (thin-delegate contract, not distinct
implementations), while SDK `simplify_polygon` (inline collinear-drop) vs core
`expolygons_simplify` (RDP) and SDK `raycast_z_down`/`object_bounds`
(`MeshSource` trait path, no core call) vs core
`AabbTree::bounds`/`raycast_first_hit`/`raycast_all_hits` are genuinely
distinct pairs; the review finding that `offset_with_miter_limit` has zero
coverage anywhere is closed by the one new delegate test
(`offset_polygons_with_miter_limit_clamps_sharp_miter_corners`, 10 mm square
via `square(0, 100_000)`, `-1.0` mm delta, `Miter`, limit `1.2` vs default
`2.0`). Downstream context M as approved (cross-crate, four wrapper
families). This is an authoring preflight result, not an implementation
acceptance result; the packet remains `draft`.

Dependency exports from `core-cross`: one new test-only symbol —
`offset_polygons_with_miter_limit_clamps_sharp_miter_corners`
(`crates/slicer-sdk/tests/host_wrappers_tdd.rs`, `fn ()`, not exported); no
new production API, file, or test target.

`core-parity` passed independent `spec-review --preflight` on 2026-09-11
after one correction round (author: quick-coder session; both reviews by
independent explore-lane sessions). Round 1 returned `PREFLIGHT BLOCKED`
with 0 blockers and 2 highs, both authoring defects: delegation scopes
pointing at `OrcaSlicerDocumented/src/...` paths that do not exist in this
tree (OrcaSlicer is not vendored and no submodule exists — repointed to
canonical upstream OrcaSlicer GitHub blob URLs pinned at
`40eab797c6a60a5949c0f92d00798da414c4b44a`, with path corrections verified
at the pin: `SkeletalTrapezoidationGraph.cpp`/`SkeletalTrapezoidationJoint.hpp`
at `Arachne/` level, `PostProcessor.cpp` at `src/slic3r/GUI/`,
`WallToolPaths.cpp` at `src/libslic3r/Arachne/`, file+function style with no
line numbers), and an arithmetic error in AC-2 (`750_000.0` units claimed as
`7.5` mm at `UNITS_PER_MM = 10_000` — corrected to `75` mm, consistent with
the fixture's mid-r-midpoint rationale). The round-2 re-run also folded in
an exactly-one-`core`-row enforcement in AC-10 (mirroring `core-cross`
AC-7) and returned S0–S8, AC commands, and Doc Impact all PASS with 0
blockers and 0 highs. Grounded premises: all nine §5.1 PARITY homes
verified (beding side table, perpendicular foot, rib-split, node distances,
dumbbell, odd-cap at-cap branch, junction reachability, local module
fallback with explicitly no Orca counterpart, postprocess order); the two
write-gate ambiguities were resolved with on-disk evidence (odd-cap = the
at-cap odd-centre branch in `beading/limited.rs`, not is-odd line-marking;
fallback = the local `arachne_params` default contract). Downstream context
M as approved (nine atomic single-file steps + ledger step). This is an
authoring preflight result, not an implementation acceptance result; the
packet remains `draft`.

Dependency exports from `core-parity`: none (test-only additions plus
ledger row; no new production API, test file, or test target).

Commit this plan's queue update together with the generated packet directory.
