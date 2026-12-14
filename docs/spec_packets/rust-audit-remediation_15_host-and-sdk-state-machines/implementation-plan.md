# Implementation Plan: host-and-sdk-state-machines

Ordering: D1 and D3/D4/D5 are independent; D2 must land after `rust-audit-remediation_11_layer-and-parallel-vec-invariants` because that packet rewrites `hydrate_slice_arena` and `FinalizationOutputBuilder::apply_to`, the two files this packet's D2 and D3 edit around. Every step except Step 8 leaves the tree compiling and every existing test green, so each step can be verified alone. Failing-first: add the criterion's test first, watch it fail for the state-shape reason (not a compile error in the test), then change the type.

Steps are ordered so the smallest blast radius lands first: a module-private type, then the two `slicer-sdk` types, then two `slicer-wasm-host` types. `crates/slicer-core` and `crates/slicer-sdk` edits mark every guest stale, but no step needs a guest rebuild until Step 8, because the only guest-driven criteria (AC-6's transport test and AC-N2's roundtrip test) run after the plain-Rust ones and are verified with the rebuilt artifacts.

## Step 1: Give `AnchorNode` a payload instead of two meanings

- Objective: make the leaf/branch distinction a variant so `start`/`end` can no longer be read with the wrong meaning, with the pruning margin and tie-break untouched.
- Surface:
  - `crates/slicer-core/src/algos/bridge_over_infill.rs` `AnchorNode`: replace `start: usize`, `end: usize`, `leaf: bool` with `payload: AnchorNodePayload`; add the private `enum AnchorNodePayload { Leaf { start, end }, Branch { left, right } }` next to it.
  - `crates/slicer-core/src/algos/bridge_over_infill.rs` `AnchorSegmentIndex::build`: build the `Leaf` payload when `end - start <= Self::LEAF_SIZE` and return `me`; otherwise recurse and set `payload = Branch { left, right }` on `nodes[me]`.
  - `crates/slicer-core/src/algos/bridge_over_infill.rs` `AnchorSegmentIndex::nearest_angle`: match `node.payload`; the `Leaf` arm iterates `self.order[start..end]` and keeps the existing `distance2 < best_d2 || (distance2 == best_d2 && index < best_index)` comparison, the `Branch` arm pushes the nearer child last.
  - `crates/slicer-core/tests/bridge_over_infill_tdd.rs`: add AC-1's test.
- Fallout: none — `AnchorNode` and its payload are private to the module and `AnchorSegmentIndex` is not exported; `determine_bridging_angle`, `presort_bridge_candidates`, `internal_bridge_angles`, and `AnchorSegmentIndex::{new, is_empty}` keep their signatures.
- Verify: `cargo test -p slicer-core --features host-algos --test bridge_over_infill_tdd 2>&1 | tee target/test-output.log | tail -5`, `cargo test -p slicer-core --features host-algos --test bridge_false_site_gating_tdd 2>&1 | tee target/test-output.log | tail -5`, and `cargo test -p slicer-core --features host-algos --test shell_classification_exact_accel_tdd 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-1's test passes, and `bridge_over_infill_tdd`, `bridge_false_site_gating_tdd`, and `shell_classification_exact_accel_tdd` pass with no assertion edited.

## Step 2: `LayerCollectionView`'s payload has one source

- Objective: replace the `OnceCell` + `Option<loader>` pair with one enum so "neither" is unrepresentable and the empty-vector fallback disappears.
- Surface:
  - `crates/slicer-sdk/src/traits.rs` `LayerCollectionView`: replace `ordered_entities: std::cell::OnceCell<Vec<slicer_ir::PrintEntity>>` and `ordered_entities_loader: Option<OrderedEntitiesLoader>` with `ordered_entities: OrderedEntities`; add the private `enum OrderedEntities { Ready(Vec<slicer_ir::PrintEntity>), Lazy { loader: OrderedEntitiesLoader, cell: std::cell::OnceCell<Vec<slicer_ir::PrintEntity>> } }`.
  - `crates/slicer-sdk/src/traits.rs` `LayerCollectionView::new` / `new_lazy`: construct `Ready` / `Lazy` respectively.
  - `crates/slicer-sdk/src/traits.rs` `impl std::fmt::Debug for LayerCollectionView`: keep the field list identical; compute `ordered_entities_loaded` as `matches!(… Ready(_))` or `cell.get().is_some()`.
  - `crates/slicer-sdk/src/traits.rs` `impl Clone for LayerCollectionView`: `Ready` clones its vector, `Lazy` clones the loader and moves a loaded cell's contents into a fresh `OnceCell`, leaving an unloaded one empty.
  - `crates/slicer-sdk/src/traits.rs` `LayerCollectionView::ordered_entities`: match on the enum; delete the `None => Vec::new()` arm.
  - `crates/slicer-sdk/src/traits.rs` `mod paint_policy_tests`: add AC-3's two clone tests beside the existing `layer_collection_view_new_lazy_loads_once_on_first_entities_access`.
- Fallout: none — both fields are private, and the `Debug` text keeps its `ordered_entities_loaded` key.
- Verify: `cargo test -p slicer-sdk --features test --lib -- layer_collection_view 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-3 passes and `LayerCollectionView::{new, new_lazy}` callers in `crates/slicer-macros/src/lib.rs` compile unchanged.

## Step 3: One at-most-once channel, used twice by `LayerCollectionBuilder`

- Objective: give "snapshot plus at most one proposal" one owner and use it for both stage dispatches the builder serves.
- Surface:
  - `crates/slicer-sdk/src/layer_collection_builder.rs`: add `pub(crate) enum ProposalSlot<T> { Open, Taken(T) }` with `record(&mut self, value: T) -> Result<(), T>` and `get(&self) -> Option<&T>`, and `pub(crate) struct ProposalChannel<S, P> { snapshot: S, proposal: ProposalSlot<P> }` with `Default`.
  - `crates/slicer-sdk/src/layer_collection_builder.rs` `LayerCollectionBuilder`: replace `proposal`, `ordered_entities`, `anchored_proposal`, `anchored_collection` with `entity_order: ProposalChannel<Vec<OrderedEntityView>, Vec<(u32, bool)>>` and `anchored: ProposalChannel<Option<OrderedEventCollection>, OrderedEventCollection>`; keep `new()` and the `Default` derive.
  - `crates/slicer-sdk/src/layer_collection_builder.rs` `set_entity_order` / `set_anchored_event_collection`: `record(...)` and map the rejected value back to the method's existing message — `set-entity-order called twice within one run-path-optimization` and `set-anchored-event-collection called twice within one anchored-events dispatch` — so both strings stay byte-identical.
  - `crates/slicer-sdk/src/layer_collection_builder.rs` `proposal`, `anchored_proposal`, `get_ordered_entities`, `get_anchored_event_collection`, `set_ordered_entities`, `set_anchored_event_snapshot`: read and write the channels' snapshot/proposal fields; `get_ordered_entities` still returns `&[]` when no snapshot was captured.
  - `crates/slicer-sdk/tests/layer_module_tdd.rs`: add AC-4's test.
- New contract: none public. `ProposalSlot` and `ProposalChannel` are `pub(crate)`; the builder's methods keep their signatures.
- Fallout: the drain sites keep compiling unchanged — `crates/slicer-wasm-host/src/marshal/native.rs` reads `support.collection.anchored_proposal()` and `builder.anchored_proposal()` on both transport legs, `crates/slicer-macros/src/lib.rs`'s drain helper reads `sdk.anchored_proposal()`, and the two production anchored proposers (`modules/core-modules/traditional-support/src/lib.rs`, `modules/core-modules/tree-support/src/lib.rs`) call `set_anchored_event_collection` on a support-stage builder. `crates/slicer-sdk/tests/layer_module_tdd.rs`, `crates/slicer-sdk/tests/property_harness.rs`, and `crates/slicer-runtime/tests/executor/anchored_events_roundtrip_tdd.rs` keep their assertions; only the message text is contractual and it does not change.
- Verify: `cargo test -p slicer-sdk --features test --test layer_module_tdd 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-4 passes and `layer_collection_builder_get_ordered_entities_reads_local_cache` plus the three empty-builder assertions in `layer_module_tdd` pass unedited.

## Step 4: Move the configuration state machine out of the macro

- Objective: make the implicit-then-explicit configuration rule a tested SDK type rather than a `OnceLock<Result<…>>` in emitted `quote!`.
- Surface:
  - `crates/slicer-sdk/src/preparation.rs`: add `PreparationConfiguration` and its two methods per D5, with `#[derive(Debug, Default)]` and `#[default]` on `Unset`; documents why `attempt` is a closure.
  - `crates/slicer-macros/src/lib.rs` `build_preparation_glue`: replace the `static __SLICER_PREPARATION_CONFIGURED: OnceLock<Result<(), ModuleError>>` with `OnceLock<::std::sync::Mutex<::slicer_sdk::preparation::PreparationConfiguration>>` plus one emitted accessor that returns the locked guard, recovering a poisoned mutex with `unwrap_or_else(|poisoned| poisoned.into_inner())` so a panicking `from_config` leaves the state `Unset` and a retry re-runs, exactly as `OnceLock::get_or_init` does today.
  - `crates/slicer-macros/src/lib.rs` `build_preparation_glue`, the `configure_preparation` body: call `.configure(|| LayerModule::from_config(&adapted).map(|_| ())).map_err(__slicer_error_out)`.
  - `crates/slicer-macros/src/lib.rs` `build_preparation_glue`, the `prepare_print` preamble: call `.defaulted(|| LayerModule::from_config(&ConfigView::default()).map(|_| ())).map_err(__slicer_error_out)?`.
  - `crates/slicer-sdk/tests/preparation_configuration_tdd.rs`: new file, own integration-test binary, holding AC-5 and AC-N3.
- New contract: `slicer_sdk::preparation::PreparationConfiguration` with `configure` and `defaulted`, exactly as written in D5.
- Fallout: no doc change lands here — Step 8 owns the four doc edits. The emitted glue's identifier `__SLICER_PREPARATION_CONFIGURED` is internal to the expansion and is not asserted anywhere. The guest crates that opt into `preparation` recompile at Step 8.
- Verify: `cargo test -p slicer-sdk --features test --test preparation_configuration_tdd 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-5 and AC-N3 pass, and `cargo check -p slicer-macros` is clean.

## Step 5: `LayerArena`'s prepared projections become one state

- Objective: replace two `Option` slots plus a sharing flag with a five-variant enum carrying the same vectors, behind unchanged accessors.
- Surface:
  - `crates/slicer-runtime/src/blackboard.rs`: add the private `#[derive(Debug, Default)] enum PreparedRegions` per D2 and replace the three fields (`prepared_regions`, `prepared_perimeter_source_regions`, `prepared_regions_serve_perimeter_source`) with `prepared_regions: PreparedRegions`.
  - `crates/slicer-runtime/src/blackboard.rs` `PreparedRegions`: add `ordinary(&self)`, `perimeter_source(&self)`, `set_ordinary(&mut self, Vec<PreparedRegionData>)` (promoting `PerimeterSourceOnly` to `Split`), and `mark_shared(&mut self)` (promoting `Ordinary` to `Shared` and restoring any other variant untouched, so no arm is unreachable).
  - `crates/slicer-runtime/src/blackboard.rs` `LayerArena::ensure_prepared_regions`, `ensure_prepared_perimeter_source_regions`, `prepared_regions`, `prepared_perimeter_source_regions`, `clear_prepared_regions`: drive the enum; both public accessors keep returning `Option<&[PreparedRegionData]>` and the sharing rule keeps returning the ordinary derivation's own allocation.
  - `crates/slicer-runtime/tests/contract/region_preparation_sharing_tdd.rs`: add AC-2's test.
- Fallout: none — every field is private and `LayerArena` is built through `new()`/`Default`. `LayerStageInput`'s `prepared_regions` and `prepared_perimeter_source_regions` fields are untouched.
- Verify: `cargo test -p slicer-runtime --test contract -- region_preparation_sharing 2>&1 | tee target/test-output.log | tail -5` and `cargo test -p slicer-runtime --test unit -- layer_arena 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-2 passes, the five existing `region_preparation_sharing_tdd` tests and AC-N1's six lifecycle tests still pass, and no assertion in either file was edited.

## Step 6: One typed phase, readiness derived

- Objective: replace `phase: &'static str` + `ready: bool` with a four-variant enum whose `Ready` variant is the only readiness source, keeping the redacted `Debug` string byte-identical.
- Surface:
  - `crates/slicer-wasm-host/src/preparation_store.rs`: add `pub enum PreparationPhase` and `as_str` per D6; change `PreparedPlanMetadata`'s `phase` field to the enum, delete `ready`, and keep `#[derive(Clone)]`.
  - `crates/slicer-wasm-host/src/preparation_store.rs`: replace `#[derive(Debug)]` with a manual `Debug` that prints `phase` through `as_str()` and `ready` through `ready()`, with the field order unchanged.
  - `crates/slicer-wasm-host/src/preparation_store.rs` `phase`, `ready`: `phase() -> PreparationPhase`; `ready()` derived.
  - `crates/slicer-wasm-host/src/preparation_store.rs` `create_owner`, `staged_description`, `check_owner`, `begin`, `PreparationTransaction::{finish, drop}`, `dispose_owner`, `dispose`, `ProjectionWriter::with_entry`, `clear`, `current`, `PreparedPlanHandle::{projection, open}`, `PreparedPieceHandle::read`: replace every string assignment, phase comparison, and `.ready` read with a variant or `ready()`; `clear(entry, phase: PreparationPhase)` takes the enum (including `PreparationTransaction::drop`'s `clear(entry, PreparationPhase::Unready)`), and its `phase == "disposed"` branch becomes `matches!(phase, PreparationPhase::Disposed)`.
  - `crates/slicer-wasm-host/src/preparation.rs`: re-export `PreparationPhase` beside `PreparedPlanMetadata`.
- Fallout, all in the same step:
  - `crates/slicer-wasm-host/src/preparation_store.rs`'s inline test module — `assert_unready`, `finish_publishes_atomically_or_not_at_all`, and `disposal_is_busy_under_active_guard_and_denies_later_reads` change their `phase()` comparisons to variants; `metadata_is_redacted_and_counts_names_and_payload_separately` keeps its exact `Debug` string.
  - `crates/slicer-wasm-host/src/preparation_native.rs`'s inline tests — `ready()` assertions unchanged.
  - `crates/slicer-wasm-host/tests/contract/preparation_projection_tdd.rs` `assert_metadata_redacted` (string kept) and `assert_live_foreign_sink_denied` (`phase()` comparison becomes a variant).
  - `crates/slicer-wasm-host/tests/contract/preparation_transport_tdd.rs` (gated `#![cfg(feature = "preparation-test-fixtures")]`) — `owner_print_concurrency_disposal`, `publication_hook_is_atomic`, and `metadata_excludes_payload` change their `phase()` comparisons; the exact `Debug` strings in `metadata_excludes_payload` are not edited.
  - `crates/slicer-wasm-host/tests/contract/whole_print_input_tdd.rs` — `assert_unpublished`, `undeclared_owner_and_future_reads_denied`, `required_inputs_fail_before_call`, and `invalid_ranges_and_snapshots`.
- Verify: `cargo test -p slicer-wasm-host --lib -- preparation_store 2>&1 | tee target/test-output.log | tail -5`, `cargo test -p slicer-wasm-host --features preparation-test-fixtures --test contract -- metadata_excludes_payload 2>&1 | tee target/test-output.log | tail -5`, `cargo test -p slicer-wasm-host --features preparation-test-fixtures --test contract -- preparation_projection 2>&1 | tee target/test-output.log | tail -5`, and `cargo test -p slicer-wasm-host --features preparation-test-fixtures --test contract -- whole_print_input 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-6 passes and no `"staging"`/`"unready"`/`"ready"`/`"disposed"` literal remains as a phase comparison in `crates/slicer-wasm-host/src`.

## Step 7: Name `PreparedHostState`'s per-call protocol

- Objective: delete the derived `fixture_permission` bool and give the input-failure latch and the output tombstone one variant each.
- Surface:
  - `crates/slicer-wasm-host/src/preparation_host.rs`: add `InputGrants` (with `FIXTURE_READ`, `from_declaration`, `reads`, `fixture_access`), `FixtureAccess`, `InputReadOutcome` (with `rejected()`), and `OutputOwnership`; replace `fixture_permission`, `input_reads`, `input_failure`, `dropped_output` on `PreparedHostState` with `grants`, `input_outcome`, `output_ownership`.
  - `crates/slicer-wasm-host/src/preparation_host.rs` `new` / `for_binding`: initialize the defaults and copy the declaration's reads into `grants`.
  - `crates/slicer-wasm-host/src/preparation_host.rs` `read_input`: record `InputReadOutcome::Rejected(error.clone())`; the declaration comparison becomes `self.grants.reads() != backing.owner.input_reads()`.
  - `crates/slicer-wasm-host/src/preparation_host.rs` `read_fixture`: gate on `self.grants.fixture_access()`.
  - `crates/slicer-wasm-host/src/preparation_host.rs` `HostPreparedPlanOutput::drop`: set `OutputOwnership::GuestDropped(Box::new(...))`.
  - `crates/slicer-wasm-host/src/preparation_host.rs` `prepare_wasm`: the config-view arm compares `state.grants.reads()`; the error mapping matches `store.data().input_outcome.rejected()`; the output recovery matches `state.output_ownership.take_output()` and force-deletes by `output_rep` only in the `GuestOwned` arm.
  - `crates/slicer-wasm-host/src/preparation_host.rs` inline tests: `fixture_permission` assertions become `fixture_access()` comparisons.
- Fallout: none outside the file — every field is private and the four existing tests keep their names and outcomes (AC-7).
- Verify: `cargo test -p slicer-wasm-host --features preparation-test-fixtures --lib -- preparation_host 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-7 passes and no `fixture_permission` identifier remains in `crates/slicer-wasm-host/src/preparation_host.rs`.

## Step 8: Rebuild guests, run the gates, update the four doc sections

- Objective: prove the whole packet against rebuilt guest artifacts and leave the docs consistent with the typed states.
- Surface:
  - Rebuild every stale guest: `cargo xtask build-guests` (D1, D3, D4, and D5 all sit in guest path-dependency closures).
  - `docs/05_module_sdk.md` § `LayerCollectionBuilder` — Path Optimization (packet 32), § Preparation capability pilot authoring; `docs/01_system_architecture.md` § Private prepared-plan storage and atomic publication; `CONTEXT.md` glossary — the four edits and their greps from the packet's Docs impact.
- Fallout: `docs/05_module_sdk.md`'s `set_entity_order` example keeps its code; only the surrounding prose gains the channel statement.
- Verify: `cargo xtask build-guests --check; echo "exit=$?"` (expect `exit=0`; `3` is infrastructure, never clean) then `cargo xtask check-test-quality` and `cargo xtask check-literals`, then `cargo build --workspace`, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, then the closure run `cargo xtask test --summary --workspace`.
- Done when: `build-guests --check` exits `0`, both xtask gates pass in enforce mode, and the closure run is green.
