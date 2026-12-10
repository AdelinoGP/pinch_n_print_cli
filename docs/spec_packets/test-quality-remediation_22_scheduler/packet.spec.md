---
packet: test-quality-remediation_22_scheduler
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (Packet Queue row #22; task ids scheduler/SCHED, scheduler/BRITTLE)
---

# Scheduler test-quality wave

## Goal

Every §5.9 scheduler/SCHED and scheduler/BRITTLE item has a recorded disposition. The FIX items land as test-only edits: the fixture and plan tests are parameterized, the manifest-ingestion roster is derived from discovery, and the non-falsifying assertions are replaced with pinned contracts. The census and §7 ledger row for `slicer-scheduler` are refreshed.

## Why

The §5.9 audit items cluster in `crates/slicer-scheduler`, and they share three faults:

- Copy-pasted test families repeat one fixture with one varying input: the `support_type` dedup family, the three accepted-stage tests, and the layer-budget and region-cap boundary tests.
- Some oracles cannot fail:
  - A hand-maintained `NON_PLACEHOLDER` roster lists two modules that no longer exist.
  - Six core-module tests `return` silently when the directory is missing.
  - The global values in the per-tool and per-object resolution tests equal the `ResolvedConfig` defaults, so inheritance is never observed.
  - The error-display tests accept any one of several words.
  - The `dag_cli` integration tests loop over a possibly empty edge list, use `||` edge disjunctions, use `assert_ne!(code, Some(0))` (a panic exit would pass), and keep a test-local copy of `tier_of`.
- Several items in the plan are already resolved on HEAD and only need evidence recorded.

All of these edit one crate's test code, so they form one census-reconciled slice.

## Scope

- In: test functions and `#[cfg(test)]` modules in these `crates/slicer-scheduler` files:
  - `src/manifest.rs`, `src/execution_plan.rs`, `src/validation.rs`;
  - `tests/unit/stage_canon_seam_support_tdd.rs`, `tests/unit/execution_plan_tdd.rs`;
  - `tests/integration/manifest_ingestion_tdd.rs`, `tests/integration/config_resolution_tdd.rs`, `tests/integration/dag_cli_integration.rs`;
  - KEEP-review marker comments only in `tests/integration/config_bounds_enforcement_tdd.rs` and `tests/contract/module_manifest_tdd.rs`.
- In: the `slicer-scheduler` key of `docs/specs/test-quality-remediation-census.json`, and the `scheduler` row of §7 in `docs/specs/test-quality-remediation-plan.md`.
- Out: all production code. That includes `ExecutionPlanError`'s Display text and the missing overflow tuples (see Open questions). **Superseded by the post-closure FWD wave (user-requested):** that wave changes `ExecutionPlanError::RegionMapCapExceeded`, the core `cap_exceeded` diagnostics and `docs/04`; see `## Deviations`. Everything else in the Out list stays out.
- Out: the four `property_*` targets (`required-features = ["property_testing"]`), `raft_claim_conflict_tdd`, and the three `region_split_*` targets. No §5.9 item names them.
- Out: the `src/dag_cli.rs` inline `mod tests`. It owns the private `tier_of` and `flatten_reason` and stays unchanged as the survivor of the integration-side mirror.
- Out: moving the per-file `LoadedModuleBuilder` fixture helpers into one shared cross-binary module (rejected; see Design notes).
- Out: `cargo test --workspace`.

## Depends on

None. Row #22 has no queue dependency, and no prior packet exports a symbol this packet consumes.

## Design notes

### §5.9 disposition (grounded against the tree on 2026-11-27)

| Item | Disposition | Evidence / action |
|---|---|---|
| SCHED `stage_order_tdd.rs` rename→ordering | RESOLVED, KEEP | `crates/slicer-scheduler/tests/stage_order_tdd.rs` holds `every_stage_belongs_to_a_known_phase` and `prepass_stages_precede_layer_stages_precede_postpass_stages`. Both are derived from `slicer_scheduler::execution_plan::STAGE_ORDER` by phase rank, use `expect` non-vacuity guards, and are a 2-test target. No edit. |
| SCHED `stage_order.rs` coverage/uniqueness derivation | RESOLVED, KEEP | `stage_order_index_covers_every_canonical_stage` (`crates/slicer-scheduler/src/stage_order.rs` `mod tests`) asserts that `stage_order_index().len() == STAGE_ORDER.len()`. The map is keyed by stage, so a duplicate `STAGE_ORDER` entry collapses it and fails the test (uniqueness). Coverage holds by construction. No edit. |
| SCHED `config_bounds_enforcement_tdd.rs` two-route retention | RESOLVED, KEEP-review (now three routes) | `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` reaches `ConfigBoundsIndex` by three routes. (1) A `LoadedModuleBuilder` fixture through `single_module_bounds`, covered by `out_of_range_support_threshold_angle_is_rejected`. (2) A real manifest through `load_module_from_paths` on `traditional-support-planner.toml`, covered by `manifest_declared_bound_rejects_out_of_range_value`. (3) The host speed table with no modules, through `host_speed_bounds`, covered by `every_speed_key_is_bounds_checked` and its siblings. Each route can regress on its own (fixture schema parsing, manifest `[config.schema]` ingestion, `slicer_ir::feedrate::speed_bounds` seeding). Both tests in the flagged pair are kept, with markers. |
| SCHED `manifest.rs` builder parameterization | FIX | `manifest::tests` in `crates/slicer-scheduler/src/manifest.rs` builds four modules inline with the same `SemVer` 1.0.0 / `TIER_LAYER` identity block. Add one `builder(id, stage, wasm)` helper and route all four through it. `loaded_module_builder_carries_optional_fields` calls `.placeholder_wasm(false)`, which is already the default, and never asserts it, so that setter is decorative. Flip it to `true` and assert it. |
| SCHED `execution_plan.rs` support_type family | FIX | Six `dedup_tests` cases repeat one two-holder fixture with one varying `support_type`. Merge them into one table test (see below). The unknown `"bogus"` fallback row and the candidates-vs-selection split are retained. |
| SCHED `stage_canon_seam_support_tdd.rs` parameterize | FIX | Three `*_module_is_not_unknown_stage` tests differ only in stage/writes; they become one table. The negative control `genuinely_unknown_stage_is_still_rejected` stays separate and is strengthened to pin the `UnknownStage { module, declared_stage }` payload. |
| SCHED `execution_plan_tdd.rs` boundary merge | FIX | Four layer-index tests become `layer_index_budget_boundaries`. Three region-cap tests become `region_map_cap_boundaries`, as a union of cases with exact `entry_count` for every rejecting row. |
| SCHED `validation.rs` fold | FIX | `report_groups_errors_and_warnings_by_severity` (`crates/slicer-scheduler/src/validation.rs`) cannot catch `is_valid` treating warnings as fatal. Fold in a warnings-only contrast (`is_valid() == true`) and pin each diagnostic's `pass` and `level`. Test count is unchanged. |
| SCHED `dag_cli.rs` merge | FIX | The `src/dag_cli.rs` inline tests stay as the library-level oracle. On the `tests/integration/dag_cli_integration.rs` side:<br>- Replace the test-local tier mirror with literal tier pins taken from the CLI output, plus a closed-set check that calls no production code. Calling `slicer_scheduler::stage_order::tier_of`, which `dag_cli::tier_of` delegates to, would be a self-referential oracle (docs/22 §2.1).<br>- Replace the vacuous serial-edge loop and the `\|\|` disjunction with pinned edges, and pin the exact `claim:sparse-fill` holder set.<br>- Pin exit code `1` from `crates/pnp-cli/src/main.rs` (`DagCmd::Stage` / `DagCmd::Depends` `std::process::exit(1)`). |
| BRITTLE `manifest_ingestion_tdd.rs` roster | FIX | Replace the hard-coded `24` with a set derived from an independent filesystem scan. Replace the `NON_PLACEHOLDER` roster (26 ids, two of them dead: `com.core.paint-segmentation`, `com.core.paint-region-annotator`) with a per-artifact classification that reads component-preamble bytes. Replace the six silent `is_dir()` returns with a loud helper. |
| BRITTLE `config_resolution_tdd.rs` explicit-config | FIX | `resolver_per_tool_overrides_global` uses a global `retract_length = 2.0`, which equals the `ResolvedConfig` default `2.0`. `resolver_per_object_overrides_global` uses a global `top_shell_layers = 3`, which equals the default `3`. The legacy-alias tests never prove that the input differs from the empty-source baseline. Use non-default values and add baseline-differs controls. |
| BRITTLE `module_manifest_tdd.rs` arc tolerance | KEEP-review | `perimeter_modules_declare_arc_tolerance` (`crates/slicer-scheduler/tests/contract/module_manifest_tdd.rs`) pins `perimeter_arc_tolerance` `type = "float"`, `default = 0.0125`, `min = 0.0`, `max = 1.0` exactly, against `classic-perimeters.toml`. Canonical has no `perimeter_arc_tolerance` key. The `0.0125` default equals canonical `RESOLUTION` (`OrcaSlicerDocumented/src/libslic3r/libslic3r.h`) and the `ResolvedConfig` default (`crates/slicer-ir/src/resolved_config.rs` `perimeter_arc_tolerance`). The test uses exact equality with no tolerance to loosen. Keep it unchanged and add a marker. |
| BRITTLE `execution_plan_tdd.rs` error-display word disjunction | FIX | The disjunctions `contains("reduce") \|\| contains("increase")` and `… \|\| contains("split")` each pass on one word. Pin the full remediation clauses that `ExecutionPlanError`'s `Display` emits. For the region cap, those are the three hints that `docs/04_host_scheduler.md` §RegionMapIR Memory Budget Contract requires (`reduce region granularity`, `raise cap`, `split job`). |
| Duplicate wrapper registrations in the bucket mains | NONE FOUND | The `#[test]` wrappers in `crates/slicer-scheduler/tests/integration/main.rs` call `pub fn`s that carry no `#[test]` attribute (`capability_derived_anchor_closure`, `support_family_selection`, `support_family_candidates_are_retained`, `support_family_selection_two_planners_coexist`, `support_family_pairing_rejected`). `tests/unit/main.rs` and `tests/contract/main.rs` are `mod` lines only. |

### Table and helper shapes (locked)

- **Support-family table.** `support_type_family_table_retains_both_holders_and_selects_family` lives in `execution_plan::dedup_tests`. Its rows are `(support_family, support_type, expected_family)`:
  - `(None, None, "traditional")`
  - `(None, Some("tree(auto)"), "tree")`
  - `(None, Some("tree(manual)"), "tree")`
  - `(None, Some("hybrid(auto)"), "tree")`
  - `(None, Some("normal(auto)"), "traditional")`
  - `(None, Some("bogus"), "traditional")` (unknown fallback, retained)
  - additive: `(Some("tree"), None, "tree")`
  - additive: `(Some("tree"), Some("normal(auto)"), "traditional")`, where `support_type` overrides, per `select_support_family`'s doc.

  Each row asserts two things:
  - Candidates: `dedup_same_claim_modules(…, row.support_type)` on the traditional/tree two-holder fixture keeps exactly the id set `{com.core.traditional-support, com.core.tree-support}` with empty diagnostics.
  - Selection: `select_support_family(row.support_family, row.support_type) == expected_family`.

  Every assertion message names the row. `support_type_preferred_module_not_among_candidates_keeps_alphabetical_default` stays separate because its fixture is different (a community holder with no family claim).
- **Layer-budget table.** `layer_index_budget_boundaries` rows, each with one `GlobalLayer`:
  - `0` → `Ok`
  - `MAX_LAYER_INDEX - 1` → `Ok`
  - `MAX_LAYER_INDEX` → `LayerIndexBudgetExceeded { layer_index: MAX_LAYER_INDEX, budget: MAX_LAYER_INDEX }`
  - `u32::MAX` → `LayerIndexBudgetExceeded { layer_index: u32::MAX, budget: MAX_LAYER_INDEX }`

  `layer_budget_check_preempts_module_binding_errors` and `layer_budget_reports_first_offending_layer_deterministically` stay separate (ordering and preemption are distinct contracts).
- **Region-cap table.** `region_map_cap_boundaries` builds one map of `DEFAULT_REGION_MAP_CAP` entries, using the existing `(i / 10, obj-{i % 3}, i)` key shape. It asserts `Ok` at that size. It then extends the same map to `cap + 1` and then to `cap + 7`, using new `region_id`s and distinct `object_id`s, which covers the old exact-count fixture's key shape. After each extension it asserts `RegionMapCapExceeded { entry_count: <exact size>, cap: DEFAULT_REGION_MAP_CAP }`. `DEFAULT_REGION_MAP_CAP` is `750_000` (`crates/slicer-ir/src/slice_ir.rs`), so the map is built once, not three times.
- **Core-modules root.** `core_modules_root()` in `manifest_ingestion_tdd.rs` returns the path and panics, naming the path, when the directory is missing. `modules/core-modules` is committed, so a missing directory is a broken checkout, not a context to skip.
- **Real-component check.** `core_modules_ship_real_component_wasm` is the renamed `core_modules_all_have_placeholder_wasm_flag_set`. For every loaded module:
  - its companion artifact (`LoadedModule::wasm_path`) is longer than 8 bytes;
  - its first 8 bytes equal the component-model preamble `[0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00]`. That expectation comes from the binary format, not from `is_placeholder_wasm`. All 24 in-tree artifacts carry it, measured with `od` on 2026-11-27.
  - `placeholder_wasm()` is `false`.

  The test also asserts that the report contains zero placeholder-warning diagnostics. The stub branch of the classification (`len <= 8` → `true` plus a warning naming the id and byte size) stays owned by the synthetic-fixture tests `placeholder_wasm_is_detected_during_ingestion` and `real_wasm_is_not_flagged_as_placeholder`.
- **Rejected alternative.** A shared cross-binary `LoadedModuleBuilder` fixture module would need a `#[path]` include in every bucket `main.rs`. Each existing helper encodes file-specific stage, claim, or IR defaults, and merging them names no regression input any test would then catch. The parameterization is therefore limited to `manifest.rs`, the file §5.9 names.

### Survivor map

| Retired / changed symbol | Surviving coverage |
|---|---|
| `support_type_tree_selects_tree_support_holder`, `support_type_absent_defaults_to_traditional_support_holder`, `support_type_normal_falls_back_to_traditional_support_holder`, `support_type_tree_manual_selects_tree_support_holder`, `support_type_hybrid_legacy_selects_tree_support_holder`, `support_type_unrecognized_value_falls_back_to_traditional_support_holder` (`src/execution_plan.rs` `dedup_tests`) | `support_type_family_table_retains_both_holders_and_selects_family` keeps all six input rows, including the `"bogus"` fallback, plus two `support_family` rows. The kept-set assertion is strengthened from `len() == 2` to the exact id set. |
| `prepass_seam_planning_module_is_not_unknown_stage`, `prepass_support_geometry_module_is_not_unknown_stage`, `layer_paint_region_annotation_module_is_not_unknown_stage` (`tests/unit/stage_canon_seam_support_tdd.rs`) | `previously_dropped_stages_pass_stage_id_validation` keeps all three rows with their original module ids and IR writes. The paired control is `genuinely_unknown_stage_is_still_rejected`, now pinning the payload. |
| `layer_index_at_budget_boundary_is_rejected`, `layer_index_just_below_budget_is_accepted`, `layer_index_zero_is_accepted`, `layer_index_u32_max_is_rejected_with_budget_error` (`tests/unit/execution_plan_tdd.rs`) | `layer_index_budget_boundaries` keeps all four rows and their exact payloads. |
| `region_map_exceeding_cap_is_rejected`, `region_map_at_cap_is_accepted`, `region_map_cap_reports_exact_computed_entry_count` (`tests/unit/execution_plan_tdd.rs`) | `region_map_cap_boundaries` covers the cap, cap+1 and cap+7 rows. The cap+1 row is strengthened from `entry_count > cap` to exact equality. |
| `core_module_placeholder_warnings_include_module_ids` (`tests/integration/manifest_ingestion_tdd.rs`) | `core_modules_ship_real_component_wasm` asserts zero placeholder warnings on the real tree. On a built tree the old derived count was `0 == 0` and could not fail. The per-id warning text is owned by `placeholder_wasm_is_detected_during_ingestion`. |
| `core_modules_all_have_placeholder_wasm_flag_set` (renamed) | `core_modules_ship_real_component_wasm` (artifact-preamble oracle, no roster). |

### Census and ledger

- Measured baseline at 2026-11-27, from `-- --list` on the working tree:
  - lib `slicer_scheduler`: 57
  - `scheduler_unit`: 43
  - `scheduler_integration`: 92
  - `scheduler_contract`: 27
  - `stage_order_tdd`: 2
- Planned deltas:
  - lib: −5. `src/execution_plan.rs` goes from 15 to 10 `#[test]`.
  - `scheduler_unit`: −7. `tests/unit/execution_plan_tdd.rs` goes from 17 to 12, and `tests/unit/stage_canon_seam_support_tdd.rs` from 7 to 5.
  - `scheduler_integration`: −1. `tests/integration/manifest_ingestion_tdd.rs` goes from 23 to 22.
  - `scheduler_contract`: 0.
  - Unchanged `#[test]` counts: `src/manifest.rs` 14, `src/validation.rs` 1, `tests/integration/config_resolution_tdd.rs` 13, `tests/integration/dag_cli_integration.rs` 10, `tests/integration/config_bounds_enforcement_tdd.rs` 32, `tests/contract/module_manifest_tdd.rs` 5.
- Expected after: lib 52, `scheduler_unit` 36, `scheduler_integration` 91, `scheduler_contract` 27, `stage_order_tdd` 2. Step 1 re-derives the baseline first. If it differs, apply the deltas to the re-derived numbers and record both.
- Census: the committed `slicer-scheduler` key lists 7 test targets. `cargo metadata` reports 12. Those 12 add `region_split_plan_tdd` and the four `property_*` targets with `required: ["property_testing"]`. This drift predates the packet, which adds and removes no targets. The refresh writes the 12-entry list in the file's existing sorted `{target, required}` shape.
- The §7 `scheduler` row becomes state `done`. It lists the retired/changed symbols above, cites the survivor map in this packet, names `cargo test -p slicer-scheduler --lib --test scheduler_unit --test scheduler_integration --test scheduler_contract --test stage_order_tdd` as the validation command, and records the Open-questions follow-ups as the remaining gap.

### Invariants

- No production file changes. A failing assertion that exposes a production defect becomes a follow-up, not a fix.
- No tolerance or canonical pin is loosened. `perimeter_arc_tolerance` stays exact. The canonical speed floors in `config_bounds_enforcement_tdd.rs` are untouched.
- Merges keep the union of cases; no row is dropped.
- KEEP-review markers use the form `// KEEP-review (scheduler): <regression input this test catches>`.
- `scheduler_integration` spawns `pnp_cli` through `pnp_cli_locator::pnp_cli_bin`, which panics if the binary is absent or stale. Every `scheduler_integration` run is therefore preceded by `cargo build -p pnp-cli`.
- `manifest_ingestion_tdd`'s real-tree tests read the staged in-tree guest artifacts (`modules/core-modules/*/*.wasm`, gitignored). Run `cargo xtask build-guests --check` before attributing a failure there, and judge by exit code: 0 fresh, 1 stale, 3 infrastructure error. If `--check` exits 0 but an in-tree artifact is missing or older than its sources, run `cargo xtask build-guests --force`, which refreshes the staged copies.

## Acceptance criteria

All commands run from the workspace root with `set -o pipefail; mkdir -p target`. "Lists" means the named test appears in `-- --list` output; "absent" means `grep -c` of the name in that output prints `0`. Every `--exact` run must report `1 passed`; a `0 passed` run is a failure.

- **AC-1** `execution_plan::dedup_tests::support_type_family_table_retains_both_holders_and_selects_family` passes. Its rows include `Some("bogus")` → `"traditional"`. Each row asserts the exact kept id set `{com.core.traditional-support, com.core.tree-support}` and `select_support_family(..) == expected_family`. `cargo test -p slicer-scheduler --lib -- --exact execution_plan::dedup_tests::support_type_family_table_retains_both_holders_and_selects_family 2>&1 | tee target/test-output.log`
- **AC-2** `stage_canon_seam_support_tdd::previously_dropped_stages_pass_stage_id_validation` passes for `PrePass::SeamPlanning`, `PrePass::SupportGeometry` and `Layer::PaintRegionAnnotation`. `stage_canon_seam_support_tdd::genuinely_unknown_stage_is_still_rejected` pins `UnknownStage { module: "com.example.bogus", declared_stage: "PrePass::NotARealStage" }`. `cargo test -p slicer-scheduler --test scheduler_unit -- stage_canon_seam_support_tdd 2>&1 | tee target/test-output.log` reports `5 passed`.
- **AC-3** `execution_plan_tdd::layer_index_budget_boundaries` and `execution_plan_tdd::region_map_cap_boundaries` pass. The region rows assert `entry_count` equal to `DEFAULT_REGION_MAP_CAP + 1` and `DEFAULT_REGION_MAP_CAP + 7` exactly. `cargo test -p slicer-scheduler --test scheduler_unit -- execution_plan_tdd 2>&1 | tee target/test-output.log` reports `12 passed`.
- **AC-4** `execution_plan_tdd::error_display_includes_layer_budget_remediation` asserts that the message contains `reduce layer count or increase layer height`. `execution_plan_tdd::error_display_includes_region_map_remediation` asserts that the message contains each of `reduce region granularity`, `raise cap` and `split job`. Neither test contains `||`. Same command as AC-3.
- **AC-5** `validation::tests::report_groups_errors_and_warnings_by_severity` asserts that a warnings-only report `is_valid()`, that an error report does not, and that each diagnostic carries the pushed `DagValidationPass` and `DiagnosticLevel`. `cargo test -p slicer-scheduler --lib -- --exact validation::tests::report_groups_errors_and_warnings_by_severity 2>&1 | tee target/test-output.log`
- **AC-6** `manifest::tests::loaded_module_builder_carries_optional_fields` asserts `placeholder_wasm() == true`. All four `LoadedModuleBuilder` sites in `manifest::tests` go through the shared `builder` helper. `cargo test -p slicer-scheduler --lib -- manifest::tests 2>&1 | tee target/test-output.log` reports `14 passed`.
- **AC-7** `manifest_ingestion_tdd::core_modules_directory_is_discoverable_and_all_load` compares the loaded modules' manifest paths against an independent `modules/core-modules/*/*.toml` (non-`Cargo.toml`) scan; the literal `24` is gone. `manifest_ingestion_tdd::core_modules_ship_real_component_wasm` asserts the 8-byte component preamble, `placeholder_wasm() == false`, and zero placeholder warnings for every core module. `manifest_ingestion_tdd::core_module_ids_are_unique` compares the loaded ids against `[module].id` values parsed from that same independent scan, and asserts the scanned ids are duplicate-free. No test in the file contains `is_dir()` followed by `return`. `cargo build -p pnp-cli && cargo test -p slicer-scheduler --test scheduler_integration -- manifest_ingestion_tdd 2>&1 | tee target/test-output.log` reports `22 passed`.
- **AC-8** In `config_resolution_tdd`, the per-tool global is `retract_length` ≠ `2.0` and the per-object global is `top_shell_layers` ≠ `3`. Each of `resolver_per_tool_overrides_global`, `resolver_per_object_overrides_global`, `legacy_first_layer_line_width_alias_resolves` and `legacy_support_overhang_angle_alias_resolves` asserts that its input differs from an empty-source `resolve` of the same field. `cargo build -p pnp-cli && cargo test -p slicer-scheduler --test scheduler_integration -- config_resolution_tdd 2>&1 | tee target/test-output.log` reports `13 passed`.
- **AC-9** In `dag_cli_integration`:
  - `dag_stage_unknown_id_exits_nonzero` and `dag_depends_unknown_module_exits_nonzero` assert `status.code() == Some(1)`.
  - `dag_depends_for_known_module_returns_global_edges` asserts a downstream edge with `to == "com.core.infill-linker"`.
  - `dag_stages_against_core_modules_returns_known_stages` pins literal tiers from the CLI JSON: `Layer::Infill` → `"per_layer"`, `PrePass::LayerPlanning` → `"prepass"`, `PostPass::LayerFinalization` → `"postpass"`. It also asserts that every reported `tier` is in the literal set `{"prepass", "per_layer", "postpass"}`. The test calls no `slicer_scheduler` function.
  - `dag_stage_layer_infill_returns_serial_edges_with_flat_reasons` asserts `!serial_edges.is_empty()` and that an edge exists with `from == "com.core.raft-default"`, `reason == "ir_write_read: SliceIR"`, and `to` equal to a measured `Layer::Infill` peer. If the measured list is empty (first [FWD]), the test is instead renamed to `dag_stage_layer_infill_reports_its_core_modules`, has no `serial_edges` loop, and asserts `modules` contains `com.core.gyroid-infill`. Either outcome is recorded in `## Deviations`.
  - `dag_claims_returns_interchangeable_for_multi_holder_claims` asserts that the `claim:sparse-fill` holder ids, sorted, are exactly `["com.core.gyroid-infill", "com.core.lightning-infill", "com.core.rectilinear-infill"]`. This set comes from the manifests' `[claims].holds`, re-verified at Step 6.

  `cargo build -p pnp-cli && cargo test -p slicer-scheduler --test scheduler_integration -- dag_cli_integration 2>&1 | tee target/test-output.log` reports `10 passed`.
- **AC-10** `out_of_range_support_threshold_angle_is_rejected`, `manifest_declared_bound_rejects_out_of_range_value` and `perimeter_modules_declare_arc_tolerance` each carry a `// KEEP-review (scheduler):` marker. Their assertions are unchanged: the arc-tolerance test still pins `Some(0.0125)`, `Some(0.0)` and `Some(1.0)` exactly. `grep -c 'KEEP-review (scheduler)' crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` prints `2`; the same grep on `crates/slicer-scheduler/tests/contract/module_manifest_tdd.rs` prints `1`.
- **AC-11** The rosters match the planned deltas: lib 52, `scheduler_unit` 36, `scheduler_integration` 91, `scheduler_contract` 27, `stage_order_tdd` 2. If Step 1 re-derived a different baseline, the expected values are that baseline plus the deltas. `cargo build -p pnp-cli && cargo test -p slicer-scheduler --lib --test scheduler_unit --test scheduler_integration --test scheduler_contract --test stage_order_tdd -- --list 2>&1 | tee target/test-output.log`, then `grep -E '^[0-9]+ tests' target/test-output.log`.
- **AC-12** `python -c "import json;d=json.load(open('docs/specs/test-quality-remediation-census.json'));s=d['slicer-scheduler'];print(len(s),[t['required'] for t in s if t['target']=='property_scheduler'])"` prints `12 [['property_testing']]`. `grep -qE '^\| scheduler \| done \|' docs/specs/test-quality-remediation-plan.md` exits 0.
- **AC-N1** The 18 retired or renamed names are absent from the AC-11 `--list` log:
  - the six `support_type_*_support_holder` tests;
  - `prepass_seam_planning_module_is_not_unknown_stage`, `prepass_support_geometry_module_is_not_unknown_stage`, `layer_paint_region_annotation_module_is_not_unknown_stage`;
  - `layer_index_at_budget_boundary_is_rejected`, `layer_index_just_below_budget_is_accepted`, `layer_index_zero_is_accepted`, `layer_index_u32_max_is_rejected_with_budget_error`;
  - `region_map_exceeding_cap_is_rejected`, `region_map_at_cap_is_accepted`, `region_map_cap_reports_exact_computed_entry_count`;
  - `core_module_placeholder_warnings_include_module_ids`, `core_modules_all_have_placeholder_wasm_flag_set`.

  For each listed name, `grep -c` of that name in `target/test-output.log` prints `0`.
- **AC-N2** The negative controls still reject:
  - `genuinely_unknown_stage_is_still_rejected` (AC-2);
  - the `MAX_LAYER_INDEX` and `u32::MAX` rows (AC-3);
  - the cap+1 and cap+7 rows (AC-3);
  - the `Some(1)` exit codes (AC-9).

  The diff is path-limited to the base SHA recorded at Step 1. `git diff --stat "$(cat target/tqr22-base.sha)" -- crates/slicer-scheduler docs/specs/test-quality-remediation-census.json` lists only files named under Scope. The plan's §7 row and this packet's own `packet.spec.md` bookkeeping are outside that path filter (the filter names the census file but not `docs/specs/test-quality-remediation-plan.md`); AC-12 checks the row. In each `crates/slicer-scheduler/src` file, every hunk of `git diff "$(cat target/tqr22-base.sha)" -- crates/slicer-scheduler/src` lies inside `mod tests` / `mod dedup_tests`, which the reviewer confirms by reading it.

## Verification

- `cargo xtask build-guests --check` (exit code: 0 fresh, 1 stale → rebuild, 3 infrastructure error)
- `cargo build -p pnp-cli`
- `set -o pipefail; cargo test -p slicer-scheduler --lib --test scheduler_unit --test scheduler_integration --test scheduler_contract --test stage_order_tdd 2>&1 | tee target/test-output.log`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-scheduler/src/manifest.rs crates/slicer-scheduler/src/execution_plan.rs crates/slicer-scheduler/src/validation.rs crates/slicer-scheduler/tests/unit/stage_canon_seam_support_tdd.rs crates/slicer-scheduler/tests/unit/execution_plan_tdd.rs crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs crates/slicer-scheduler/tests/integration/config_resolution_tdd.rs crates/slicer-scheduler/tests/integration/dag_cli_integration.rs crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs crates/slicer-scheduler/tests/contract/module_manifest_tdd.rs` reports `0 finding(s)`, or every finding carries a `// test-quality:` waiver.

## Docs impact

Original wave: none — the change was test-only, with no IR, WIT, scheduler, claim, manifest, host-service or SDK contract changes. The only non-test artifacts it touched are the program's own census key and §7 ledger row, both checked by AC-12.

Post-closure FWD wave (below): `docs/04_host_scheduler.md` §RegionMapIR Memory Budget Contract gains the explicit five-contributor bound on the overflow diagnostic. The `ExecutionPlanError::RegionMapCapExceeded` shape changed (a Rust planning-error API, not an IR/WIT/manifest/host-service/SDK contract); no other doc describes that variant.

## Open questions

- [RESOLVED post-closure] `docs/04_host_scheduler.md` §RegionMapIR Memory Budget Contract requires the overflow diagnostic to name the "top contributing `(object_id, region_count, layer_count)` tuples". `ExecutionPlanError::RegionMapCapExceeded` (`crates/slicer-scheduler/src/execution_plan.rs`) now carries `top_contributors: Vec<RegionMapContributor>` (new public type, plus `REGION_MAP_TOP_CONTRIBUTORS = 5`), and its `Display` prints every tuple as `(object_id, region_count, layer_count)`. `docs/04` records the five-contributor bound. See `## Deviations` → "Post-closure FWD wave".
- [RESOLVED at Step 6] The `dag stage Layer::Infill` serial-edge shape was unmeasured at authoring (no `pnp_cli` binary was present). Step 6 measured it **nonempty** — `com.core.raft-default` writes `SliceIR`, which its five `Layer::Infill` peers read — and `dag_stage_layer_infill_returns_serial_edges_with_flat_reasons` pins the measured `ir_write_read: SliceIR` edge from `com.core.raft-default` to `com.core.gyroid-infill`. The empty-list fallback (drop the loop and rename the test to `dag_stage_layer_infill_reports_its_core_modules`) did not apply. See `## Deviations` → "Step 6 measurements". The vacuous loop must not come back.
- [RESOLVED post-closure] The `support_family_selection` wrapper in `crates/slicer-scheduler/tests/integration/main.rs` ran three `pub fn`s under one `#[test]`, so a failure named only the wrapper. It is now three `#[test]` wrappers (`support_family_selection`, `support_family_candidates_are_retained`, `support_family_selection_two_planners_coexist`), so a failure names the scenario. Not a duplicate registration and not a §5.9 item; the REG-style review item is closed the same way.

## Deviations

### Step 1 baseline (re-derived 2026-12-06)

- `git rev-parse HEAD` = `20413c357894a04ab372f0e17a141cd63e6cc6af`, recorded at `target/tqr22-base.sha`. `git status --porcelain -- crates/slicer-scheduler docs/specs/test-quality-remediation-census.json` was empty, so no pre-existing dirty path needs discounting under AC-N2.
- `cargo xtask build-guests --check` exit `0` (guests fresh; no rebuild).
- The `-- --list` roster reproduces the packet's 2026-11-27 baseline exactly: lib 57, `scheduler_unit` 43, `scheduler_integration` 92, `scheduler_contract` 27, `stage_order_tdd` 2. No delta adjustment is needed; AC-11's planned "after" values (52 / 36 / 91 / 27 / 2) stand.
- Per-file `#[test]` counts also match the packet: `manifest.rs` 14, `execution_plan.rs` 15, `validation.rs` 1, `stage_canon_seam_support_tdd.rs` 7, `execution_plan_tdd.rs` 17, `manifest_ingestion_tdd.rs` 23, `config_resolution_tdd.rs` 13, `dag_cli_integration.rs` 10, `config_bounds_enforcement_tdd.rs` 32, `module_manifest_tdd.rs` 5.
- Because the baseline matched, no Step-1 packet defect was found.

### Step 6 measurements (taken from `target/debug/pnp_cli.exe` before the edits)

- `dag stage Layer::Infill` returns a **nonempty** `serial_edges` list, so the packet's nonempty branch applies. The measured pin is `from = "com.core.raft-default"`, `to = "com.core.gyroid-infill"`, `reason = "ir_write_read: SliceIR"`; the test is not renamed to `dag_stage_layer_infill_reports_its_core_modules`.
- `dag depends com.core.gyroid-infill` reports downstream edge `com.core.gyroid-infill -> com.core.infill-linker`, matching the packet's pin.
- `dag claims` reports `claim:sparse-fill` holders exactly `["com.core.gyroid-infill", "com.core.lightning-infill", "com.core.rectilinear-infill"]`; the default `pnp-cli` build registers no integrated modules (`slicer_integrated_modules::integrated_registrations()` is feature-gated and the default features are off), so no measured superset is needed.
- `dag stages` pins `Layer::Infill` -> `per_layer`, `PrePass::LayerPlanning` -> `prepass`, `PostPass::LayerFinalization` -> `postpass`, and every reported tier is in `{"prepass", "per_layer", "postpass"}`.
- `ResolvedConfig` defaults that AC-8's baseline-differs controls rely on: `retract_length` 2.0, `top_shell_layers` 3, `support_threshold_angle` 30.0, `initial_layer_line_width` `ResolvedFloatOrPercent { value: 0.0, is_percent: false }`. The packet's chosen inputs (1.25, 6, 55.0, 0.4) therefore all differ from an empty-source resolve, so no substitute value was needed.

### Step 5 scan scope

`core_module_manifest_paths` scans root-level `*.toml` as well as every immediate subdirectory's, mirroring `discover_manifest_paths` in `crates/slicer-scheduler/src/manifest.rs`. On this tree that resolves to the 24 subdirectory manifests and zero root-level ones, so AC-7's `modules/core-modules/*/*.toml` set is byte-identical; the extra root-level arm only keeps the derivation honest if a manifest ever moves up one level, and it adds no test input today.

### Step 8 reconciliation (2026-12-06)

- Roster after the edits, from the AC-11 `--list` run: lib 52, `scheduler_unit` 36, `scheduler_integration` 91, `scheduler_contract` 27, `stage_order_tdd` 2 — exactly the planned deltas applied to the re-derived baseline, so no adjustment was needed.
- AC-N1: all 18 retired/renamed names grep `0` in the `--list` log; the five merged/renamed survivors (`support_type_family_table_retains_both_holders_and_selects_family`, `layer_index_budget_boundaries`, `region_map_cap_boundaries`, `previously_dropped_stages_pass_stage_id_validation`, `core_modules_ship_real_component_wasm`) grep `1` each.
- Census: the `slicer-scheduler` key now lists the 12 `kind == ["test"]` targets from `cargo metadata --no-deps`; the four `property_*` targets carry `required: ["property_testing"]`. This closes the pre-existing 7-vs-12 drift; the packet added and removed no target.
- §7 `scheduler` row set to `done`, with the survivor map, the validation command and the two Open-questions follow-ups as the remaining gap at closure; the post-closure wave below closes both, so the row's remaining-gap cell now reads `none`, and its validation cell records 53 / 36 / 93 / 27 / 2.
- Gates, all run on the final tree: `cargo build --workspace` PASS; `cargo xtask build-guests --check` exit 0; the five-binary test run PASS with 0 failed; `cargo check --workspace --all-targets` PASS; `cargo clippy --workspace --all-targets -- -D warnings` PASS (exit 0; the only `warning:` line is cargo's third-party future-incompat notice for `nom`/`quick-xml`, which is present on an unmodified build too); `cargo xtask check-literals` 0 violations; `cargo xtask check-test-quality --report` over the ten touched paths 0 findings.
- Path scope: `git diff --stat` against the base SHA lists exactly the ten Rust files plus `docs/specs/test-quality-remediation-census.json`. The plan's §7 `scheduler` row and this packet's own file are outside AC-N2's path filter; AC-12 checks the row.
- No production file changed: the `git diff` over `crates/slicer-scheduler/src` touches only `mod tests` (`manifest.rs`, `validation.rs`) and `mod dedup_tests` (`execution_plan.rs`).
- No deviation opened a production defect at closure; both `[FWD]` items were subsequently closed by the post-closure FWD wave below.

### Review notes (2026-12-06)

- Full packet-scope `spec-review` verdict: **APPROVED WITH NOTES**, zero Critical and zero High findings. Two Medium notes were fixed in this packet's own text and re-reviewed: M1 (the measured `dag stage Layer::Infill` serial-edge bullet was still tagged `[FWD]`) is retagged `[RESOLVED at Step 6]` with a pointer to `## Deviations`; M2 (two sentences described a dirty working tree that no longer exists) are reworded, including AC-N2's justification sentence, without changing the criterion's substance.
- The Low note L1 (the `claim:sparse-fill` holder set is a literal) is left as designed: the Design notes lock the exact measured set and forbid the `>=` fallback, so an added holder must be a reviewed decision — the pin failing on an addition is the intent, not the docs/22 §2.4 stays-green pattern.
- The follow-up full review's Low note L2 (AC-N2's new parenthetical claimed `docs/specs/` was excluded wholesale) is fixed with the reviewer's suggested wording in AC-N2 and in the Step 8 "Path scope" line: the filter names the census file but not the plan file, and this packet's own file is likewise outside it.

### Post-closure FWD wave (2026-12-06, user-requested)

Both remaining `[FWD]` items are closed. This is the first change in this packet that touches production code; the precedent is the post-closure FWD waves in packets 17, 19 and 20.

**1. `RegionMapCapExceeded` now names its top contributors (production + docs + tests).**

- `crates/slicer-scheduler/src/execution_plan.rs`:
  - new `pub const REGION_MAP_TOP_CONTRIBUTORS: usize = 5`;
  - new `pub struct RegionMapContributor { object_id, region_count, layer_count }` whose `Display` renders `(object_id, region_count, layer_count)`;
  - `ExecutionPlanError::RegionMapCapExceeded` gains `top_contributors: Vec<RegionMapContributor>`;
  - `region_map_top_contributors` groups the map's keys by object, counts entries and distinct `global_layer_index` values, orders by region count descending, then layer count descending, then object id ascending, and truncates to the bound;
  - `Display` prints `top contributing (object_id, region_count, layer_count) tuples: [...]` before the unchanged remediation clause.
- `crates/slicer-scheduler/src/lib.rs` re-exports both new names.
- `docs/04_host_scheduler.md` §RegionMapIR Memory Budget Contract records the five-contributor bound and the ordering.
- Why a scheduler-local type: `slicer-scheduler` does not depend on `slicer-core` (core sits below it in the dependency graph), so the scheduler crate cannot reuse `TopContributor`; its rendering uses the doc's literal tuple form. The wave's review found the core-side diagnostic was **not** equivalent: `RegionMappingError::CapExceeded` carried the same three fields, but both of its construction sites (`cap_exceeded` and the whole-plan precheck in `execute_region_mapping_inner`) computed `layer_count` map-wide — identical for every contributor and contradicting `TopContributor`'s own field docs — and ordered ties by `HashMap` iteration. Both sites now share one `collect_top_contributors` helper with the same per-object counting and total order as the scheduler's, so the docs/04 ordering holds for both diagnostics; the only duplication left is the three-field shape.
- Tests (core side): `algo_region_mapping_tdd::region_map_cap_exceeded_names_top_contributors_deterministically` builds a 9-entry, 3-layer, 6-object plan and pins the exact top five (`obj_a`/`obj_c`/`obj_d` at 2 regions over 2 layers, then `obj_b`/`obj_e` at 1/1, `obj_f` truncated) across five repeated calls; a map-wide `layer_count` would read 3 and the ties would follow hash order, so both defects fail it.
- Tests:
  - `execution_plan_tdd::region_map_cap_boundaries` pins the exact contributor lists at cap+1 (three base objects at `CAP / 3` regions over `CAP / 10` layers, plus one overflow object) and at cap+7 (top five of ten objects: proves region-count ordering, the object-id tie-break and the five-row truncation).
  - new lib test `region_map_cap_tests::top_contributors_order_deterministically_and_truncate` pins region-count order, the layer-count tie-break (`beta` 3/2 before `alpha` 3/1), the object-id tie-break (`delta` before `epsilon`) and truncation (`zeta` dropped) on a six-object map.
  - `execution_plan_tdd::error_display_includes_region_map_remediation` pins the label, both rendered tuples and the three remediation clauses.

**2. The `support_family_selection` wrapper is split.**

- `crates/slicer-scheduler/tests/integration/main.rs` runs the three `pub fn`s under three separate `#[test]` wrappers (`support_family_selection`, `support_family_candidates_are_retained`, `support_family_selection_two_planners_coexist`), so a failure names the scenario. `support_family_pairing_rejected` (1:1) is unchanged.

**Rosters after the wave** (AC-11 command): lib 53, `scheduler_unit` 36, `scheduler_integration` 93, `scheduler_contract` 27, `stage_order_tdd` 2. The lib delta is the new contributor test; the integration delta is the wrapper split (+2). The census key is unchanged (no target added or removed).

**Gates on the wave's tree:** `cargo test -p slicer-core --features host-algos --test algo_region_mapping_tdd` (25 passed, including the new contributor test); `cargo check -p slicer-core --features host-algos,property_testing --all-targets` (the feature-gated property targets that consume `top_contributors` compile); `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask check-literals` (0 violations); `cargo xtask check-test-quality --report` over the six touched Rust files (0 findings) and `cargo xtask build-guests --check` (exit 0). The §7 validation cell now records 53 / 36 / 93 / 27 / 2 and its remaining-gap cell reads "none".

**§7 row repair.** The row's retired-symbols cell spelled the `||` disjunction with two literal pipes, which split the Markdown table into extra columns. While updating the row for this wave the text became `logical-OR`, and every row of the §7 table now parses as six columns.
