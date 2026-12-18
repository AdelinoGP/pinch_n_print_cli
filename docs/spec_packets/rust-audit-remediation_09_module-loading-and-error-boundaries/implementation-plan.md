# Implementation Plan: module-loading-and-error-boundaries

Ten findings across seventeen steps. Each finding stands alone: where a defect needs a
failing-first proof and then a fix, the proof's step comes first; where the two are the same
edit, the step carries both. Every step leaves `cargo check --workspace --all-targets` clean
and no step mixes two findings. Land them in any order **except** where stated:

- `BUG-11` is Steps 1-3 (tests, ingestion, fail-closed half) and `BUG-10` is Steps 4-5;
  both are scheduler/wasm-host only and touch no guest input.
- `INV-07` is Step 6, `LLM-06` is Step 7, and both edit
  `crates/slicer-scheduler/src/manifest.rs`. Do Step 6 first: its fallout is one test
  assertion, while Step 7 rewrites 140 call sites in the same files. Reversing them means
  editing those 140 sites twice.
- `INV-05` is Steps 8-9, `INV-06` is Steps 10-11. Both are host-only across `slicer-gcode`,
  `slicer-model-io` and `pnp-cli`, and independent of everything else here.
- Host-only but single-step: `INC-07` (Step 12, `pnp-cli` visual-debug version gates) and
  `INC-08`'s `SliceRunError` half (Step 15, `crates/slicer-runtime/src/run.rs` — `slicer-runtime`
  is not compiled into any guest).
- Guest-input crates, one step each: `INC-01` (Step 13, `crates/slicer-ir` plus
  `crates/slicer-macros`), `INC-08`'s `apply_to` half (Step 14, `crates/slicer-sdk`) and
  `MX-012` (Step 16, `crates/slicer-sdk` plus `modules/core-modules/support-surface-ironing`).
  Each ends with `cargo xtask build-guests` and a `--check` exit 0. Guests are not rebuilt by
  `cargo build` or `cargo test`, so a green module test binary can be running yesterday's
  `.wasm`.
- Step 17 is docs, gates and closure.

Baseline provenance for any number this plan re-measures: none is required by this packet —
every criterion is a typed-value or count assertion, not a captured digest or golden. If a
step ends up measuring something (a message byte length, a fixture digest), record
`git rev-parse HEAD`, the uncommitted paths, the cargo profile, the enabled features and
`CARGO_TARGET_DIR` beside it (`docs/spec_packets/README.md` gotcha 9).

Test-command discipline throughout: every `cargo test` tees to `target/test-output.log`
(`… 2>&1 | tee target/test-output.log`) and inspection reads that file, never a re-run
(AGENTS.md §Test Discipline). A missed `| tee target/test-output.log` is a discipline slip,
not a formatting preference — read the file, not the console.

## Step 1: Failing-first tests for the external skip

- Objective: pin that the scan survives one malformed external manifest, that an integrated
  registration's failure is still `Err`, and that the three ADR-mandated fatal kinds are
  still `Err` on disk.
- Surface:
  - `crates/slicer-scheduler/tests/integration/manifest_skip_tdd.rs` (new file) — add
    `malformed_external_manifest_is_skipped_with_error_diagnostic` (AC-1),
    `malformed_integrated_registration_stays_fatal` (AC-N1) and
    `adr_mandated_fatal_ingest_kinds_stay_fatal` (AC-N10). Model the fixture helpers on
    `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs`'s `ModuleFixture`,
    `write_module_in` and `valid_manifest_toml` — re-declare the three locally, because that
    file's copies are private to its binary and `crates/slicer-scheduler/tests/common/` has no
    aggregator (its helpers are reached per-file through
    `#[path = "common/<file>.rs"] mod <file>;`, as `crates/slicer-scheduler/tests/property_config.rs`
    does). A shared module here would have to add a `#[path]` include to every scheduler test
    binary for two fixture functions this packet is otherwise not touching.
    **Pass `with_wasm = true` for both AC-1 fixtures.** `ingest_manifest` calls
    `ensure_same_stem_wasm_exists` before it parses anything, so a malformed manifest with no
    companion `.wasm` returns `LoadErrorKind::MissingWasm` and AC-1's `Schema` assertion can
    never hold; the valid module needs its `.wasm` too, or it is skipped and `report.modules`
    is empty.
    AC-N10's three fixtures need the same `with_wasm = true`, and **one manifest per root**:
    the criterion expects `Err`, the scan stops at the first fatal error, and
    `discover_manifest_paths` sorts the paths it returns — so a second manifest in the same
    root makes which one fails a question of file naming instead of the shape under test.
    Build each from `valid_manifest_toml` and mind TOML's scoping rules — `paint_only = true`
    is **prepended**, because a bare key binds to the last table header and appending it after
    `[hints]` would parse as `hints.paint_only` (the round would then pass for the wrong
    reason); the two `[[region_split]]` blocks **append** after `[hints]`, because `[[…]]`
    opens a new root-level array-of-tables. Use `semantic = "material"` at
    `priority = 101` (registered `100`) for the core mismatch and any name outside
    `CORE_REGION_SPLIT_PRIORITIES` at `priority = 999` (floor `1000`) for the community case,
    both with `value_type = "tool_index"`.
  - `crates/slicer-scheduler/tests/integration/main.rs` — add `mod manifest_skip_tdd;`.
    Without the `mod` line the file never compiles and
    `cargo test -p slicer-scheduler --test scheduler_integration -- malformed_external`
    reports `0 tests` as a pass (`docs/spec_packets/README.md` gotcha 4).
- Fallout: none — the file is new. AC-1 fails against the live tree (the live `?` propagates
  `LoadErrorKind::Schema`); AC-N1 and AC-N10 **pass** today, because the live `?` already
  makes every ingest failure fatal. They are the guards the fix must not break, not REDs —
  record them as such rather than forcing a failing assertion.
- Verify: `cargo test -p slicer-scheduler --test scheduler_integration -- manifest_skip_tdd 2>&1 | tee target/test-output.log`
- Done when: `malformed_external_manifest_is_skipped_with_error_diagnostic` fails on the
  `expect("a malformed external manifest must not abort the scan")` call, while
  `malformed_integrated_registration_stays_fatal` and
  `adr_mandated_fatal_ingest_kinds_stay_fatal` pass — they are the guards the fix must not
  break.

## Step 2: Diagnose and skip at ingestion

- Objective: record an external ingest failure as an `Error` diagnostic plus a
  `SkippedModule`, keep scanning, keep integrated failures fatal, and keep the three
  ADR-mandated fatal invariant kinds fatal on disk (ADR-0018, ADR-0071).
- Surface:
  - `crates/slicer-scheduler/src/manifest.rs` `SkippedModule`: new public struct —
    `path: PathBuf`, `module_id: Option<ModuleId>`, `reason: LoadError` — deriving
    `Debug, Clone, PartialEq`. Doc each field; `module_id` is `Some` only when the manifest
    parsed far enough to name itself — the three fatal kinds never become skips at all, and
    their `LoadError` carries no id to recover (see below).
  - Same file `LoadModulesReport`: add `pub skipped: Vec<SkippedModule>` with a doc sentence
    naming what lands there and why it is not in `diagnostics` alone (the id is needed by the
    fail-closed check in Step 3).
  - Same file: add `fn is_adr_fatal_ingest_kind(kind: &LoadErrorKind) -> bool` — one
    documented arm per ADR clause, `LoadErrorKind::CorePriorityMismatch { .. }`,
    `LoadErrorKind::CommunityPriorityBelowFloor { .. }` (ADR-0018 §Decision, each of which
    says "a fatal `LoadErrorKind::…`") and `LoadErrorKind::PaintOnlyWithoutRegionSplit`
    (ADR-0071 §Decision), `false` otherwise. Note in its doc comment that ADR-0018 spells the
    first one `CoreSemanticPriorityMismatch` while the live enum spells it
    `CorePriorityMismatch`, and that `CorePriorityOutOfRange` — the unrelated
    `module.priority` range check — is deliberately not a member.
  - Same file `load_modules_from_roots_with_integrated`: in the disk loop replace
    `let result = ingest_manifest(&manifest_path, &wasm_path)?;` with a `match` whose `Err`
    arm first asks `if is_adr_fatal_ingest_kind(&error.kind) { return Err(error); }` — those
    three kinds stay fatal, unamended, per §`BUG-11`'s carve-out — and otherwise pushes
    `LoadDiagnostic { level: DiagnosticLevel::Error, path: error.path.clone(),
    field: error.field.clone(), message: error.message.clone() }` plus one `SkippedModule`,
    then `continue`s. Do not change the tier-5 loop's `?`: add a doc sentence beside it
    stating that embedded TOML is a build-time invariant (ADR-0056), so its failure stays
    fatal while a disk manifest's does not.
  - Same file `ingest_manifest`: keep returning `Result`. The classification decision belongs
    in the scan loop, not in the parser — the single-manifest entry points
    (`load_module_from_paths`, `crates/pnp-cli/src/plugin_cmd.rs`, and the audit checks) must
    keep seeing `Err`.
- New contract: `SkippedModule` and `LoadModulesReport::skipped` are new public
  `slicer-scheduler` surface. Re-export `SkippedModule` from `crates/slicer-scheduler/src/lib.rs`
  beside the existing `LoadDiagnostic`/`LoadError` re-exports, and add it to the
  `crates/slicer-runtime/src/lib.rs` transitional re-export block if that block names the
  sibling types.
- Fallout: three tests in `crates/slicer-runtime/tests/plugin_acceptance_tdd.rs` assert
  whole-scan failure through `load_modules_from_roots(...).expect_err(...)` —
  `plugin_manifest_refuses_duplicate_page_name`, `plugin_installed_bundle_audit_refuses_modified_wasm`
  and `plugin_broken_manifest_without_stage_is_refused`. All three become `Ok` plus an
  `Error` diagnostic plus a `skipped` row; rewrite them to assert the diagnostic's `path`,
  `field` and `message` (a `LoadDiagnostic` has no `kind` — `level`, `path`, `field`,
  `message`) plus the `skipped` row's `reason.kind`, instead of the returned error. Their CLI
  halves
  (`pnp_cli plugin page-data`) stay assertions on exit code 1 — that half is Step 3's.
  Do not delete any of the three: each pins a distinct ingest rejection (duplicate page,
  tampered bundle, missing `[stage]`) and every one of them is reachable from a shipped
  command.
- Fallout, `LoadModulesReport`'s new field: none beyond the struct itself.
  `rg -nE 'LoadModulesReport[[:space:]]*\{' crates/ modules/ xtask/` matches only the
  definition (`crates/slicer-scheduler/src/manifest.rs:681`) — **0 struct-literal sites
  workspace-wide** — and the single construction is `LoadModulesReport::default()` at `:716`,
  so `pub skipped: Vec<SkippedModule>` needs no site edit. Re-derive the count rather than
  trusting it if the tree has moved.
- Verify: `cargo test -p slicer-scheduler --test scheduler_integration 2>&1 | tee target/test-output.log`
  then `cargo test -p slicer-runtime --test plugin_acceptance_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-1, AC-N1 and AC-N10 pass, the three `plugin_acceptance_tdd` cases are rewritten
  and green, and the rest of `scheduler_integration` (including
  `bad_root_is_skipped_with_diagnostic_and_other_roots_still_load` and
  `all_roots_bad_returns_ok_with_empty_modules_and_error_diagnostics`) is unchanged and green.

## Step 3: Fail closed only when the skipped module is required

- Objective: make a skipped module that a loaded module names in `compatibility.requires`
  fail the live load with a typed error, and report the skip reason to the two consumers that
  name a module directly.
- Surface:
  - `crates/slicer-wasm-host/src/execution_plan_live.rs` `LiveModuleLoadError`: add
    `SkippedRequiredModule { module_id: ModuleId, required_by: Vec<ModuleId>, reason: LoadError }`
    with a `Display` arm naming the module, the sorted `required_by` list and
    `reason.path`/`reason.message` — an operator must be able to fix the TOML from the
    message alone.
  - Same file `load_live_modules_for_plan_manifest_first`: after
    `load_modules_from_roots_with_integrated(...)` returns, before `assemble_registry`,
    resolve `report.skipped` against `report.modules.iter().flat_map(|m| m.requires_modules())`.
    Build the map skip-id → sorted requiring ids, and return the first (deterministic: order
    by `module_id`) as `Err(Box::new(LiveModuleLoadError::SkippedRequiredModule { .. }))`.
    Skips whose `module_id` is `None` never reach this check. Add a doc paragraph on the
    function stating the rule and the two things it deliberately does not do (no escalation
    for an unrequired skip; integrated failures never appear here because they are fatal
    upstream).
  - `crates/pnp-cli/src/plugin_cmd.rs` `run_plugin_page_data`: before the
    `plugin module '<id>' not found in search paths` fallback, look the requested id up in
    `report.skipped` and, on a hit, return an error naming the skipped manifest's path,
    field and message (reuse the existing `format!` style; no new error type in a CLI).
  - `crates/slicer-runtime/tests/integration/live_module_loading_tdd.rs` — add
    `skipped_module_required_by_a_loaded_module_fails_the_live_load` (AC-2) and
    `unrequired_skipped_module_loads_and_is_reported` (AC-N2), reusing the file's existing
    temporary-root helpers.
  - `crates/slicer-runtime/tests/plugin_acceptance_tdd.rs` — add
    `plugin_skipped_manifest_reports_ingest_reason` (AC-3) beside the three rewritten cases.
- New contract: `LiveModuleLoadError::SkippedRequiredModule` is new public
  `slicer-wasm-host` surface, re-exported through `crates/slicer-runtime/src/lib.rs` with the
  enum. Packet 10 (`transform-and-coord-ssot`) and Packet 19 do not consume it; it exists for
  operators and for `run_slice`'s error text.
- Fallout: `crates/slicer-runtime/src/run.rs` maps every `LiveModuleLoadError` through
  `SliceRunError(format!(...))` at three `load_modules_from_roots_with_integrated` call sites
  and through `load_live_modules_for_plan_manifest_first`'s `.map_err`. Those sit down for no
  reason: the new variant only needs `Display` to be right. Its class assignment happens in
  Step 15 with the rest of `SliceRunError`'s typing — do not pre-empt it here.
- Verify: `cargo test -p slicer-runtime --test integration -- live_module_loading_tdd 2>&1 | tee target/test-output.log`
  then `cargo test -p slicer-runtime --test plugin_acceptance_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-2, AC-N2 and AC-3 pass; `pnp_cli module diagnose` on a root with one broken
  manifest exits 1 and prints the `error` diagnostic (already true via
  `crates/slicer-runtime/src/diagnose.rs`; confirm with a `cargo run -p pnp-cli -- module diagnose
  --module-dir <tmp>` smoke, not a new test).

## Step 4: Failing-first tests for the config-registry panic

- Objective: pin that a module-schema disagreement is a typed `Err` and that it reaches the
  live composition root, before removing the panic.
- Surface:
  - `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` — add
    `config_schema_type_disagreement_is_a_typed_error` (AC-4). Build two modules with
    `LoadedModuleBuilder` whose `ConfigSchema` declares a non-host key `test_conflict_key`
    (not a host-declared key like `layer_height`, which would add host provenance as a third
    declarer) with `field_type` `"float"` and `"int"`. In Step 4, drive it through the existing
    `ConfigBoundsIndex::from_modules(&modules)` so the RED fails by panicking inside
    `assemble_config_registry`; in Step 5, switch the call to
    `ConfigBoundsIndex::try_from_modules(&modules)` and assert
    `matches!(err, RegistryLoadError::TypeDisagreement { ref key, ref declarers } if key == "test_conflict_key" && declarers.len() == 2)`.
    No `#[should_panic]` — the assertion is the proof it does not panic.
- Fallout: `ConfigBoundsIndex::try_from_modules` does not exist until Step 5, so Step 4's
  failing-first test calls `ConfigBoundsIndex::from_modules(&modules)` directly (producing the
  live panic RED) and Step 5 updates that one call to `try_from_modules(&modules)` + the `Err`
  match assertion.
- Verify: `cargo test -p slicer-scheduler --test scheduler_integration -- config_schema_type_disagreement 2>&1 | tee target/test-output.log`
- Done when: the test fails by panicking inside `assemble_config_registry` (`explicit panic`,
  message `loaded module config schemas must reconcile`) rather than on an assertion, so Step
  5 has a panic to remove.

## Step 5: One fallible registry constructor

- Objective: remove the panic, add the fallible module-schema constructor, and switch the two
  production call sites and the panicking test call sites over.
- Surface:
  - `crates/slicer-scheduler/src/config_resolution.rs` `assemble_config_registry`: return
    `Result<ConfigSchemaRegistry, RegistryLoadError>` — `assemble_registry(...).map(|outcome| outcome.registry)`,
    no `unwrap_or_else`. Import `RegistryLoadError` from `slicer_config` beside the existing
    `ConfigSchemaRegistry` import.
  - Same file: add `fn host_only_registry() -> ConfigSchemaRegistry` = the empty-declaration
    `assemble_config_registry(&[])` with its `expect` and a doc comment stating the argument
    the spec records (only static `HostChannels::from_live()` rows; a `RegistryLoadError`
    needs two declarations for one key, so this is not reachable from module data). Point
    `ConfigBoundsIndex::empty()` and `from_declarations` at it.
  - Same file `ConfigBoundsIndex`: rename `from_modules` to `try_from_modules` returning
    `Result<Self, RegistryLoadError>`; keep the doc comment, adding a sentence that a
    reconciliation failure is `RegistryLoadError` per ADR-0067's reconciliation rule ("Type
    must agree across all declarers. Disagreement is a load error."). Delete `from_modules`
    outright — no deprecated shim (`docs/spec_packets/README.md` / no wrapper shims).
  - `crates/slicer-runtime/src/run.rs`: both
    `ConfigBoundsIndex::from_modules(loaded.bindings.iter().map(|b| &b.module))` sites become
    `ConfigBoundsIndex::try_from_modules(...).map_err(|error| SliceRunError(format!("config registry assembly failed: {error}")))?`.
    Keep the message prefix style of the surrounding code; Step 15 re-types it.
- New contract: `ConfigBoundsIndex::try_from_modules<'a, I>(modules: I) -> Result<Self, RegistryLoadError>`
  where `I: IntoIterator<Item = &'a LoadedModule>` — the same bound `from_modules` has, so the
  four call sites and their closure map exactly.
- Fallout:
  - `try_from_modules` replaces a panicking constructor. Enumerate the replacements with
    `rg -n 'ConfigBoundsIndex::from_modules' crates/ modules/ xtask/` and re-derive the list —
    at authoring time it is three production/doc sites
    (`crates/slicer-runtime/src/run.rs` twice,
    `crates/slicer-scheduler/src/config_resolution.rs`'s doc links,
    `crates/slicer-ir/src/feedrate.rs`'s doc reference) plus ~18 test sites:
    `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (eleven),
    `crates/slicer-scheduler/tests/integration/config_resolution_tdd.rs`,
    `crates/slicer-runtime/tests/common/perimeter_harness.rs`,
    `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs`,
    `crates/slicer-runtime/tests/integration/perimeter_spatial_capture.rs`,
    `crates/slicer-runtime/tests/contract/resolved_config_view_tdd.rs` (two),
    `crates/slicer-runtime/tests/contract/config_view_encapsulation_source_tdd.rs` and
    `crates/slicer-runtime/tests/executor/source_identity_repair_tdd.rs`. Each becomes
    `try_from_modules(..).expect("fixture schemas reconcile")`, except the two
    `crates/slicer-runtime/src/run.rs` sites
    above, which propagate.
  - Doc-comment references in `crates/slicer-scheduler/src/config_resolution.rs` and
    `crates/slicer-ir/src/feedrate.rs` name `from_modules`; update them with the rename, or
    `cargo doc` links break silently.
  - `crates/slicer-scheduler/tests/property_config.rs` and
    `crates/slicer-scheduler/tests/property_config_contracts.rs` use
    `from_declarations` — unaffected by the rename, but both are
    `required-features = ["property_testing"]` targets: a default
    `cargo test -p slicer-scheduler` never compiles them (AGENTS.md §Feature-gated test files
    report green when they don't compile). Run them explicitly, each through its own
    runner: `property_config.rs` enforces the registry property context
    (`missing_property_context` under a plain `cargo test` is the intended result), so run
    it via `cargo xtask test --summary --properties --property H-CONFIG-BOUNDS --tier routine`;
    `property_config_contracts.rs` is registry-context-independent, so run it via
    `cargo test -p slicer-scheduler --features property_testing --test property_config_contracts`.
  - Adding a private `host_only_registry()` and a new `Result` return does not touch any
    struct literal, so `cargo xtask check-literals` stays quiet.
- Verify: `cargo test -p slicer-scheduler --test scheduler_integration 2>&1 | tee target/test-output.log`
  then `cargo xtask test --summary --properties --property H-CONFIG-BOUNDS --tier routine 2>&1 | tee target/test-output.log`
  (registry-backed runner for `property_config.rs`; a plain `cargo test` of that binary fails
  by design with `missing_property_context`)
  then `cargo test -p slicer-scheduler --features property_testing --test property_config_contracts 2>&1 | tee target/test-output.log`
  then `cargo check --workspace --all-targets 2>&1 | tee target/test-output.log` (AC-5: the
  two `crates/slicer-runtime/src/run.rs` bounds sites do not compile unless they propagate)
- Done when: AC-4 and AC-5 pass — `rg -n 'panic!\("loaded module config schemas must reconcile' crates/`
  and `rg -n 'ConfigBoundsIndex::from_modules' crates/ xtask/` both return nothing (the two
  manifest TOML comments under `modules/core-modules/*-support-planner/*.toml` are prose and
  outside AC-5's code gate), and the workspace checks clean.

## Step 6: A builder default that is loadable

- Objective: `max_ir_schema` becomes `Option<SemVer>` so "unset" means "no upper bound", and
  the DAG validation reads it that way.
- Surface:
  - `crates/slicer-scheduler/src/manifest.rs`: `LoadedModule::max_ir_schema` becomes
    `pub(crate) max_ir_schema: Option<SemVer>`; the accessor becomes
    `pub fn max_ir_schema(&self) -> Option<SemVer>`; `LoadedModuleBuilder`'s field becomes
    `Option<SemVer>` defaulting to `None` in `new()`, and its `max_ir_schema(v: SemVer)` setter
    stores `Some(v)` — the setter's signature must not change, or all ~60 chained call sites
    rewrite for nothing. Doc both the field and the accessor: `None` means no upper bound, and
    it is what an in-process builder gets.
  - `crates/slicer-scheduler/src/validation.rs` `validate_ir_versions`: the condition becomes
    `semver_lt(request.host_ir_schema_version, module.min_ir_schema) || module.max_ir_schema.is_some_and(|max| !semver_lt(request.host_ir_schema_version, max))`.
    Leave `SchedulerError::IrVersionIncompatible`'s fields alone (the `required` slot still
    reports `min_ir_schema`; see the packet's third open question).
  - `crates/slicer-scheduler/tests/integration/manifest_skip_tdd.rs` — add
    `builder_default_max_ir_schema_is_unbounded` (AC-6) and
    `explicit_max_ir_schema_is_still_enforced` (AC-N3). Drive `validate_startup_dag` with a
    `DagValidationRequest` whose `host_ir_schema_version` is
    `slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION`; assert no
    `DagValidationPass::IrVersionCompatibility` error for the default-built module and one for
    the `semver(0, 0, 1)` build. AC-N3's manifest half reads
    `module.max_ir_schema() == Some(SemVer { major: 0, minor: 0, patch: 1 })`.
- Fallout: `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs`'s
  `assert_eq!(module.max_ir_schema(), semver(2, 0, 0))` becomes
  `assert_eq!(module.max_ir_schema(), Some(semver(2, 0, 0)))`. That is the only reader
  assertion in the tree; re-confirm with `rg -n 'max_ir_schema\(\)' crates/ modules/ xtask/`.
  The nine test helper builders and one `#[cfg(test)]` fixture that omit `.max_ir_schema(..)`
  need no edit — that is the point of the change — but each becomes loadable, so any test that
  was implicitly asserting a rejection must be re-read. No `LoadedModule { .. }` struct
  literal exists outside the struct's own definition (every construction goes through the
  builder), so the field's type change has no literal fallout — re-confirm with
  `rg -n 'LoadedModule \{' crates/ modules/ xtask/`.
- Verify: `cargo test -p slicer-scheduler --test scheduler_integration 2>&1 | tee target/test-output.log`
  then `cargo test -p slicer-scheduler --test scheduler_unit 2>&1 | tee target/test-output.log`
  then `cargo test -p slicer-runtime --test unit -- dag_validation_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-6 and AC-N3 pass, `dag_validation_tdd`'s existing
  `IrVersionIncompatible` case is unchanged and green, and no manifest parser path changes
  (the key stays `required_semver`, so every shipped manifest still lands `Some`).

## Step 7: Delete `LoadedModuleBuilder::new`'s ignored argument

- Objective: remove the dead fourth parameter and its three meaningless values from 140 call
  sites.
- Surface:
  - `crates/slicer-scheduler/src/manifest.rs` `LoadedModuleBuilder::new`: drop
    `_legacy_world: impl Into<String>` and the `stage`/`wasm_path` adjacency reflows to
    `(id, version, stage, wasm_path)`. Update the three doc blocks that describe it: the
    `LoadedModule` construction paragraph ("the four manifest-derived identity fields"), the
    builder's own paragraph ("Its fourth positional argument is an ignored legacy slot …"),
    and the `new` doc line ("the identity fields and an ignored legacy slot").
  - Every call site: delete the fourth argument line/segment. Enumerate with
    `rg -n 'LoadedModuleBuilder::new' crates/ modules/ xtask/` — 140 sites across 101 files at
    authoring time; `slicer_schema::TIER_LAYER`, `String::new()` and `"perimeters-module"` are
    the three values to delete.
  - `crates/slicer-scheduler/src/manifest.rs` `ingest_manifest_text`: its own call passes
    `String::new()`; it collapses to four arguments like the rest.
- New contract: none — a parameter is removed. The builder is `pub` API used only in-tree
  (community modules reach it through the SDK, not through `slicer-scheduler`), so no external
  caller breaks.
- Fallout:
  - Unused imports. `slicer_schema` is imported in files whose only use was `TIER_LAYER`;
    delete those imports rather than `#[allow(unused_imports)]`, and keep
    `slicer_schema::TIER_LAYER` itself (real constant, live consumers in
    `crates/slicer-schema/src/lib.rs`).
  - Feature-gated test targets. Several call sites are inside `#[cfg(test)]` modules and
    `property_testing`-gated binaries; `cargo check --workspace --all-targets` catches the
    former, and the latter need
    `cargo check -p slicer-scheduler --features property_testing --all-targets` plus
    `cargo check -p slicer-core --features host-algos --all-targets`. A missed gated site is
    a compile error hiding behind a green narrow run.
- Verify: `cargo check --workspace --all-targets 2>&1 | tee target/test-output.log` then
  `cargo test -p slicer-scheduler --test scheduler_unit 2>&1 | tee target/test-output.log`
- Done when: AC-15 holds — the workspace checks clean,
  `rg -n '_legacy_world:' crates/ modules/ xtask/` returns nothing, and the builder's docs no
  longer describe an ignored slot.

## Step 8: Failing-first tests for the duplicate `entity_id`

- Objective: pin the duplicate as a typed error, in the emitter that actually aliases the
  profiles.
- Surface:
  - `crates/slicer-gcode/tests/gcode_emit_tdd.rs` — add
    `duplicate_entity_id_is_a_typed_emit_error` (AC-7) and
    `distinct_entity_ids_keep_their_own_speed_profiles` (AC-N4), reusing
    `print_entity_fixture_with_id`, `layer_with_entity` and the file's existing
    `GCodeEmitter` fixture. AC-7: one layer, `global_layer_index == 3`, two entities both
    `entity_id == 7`; assert the returned `Err(GCodeEmitError::DuplicateEntityId { layer_index: 3, entity_id: 7 })`.
    AC-N4: ids `7` and `8` with different `speed_profiles` rows; assert each entity's emitted
    `F` values match its own factor and not the other's.
- Fallout: none. No existing gcode test builds two entities with the same id, and the helper
  that would (`print_entity_fixture_with_id`) already documents the uniqueness contract in its
  doc comment.
- Verify: `cargo test -p slicer-gcode --test gcode_emit_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-7 fails by panicking under `debug_assert` with the message naming
  `entity_id 7` and the layer Z, and AC-N4 passes.

## Step 9: Raise it from `emit_instance`

- Objective: replace the `debug_assert` with a returned `Err` on the one path both drivers
  share.
- Surface:
  - `crates/slicer-gcode/src/error.rs` `GCodeEmitError`: add
    `DuplicateEntityId { layer_index: u32, entity_id: u64 }` with a `#[error(...)]` message
    naming both and the consequence ("entity_ids must be unique per layer"), and doc that it
    maps to `PostpassError::GCodeEmit` like its neighbours.
  - `crates/slicer-gcode/src/emit.rs` `emit_instance`: replace the `debug_assert!` with
    `if !seen_entity_ids.insert(entity.entity_id) { return Err(GCodeEmitError::DuplicateEntityId { layer_index: layer.global_layer_index, entity_id: entity.entity_id }); }`
    and keep the explanatory comment block, rewritten to state that the error is now the
    boundary. `emit_instance` already returns `Result<InstanceSummary, GCodeEmitError>` and is
    the single loop both the by-layer and by-object drivers use, so no second site needs the
    check — verify that with `rg -n 'ordered_entities.iter().enumerate()' crates/slicer-gcode/src/emit.rs`
    before assuming it.
  - `crates/slicer-runtime/src/postpass.rs` — the exhaustive `GCodeEmitError` → `PostpassError`
    map gains an arm for the new variant, mapping to
    `PostpassError::GCodeEmit { message }` and formatting the layer and id.
- New contract: `GCodeEmitError::DuplicateEntityId { layer_index: u32, entity_id: u64 }`.
- Fallout: the `crates/slicer-runtime/src/postpass.rs` map is exhaustive, so the crate does
  not compile until the arm
  lands — do both edits in this step. If
  `crates/slicer-gcode/tests/property_gcode.rs`'s generator ever emits two entities with one
  id in a layer, the new hard error turns a property into a failure; check the generator's
  id assignment with `rg -n 'entity_id' crates/slicer-gcode/tests/property_gcode.rs` before
  running `--features property_testing`.
- Verify: `cargo test -p slicer-gcode --test gcode_emit_tdd 2>&1 | tee target/test-output.log`
  then `cargo test -p slicer-gcode 2>&1 | tee target/test-output.log`
- Done when: AC-7 and AC-N4 pass, every other `slicer-gcode` binary is green, and
  `rg -n 'debug_assert!' crates/slicer-gcode/src/emit.rs` no longer matches the entity-id
  assertion.

## Step 10: Failing-first tests for the malformed plate

- Objective: pin that "cannot tell" is not reported as "fits", at the library and at the CLI.
- Surface:
  - `crates/slicer-model-io/tests/bed_placement_tdd.rs` — add
    `malformed_bed_shape_is_undetermined` (AC-8) and
    `bed_overflow_classifies_fits_and_exceeds` (AC-N5). AC-8's four inputs are the ones the
    criterion lists; assert the `BedShapeDefect` variant per input rather than just
    `Undetermined`. AC-N5 rewrites the two existing assertions
    (`bed_overflow_mm(&mesh, &square).expect("must report overflow")` and
    `assert_eq!(bed_overflow_mm(&mesh, &square), None)`), not deletes them.
  - `crates/pnp-cli/src/main.rs` — add `bed_warning_reports_a_malformed_plate` (AC-9) to the
    file's existing `#[cfg(test)] mod printable_area_tests` (or as a sibling
    `#[cfg(test)] mod bed_warning_tests` right beside it, registered at that same module scope;
    `mod scad_placement_tests` is the precedent for a second module in this file). It is the
    module that already covers `parse_printable_area`, which is half of what AC-9 asserts, so
    extending it keeps the bed-shape tests in one place; `use super::{bed_warning,
    read_bed_shape};` and `tempfile` (already a `pnp-cli` dev-dependency) cover the rest.
    `pnp_cli`'s `[[bin]]` target is `crates/pnp-cli/src/main.rs`, so this runs under
    `cargo test -p pnp-cli --bin pnp_cli`.
- Fallout: AC-9 needs a pure function to assert on; Step 11 extracts it. Write the test against
  `bed_warning(mesh, bed_shape, infinite_y) -> Option<String>` (the name Step 11 creates) and
  record the RED as a compile error **for AC-9 only** — the behaviour under test does not exist
  as a callable yet, which is a legitimate add-then-fill (this is the shape
  `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` already uses for
  capacity-rejecting builders). AC-8's RED is a real assertion failure and must be.
- Verify: `cargo test -p slicer-model-io --test bed_placement_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-8 fails on the `Undetermined` expectation for all four inputs (the live
  `Option` returns `None`, which the rewritten assertion reads as `Fits`), and AC-N5 passes
  against the live values it re-encodes.

## Step 11: Classify the bed answer and report it

- Objective: give the malformed-plate case its own answer and get it in front of the operator.
- Surface:
  - `crates/slicer-model-io/src/loader.rs`: add `pub enum BedShapeDefect { TooFewPoints,
    OddCoordinateCount, NonFinite, Degenerate }` and
    `pub enum BedOverflow { Fits, Exceeds { x_mm: f32, y_mm: f32 }, Undetermined { reason: BedShapeDefect } }`,
    both `Debug, Clone, Copy, PartialEq` with doc'd fields, and change
    `bed_overflow_mm` to return `BedOverflow`: classify the slice first (length `< 6` →
    `TooFewPoints`; odd length → `OddCoordinateCount`; a non-finite component → `NonFinite`;
    `max_x <= min_x || max_y <= min_y` → `Degenerate`) then fall through to the existing
    AABB-overflow arithmetic unchanged. Keep `bed_extent_mm`'s `Option` signature — it has
    other consumers and this finding is about `bed_overflow_mm`'s conflation.
  - `crates/slicer-model-io/src/lib.rs` — export `BedOverflow` and `BedShapeDefect` from the
    same `pub use loader::{…}` list that carries `bed_overflow_mm` and `bed_extent_mm`.
  - `crates/pnp-cli/src/main.rs`: extract
    `fn bed_warning(mesh: &slicer_ir::MeshIR, bed_shape: &[f64], infinite_y: bool) -> Option<String>`
    from `warn_if_off_bed`'s body — `Exceeds` keeps the current text verbatim (including the
    `belt_printer_infinite_y` X-only narrowing), `Undetermined` gets its own text naming the
    defect variant and the coordinate count, `Fits` returns `None`. `warn_if_off_bed` becomes
    `if let Some(message) = bed_warning(..) { eprintln!("{message}"); }`.
  - Same file `read_bed_shape`: change the private helper's return type to
    `(Vec<f64>, Option<String>)` so a malformed authored `printable_area` returns
    `(ResolvedConfig::default().printable_area, Some(warning))` naming `printable_area` and the
    250×250 fallback, and a valid or absent `printable_area` returns `(coords, None)`. The one
    caller in the `slice` path prints the warning via `if let Some(msg) = warning { eprintln!("{msg}"); }`,
    and `bed_warning_reports_a_malformed_plate` asserts the `Some(warning)` / `None` return
    directly without needing stderr capture.
- New contract: `slicer_model_io::BedOverflow` and `slicer_model_io::BedShapeDefect` are new
  public `slicer-model-io` surface. Nothing else in the tree calls `bed_overflow_mm` outside
  `crates/pnp-cli/src/main.rs` and the test file above, so the signature change has no further
  fallout (`rg -n 'bed_overflow_mm' crates/ modules/ xtask/`).
- Fallout: `crates/pnp-cli/src/main.rs`'s warning string currently carries a run of spaces
  where a line was joined ("… by {over_x:.2} mm in X and              {over_y:.2} mm in Y").
  Keep or fix it deliberately — AC-N5 does not assert on it, and a formatting fix here would
  change an operator-visible line in a step about classification. Leave it, and note it.
- Verify: `cargo test -p slicer-model-io --test bed_placement_tdd 2>&1 | tee target/test-output.log`
  then `cargo test -p pnp-cli --bin pnp_cli 2>&1 | tee target/test-output.log`
- Done when: AC-8, AC-N5 and AC-9 pass, and
  `rg -n 'bed_overflow_mm' crates/ modules/ xtask/` shows no consumer still matching on
  `Option`.

## Step 12: Fix the visual-debug version gates

- Objective: replace all five exact-version disjunctions in `visual_debug.rs` with ordered
  comparisons, so `1.4.0` carries the 1.3.0 field and the next version cannot repeat the
  defect.
- Surface:
  - `crates/pnp-cli/src/visual_debug.rs`: add `fn schema_rank(version: &str) -> Option<u8>` and
    `fn schema_at_least(declared: &str, floor: &str) -> bool` beside `schema_supported`, with
    doc comments stating that the rank table is the supported set and that adding a version
    means adding a rank, not a new equality chain.
  - Same file `schema_supported`: becomes `schema_rank(version).is_some()`.
  - Same file `strict_options`: becomes `schema_at_least(schema_version, VERSION_1_1)`. Over
    the supported set that is exactly today's four-way disjunction (`1.0.0` excluded, `1.1.0`
    through `1.4.0` included) and over an unsupported string `schema_rank` is `None`, so it
    stays `false` as it does today. It is in this step because it is the fourth
    `== VERSION_1_…` chain in the file and because the Done-when grep below cannot match only
    `legend_version_for` while it stands.
  - Same file `run_model_source`'s `scheduled_layer_zs`: gate on
    `schema_at_least(req.schema_version, VERSION_1_3)`.
  - Same file `run_visual_debug`'s `is_v1_2_plus` and `is_v1_4`: become
    `schema_at_least(req.schema_version, VERSION_1_2)` and
    `schema_at_least(req.schema_version, VERSION_1_4)`. `legend_version_for` keeps its chain —
    it records a distinct fact (which legend a version writes) and its chain is exhaustive by
    construction over the supported set, so it is the one intentional `== VERSION_1_…`
    consumer left.
  - `crates/pnp-cli/tests/layer_range_scope_visual_debug_tdd.rs`: add
    `scheduled_layer_zs_is_emitted_for_schema_1_4` (AC-12) and
    `scheduled_layer_zs_is_absent_below_1_3` (AC-N7), reusing the file's existing model-source
    request builder and its `scheduled_layer_zs` JSON reader.
- Fallout: `is_v1_2_plus` gates the silhouette/view option rejection paths, `is_v1_4` the
  preparation bundle, and `strict_options` the typed `deny_unknown_fields` options parse
  (`run_visual_debug` line ~985 and the `VisualizationSpec` read at line ~233); all four are
  behaviour-preserving rewrites over the same supported set, so no test should move. Run the
  whole `visual_debug_*` family rather than one file, because those gates feed several:
  `cargo test -p pnp-cli --test visual_debug_validation_tdd --test
  visual_debug_request_bundle_tdd --test visual_debug_silhouette_bundle_tdd --test
  preparation_visual_bundle_tdd 2>&1 | tee target/test-output.log`.
- Verify: `cargo test -p pnp-cli --test layer_range_scope_visual_debug_tdd 2>&1 | tee target/test-output.log`
  then the sweep above.
- Done when: AC-12 and AC-N7 pass, and `rg -n '== VERSION_1_' crates/pnp-cli/src/visual_debug.rs`
  matches only `legend_version_for` — today it reports fourteen lines across `strict_options`,
  `schema_supported`, `legend_version_for`, `is_v1_2_plus`, `is_v1_4` and the
  `scheduled_layer_zs` gate, so a single unconverted chain shows up as a second function.

## Step 13: One region-id rule, fatal in the guest glue

- Objective: make the guest parse the canonical spelling fatally, through one rule owned by
  `slicer-ir`, and keep the host's verdict identical.
- Surface:
  - `crates/slicer-ir/src/slice_ir.rs`: add `pub struct RegionIdParseError` (a `String` of the
    offending input, `Display` naming it) and
    `pub fn parse_canonical_region_id(raw: &str) -> Result<RegionId, RegionIdParseError>` moving
    the exact rule from `crates/slicer-wasm-host/src/host.rs` (decimal `u64`, and
    `parsed.to_string() == raw` so leading zeros, signs, whitespace and hex all fail). Keep the
    host's message wording (`expected canonical decimal u64 string with no leading zeros, got
    '<raw>'`) in the `Display` so no operator-visible text moves.
  - `crates/slicer-wasm-host/src/host.rs` `parse_canonical_region_id`: become
    `slicer_ir::parse_canonical_region_id(raw).map_err(|error| error.to_string())`, keeping
    `pub(crate)` and the eleven call sites untouched (seven in `host.rs`, three in
    `marshal/in_.rs`, one in `marshal/out.rs`). Replace the doc comment's "Kept
    host-side (not in `slicer-ir`) so a host-only boundary validator does not force a guest
    rebuild" with the new ownership statement (both sides of the WIT boundary need one rule;
    `INC-01`), and record in that comment why ADR-0003 does not forbid the move: the parser
    names no `wit_bindgen` type, so it is not one of the per-world conversions ADR-0003 keeps
    generated inside each guest.
  - `crates/slicer-macros/src/lib.rs`: `__slicer_parse_region_id` already exists with the
    right rule but is emitted inside the finalization world's glue only, so no layer world can
    call it. Emit a second copy of the same token definition from `layer_stage_helpers(stage)` —
    the helper stream **every** `build_layer_*_glue` splices
    (`#preamble #aliases #helpers #stage_helpers`), so the emitted `fn` lands in the same
    `mod __slicer_<stage>_world_export` scope as the `layer_light_helpers` /
    `layer_glue_helpers` bodies and as the per-stage `#arm` bodies — and make its body
    `::slicer_ir::parse_canonical_region_id(raw).map_err(|error| error.to_string())`, keeping
    the `Result<u64, ::std::string::String>` signature. Leave the existing definition inside
    `build_finalization_world_glue` where it is (a different world module, so the two do not
    collide) so the finalization call site and its `match … __slicer_error_out(..)` at the
    `entity.region_key.region_id` conversion are untouched. Then replace **all six** falls:
    - `layer_light_helpers` / `__slicer_adapt_slice_regions` —
      `r.region_id().parse().unwrap_or(0)` → `__slicer_parse_region_id(&r.region_id())` +
      `map_err(|message| ::slicer_sdk::error::ModuleError::fatal(3, message))`, propagated by
      making the helper return `Result<Vec<_>, ModuleError>`;
    - `layer_light_helpers` / `__slicer_support_plan_from_view` —
      `entry.region_id.parse().unwrap_or(*region_id)` →
      `__slicer_parse_region_id(&entry.region_id).map_err(..)?` (the helper already returns
      `Result<_, ModuleError>`);
    - `layer_glue_helpers` / `__slicer_adapt_perimeter_regions` —
      `r.region_id().parse().unwrap_or(0)`, same treatment as the slice adapter;
    - `layer_glue_helpers` / `__slicer_adapt_perimeter_regions` —
      `wall_source_region_id`'s `.map(|s| s.parse().unwrap_or(0))` →
      `.map(|s| __slicer_parse_region_id(&s)).transpose().map_err(..)?` so the `Option` shape
      survives;
    - `layer_stage_helpers` / the `WitOrderedEntityView` drain —
      `e.region_key.region_id.parse().unwrap_or(0)` → `__slicer_parse_region_id(&e.region_key.region_id)`
      + `map_err(..)?`;
    - `build_layer_infill_postprocess_glue`'s arm body / the `sdk_prior_infill` conversion —
      `r.region_id.parse().unwrap_or(0)` → `__slicer_parse_region_id(&r.region_id)` +
      `map_err(..)?`.
    `__slicer_adapt_slice_regions` and `__slicer_adapt_perimeter_regions` change
    their return type to `::std::result::Result<::std::vec::Vec<_>,
    ::slicer_sdk::error::ModuleError>` and their eight call sites in the `build_layer_*_glue`
    arms take `match __slicer_adapt_slice_regions(&regions) { Ok(v) => v, Err(e) => return
    Err(__slicer_error_out(e)) }`.
  - `crates/slicer-ir/tests/ir_tests.rs` — add
    `canonical_region_id_accepts_only_the_canonical_spelling` (AC-10).
  - `crates/slicer-macros/tests/all_worlds_glue_tdd.rs` — add
    `region_id_parse_has_no_zero_alias` (AC-11) beside the file's existing source-level guards
    on `crates/slicer-macros/src/lib.rs`, and start it with the waiver comment the other five
    carry, e.g. `// test-quality: source guard — the glue is wasm32-only; protects the single
    region-id rule across all six layer-world parse sites`. State in its doc comment why a
    source guard is correct here (`#[cfg(target_arch = "wasm32")]` glue is unreachable from a
    host test, which is what this file exists for) and that the waiver is required:
    `docs/22_test_quality.md` §2.5 lists the source-grep assertion as a false-green pattern
    whose legitimate use must be waived by name, and §5's `cargo xtask check-test-quality`
    fails an unwaived finding. The waiver names the wasm32-only glue (the use the file's five
    existing guards established) and the guard also fits §2.5's legitimate form (a): it pins
    the absence of the retired `parse().unwrap_or(0)` spelling until the wasm32 glue has a
    behavioural witness, which is what `closure_api_is_fully_removed` is cited in §2.5 for.
    Use the file's existing `top_level_fn` to extract each of the
    four containing items and its existing `calls` helper to count the
    `__slicer_parse_region_id(` sites inside them — that is what makes the guard cover all six
    rather than only "no fallback string survives".
- New contract: `slicer_ir::parse_canonical_region_id(&str) -> Result<RegionId, RegionIdParseError>`
  and `slicer_ir::RegionIdParseError`. Packet 10 (`transform-and-coord-ssot`, `INV-04`'s
  "one owner module for region-id encode/decode plus range validation of guest ids") consumes
  this; it is the reason the function lives in `slicer-ir` rather than in the host.
- Fallout:
  - `crates/slicer-ir` is a dependency of every guest: this step marks every guest stale.
    Run `cargo xtask build-guests` then `cargo xtask build-guests --check` (exit 0) before
    trusting any guest test. Do not interpret a typed-instantiation failure before that exit
    code is 0.
  - The wasm-host call sites map the error into `String`; keep their `.map_err(|reason| …)`
    closures compiling by converting the `String` the wrapper returns (they already take a
    `String`).
  - `crates/slicer-wasm-host/tests/contract/variant_identity_accessors_tdd.rs::declared_keys_and_canonical_ids_are_enforced`
    asserts the exact message text for `"01"` on both views. It must pass unedited — if the
    shared `Display` differs by a character, fix the shared `Display`, not the test.
  - Tokens emitted by `layer_stage_helpers` are only compiled inside
    `#[cfg(target_arch = "wasm32")] mod __slicer_<stage>_world_export`, so
    `cargo check --workspace --all-targets` is **blind** to a mistake in the hoisted `fn`
    (the proc macro's own tests only read the source text). `cargo xtask build-guests` is the
    only compiler witness for this half of the step — run it before believing any green.
- Verify: `cargo test -p slicer-ir --test ir_tests 2>&1 | tee target/test-output.log` then
  `cargo test -p slicer-macros --test all_worlds_glue_tdd 2>&1 | tee target/test-output.log`
  then `cargo test -p slicer-wasm-host --test contract 2>&1 | tee target/test-output.log` then
  `cargo xtask build-guests && cargo xtask build-guests --check`
- Done when: AC-10, AC-11 and AC-N6 pass, `build-guests --check` exits 0, and each of these
  returns nothing:
  `rg -n 'parse\(\)\.unwrap_or\(0\)' crates/slicer-macros/src/lib.rs`,
  `rg -n 'parse\(\)\.unwrap_or\(\*region_id\)' crates/slicer-macros/src/lib.rs` and
  `rg -n '\.parse\(\)' crates/slicer-macros/src/lib.rs` — the six live sites were every
  `.parse()` in the file, so a survivor is one of them.
  `cargo xtask check-test-quality` must also be clean, which is the gate that proves the new
  source guard carries its waiver.

## Step 14: Type `apply_to`'s failures

- Objective: give `FinalizationOutputBuilder::apply_to` a typed error whose `Display`
  reproduces today's messages, and let the two host seams keep their fatality.
- Surface:
  - `crates/slicer-sdk/src/traits.rs`: add `ApplyOp` and `FinalizationApplyError` (the fourteen
    variants the packet's Design notes list, each carrying the fields its message interpolates)
    with doc'd fields; implement `Display` + `std::error::Error`. Convert all 14
    `Err(format!(...))` returns in `apply_to` to their variant, keeping each message's wording,
    and give the three paths that propagate without formatting one their own variant:
    - `validate_locked_entity_order`'s `return Err(error)` in the `MergeOp::SortLayer` arm
      (helper at `:1111`, formatting `"locked entity block {tag} was split or reordered"` at
      `:1138`) → `LockedEntityBlockViolation { tag }`. Returning the variant from the helper is
      the smaller change; either way the `u64` tag must reach it, because
      `crates/slicer-sdk/tests/finalization_builder_tdd.rs:166` asserts
      `"locked entity block"` and the arm still restores `before` before returning.
    - the annotation merge's
      `.ok_or_else(|| format!("annotation references unknown layer {layer_index}"))?` →
      `AnnotationUnknownLayer { layer_index }`.
    - `?` on `crate::order_lock::remap_order_locks_to_global` (declared
      `-> Result<(), String>` at `crates/slicer-sdk/src/order_lock.rs:42-62`, emitting
      `"order-lock tag 0 is invalid"` and `"unknown global tag {tag}"`) → `OrderLockRemap(String)`
      holding that message verbatim. Do not retype `order_lock` in this step.
    Change the signature to `Result<(), FinalizationApplyError>` and update its doc comment's
    "Order of operations" block to say which op each variant belongs to. Before editing, check
    the count: `rg -n 'Err\(format!' crates/slicer-sdk/src/traits.rs` reports 16 lines — 14 in
    `apply_to` (`:1509-1998`), plus `validate_locked_entity_order:1138` and
    `set_entity_order:1402`. `set_entity_order`'s own `Result<(), String>` is the record-time
    Packet-58 single-permutation rejection and stays unchanged.
  - `crates/slicer-wasm-host/src/dispatch.rs` (two `apply_to` call sites) and
    `crates/slicer-wasm-host/src/marshal/native.rs` (one) — `.map_err(|message| …)` becomes
    `.map_err(|error| …)` with `format!("finalization merge failed: {error}")` unchanged, so
    `FinalizationError::FatalModule`'s text does not move.
  - `crates/slicer-sdk/tests/finalization_builder_tdd.rs` — add
    `apply_to_reports_typed_failures_atomically` (AC-N8).
- New contract: `slicer_sdk::traits::FinalizationApplyError` and `ApplyOp`.
- Fallout:
  - `apply_to` has 33 call sites on 33 lines across eight code files. Re-derive with
    `rg -n '\.apply_to\(' crates/ modules/ xtask/`; at authoring time they are
    `crates/slicer-sdk/tests/finalization_builder_tdd.rs` (21),
    `crates/slicer-runtime/tests/executor/finalization_builder_permute.rs` (4),
    `crates/slicer-runtime/tests/executor/finalization_builder_insert.rs` (2),
    `crates/slicer-wasm-host/src/dispatch.rs` (2),
    `crates/slicer-sdk/tests/finalization_module_tdd.rs` (1),
    `crates/slicer-runtime/tests/executor/finalization_builder_readback.rs` (1),
    `crates/slicer-wasm-host/src/marshal/native.rs` (1) and
    `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs` (1). Most are `.expect(..)`,
    which needs `E: Debug` — the derive covers it.
  - Four finalization test files have **zero** direct `.apply_to(` calls and need no edit:
    `crates/slicer-runtime/tests/executor/finalization_live_tdd.rs`,
    `finalization_world_deep_copy_tdd.rs`, `macro_finalization_deep_copy_tdd.rs` and
    `anchored_events_roundtrip_tdd.rs`. A fifth,
    `crates/slicer-runtime/tests/executor/finalization_mutation_roundtrip_tdd.rs`, also has zero
    direct calls but is a real consumer of this step: its NEG-3 case drives the host seam and
    asserts the surfaced `FatalModule` text contains `"entity_id"` and `"99"` (`:290`, `:294`),
    so it is the end-to-end proof that `Display` survives `dispatch.rs`'s
    `format!("finalization merge failed: {error}")`.
  - `crates/slicer-sdk` is a guest dependency: this step marks every guest stale. Rebuild and
    `--check` as in Step 13.
  - Test strings: four files assert substrings of these messages, and the three newly-typed
    paths add two more constraints, so grep before rewriting an arm. Keep
    `"locked"` + `"geometry"` (`crates/slicer-sdk/tests/finalization_builder_tdd.rs:136`),
    `"locked entity block"` (`:166`), `"entity_id"` + `"99"` (`:509`, `:514`),
    `"synthetic"` + `"99"` (`:560`, `:565`),
    `"position 99 out of bounds"`
    (`crates/slicer-runtime/tests/executor/finalization_builder_insert.rs:187`),
    `"annotation references unknown layer 99"`
    (`crates/slicer-wasm-host/tests/contract/finalization_annotation_access_tdd.rs:130`) and
    `"finalization merge failed"`
    (`crates/slicer-wasm-host/tests/contract/finalization_annotation_access_tdd.rs:153`)
    present in the corresponding `Display` arms. Two files consume `apply_to` without asserting
    a message — `finalization_builder_permute.rs` (`result.is_err()` only at `:176`; the
    `"twice"`/`"layer 0"` assertion at `:214` belongs to `set_entity_order`, outside this step)
    and `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs` (`.expect(..)` success path) —
    so neither binds the new `Display` text.
- Verify: `cargo test -p slicer-sdk --test finalization_builder_tdd 2>&1 | tee target/test-output.log`
  then `cargo test -p slicer-sdk 2>&1 | tee target/test-output.log` then
  `cargo test -p slicer-runtime --test executor -- finalization 2>&1 | tee target/test-output.log`
  then `cargo xtask build-guests && cargo xtask build-guests --check`
- Done when: AC-N8 passes, every `apply_to` consumer compiles, no assertion on a message
  substring was weakened, and `build-guests --check` exits 0.

## Step 15: Classify `SliceRunError`

- Objective: give `run_slice`'s error a machine-readable class without rewriting the 72 sites
  that produce it.
- Surface:
  - `crates/slicer-runtime/src/run.rs`: replace `pub struct SliceRunError(pub String)` with the
    struct + `SliceRunErrorKind` from the packet's Design notes: private `kind` and `message`,
    `new`, `kind`, `message`, the per-class constructors used by the sites
    (`config_resolution`, `config_ingestion`, `model_ingestion`, `module_loading`,
    `plan_assembly`, `execution`, `visual_capture`, `internal`), and `Display`/`Error` as they
    are. Keep `From<String>`/`From<&str>` mapping to `Internal`.
  - Same file: convert all 72 `SliceRunError(format!(...))` sites to the constructor whose
    class matches the surrounding code (`"config resolution failed:"` sites → `config_resolution`,
    `"failed to load modules from"` → `module_loading`, `"failed to build execution plan"` →
    `plan_assembly`, and so on). The class is the one thing the site knows and the wrapper does
    not — assign it there.
  - `crates/slicer-runtime/src/pipeline.rs` (2 sites),
    `crates/slicer-runtime/src/preparation_lifecycle.rs` (5),
    `crates/slicer-runtime/src/preparation_visual_capture.rs` (2, one in `#[cfg(test)]`) and
    `crates/pnp-cli/src/visual_debug.rs` (1) — switch tuple construction to
    `SliceRunError::internal(..)` or the class that fits, and `.0` reads to `message()`.
  - `crates/pnp-cli/src/visual_debug.rs`'s comment claiming "`SliceRunError` stays an opaque
    `pub String`" — rewrite it: the type is opaque but no longer a `String`, and the variant
    match beside it is still the reason the comment exists.
  - `crates/slicer-runtime/tests/integration/live_module_loading_tdd.rs` (or a new
    `crates/slicer-runtime/tests/integration/slice_run_error_tdd.rs` registered with a `mod`
    line in `crates/slicer-runtime/tests/integration/main.rs`) — add
    `slice_run_error_carries_a_class` (AC-13).
- New contract: `slicer_runtime::SliceRunErrorKind` plus `SliceRunError::{new, kind, message}`
  and the per-class constructors, re-exported through `crates/slicer-runtime/src/lib.rs`'s
  existing `SliceRunError` re-export.
- Fallout:
  - `.0` reads: `crates/slicer-runtime/src/run.rs`'s own `#[cfg(test)]` module (3) and
    `crates/slicer-runtime/tests/e2e/preparation_runtime_lifecycle_tdd.rs` (~5) assert on
    `error.0.contains(..)`; they become `error.message().contains(..)`. Enumerate with
    `rg -n 'error\.0' crates/ modules/ xtask/` — every hit needs a look, and only `SliceRunError`
    ones change.
  - `crates/pnp-cli` constructs `SliceRunError` once inside
    `map_preparation_visual_error`; that closure's shape is unchanged.
  - `SliceRunError` is public and a consumer outside this workspace could destructure it, but
    nothing in-tree does outside the list above, so the break is contained.
- Verify: `cargo test -p slicer-runtime --test integration 2>&1 | tee target/test-output.log`
  then `cargo test -p slicer-runtime --lib 2>&1 | tee target/test-output.log` then
  `cargo test -p slicer-runtime --test e2e -- preparation_runtime_lifecycle 2>&1 | tee target/test-output.log`
- Done when: AC-13 passes, `rg -n 'SliceRunError\(format!' crates/` returns nothing, and every
  operator-visible message text is unchanged (`rg -n 'SliceRunError::' crates/slicer-runtime/src/run.rs`
  shows constructors, not string reformatting).

## Step 16: `support-surface-ironing` stops discarding, and the builder can reject

- Objective: one `begin_region` per region, a fatal push failure, and the capacity lever that
  makes the failure testable.
- Surface:
  - `crates/slicer-sdk/src/builders.rs` `SupportOutputBuilder`: add
    `max_support_paths`/`max_interface_paths`/`max_raft_paths: Option<usize>` fields, initialise
    them to `None` in `new()`, add
    `pub fn with_capacity(max_support_paths: Option<usize>, max_interface_paths: Option<usize>, max_raft_paths: Option<usize>) -> Self`
    documented exactly like `PerimeterOutputBuilder::with_capacity` (same `Err` message shape,
    `None` = unbounded), and make **all four** pushes check their limit before pushing:
    `push_support_path`, `push_interface_path`, `push_base_interface_path` and
    `push_raft_path`. `push_base_interface_path` is the one that is easy to forget — it pushes
    into the same `self.interface_paths` / `self.interface_path_origins` vectors as
    `push_interface_path`, so limiting only the latter leaves a one-call bypass.
  - `modules/core-modules/support-surface-ironing/src/lib.rs` `run_support_postprocess`: delete
    the second `output.begin_region(...)` call (the one after the `polygons.is_empty()` guard),
    keep the first — the once-per-region rule is `SupportOutputBuilder::begin_region`'s own doc
    comment ("Call once per region before pushing that region's support output"), not ADR-0022,
    whose normative scope is the perimeter builder and whose original support-stage exclusion
    ("`SupportIR` is flat") its 2026-09-08 amendment supersedes — and replace
    `let _ = output.push_support_path(path);` with
    `output.push_support_path(path).map_err(|message| ModuleError::fatal(2, message))?;`.
    **`BASE_SPEED` does not change** — it is deferred to orca-gap issue 240.
  - `crates/slicer-runtime/tests/contract/support_builder_capacity_error_tdd.rs` (new file) —
    add `capacity_zero_support_paths_is_fatal` (AC-14) and
    `each_region_tags_only_its_own_paths` (AC-N9), plus AC-14's second half in the same file: a
    builder from `with_capacity(None, Some(0), None)` rejects both `push_interface_path` and
    `push_base_interface_path` with `builder at capacity: interface_paths (limit=0)`. Register
    it with `mod support_builder_capacity_error_tdd;` in
    `crates/slicer-runtime/tests/contract/main.rs`;
    `support-surface-ironing` is already a dev-dependency of `slicer-runtime`. Model the module
    config fixture on `crates/slicer-runtime/tests/contract/integrated_parity_support_surface_ironing_tdd.rs`,
    which already builds one.
- New contract: `slicer_sdk::builders::SupportOutputBuilder::with_capacity(Option<usize>, Option<usize>, Option<usize>)`.
- Fallout:
  - `crates/slicer-sdk` and the module both feed guests: rebuild and `--check` after this step.
  - `capacity` messages become observable for support pushes only when a limit is set, and
    `new()` sets none, so no existing support-output test changes behaviour. Confirm with
    `cargo test -p slicer-runtime --test contract` as a whole, not only the new file.
  - The new test file must be registered in the aggregator or it compiles to nothing
    (`docs/spec_packets/README.md` gotcha 4).
  - `SupportOutputBuilder`'s `impl Default` delegates to `new()` (no edit) and its manual
    `impl std::fmt::Debug` lists only the three path collections with `.finish()` — a
    struct-level field addition compiles unchanged there, so leave it alone rather than
    adding the limits to the debug output.
- Verify: `cargo test -p slicer-runtime --test contract -- support_builder_capacity_error_tdd 2>&1 | tee target/test-output.log`
  then `cargo test -p slicer-runtime --test contract 2>&1 | tee target/test-output.log` then
  `cargo xtask build-guests && cargo xtask build-guests --check`
- Done when: AC-14 and AC-N9 pass, the rest of the `contract` binary is green including
  `integrated_parity_support_surface_ironing_tdd` and
  `perimeter_builder_capacity_error_tdd`, and `build-guests --check` exits 0.

## Step 17: Docs, gates and closure

- Objective: land the normative doc edits, run every gate, and record the acceptance evidence.
- Surface:
  - `docs/04_host_scheduler.md` (ingest rule + `Option<SemVer>` field listing),
    `docs/17_agent_debugging.md` (diagnose exit codes), `docs/19_visual_debug.md`
    (schedule readout across versions), `docs/05_module_sdk.md` (support capacity row, plus
    the `SliceRunError`/`FinalizationApplyError` addition) — the five edits named in
    `packet.spec.md` §Docs impact, each with its `rg -q` check.
  - On `docs/05_module_sdk.md` specifically: the `SliceRunError` half is an **addition**, not a
    correction, because nothing in the file describes it today (the search
    `rg -n 'SliceRunError' docs/*.md` matches nothing), and the `Result<(), String>` statements
    that do exist are `SupportGeometryOutput::push-diagnostic`'s WIT-mirrored return,
    §"`PerimeterOutputBuilder` failure modes", and the five record-time signatures under
    §"Finalization Mutation API (`PostPass::LayerFinalization`)" (lines 2172/2191/2215/2229/2245,
    all of which keep `Result<(), String>` — `apply_to` is not among them). Leave every one of
    those alone. Add a subsection after the existing `ModuleError` builder subsection covering
    `SliceRunError`'s `kind()`/`message()` accessors and `SliceRunErrorKind`'s classes, and
    `FinalizationOutputBuilder::apply_to`'s `Result<(), FinalizationApplyError>` with its
    variants grouped by op. Land two checks, both red against the current text because neither
    name appears in it: `rg -q 'FinalizationApplyError' docs/05_module_sdk.md` and
    `rg -q 'SliceRunError' docs/05_module_sdk.md`.
  - On `docs/17_agent_debugging.md` specifically: edit the two exit-code bullets in place.
    The `1` bullet gains the malformed **external** manifest file (bad TOML, a missing
    `[stage]`, a missing companion `.wasm`) as a reported-and-skipped case; the `2` bullet
    loses that example and keeps only the hard loader boundary — after `BUG-11` that is an
    integrated tier-5 registration's own manifest failing ingestion, a build-time invariant
    rather than user input, plus a disk manifest that violates one of the three ADR-mandated
    fatal invariants (`CorePriorityMismatch`, `CommunityPriorityBelowFloor`,
    `PaintOnlyWithoutRegionSplit`; Step 2's `is_adr_fatal_ingest_kind`). Name both, or the
    `2` bullet under-reports what still exits 2. The bullet's parenthetical names
    `load_modules_from_roots`;
    `run_diagnose` actually calls `load_modules_from_roots_with_integrated`
    (`crates/slicer-runtime/src/diagnose.rs`), so correct that while you are in the bullet.
    Do **not** move the unreadable `--module-dir` root into `2`: the live `1` bullet already
    covers it ("that root is skipped and reported as an `error`-level diagnostic naming it,
    not a hard failure"), and it stays there. Land two checks that fail against the current
    text: `rg -q 'a malformed external manifest' docs/17_agent_debugging.md`
    and `rg -q 'an integrated tier-5 registration' docs/17_agent_debugging.md`.
  - No `docs/DEVIATION_LOG.md` row, no `docs/15_config_keys_reference.md` regeneration (this
    packet adds no config key), no root `test-properties.toml` change (the plan's §4.1 map assigns
    this packet no property), and no `docs/07_implementation_status.md` hand edit.
- Fallout: `cargo xtask check-deviations --check` rewrites nothing because no row moved; if it
  reports the file out of date, that is a stale check, not this packet — diagnose before
  regenerating.
- Verify:

  In order, after every edit lands:
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test -p slicer-scheduler --test scheduler_integration --test scheduler_unit --test scheduler_contract 2>&1 | tee target/test-output.log`
  - `cargo xtask test --summary --properties --property H-CONFIG-BOUNDS --tier routine 2>&1 | tee target/test-output.log` (registry-backed runner for `property_config.rs`; plain `cargo test` of that binary fails by design with `missing_property_context`)
  - `cargo test -p slicer-scheduler --features property_testing --test property_config_contracts 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-gcode 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-model-io --test bed_placement_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-ir --test ir_tests 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-macros --test all_worlds_glue_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-sdk 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-wasm-host --test contract --test unit 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test integration --test contract --test plugin_acceptance_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e 2>&1 | tee target/test-output.log`
  - `cargo test -p pnp-cli --test layer_range_scope_visual_debug_tdd --test visual_debug_validation_tdd --bin pnp_cli 2>&1 | tee target/test-output.log`
  - `cargo build -p slicer-core --features host-algos --all-targets` and
    `cargo check -p slicer-core --features host-algos --all-targets` (the feature-gated
    targets a narrow run misses)
  - `cargo xtask build-guests --check` (exit 0)
  - `cargo xtask check-literals`, `cargo xtask check-test-quality`,
    `cargo xtask check-deviations --check`
  - `cargo xtask test --summary --workspace` — closure only, after every command above is
    green (AGENTS.md §Test Discipline). Dispatch it to a sub-agent and take a `FACT pass/fail`
    answer rather than absorbing the output.
- Done when: every command above is green, `packet.spec.md` closes with a `## Deviations`
  section if any step diverged, and the implementer adds the
  `docs/specs/rust-audit-remediation-plan.md` §6 Ledger row naming the closing commit and the
  ten census ids (`BUG-10`, `BUG-11`, `INV-05`, `INV-06`, `INV-07`, `INC-01`, `INC-07`,
  `INC-08`, `LLM-06`, `MX-012`). That row is the implementer's at closure — a packet author
  never edits the plan.
