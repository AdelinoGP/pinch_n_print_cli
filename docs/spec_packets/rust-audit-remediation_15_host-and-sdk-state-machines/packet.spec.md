---
packet: rust-audit-remediation_15_host-and-sdk-state-machines
status: implemented
---

# One typed state per cluster: seven bool/Option/string state groups become enums

## Goal

Give each of the seven state clusters named by `SM-01`–`SM-07` and `X-SM-01` a single typed owner — one enum or payload-carrying variant per cluster — so that the set of reachable states is the type's set of variants and no caller has to reconstruct the state from a bool beside an `Option` or a `&'static str` beside a bool.

## Why

Eight census rows — `SM-01`–`SM-07`, plus `X-SM-01`, which extends `SM-06` — report one defect shape across seven sites. A value that is one of a small, closed set of states is carried as a field pair or a field triple whose combination encodes the state, so every read site re-derives the state from booleans and `Option`s, and combinations the protocol forbids remain representable. The same argument was already made and accepted for a neighbouring seam: ADR-0020 replaced `LayerStageCommitData` with a per-stage enum because "a data-only type can carry values but not a protocol", deleted `needs_seam_injection` as "implied by the `Perimeters` variant", and recorded that the defect class is a flag, a lie-value, and silence. These seven clusters are the surviving instances of that class in host, runtime, SDK, and macro crates.

Re-read against the live tree at authoring time, the seven clusters are:

- `AnchorNode` (`crates/slicer-core/src/algos/bridge_over_infill.rs`) overloads `start`/`end` with two meanings selected by `leaf: bool` — leaf indices into `order`, inner child node indices — and the meaning is documented only by a field comment.
- `LayerArena` (`crates/slicer-runtime/src/blackboard.rs`) carries two `Option<Vec<PreparedRegionData>>` slots plus `prepared_regions_serve_perimeter_source: bool`, a sharing decision that describes the *other two* fields and is only meaningful while one of them is populated.
- `LayerCollectionView` (`crates/slicer-sdk/src/traits.rs`) carries `ordered_entities: OnceCell<Vec<PrintEntity>>` beside `ordered_entities_loader: Option<OrderedEntitiesLoader>`, so "materialized eagerly", "lazy and not yet materialized", "lazy and materialized", and an unreachable "neither" are all expressible.
- `LayerCollectionBuilder` (`crates/slicer-sdk/src/layer_collection_builder.rs`) serves two different stage dispatches from one field group: an entity-order snapshot plus `Option<Vec<(u32, bool)>>` proposal, and an anchored-event snapshot plus `Option<OrderedEventCollection>` proposal. Two at-most-once protocols are written twice.
- `build_preparation_glue` (`crates/slicer-macros/src/lib.rs`) emits `static __SLICER_PREPARATION_CONFIGURED: OnceLock<Result<(), ModuleError>>` shared by the private `configure-preparation` export and by `prepare-print`'s implicit empty-configuration fallback, so a verdict computed from one configuration is served forever to a caller that supplied another.
- `PreparedPlanMetadata` (`crates/slicer-wasm-host/src/preparation_store.rs`) carries `phase: &'static str` with four spellings and `ready: bool` that is true exactly when the string is `"ready"` (`X-SM-01` extends `SM-06`).
- `PreparedHostState` (`crates/slicer-wasm-host/src/preparation_host.rs`) carries `fixture_permission: bool` derived from `input_reads`, an `Option<PreparationInputError>` latch written in one host frame and read in another, and an `Option<PreparationOutputData>` tombstone — three fields whose meaning depends on where in the per-call protocol they are read rather than on their types.

One packet, because the work is one vocabulary decision applied seven times: each site is mechanical, each keeps its public signature, and splitting the packet is how four different spellings of "state that a protocol moves through" appear in the same program.

## Scope

- In: the seven sites above, each behind an unchanged public signature; `slicer_sdk::preparation::PreparationConfiguration` as the home of the macro's configuration state machine, so the fixed rule is unit-testable without compiling a guest (ADR-0003 forbids sharing generated WIT conversions, not plain SDK logic); one pin test per cluster, extending the existing test files that already drive each surface.
- Out: `HostLayerCollectionBuilder`'s proposal storage (`crates/slicer-wasm-host/src/host.rs`), which is the host side of the WIT resource and is not named by any row in this packet.
- Out: `SupportOutputCapture::anchored_proposal` (`crates/slicer-sdk/src/test_support/capture.rs`) — a deliberately last-write-wins test sink, not an at-most-once protocol; consolidating it is `rust-audit-remediation_17_helper-dedup`'s call.
- Out: `FinalizationOutputBuilder::apply_to` and its `pub(crate) RecordedLayerAddress` (`SM-*` does not name it; `rust-audit-remediation_11_layer-and-parallel-vec-invariants` owns it).
- Out: any WIT, IR, schema, manifest, config, or stage-list change. This packet changes no wire format and bumps no version.

## Depends on

- `rust-audit-remediation_11_layer-and-parallel-vec-invariants` (draft): implementation must wait. Two files are rewritten on both sides — that packet rewrites `FinalizationOutputBuilder::apply_to` in `crates/slicer-sdk/src/traits.rs`, the file that also holds `LayerCollectionView` (`SM-03`), and rewrites `hydrate_slice_arena` in `crates/slicer-runtime/src/layer_executor.rs`, a production caller of `LayerArena::set_slice` in the same file that holds the production callers of the four prepared-region accessors (`prepare_dispatch_region_views`, `execute_single_layer_inner`, `execute_captured_stages_with_support_tools`; `SM-02`). Both packets also mark every guest stale, so landing them out of order pays the guest rebuild twice. No symbol crosses the boundary: this packet adds only private types plus one `slicer-sdk` type, and #11's planned exports (`slicer_ir::layer_index::*`, `slicer_ir::{ParallelVecLengthMismatch, SupportSourceKey}`, `SupportPlanSkeleton::{try_new, validate, points_with_wall_counts}`, `EntitySpeedProfile::{for_entity, validate_for}`, `SlicedRegion::{source_key, matches_source_key}`, `SliceIR::{find_region, find_region_mut}`, `slicer_sdk::traits::RecordedLayerAddress`) name nothing this packet touches semantically. `slicer_sdk::RecordedLayerAddress` lives in the same file as `LayerCollectionView`, which is a conflict surface, not a dependency.

## Design notes

### D1 — `SM-01`: `AnchorNode` carries a payload, not two meanings in three fields

`struct AnchorNode` stays a bounding box plus one `payload: AnchorNodePayload`:

```rust
enum AnchorNodePayload {
    /// `order[start..end]` holds this node's segment indices.
    Leaf { start: usize, end: usize },
    /// Child node indices; both children are inner or leaf nodes.
    Branch { left: usize, right: usize },
}
```

`build` returns the node index and fills `payload` per arm; `nearest_angle` matches on it. `LEAF_SIZE = 8`, `box_distance2`, `prunable`, and the traversal (nearer child pushed last, `best_index` = lowest index among equal `distance2`) are unchanged: the pruning margin and the tie-break are behavioural contracts, and this step is a representation change. `AnchorNode` and its payload are private to the module; nothing outside `crates/slicer-core/src/algos/bridge_over_infill.rs` names either.

Conforms to ADR-0061: the documented deterministic tie-break is preserved because the comparison `distance2 < best_d2 || (distance2 == best_d2 && index < best_index)` is untouched. `determine_bridging_angle`, `presort_bridge_candidates`, and `internal_bridge_angles` keep their signatures.

### D2 — `SM-02`: `LayerArena`'s prepared-region slots become one enum with five states

The five reachable combinations of (ordinary slot, perimeter-source slot, sharing flag) become five variants, named for what a consumer can observe:

```rust
enum PreparedRegions {
    /// Nothing derived; the next `ensure_*` call derives on demand.
    None,
    /// Ordinary projection only.
    Ordinary(Vec<PreparedRegionData>),
    /// One derivation serves both consumers
    /// (`slicer_wasm_host::marshal::perimeter_source_projection_is_identity`).
    Shared(Vec<PreparedRegionData>),
    /// Perimeter-source projection only; the ordinary slot has not been asked for.
    PerimeterSourceOnly(Vec<PreparedRegionData>),
    /// Two distinct projections.
    Split { ordinary: Vec<PreparedRegionData>, perimeter_source: Vec<PreparedRegionData> },
}
```

All five are reachable from the live dispatch order and must stay so. `prepare_dispatch_region_views` (`crates/slicer-runtime/src/layer_executor.rs`) calls `ensure_prepared_perimeter_source_regions` for `Layer::Perimeters` and `ensure_prepared_regions` for `Layer::Infill`, `Layer::Support`, `Layer::AnchoredEvents`, `Layer::SupportPostProcess`, on one arena per layer; so a modifier-child slice (non-identity projection) that runs `Layer::Perimeters` first reaches `PerimeterSourceOnly`, and the following `Layer::Infill` must produce `Split` rather than serve the wall-owning derivation as the ordinary one. `Shared` carries the ordinary vector itself, so the pointer-identity assertion in `region_preparation_sharing_tdd::one_derivation_serves_both_projections_when_they_coincide` (`std::ptr::eq(ordinary.as_ptr(), source.as_ptr())`) still holds by construction.

Accessors keep their shapes: `prepared_regions()` and `prepared_perimeter_source_regions()` still return `Option<&[PreparedRegionData]>`, so `LayerStageInput`'s two fields and the four call sites do not change. `clear_prepared_regions` becomes `self.prepared_regions = PreparedRegions::None`; `set_slice`, `take_slice`, and `reset` keep calling it. Derive `Debug` and `Default` (default `None`) so `#[derive(Debug, Default)] pub struct LayerArena` keeps working.

Conforms to ADR-0005 (arena stays in `slicer-runtime`; the input struct stays in `slicer-wasm-host`) and ADR-0020 (this is the same "state is a variant" argument applied one level below `apply`; ADR-0020's `LayerStageCommit` and `apply` are untouched).

### D3 — `SM-03`: `LayerCollectionView`'s payload has one source

```rust
enum OrderedEntities {
    /// Materialized at construction.
    Ready(Vec<slicer_ir::PrintEntity>),
    /// Materialized on first read through `loader`, then cached.
    Lazy { loader: OrderedEntitiesLoader, cell: std::cell::OnceCell<Vec<slicer_ir::PrintEntity>> },
}
```

`ordered_entities()` matches, and the `None => Vec::new()` fallback disappears with the state that made it reachable. The manual `Debug` keeps printing exactly its current field list, with `ordered_entities_loaded` = `matches!(Ready)` or `cell.get().is_some()`. `Clone` reproduces the current semantics: a loaded `Lazy` stays loaded, an unloaded `Lazy` stays unloaded with the loader shared. `LayerCollectionView::new`, `new_lazy`, `layer_index`, `z`, `entity_count`, `tool_changes`, `z_hops` are unchanged.

### D4 — `SM-04`: `LayerCollectionBuilder` gets one at-most-once channel type, used twice

Both field groups are "a snapshot plus at most one proposal". That pattern gets one owner:

```rust
pub(crate) enum ProposalSlot<T> {
    /// No proposal recorded in this dispatch.
    Open,
    /// The one proposal this dispatch accepts.
    Taken(T),
}

pub(crate) struct ProposalChannel<S, P> {
    snapshot: S,
    proposal: ProposalSlot<P>,
}
```

and the builder holds two of them: `entity_order: ProposalChannel<Vec<OrderedEntityView>, Vec<(u32, bool)>>` and `anchored: ProposalChannel<Option<OrderedEventCollection>, OrderedEventCollection>`. The snapshot type parameter carries the real difference between the channels — the host always stages an entity-order list (possibly empty), while an anchored-event snapshot may genuinely not exist for the dispatch.

Preserved exactly, because callers and tests pin them: every public method signature; the two rejection messages, verbatim (`set-entity-order called twice within one run-path-optimization`, `set-anchored-event-collection called twice within one anchored-events dispatch` — `anchored_events_roundtrip_tdd::duplicate_anchored_proposal_is_rejected_and_commits_nothing` asserts on the second); `get_ordered_entities() -> &[OrderedEntityView]` returning an empty slice when nothing was captured; `proposal()` and `anchored_proposal()` returning `Option<&…>` for the macro drain; `set_ordered_entities` and `set_anchored_event_snapshot` staying usable before or after a proposal without dropping one. `ProposalSlot::record(&mut self, value: T) -> Result<(), T>` hands the rejected value back so each method keeps its own message; `Default` on the builder still yields both channels open.

Rejected alternative: one constructor per stage (`new_path_optimization`, `new_anchored_events`, …) making the cross-stage channel unrepresentable. It changes `new()`'s contract, which the macro emits at every native stage arm and which every module and host test that builds a builder calls, for no behavioural gain. A `Layer::Support` module can already call `set-entity-order` and the support drain ignores it; closing that hole is the host-side resource's job (`HostLayerCollectionBuilder` in `crates/slicer-wasm-host/src/host.rs`), which no row in this packet names.

Conforms to ADR-0062: `set-entity-order` stays at-most-once-per-invocation and its rejection stays an `Err` with no mutation, so the atomic-fatal contract for path-optimization proposals is unchanged. Conforms to ADR-0056: the native adapter and the WIT shim both construct and drain this one type, so the typed changes reach both transports identically.

### D5 — `SM-05`: the configuration verdict becomes an SDK state machine

The rule cannot live in `quote!` and be tested. `build_preparation_glue` emits a `static` holding `PreparationConfiguration`, and all the logic moves into `slicer_sdk::preparation`:

```rust
#[derive(Debug, Default)]
pub enum PreparationConfiguration {
    /// No `from_config` attempt has run on this instance.
    #[default]
    Unset,
    /// The implicit empty-configuration attempt `prepare-print` makes for a
    /// driver that never calls `configure-preparation`. Provisional.
    Implicit(Result<(), ModuleError>),
    /// The `configure-preparation` verdict; authoritative for this instance.
    Explicit(Result<(), ModuleError>),
}

impl PreparationConfiguration {
    /// `configure-preparation`: an explicit verdict replaces a provisional
    /// implicit one and is reused thereafter.
    pub fn configure(&mut self, attempt: impl FnOnce() -> Result<(), ModuleError>) -> Result<(), ModuleError>;
    /// `prepare-print`: reuse an explicit verdict, else an implicit one, else
    /// run and record the implicit verdict.
    pub fn defaulted(&mut self, attempt: impl FnOnce() -> Result<(), ModuleError>) -> Result<(), ModuleError>;
}
```

The glue becomes a `OnceLock<Mutex<PreparationConfiguration>>` plus two one-line calls. `attempt` is a closure so `from_config` runs only when the state is `Unset`, preserving the current cost of a legacy driver's repeated `prepare-print` and the current behaviour of a configured instance. `ModuleError` is `Clone + Send` (`crates/slicer-sdk/src/error.rs`), so `Mutex` satisfies the `Sync` a `static` needs; a wasm32 guest has no contention to pay for.

`implicit`/`explicit` as a `OnceLock` pair was rejected: two cells whose relationship is a precedence rule in a comment is the shape this packet removes, and `or_else` precedence is exactly the "reconstruct the state at the read site" defect. Lock-free is not worth re-creating it.

Honest trigger statement: no live path is known to call `configure-preparation` after `prepare-print` on one instance — `preparation_host.rs::prepare_wasm` builds a fresh store per call and calls `FrozenIndices::configure` first when the export exists. The row is therefore fixed as boundary hardening, per the plan's "unreachable triggers are still fixed" rule: `FrozenIndices::configure`'s own comment documents the legacy component that has no export and reaches `prepare-print`'s fallback, and any driver, harness, or future reuse of one instance that replays `configure-preparation` with a second configuration currently receives the first configuration's verdict.

### D6 — `SM-06` + `X-SM-01`: one phase, and readiness derived from it

```rust
/// Lifecycle phase of one prepared-plan owner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreparationPhase {
    /// Created; a transaction may begin.
    #[default]
    Unready,
    /// A transaction is staging pieces; nothing is published.
    Staging,
    /// The complete piece set is published and readable.
    Ready,
    /// Retained storage was cleared; old handles fail, captured lengths survive.
    Disposed,
}

impl PreparationPhase {
    /// The spelling the metadata snapshot has always carried: `"unready"`,
    /// `"staging"`, `"ready"`, `"disposed"`.
    pub fn as_str(self) -> &'static str;
}
```

`PreparedPlanMetadata` loses the `ready` field and stores `phase: PreparationPhase`; `phase()` returns `PreparationPhase`; `ready()` is `self.phase == PreparationPhase::Ready`. Every `== "staging"` / `!= "unready"` / `== "disposed"` comparison and `.ready` read in `create_owner`, `staged_description`, `check_owner`, `begin`, `current`, `dispose_owner`, `dispose`, `ProjectionWriter::with_entry`, `PreparationTransaction::{finish, drop}`, `PreparedPieceHandle::read`, `PreparedPlanHandle::{projection, open}`, and `clear(entry, phase)` becomes a variant test or a typed argument.

The metadata `Debug` output is a redaction contract, not a convenience: `assert_metadata_redacted` (`crates/slicer-wasm-host/tests/contract/preparation_projection_tdd.rs`), `preparation_transport_tdd.rs`, and the inline `preparation_store.rs` test all assert one exact string containing `phase: "ready", ready: true`. So `PreparedPlanMetadata` gets a manual `Debug` that prints `phase` through `as_str()` and `ready` through `ready()` — the string is byte-identical and the tests are not touched. Do not "fix" those three assertions.

Conforms to ADR-0066: its metadata whitelist ("owner, phase, ready state, piece names/lengths, …") is still exactly what the snapshot exposes; this change makes readiness a fact about the phase instead of a second copy of it. Nothing else is added — `PreparedPlanMetadata` crosses no wire, so it gains no `Display`, serde, or ordering surface, and `PreparationPhase` gains only `as_str` plus the derives the snapshot needs.

### D7 — `SM-07`: `PreparedHostState`'s per-call protocol gets names

```rust
/// Input-read grants copied from the frozen declaration.
struct InputGrants(Vec<String>);
impl InputGrants {
    const FIXTURE_READ: &'static str = "fixture";
    fn from_declaration(declaration: Option<&PreparationDeclaration>) -> Self;
    fn reads(&self) -> &[String];
    fn fixture_access(&self) -> FixtureAccess;
}

/// Whether the declaration grants the controlled-only fixture read.
enum FixtureAccess { Granted, Denied }

/// First typed input rejection observed in this call.
enum InputReadOutcome { Clean, Rejected(PreparationInputError) }

/// Whether the guest destroyed its owned output resource before returning.
enum OutputOwnership {
    GuestOwned,
    GuestDropped(Box<PreparationOutputData>),
}
```

`PreparedHostState` stores `grants: InputGrants`, `input_outcome: InputReadOutcome`, `output_ownership: OutputOwnership`. `fixture_permission` is deleted rather than typed: it is a pure function of `grants`, `new()` currently leaves it `false` beside an empty grant list and `for_binding()` recomputes it, and `crates/slicer-wasm-host/src/preparation_native.rs::prepare_requested` already derives it inline per call from `input_reads` (`reader.input_reads.iter().any(|read| read == "fixture")`) — so the WASM side is the only one keeping a second copy. `read_input` records `InputReadOutcome::Rejected`; `prepare_wasm`'s error mapping asks `input_outcome.rejected()`; the output-recovery branch matches `OutputOwnership`, with a `take_output` helper so the `GuestOwned` arm still force-deletes by `output_rep`.

Conforms to ADR-0066 and ADR-0056: owner checks, declaration-grant equality (`grants.reads() != backing.owner.input_reads()`), and the `AccessDenied`/`NotReady` outcomes are unchanged, and the native reader keeps deriving fixture access the way this change makes the WASM side derive it.

### ADR conformance

No new ADR. Grepped `docs/adr/` for every touched seam and crate — `blackboard`, `LayerArena`, per-layer arena, anchored, `OrderedEventCollection`, `layer-collection-builder`, `set-entity-order`, `OrderedEntityView`, `preparation`, `PreparedPlan`, `slicer-macros`, proc-macro, `OnceLock`, `from_config`, `bridge_over_infill`, `slicer_sdk`, `OutputBuilder`, native dispatch — and read in full every ADR that matched a seam this packet edits. Highest on-disk ADR is `0077`; `rust-audit-remediation_02` and `_13` reserve `0078` and `0079`, so a new local record would be `0080` — not needed, for the reasons below. Each step is a representation change behind unchanged signatures, adds no cross-crate contract, no IR/WIT/stage/claim/manifest entry, and no behavioural change outside D5's hardened configuration rule, which ADR-0066 already governs at the level it constrains.

- **ADR-0003** — "WIT↔IR conversions stay generated per-world inside `#[slicer_module]`": conformed. D5 moves plain SDK logic only; every WIT-facing conversion stays in the per-world generated module, and the guest round-trip contract tests remain the only coverage for it.
- **ADR-0004** — "Test support lives in slicer-sdk behind a `test` feature": conformed. D4's channel types live in `layer_collection_builder`, not in `test_support`, and reach `test_support` only if a later packet folds `SupportOutputCapture` onto them (out of scope).
- **ADR-0005** (runner traits and `*StageInput` in `slicer-wasm-host`; `Blackboard`/`LayerArena` in `slicer-runtime`) — conformed. D2 keeps `LayerArena` and both accessors' shapes, so `LayerStageInput`'s two prepared-region fields and the dependency direction do not move. Its rejected alternative stays rejected: a `LayerArenaAccess` adapter trait in `slicer-ir` would put arena fixup across the crate seam, so `PreparedRegions` must stay private to `crates/slicer-runtime/src/blackboard.rs` and must not be promoted into `slicer-ir` for a later packet's convenience.
- **ADR-0020** (layer-stage commit is a per-stage enum applied by one arena-side `apply`; no lie-values; a flag implied by a variant is deleted) — conformed and extended. D6 deletes `ready` for the same reason ADR-0020 deleted `needs_seam_injection`, and D2 replaces a describing flag with a variant. `LayerStageCommit`, `apply`, and `StageApplyContext` are untouched.
- **ADR-0022** (explicit per-region origin for perimeter output builders) — not touched: origin resolution and the `explicit_perimeter_origin.or(current_perimeter_region).or(current_slice_region)` chain are unchanged, and no builder gains state it did not already have (its rejected Shape 1 is the warning that builders are stateless tags; D4 re-types existing state, it does not add a channel).
- **ADR-0045** (per-stage versioned interfaces over monolithic tier worlds) — conformed. No world, package, or version changes; D5 edits the private `preparation-ingestion` world's export *body*, not its declaration.
- **ADR-0056** (integrated modules: native dispatch inside one module model; parity gate runs both paths and requires both artifacts fresh) — conformed. D4 and D7 keep the native and WASM adapters structurally identical, which is what the parity gate compares, and Step 8's rebuild is that gate's freshness precondition.
- **ADR-0059** (support families and anchored entities) — conformed. Anchored entities stay per-layer ordered event collections; D4's anchored channel carries the same `OrderedEventCollection` through the same seam.
- **ADR-0061** (deterministic bridge-orientation tie-break) — conformed. D1 preserves the tie-break expression exactly.
- **ADR-0062** (order lock; host enforces the at-most-once, atomic, fatal proposal contract) — conformed. D4 preserves the at-most-once rule and both rejection messages.
- **ADR-0064** / **ADR-0065** (existing tests retire if unjustified; test-quality gate in enforce mode) — conformed. Every step extends or keeps an existing pinning test; none is weakened or deleted.
- **ADR-0066** (private layer preparation belongs to the consuming module; host owns transport, lifetime, access checks; metadata whitelist) — conformed. D5/D6/D7 change how the host records the states ADR-0066 already specifies, and keep the metadata whitelist and the native/WASM equivalence it relies on.
- **ADR-0073** (full-source variant-chain identity) — not touched: no key or identity type in this packet.

No `docs/DEVIATION_LOG.md` row is created or closed: all eight census rows carry `gcode_parity_risk: false`, this packet emits no G-code and no IR, and none of the seven fixes moves behaviour toward or away from canonical OrcaSlicer.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

`crates/slicer-core` (D1) and `crates/slicer-sdk` (D3, D4, D5) are both in every guest's path-dependency closure, so this packet marks **every** guest stale once; the rebuild is one `cargo xtask build-guests`, and it must run before the guest-driven criteria — AC-6 (`preparation-transport-path` guest) and AC-N2 (`anchored-events-roundtrip-guest`) — are trusted. AC-1, AC-2, AC-3, AC-4, AC-5, AC-7, AC-N1, and AC-N3 drive plain Rust and need no rebuild.

### Fallout to land in the same step (README gotcha 6)

`PreparedPlanMetadata` loses a field and gains a manual `Debug`; the field's private visibility means no struct literal outside `crates/slicer-wasm-host/src/preparation_store.rs::create_owner` exists, and it is not on the `check-literals` watchlist in practice (every field is private), so no `..`/`// exhaustive:` waiver is needed. The three exact-`Debug`-string assertions and every `phase()`/`ready()` site are enumerated in Step 6 of the implementation plan; they are the only `SM-06` fallout. D2, D3, D4, D5, and D7 remove or add private fields on `pub` types whose fields are already private, so no literal site outside their own crate changes.

## Acceptance criteria

- **AC-1** `AnchorSegmentIndex`'s query keeps its documented tie-break: when two segments tie on `distance2`, the lower reference index wins, whichever leaf holds it. New test `nearest_anchor_tie_prefers_lowest_segment_index_across_a_leaf_boundary` in `crates/slicer-core/tests/bridge_over_infill_tdd.rs` builds ten anchors so `LEAF_SIZE = 8` forces a split and the tied pair does not start the stack order: its reference index 0 is a horizontal segment whose nearest-anchor angle is 90 degrees, and a later-index segment is vertical, whose angle would surface as the `0.001` floor of `determine_bridging_angle`. The test asserts `(angle - 90.0).abs() <= 1e-6` (the existing tolerance style in that file) and that a second identical call returns the same value. `cargo test -p slicer-core --features host-algos --test bridge_over_infill_tdd -- nearest_anchor_tie_prefers_lowest_segment_index_across_a_leaf_boundary 2>&1 | tee target/test-output.log | tail -5`
- **AC-2** All five `PreparedRegions` states are reachable and distinguishable through the two unchanged accessors. New test `perimeter_source_before_ordinary_yields_two_derivations_for_a_modifier_child` in `crates/slicer-runtime/tests/contract/region_preparation_sharing_tdd.rs` stages the modifier-child slice of `a_modifier_child_forces_the_two_projections_apart`, calls `ensure_prepared_perimeter_source_regions` **first** and asserts `prepared_regions()` is `None` while `prepared_perimeter_source_regions()` has length 1, then calls `ensure_prepared_regions` and asserts the ordinary projection has length 2, the two pointers differ, and `source[0].needs_support` stayed true. `cargo test -p slicer-runtime --test contract -- perimeter_source_before_ordinary_yields_two_derivations_for_a_modifier_child 2>&1 | tee target/test-output.log | tail -5`
- **AC-3** A lazy `LayerCollectionView` keeps its current clone semantics: the loader runs once per cache, and `Debug` reports `ordered_entities_loaded` truthfully. `layer_collection_view_new_lazy_loads_once_on_first_entities_access` stays as it is. In the same `#[cfg(test)] mod paint_policy_tests` module of `crates/slicer-sdk/src/traits.rs`, add `layer_collection_view_clone_carries_a_loaded_payload` — build lazily with a counting loader, read once (count 1), clone, read the clone (count still 1, both views report `ordered_entities_loaded: true`) — and `layer_collection_view_clone_before_load_reads_independently` — clone before any read, assert both views report `ordered_entities_loaded: false`, read each once, and assert the loader ran twice, because a pre-load clone owns its own empty cache rather than sharing the original's cell. `cargo test -p slicer-sdk --features test --lib -- layer_collection_view 2>&1 | tee target/test-output.log | tail -5`
- **AC-4** Both builder channels record at most one proposal, keep the snapshot readable after a proposal, and keep their exact messages. New test `layer_collection_builder_channels_record_one_proposal_each` in `crates/slicer-sdk/tests/layer_module_tdd.rs` asserts `proposal()` is `None` and `anchored_proposal()` is `None` on a fresh builder, that `set_entity_order` then returns `Err` containing `set-entity-order called twice within one run-path-optimization` on a second call while `proposal()` still yields the first list, that `set_ordered_entities` after the proposal leaves the proposal intact and updates `get_ordered_entities()`, and that `set_anchored_event_snapshot` before and after `set_anchored_event_collection` leaves `anchored_proposal()` holding the single proposal while `get_anchored_event_collection()` reflects the latest snapshot. `cargo test -p slicer-sdk --features test --test layer_module_tdd -- layer_collection_builder_channels_record_one_proposal_each 2>&1 | tee target/test-output.log | tail -5`
- **AC-5** An explicit configuration verdict replaces a provisional implicit one, and each verdict is reused for its own configuration. New test file `crates/slicer-sdk/tests/preparation_configuration_tdd.rs` with `implicit_default_verdict_yields_to_the_first_explicit_configuration`: start from `PreparationConfiguration::default()`, call `defaulted(|| Err(ModuleError::fatal(1, "empty config")))` and assert `Err` with code 1; call `configure` with an `Ok` attempt and assert `Ok`, then call `defaulted` again with an attempt that must not run (a `panic!`-ing closure) and assert `Ok`; call `configure` again with an attempt that must not run and assert the same `Ok`. `cargo test -p slicer-sdk --features test --test preparation_configuration_tdd -- implicit_default_verdict_yields_to_the_first_explicit_configuration 2>&1 | tee target/test-output.log | tail -5`
- **AC-6** `PreparedPlanMetadata::phase()` returns `PreparationPhase`, `ready()` is derived from it, and the redacted `Debug` text is byte-identical. `metadata_excludes_payload` (`crates/slicer-wasm-host/tests/contract/preparation_transport_tdd.rs`, gated `#![cfg(feature = "preparation-test-fixtures")]`) keeps its exact `Debug` string containing `phase: "ready", ready: true` while its `phase()` comparison becomes `PreparationPhase::Ready`; `owner_print_concurrency_disposal` and `publication_hook_is_atomic` in the same file become `::Disposed` and `::Staging`; `whole_print_input_tdd`'s `assert_unpublished`, `undeclared_owner_and_future_reads_denied`, `required_inputs_fail_before_call`, and `invalid_ranges_and_snapshots`, `preparation_projection_tdd`'s `assert_live_foreign_sink_denied`, and the inline `metadata_is_redacted_and_counts_names_and_payload_separately`, `finish_publishes_atomically_or_not_at_all`, and `disposal_is_busy_under_active_guard_and_denies_later_reads` make the same comparison change and keep every exact-string assertion. `cargo test -p slicer-wasm-host --features preparation-test-fixtures --test contract -- metadata_excludes_payload 2>&1 | tee target/test-output.log | tail -5` and `cargo test -p slicer-wasm-host --lib -- preparation_store 2>&1 | tee target/test-output.log | tail -5`
- **AC-7** A prepared host state denies a fixture read unless the declaration grants it, and distinguishes a typed input rejection from a module failure. The existing `fixture_owner_reads_only_with_exact_grant`, `ordinary_ir_reads_do_not_grant_preparation_access` (gated `#[cfg(feature = "preparation-test-fixtures")]`), `read_fixture_denied_in_production_mode`, and `foreign_owner_output_denied` keep their assertions with `fixture_permission` replaced by `FixtureAccess::Granted`/`Denied`, and `preparation_transport_tdd::fixture_ordinary_reads_two_bounded_pairs` still observes `read_calls == 2`. `cargo test -p slicer-wasm-host --features preparation-test-fixtures --lib -- preparation_host 2>&1 | tee target/test-output.log | tail -5`
- **AC-N1** A slice lifecycle still drops both prepared projections and the sharing decision with them. The existing `layer_arena_take_slice_invalidates_prepared_region_data`, `layer_arena_successful_set_slice_starts_unprepared`, `layer_arena_reset_clears_prepared_region_data`, and `layer_arena_failed_set_slice_preserves_existing_prepared_pairing` in `crates/slicer-runtime/tests/unit/blackboard_layer_arena_tdd.rs`, plus `the_sharing_decision_dies_with_its_slice` and `nothing_is_prepared_without_a_staged_slice` in `region_preparation_sharing_tdd.rs`, keep their names and assertions unchanged — the enum must not make a stale derivation survivable. `cargo test -p slicer-runtime --test unit -- layer_arena 2>&1 | tee target/test-output.log | tail -5`
- **AC-N2** A second anchored proposal in one dispatch is still rejected and commits nothing. `crates/slicer-runtime/tests/executor/anchored_events_roundtrip_tdd.rs::duplicate_anchored_proposal_is_rejected_and_commits_nothing` keeps its existing assertions unedited (`dispatch(config)` returns `Err` whose text contains `anchored-events dispatch`, so no `LayerStageCommit` is produced and nothing reaches the arena). `cargo test -p slicer-runtime --test executor -- duplicate_anchored_proposal_is_rejected_and_commits_nothing 2>&1 | tee target/test-output.log | tail -5`
- **AC-N3** An explicit configuration failure is terminal for that configuration and is never masked by the implicit verdict. Add `explicit_failure_is_not_replaced_by_the_implicit_default` to `crates/slicer-sdk/tests/preparation_configuration_tdd.rs`: `defaulted(|| Ok(()))` then `configure(|| Err(ModuleError::fatal(7, "bad")))` returns `Err` code 7, and a following `defaulted(|| Ok(()))` returns `Err` code 7 rather than `Ok`. `cargo test -p slicer-sdk --features test --test preparation_configuration_tdd -- explicit_failure_is_not_replaced_by_the_implicit_default 2>&1 | tee target/test-output.log | tail -5`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask build-guests --check` (exit `0`; rebuild first, and treat exit `3` as infrastructure, never as clean)
- `cargo xtask test --summary --workspace` — the closure gate only, after every criterion above is green. Every guest is stale in this packet, so this is the run that exercises the rebuilt guests through the host, runtime, and macro contract suites.

## Docs impact

- `docs/05_module_sdk.md` § `LayerCollectionBuilder` — record the two independent at-most-once channels (entity order, anchored events) and that each rejection leaves the earlier proposal intact. `rg -q 'two independent at-most-once channels' docs/05_module_sdk.md`
- `docs/05_module_sdk.md` § Preparation capability pilot authoring — record that `prepare-print`'s implicit empty-configuration check is provisional and that the first `configure-preparation` verdict is authoritative per instance, not per print. `rg -q 'implicit empty-configuration check is provisional' docs/05_module_sdk.md`
- `docs/01_system_architecture.md` § Private prepared-plan storage and atomic publication (`PreparedPlanMetadata`) — name `PreparationPhase` as the phase's type and state that readiness is derived from it. `rg -q 'PreparationPhase' docs/01_system_architecture.md`
- `CONTEXT.md` § glossary — add `### Preparation phase` after `### Prepared plan piece`: the four host-owned phases of a prepared-plan owner, and that readiness is the `Ready` phase rather than a separate flag. `rg -q '^### Preparation phase' CONTEXT.md`

## Open questions

- `[FWD]` `PreparationPhase` has no consumer outside `crates/slicer-wasm-host` today. Leave `phase()` typed and unconsumed; do not add a `Display`/serde surface for a caller that does not exist.
- `[FWD]` `crates/slicer-sdk/src/test_support/capture.rs::SupportOutputCapture::anchored_proposal` keeps its infallible last-write-wins setter in this packet. Fold it onto `ProposalSlot` only if `rust-audit-remediation_17_helper-dedup` decides a capture sink should reject a second proposal; doing it here would change a `test`-feature API that module tests call.
- `[FWD]` `prepare-print`'s implicit default configuration stays as a compatibility hatch (its legacy trigger is documented on `FrozenIndices::configure`). Removing it is a separate decision about dropping pre-export components, which ADR-0066's amendment history does not authorize here.
