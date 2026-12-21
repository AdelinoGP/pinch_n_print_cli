# Implementation Plan: layer-and-parallel-vec-invariants

Order matters in three ways. `slicer-ir` comes first (Steps 1–4) because every later step compiles against its new surface and because the first edit to `crates/slicer-ir/src/**` marks all guests stale — rebuild once, before any guest test is interpreted. The runtime's region-key and region-lookup steps (6–7) come before the finalization shift (Step 8) only because they share a file with nothing else here; Steps 5–9 are independent of each other and each leaves the tree compiling. Guest steps (10–12) come last so the guest rebuild happens after every `slicer-ir` edit is in.

TDD expectations: every step starts from the criterion named in its `Verify` line, written first and observed failing. Steps 1–4's new tests live in one new file, `crates/slicer-ir/tests/ir_invariant_tdd.rs`, which is one-bin-per-file in that crate — no aggregator registration, no `required-features`. Steps 6, 7 and 12's tests live in `#[cfg(test)] mod tests` modules reached by `--lib`, because the functions they pin are private.

Fixture discipline for new struct literals: `LayerCollectionIR` and `SlicedRegion` (each ≥5 named fields) are watched types under `docs/21_data_defaults_and_fixtures.md` (`SliceIR` has 4 fields and `SupportPlanSkeleton`/`EntitySpeedProfile` have 2 fields each, so those three are below the watchlist threshold and should stay exhaustive without `..Default::default()`). Use `..Default::default()` on watched types where a `Default` exists, or add an `// exhaustive: <reason>` waiver; `cargo xtask check-literals` is part of every step's verify pass at closure.

## Step 1: Give `slicer-ir` the paired-vector validator

- Objective: one owner for "these two vectors must agree in length", so three ingress paths and one host marshal path stop each spelling the rule.
- Surface:
  - `crates/slicer-ir/src/slice_ir.rs` `SupportPlanSkeleton`: add `try_new(points, wall_counts) -> Result<Self, ParallelVecLengthMismatch>`, `validate(&self) -> Result<(), ParallelVecLengthMismatch>`, and `points_with_wall_counts(&self) -> impl Iterator<Item = (&Point3, u32)>` (`zip`-based, so it yields the shorter length). Keep both fields `pub` and unchanged in type; the doc comment states the constructor is the sanctioned producer and `validate` the checked reader.
  - `crates/slicer-ir/src/slice_ir.rs` `EntitySpeedProfile`: add `for_entity(entity_id: u64, point_count: usize, factors: Vec<f32>) -> Result<Self, ParallelVecLengthMismatch>` and `validate_for(&self, point_count: usize) -> Result<(), ParallelVecLengthMismatch>`.
  - `crates/slicer-ir/src/slice_ir.rs`: `pub struct ParallelVecLengthMismatch { pub left: usize, pub right: usize }` with `Display` (`"... wall-counts length {left} does not match points length {right}"`) and `impl std::error::Error`. **`left` is always the wall-count side and `right` always the point side**: `left = wall_counts.len()`, `right = points.len()`. That is deliberately *not* the struct's field order (`points` is declared first) and *not* the constructor's argument order (`try_new(points, wall_counts)`), because it is the order the two bespoke strings already print in — `crates/slicer-wasm-host/src/marshal/in_.rs:1171`-`1172` and `crates/slicer-wasm-host/src/marshal/native.rs:2064`-`2065` both pass `skeleton.wall_counts.len()` as the first argument and `skeleton.points.len()` as the second — so `try_new(vec![p0, p1], vec![1])` is `{ left: 1, right: 2 }` and AC-7's literal is unambiguous. `slicer-ir` already depends on `thiserror`, so derive `Debug, Clone, PartialEq, Eq` and hand-write `Display` only if the derive form would change the message the existing bespoke strings carry.
  - `crates/slicer-ir/src/lib.rs`: add `ParallelVecLengthMismatch` to the `pub use slice_ir::{…}` block, between `PaintValue` and the `// Perimeter types` comment. Callers reach it as `slicer_ir::ParallelVecLengthMismatch` (`ir_invariant_tdd` and `seam-placer`'s Step 10 dispatch test both do), so there is nothing to import from `slice_ir::` directly.
- New contract: the three signatures above plus `pub struct ParallelVecLengthMismatch { pub left: usize, pub right: usize }`.
- Fallout: both fields stay public, so every existing struct literal still compiles; `crates/slicer-sdk/src/traits.rs`'s `apply_to` continues to build profiles with a literal and is changed in Step 8, not here.
- Verify: `cargo test -p slicer-ir --test ir_invariant_tdd -- support_plan_skeleton_rejects_a_wall_count_mismatch 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-7's `slicer-ir` half and AC-8's `slicer-ir` half pass, and `cargo check -p slicer-ir --all-targets` is clean.

## Step 2: Route the four host sites through the validator, removing one panic

- Objective: replace three bespoke length checks and one `assert_eq!` with the Step-1 owner, and turn the panic into a typed error the guest sees at the call.
- Surface:
  - `crates/slicer-wasm-host/src/marshal/in_.rs` `support-plan` decode: `skeleton.validate().map_err(...)`, keeping the message prefix `support-generation-output: skeleton`.
  - `crates/slicer-wasm-host/src/marshal/native.rs` integrated-tier decode: `skeleton.validate()` with the `native support-generation-output: skeleton` prefix.
  - `crates/slicer-wasm-host/src/preparation_input.rs` plan projection: `skeleton.validate()` inside the existing `invalid(...)` mapping.
  - `crates/slicer-wasm-host/src/host.rs` `wit_support_plan_entry!`: the closure returns `Result<$($wit)::+::SupportPlanEntryView, String>`, the `assert_eq!` is deleted, and the skeleton is built from `s.points` / `s.wall_counts` after `s.validate()?`. Both `HostSupportQueryView::support_plan_entries` implementations (`-> wasmtime::Result<Vec<…>>`) collect into `Result<Vec<_>, String>` and `?` with `anyhow::Error::msg`.
- Fallout: none outside these four files — the macro has two call sites, both in `host.rs`.
- Verify: `cargo test -p slicer-wasm-host --test contract -- support_plan_query_view_rejects_a_mismatched_skeleton 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-N4 passes, `rg -n 'must align with points' crates/slicer-wasm-host/src` is empty, and `cargo check -p slicer-wasm-host --all-targets` is clean.

## Step 3: Own the layer-row index and its insert shift

- Objective: one function that performs the shift, re-stamps entity `region_key.global_layer_index`, and refuses to wrap `u32`.
- Surface:
  - New `crates/slicer-ir/src/layer_index.rs`, declared as `pub mod layer_index;` in `crates/slicer-ir/src/lib.rs`:
    - `pub fn find_slice(slices: &[SliceIR], global_layer_index: u32) -> Option<&SliceIR>`
    - `pub fn find_slice_mut(slices: &mut [SliceIR], global_layer_index: u32) -> Option<&mut SliceIR>`
    - `pub fn renumber_rows_for_insert(rows: &mut [LayerCollectionIR], insert_pos: usize) -> Result<u32, LayerRowIndexError>`
    - `pub enum LayerRowIndexError { Overflow { global_layer_index: u32 }, SharedPairCollision { global_layer_index: u32 } }` with `Display` and `std::error::Error`.
  - `renumber_rows_for_insert` pre-validates every index it will touch — each row's `global_layer_index` and every entity's `region_key.global_layer_index`, for positions at or after `insert_pos` — with `checked_add(1)`, returning `Err(LayerRowIndexError::Overflow { global_layer_index })` before writing anything. On success it walks `rows.len() - 1 ..= insert_pos` downward (so each row keeps its own value while being read), adds one to the row index and to every `ordered_entities[i].region_key.global_layer_index`, and returns `rows[insert_pos - 1].global_layer_index + 1` for the caller to stamp on the row it inserts. `insert_pos == 0` is the caller's error to prevent (the SDK never passes it, because an insert-after-index insert_pos is at least 1). Before any write, a row at `insert_pos` sharing its predecessor's index returns `Err(LayerRowIndexError::SharedPairCollision { global_layer_index })`; intentional sharing away from that boundary still shifts normally.
  - `crates/slicer-ir/src/lib.rs`: re-export `layer_index::{find_slice, find_slice_mut, renumber_rows_for_insert, LayerRowIndexError}`.
- New contract: the four signatures above.
- Fallout: this step adds no name to `pub use slice_ir::{…}` — that block gains `ParallelVecLengthMismatch` in Step 1 and `SupportSourceKey` in Step 4, two lines total — so a rebase against dependency packet #10 (which rewrites the block) reduces to those two lines plus this step's `pub mod layer_index;` and `pub use layer_index::{…}` additions.
- Verify: `cargo test -p slicer-ir --test ir_invariant_tdd -- renumber_rows_for_insert_rejects_u32_max 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-N2 passes and `cargo check -p slicer-ir --all-targets` is clean.

## Step 4: Own the full-source region lookup

- Objective: one matcher for a region's `(object_id, region_id, ordered variant_chain)`, so no call site re-derives a two-field key.
- Surface:
  - `crates/slicer-ir/src/slice_ir.rs` `SlicedRegion`: `source_key(&self) -> SupportSourceKey` and `matches_source_key(&self, key: &SupportSourceKey) -> bool`, comparing `object_id`, `region_id` and `variant_chain` exactly (empty chain is an identity, never a wildcard).
  - `crates/slicer-ir/src/slice_ir.rs` `SliceIR`: `find_region(&self, key: &SupportSourceKey) -> Option<&SlicedRegion>` and `find_region_mut(&mut self, key: &SupportSourceKey) -> Option<&mut SlicedRegion>`, both `self.regions.iter{_mut}().find(matches_source_key)`.
  - `crates/slicer-ir/src/slice_ir.rs` `SupportSourceKey`'s doc comment gains the second reader (it is no longer only `SupportAnalysisIR::family_assignments`' key).
  - `crates/slicer-ir/src/lib.rs`: add `SupportSourceKey` to the `pub use slice_ir::{…}` block, between `SupportRole` and `SupportType`. It is **not** re-exported today — `rg -n SupportSourceKey crates/slicer-ir/src/lib.rs` is empty and the type lives only at `crates/slicer-ir/src/slice_ir.rs` — so without this line every crate-root citation in this packet (`SliceIR::find_region`'s signature, Step 7's `build_region_timelines` key, AC-6's test) would have to spell `slicer_ir::slice_ir::SupportSourceKey`. Re-exporting keeps the packet on one path and matches how `SlicedRegion`, `RegionKey` and `SupportGeometryKey` already reach callers.
- Fallout: two call-site populations inside `crates/slicer-runtime/src/slice_postprocess_prepass.rs`, verified against the live file. `find_region_mut` (defined `:2019`) has **three** call sites: `:187` in `commit_shell_classification_builtin`'s serial apply loop, `:1749` and `:1795` in `gate_internal_bridge_sites_clustered` (defined `:1171`) — one for the qualified bridge region, one for the upper layer's `upper_convertible_surfaces` read. `clone_region_polys` (defined `:2030`) also has **three**: `:378` in `project_shadow` (defined `:362`), and `:506` and `:510` in `compute_region_updates` (defined `:476`) — the current region's polys and the `timeline.get(pos + 1)` neighbour's. All six are inside this file and each takes the `SupportSourceKey` from the edit or the timeline key it already holds, so no signature crosses a crate boundary and no test needs a new import.
- Verify: `cargo test -p slicer-ir --test ir_invariant_tdd -- find_region_mut_matches_the_full_source_identity 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-6's `slicer-ir` half and AC-N5 pass, and `rg -n 'SupportSourceKey' crates/slicer-ir/src/lib.rs` reports exactly one line — the new re-export, proving every citation in this packet can be the crate-root path.

## Step 5: Rebuild the guests once, before any guest test is read

- Objective: make every guest artifact fresh so Steps 10–12 and every host-integration test run against them.
- Surface: none — `cargo xtask build-guests` over the tree as of Step 4.
- Verify: `cargo xtask build-guests 2>&1 | tee target/test-output.log | tail -20` then `cargo xtask build-guests --check; echo "exit=$?"`.
- Done when: the check prints `exit=0`. An `exit=3` is an infrastructure error (missing `wasm-tools`, unreadable WIT set), not freshness, and must be resolved before continuing.

## Step 6: Resolve slices by identity in the runtime

- Objective: remove the positional read of the whole-print `Vec<SliceIR>` and the three position-as-index `RegionKey` constructions.
- Surface:
  - `crates/slicer-runtime/src/layer_executor.rs` `hydrate_slice_arena`: replace `slice_vec.get(layer.index as usize)` with `slicer_ir::layer_index::find_slice(slice_vec, layer.index)` and `.cloned()`; keep the existing `LayerExecutionError::FatalLayer` with `message` naming the index. Keep the `stage_modifier_footprints(&mut slice, blackboard, layer)` call and its order.
  - `crates/slicer-runtime/src/slice_postprocess_prepass.rs` `resolve_opening_params` (`first_idx as u32` at `:747`), the `gate_internal_bridge_sites_clustered` region loop (`:1237`; `gate_internal_bridge_sites` at `:1132` is the thin wrapper that calls it), and `resolve_shell_counts` (`:1986`): `global_layer_index: first_idx as u32` becomes `slices[first_idx].global_layer_index`. Only the bridge loop holds the collection today — `gate_internal_bridge_sites_clustered` (defined `:1171`) already takes `slices: &mut [SliceIR]`, so its region loop reads the identity off the slice it already indexes and its signature does not move. `resolve_opening_params` (defined `:737`) and `resolve_shell_counts` (defined `:1975`) both take `(region_map, object_id, region_id, timeline)` and **no** slice collection, so each gains a `slices: &[SliceIR]` parameter and every caller passes it (enumerated under Fallout). `first_idx` stays the timeline's `Vec` position at all three sites — it is the lookup *into* `slices` that becomes identity-keyed, not the timeline's meaning.
  - `crates/slicer-runtime/tests/common/seed.rs`: correct the doc comment, which currently states the positional invariant and explains the padding as load-bearing.
  - `crates/slicer-runtime/tests/executor/layer_slice_tdd.rs`: add the AC-4 test beside the existing seeded-plan tests.
- Fallout: two signature changes and four call sites, all in `slice_postprocess_prepass.rs`. `resolve_shell_counts` and `resolve_opening_params` have one production caller each, both inside `commit_shell_classification_builtin`'s per-region `timelines` closure: `:173` (`resolve_shell_counts`) and `:175` (`resolve_opening_params`). `new_vec` (`:140`) is in scope there and `&new_vec` is already handed to `compute_region_updates` at `:176`-`:177`, so each of the two calls gains that same `&new_vec` and no borrow needs restructuring. `resolve_opening_params`' other two callers are the in-file tests at `:2398` and `:2410`, which pass `(&region_map, &"auto".into() | &"explicit".into(), 0, &[0])` today: each gains a one-slice vec, and the module's existing `slice_with(index, polygons)` helper (`:2062`, inside the same `mod tests` at `:2044`) already builds exactly that fixture, so `let slices = [slice_with(0, vec![])];` keeps each test's `RegionMapIR` entry (`global_layer_index: 0`) matching the slice it hands in. `resolve_shell_counts` has no test caller, and neither `gate_internal_bridge_sites_clustered` nor `hydrate_slice_arena` (`layer_executor.rs`) changes signature. Step 7 adds `variant_chain` to these same two helpers, so their argument lists grow twice across two steps against the same four call sites; that is why the census is written here rather than deferred to Step 7's.
- Verify: `cargo test -p slicer-runtime --test executor -- slice_resolution_uses_global_layer_index_not_vec_position 2>&1 | tee target/test-output.log | tail -5` and `cargo test -p slicer-runtime --lib -- region_map_keys_use_the_slice_global_layer_index_not_its_position 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-4 and AC-5 pass. The seed helper keeps its padding (harmless); only the comment changes.

## Step 7: Make the region lookup and the region-map key chain-aware

- Objective: a region is addressed by its full source origin at every reader in the shell-classification pass, so a chain-differing region gets its own resolved config instead of the 3/3 fallback.
- Surface:
  - `crates/slicer-runtime/src/slice_postprocess_prepass.rs` `RegionEdit` (declared `:293`): add `variant_chain: Vec<(String, PaintValue)>`, populated from the region the edit was computed against. Its only struct-literal site is `:644` in `commit_shell_classification_builtin`'s `compute_region_updates` projection; `RegionEdit` is private to the file, so no literal outside it needs the field.
  - `build_region_timelines`: return `HashMap<SupportSourceKey, Vec<usize>>`, keyed `slicer_ir::SupportSourceKey`, with a comment tying the key to `SliceIR::find_region`. Keep the raft-index skip. The new key type reaches four declaration sites in this file: `build_region_timelines`'s own return and local (`:1859`, `:1863`, constructed at `:1873`), both gate entry points' `timelines` parameter (`:1134` and `:1173`), and the production consumer at `:171`, which destructures the pair (`|((object_id, region_id), timeline)|`) and then reads it three times — `resolve_shell_counts` at `:173`, `resolve_opening_params` at `:175`, `compute_region_updates` at `:176`-`177`. That consumer binds `|(source_key, timeline)|` and passes the one key to all three; it is the only production site that destructures the timeline key.
  - `gate_internal_bridge_sites_clustered` (`:1171`): its region loop binds `(object_id, region_id)` off the timeline key at `:1229` (`for ((object_id, region_id), timeline) in timelines`); bind `for (source_key, timeline) in timelines` and carry that one `&SupportSourceKey` through the whole loop body. All four inline two-field lookups then become `SliceIR::find_region` against the slice they already index: `:1353` (`slices_ro[slice_idx].regions.iter().find(...)`, the target-flow-height candidate), `:1495` (the `preps.par_iter()` precomputed-commit region), `:1595` (the `timeline[filled_start..prep.timeline_position]` lower candidates) and `:1655` (the region the precomputed result is returned for). Each currently spells `candidate.object_id == *object_id && candidate.region_id == *region_id`. The two `find_region_mut` addresses at `:1749` and `:1795` take the same key, so pass `source_key` there rather than `object_id` / `*region_id`. `qualified_by_entry` (`:1186`) carries the identical collision in a map key — `HashMap<(usize, ObjectId, RegionId), QualifiedSites>`, inserted `:1761`, read `:1778` — so re-key it `(usize, SupportSourceKey)`; otherwise two chain-differing siblings on one layer overwrite each other's qualified sites while every `find` is already chain-aware.
  - `compute_region_updates` and `build_bridge_depth_layers`: take the `SupportSourceKey` and resolve regions with `SliceIR::find_region` instead of an inline two-field `find` (`build_bridge_depth_layers`'s is at `:985`).
  - `resolve_shell_counts` / `resolve_opening_params`: take the key's `variant_chain` and put it in the `RegionKey` instead of `Vec::new()`.
  - `find_region_mut` / `clone_region_polys`: delete both and call `SliceIR::find_region_mut` / `find_region` through the key; `find_region_mut`'s three call sites take the `SupportSourceKey` from the edit or the timeline key.
  - `crates/slicer-runtime/src/slice_postprocess_prepass.rs`'s `#[cfg(test)] mod tests`: add AC-6(ii), AC-6(iii) and AC-5's tests; `dependent_bridge_fixture()` is the shape to extend, and `run_gate_with` (`:2605`) is the driver AC-6(iii) needs.
- Fallout: six call sites, all inside this file, matching Step 4's census. `find_region_mut` has **three** — `:187` in `commit_shell_classification_builtin`'s serial apply loop (takes the key from the `RegionEdit` that now carries `variant_chain`), and `:1749` and `:1795` in `gate_internal_bridge_sites_clustered` (qualified bridge region; upper layer's `upper_convertible_surfaces` read — both take it from the timeline key already in scope). `clone_region_polys` has **three** — `:378` in `project_shadow`, and `:506` and `:510` in `compute_region_updates` (current region, `timeline.get(pos + 1)` neighbour); each replaces its `object_id` / `region_id` pair with one `&SupportSourceKey`. `RegionEdit`'s one literal is `:644`. `resolve_shell_counts` / `resolve_opening_params` have one caller each — the `:171` closure, whose two calls at `:173` and `:175` take the new chain argument. No signature escapes the file. Beyond those six, this step's own region loop adds **four** more readers and one map key, all inside `gate_internal_bridge_sites_clustered` and all resolved from the single `SupportSourceKey` bound at `:1229`: the `.iter().find(|candidate| candidate.object_id == *object_id && candidate.region_id == *region_id)` lookups at `:1353`, `:1495`, `:1595`, `:1655`, and `qualified_by_entry`'s `(usize, ObjectId, RegionId)` key at `:1186` (inserted `:1761`, read `:1778`), which becomes `(usize, SupportSourceKey)`. `build_bridge_depth_layers`'s inline find at `:985` is the fifth, listed under Surface. Missing any of them leaves a two-field key inside a function whose other two region readers are already chain-aware — the exact half-fix that resolves a chain-differing sibling's config correctly and then hands it the sibling's bridge sites. The in-file test callers move with the signatures, all inside `#[cfg(test)] mod tests`: `resolve_opening_params` at `:2398` and `:2410` (each calls `(&region_map, &"auto".into() | &"explicit".into(), 0, &[0])` today, so each gains the chain argument), `build_region_timelines` at `:2176` and `:2611` (each binds the returned map and hands it straight to `gate_internal_bridge_sites` / `gate_internal_bridge_sites_clustered` at `:2194` / `:2629`, so the call site itself needs no edit — only the two helpers' `timelines` parameter type has to move with it), and `run_gate_with` (`:2605`), which is the driver AC-6(iii) extends. Private helpers, one file, no crate boundary.
- Verify: `cargo test -p slicer-runtime --lib -- chain_differing_regions_take_their_own_resolved_config 2>&1 | tee target/test-output.log | tail -5` and `cargo test -p slicer-runtime --lib -- chain_differing_siblings_take_their_own_bridge_sites 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-6's runtime half passes, `rg -n '\.object_id == .*&& [a-z_]+\.region_id ==' crates/slicer-runtime/src/slice_postprocess_prepass.rs` is empty (seven lines today: `:985`, `:1353`, `:1495`, `:1595`, `:1655`, `:2027`, `:2038`), and `rg -n 'variant_chain: Vec::new\(\)' crates/slicer-runtime/src/slice_postprocess_prepass.rs` reports only sites that genuinely carry a chain-less source.

## Step 8: Renumber on synthetic insert, and address recorded ops by pre-insert index

- Objective: an insert shifts the rows after it and every later recorded operation still targets the layer the guest named.
- Surface:
  - `crates/slicer-sdk/src/traits.rs` `apply_to`: add `pub(crate) struct RecordedLayerAddress` with `note_insert(&mut self, predecessor_identity: u32)` and `resolve(&self, recorded: u32) -> Option<u32>`. The resolver is a **chronological identity fold** — `let mut cur = recorded; for &p in &self.inserted { if cur > p { cur = cur.checked_add(1)?; } } Some(cur)` — not a position fold or a count of positions at or below `recorded`. Every arm resolves a recorded `layer`/`idx` before identity lookup. `MergeOp::InsertSynthLayer` finds the resolved predecessor's current position by identity and computes `insert_pos = predecessor_pos + 1`, never `resolve(idx) + 1` as a position. Step 18 owns the checked-overflow mappings and the full gapped/shared test matrix.
  - `MergeOp::InsertSynthLayer` arm, in this order: resolve `idx` through `addr.resolve`; return `SyntheticLayerOutOfBounds` if the fold overflows or the resolved identity is absent; find the predecessor's current position by identity; derive `insert_pos = predecessor_pos + 1`; call `slicer_ir::layer_index::renumber_rows_for_insert(layers.as_mut_slice(), insert_pos)` and map its typed errors; build the new row with the returned `global_layer_index` and matching entity `region_key.global_layer_index`; `layers.insert(insert_pos, new_layer)`; then `note_insert(resolved_identity)`. The shift runs before the `Vec::insert` because the helper takes a slice and must see only the pre-insert rows. Bounds failure is an identity-lookup failure, not a numeric comparison of a recorded position with the growing `layers.len()`.
  - `MergeOp::ModifyEntity`'s `SetPointSpeedFactors` arm: replace the inline length check with `EntitySpeedProfile::validate_for(&profile, n)` while keeping the existing `Err` string shape.
  - The `apply_to` doc comment's numbered order list gains the recorded-index rule and stops implying that `InsertSynthLayer` runs after `InsertEntityAt`/`SetEntityOrder`.
- New contract: none public — `RecordedLayerAddress` stays `pub(crate)`.
- Fallout: `crates/slicer-sdk/tests/finalization_builder_tdd.rs` — AC-1 rewrites `insert_synthetic_layer_after_inserts_at_position`, AC-2 and AC-3 add tests. `MergeOp` is *matched* elsewhere, so no variant may be added, removed or reordered: `crates/slicer-macros/src/lib.rs` destructures all five exhaustively to relay them across WIT — one arm each at `:2447` (`ModifyEntity`), `:2473` (`SortLayer`), `:2481` (`InsertSynthLayer`), `:2487` (`InsertEntityAt`) and `:2495` (`SetEntityOrder`) — forwarding `InsertSynthLayer` as `insert_synthetic_layer_after(*idx, &wit_data)` (`:2485`). That relay is itself the confirmation of D3's premise: the guest records `idx` against the layer view it was handed, so a recorded index is a pre-insert address. `MergeOp` variants are also constructed in tests (`modules/core-modules/wipe-tower/tests/finalization_live_tdd.rs` — `InsertEntityAt`; `modules/core-modules/overhang-classifier-default/tests/basic_tdd.rs` and `crates/slicer-runtime/tests/integration/overhang_classifier_refactor_regression_tdd.rs` — `ModifyEntity`) and matched in `crates/slicer-sdk/src/paint_wire.rs:135` (`InsertEntityAt`). None of those files changes: the variants keep their shape, `RecordedLayerAddress` lives inside `apply_to` as `pub(crate)`, and the remap is invisible to callers.
- Verify: `cargo test -p slicer-sdk --test finalization_builder_tdd 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-1, AC-2, AC-3, AC-N1 and AC-8's SDK half pass; Step 18 later expands `finalization_builder_tdd` with the AC-16 matrix without changing those contracts.

## Step 9: Amend ADR-0052 and the two doc sections that describe the shift

- Objective: record the contract the code now holds, in the places its readers look.
- Surface:
  - `docs/adr/0052-per-point-speed-factor-contract.md`: append an amendment in the file's existing style (dated, headed `## Amendment — … (rust-audit-remediation_11_layer-and-parallel-vec-invariants)`) stating that `MergeOp::InsertSynthLayer` shifts every row at or after the insert position by one, re-stamps the shifted rows' entity `region_key.global_layer_index`, addresses recorded merge ops by pre-insert index, and preserves intentional index sharing between an anchored solo row and its upper `Model` row (ADR-0059). State explicitly that the five-variant `MergeOp` basis of the 2026-08-05 stale-row replacement and every Decision/Consequences clause remain authoritative.
  - `docs/02_ir_schemas.md` §IR 10 — LayerCollectionIR, and `docs/05_module_sdk.md` §`insert_synthetic_layer_after`, per the packet's Docs impact bullets.
- Verify: `rg -q 'rust-audit-remediation_11_layer-and-parallel-vec-invariants' docs/adr/0052-*.md && rg -q 'renumber_rows_for_insert' docs/02_ir_schemas.md && rg -q 'resolved against the pre-insert' docs/05_module_sdk.md`
- Done when: all three greps succeed and the ADR still contains its original Decision, Consequences and both earlier amendments verbatim.

## Step 10: `seam-placer` fails closed on a paired-array mismatch

- Objective: no unchecked indexing and no `debug_assert_eq!` on a loop whose `width_profile.widths` or `feature_flags` disagrees with `path.points`.
- Surface:
  - `modules/core-modules/seam-placer/src/lib.rs` `rotate_wall_loop`: return `loop_.clone()` when either `width_profile.widths.len() != path.points.len()` or `feature_flags.len() != path.points.len()`; delete the `debug_assert_eq!`. Keep the open-path and zero-effective-point early returns.
  - The emission loop in `run_wall_postprocess`: before rotating, check both lengths and, on mismatch, record `parallel_array_mismatch_error = Some(ModuleError::non_fatal(8, format!("wall loop {wall_index} has mismatched parallel arrays: {mismatch}")))` exactly once (same `is_none()` guard shape as `empty_wall_loop_error`), and at the return site chain it: `empty_wall_loop_error.or(parallel_array_mismatch_error).or(degraded_error)`. `slicer_ir::ParallelVecLengthMismatch` supplies the `{mismatch}` text.
- Verify: `cargo test -p seam-placer --lib -- rotate_wall_loop 2>&1 | tee target/test-output.log | tail -5` and `cargo test -p seam-placer --test seam_placer_dispatch_tdd -- mismatched_parallel_arrays_report_non_fatal_code_8 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-9 passes and the rest of the module's suite is green.

## Step 11: `seam-planner-default` rejects a layer/contour mismatch

- Objective: no silent truncation of candidate layers.
- Surface:
  - `modules/core-modules/seam-planner-default/src/visibility.rs` `build_seam_candidates_with_sample_count`: return `Result<Vec<Vec<SeamCandidate>>, slicer_sdk::error::ModuleError>`; replace `debug_assert_eq!` with an early `Err(ModuleError::fatal(1, …))` naming both counts. `build_seam_candidates` threads the result.
  - The in-file `#[cfg(test)] mod tests`: the six existing `build_seam_candidates_with_sample_count` call sites (`:661`, `:697`, `:723`, `:754`, `:779`, `:790`) take `.expect("counts agree")`.
- Verify: `cargo test -p seam-planner-default --lib -- visibility 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-10 passes and `rg -n 'debug_assert_eq!\(layers' modules/core-modules/seam-planner-default/src` is empty.

## Step 12: Delete `infill-linker`'s dead paired-vector surface and pin the finiteness rule

- Objective: remove the carrier read only by a debug assert, and prove the invariant it was reaching for at its constructor.
- Surface:
  - `modules/core-modules/infill-linker/src/offset.rs`: delete `ExPolygonWithOffset::polygons_ccw`, its initializer in `new`, and `fn is_ccw`.
  - `modules/core-modules/infill-linker/src/orchestrate.rs`: delete `RegionRecord::anchor_base_mm` and its struct-literal value; delete the `debug_assert!` in `fn anchor`, leaving the `match bucket` returning `records[index].sparse_anchor` / `AnchorParams::solid()`. Keep the local `let anchor_base_mm = line_width_to_spacing(...)` binding — it is `AnchorParams::from_config`'s `base_spacing_mm` argument.
  - `modules/core-modules/infill-linker/tests/anchor_length_tdd.rs`: add AC-11's `from_config_sanitizes_non_finite_anchor_lengths`.
- Verify: `cargo test -p infill-linker --test anchor_length_tdd 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-11 passes, `rg -n 'polygons_ccw|fn is_ccw' modules/core-modules/infill-linker/src` is empty, and the module's whole suite is green.

## Step 13: Rebuild the guests and re-check freshness

- Objective: the guest sources changed in Steps 10–12, so the artifacts must be rebuilt again before their dispatch tests are trusted.
- Surface: none — `cargo xtask build-guests`.
- Verify: `cargo xtask build-guests 2>&1 | tee target/test-output.log | tail -20` then `cargo xtask build-guests --check; echo "exit=$?"`.
- Done when: the check prints `exit=0`, and `seam-placer`, `seam-planner-default` and `infill-linker` each pass their whole suite against the rebuilt artifacts.

## Step 14: Close the gates

- Objective: the verification list passes end to end.
- Surface: `docs/02_ir_schemas.md` §IR 6, §IR 9b (`points_with_wall_counts`), and §IR 10 (`EntitySpeedProfile::validate_for`), plus `docs/05_module_sdk.md` §`SetPointSpeedFactors` (`EntitySpeedProfile::validate_for`), per the packet's Docs impact; no other docs.
- Verify: every line of the packet's Verification section, in order, ending with `cargo xtask test --summary --workspace` dispatched to a sub-agent with a pass/fail return.
- Done when: every gate is green, `cargo xtask check-literals` and `cargo xtask check-test-quality` report enforce-mode success, and AC-N6 and AC-N7's shape assertions hold against the final diff.

## Step 15: Add the `finalization_drain` host helper (AC-12, AC-15, AC-18)

- Objective: one private host-side helper that appends legacy `insert_synthetic_layer(z, paths)` entries after `apply_to`, with collision-free entity IDs and an order-lock guard.
- Surface:
  - New `crates/slicer-wasm-host/src/finalization_drain.rs`, declared `pub(crate) mod finalization_drain;` in `crates/slicer-wasm-host/src/lib.rs`:
    - `pub(crate) enum FinalizationDrainError { Overflow { global_layer_index: u32 }, SharedPairCollision { global_layer_index: u32 }, IdExhausted, OrderLockPresent }` with `Display` and `std::error::Error`.
    - `pub(crate) fn append_legacy_synthetic_layers(layers: &mut Vec<LayerCollectionIR>, synthetic: &[(f32, Vec<ExtrusionPath3D>)], max_entity_id: u64) -> Result<u32, FinalizationDrainError>`:
      - Empty `synthetic` → `Ok(0)`, `layers` untouched.
      - AC-18 guard first: if any path in any entry has `order_lock.is_some()`, return `Err(OrderLockPresent)` before any mutation.
      - Whole-batch atomicity: before the mutating loop, preview every entry in the same per-entry order with local `preview_last` / `preview_next_id` values and checked addition. A later row-index overflow or ID exhaustion returns before the first push, leaving the direct helper caller's `layers` unchanged across the entire batch.
      - For each `(z, paths)` entry in order: an empty `layers` starts at `global_layer_index == 0` without calling the insert-after helper; otherwise compute `insert_pos = layers.len()` and call `slicer_ir::layer_index::renumber_rows_for_insert(layers.as_mut_slice(), insert_pos)` (at `insert_pos == len` this shifts no existing row and returns `last.global_layer_index + 1` with checked overflow → `Err(Overflow)`), build the new `LayerCollectionIR` with entity IDs allocated from `max_entity_id + 1` sequential in `topo_order` (checked `u64` addition → `Err(IdExhausted)` before any row is appended), `layers.push(new_layer)`, and update the running max.
      - Returns the number of appended rows.
    - `#[cfg(test)] mod tests` with unit `legs_agree` tests covering: empty synthetic input, an empty layer collection, single append, multiple appends, dense rows, ADR-0059 shared-index rows, gapped rows, overflow (last index `u32::MAX`), ID exhaustion, the order-lock guard, and multi-entry atomicity when a later entry exhausts IDs or overflows the layer index.
  - `crates/slicer-wasm-host/src/lib.rs`: add `pub(crate) mod finalization_drain;`.
- New contract: the helper signature and error enum above; host-only, no WIT or schema change.
- Verify: `cargo test -p slicer-wasm-host --lib -- finalization_drain 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-12, AC-15 and AC-18's helper halves pass and `cargo check -p slicer-wasm-host --all-targets` is clean.

## Step 16: Wire both transport legs through the drain helper (AC-13)

- Objective: WASM dispatch and native marshal both extract the legacy synthetic layers before `apply_to` consumes the builder, then drain them after, with identical error normalization.
- Surface:
  - `crates/slicer-wasm-host/src/dispatch.rs` `dispatch_finalization_call`: before `apply_to` consumes the builder, extract `let legacy_synthetic = builder.synthetic_layers().to_vec();` and `let max_entity_id = <collection-wide max across layers>;`. After `apply_to` returns `Ok`, call `finalization_drain::append_legacy_synthetic_layers(layers, &legacy_synthetic, max_entity_id)`. On drain error, return an identical normalized `FatalModule` message and leave the caller's `layers` unchanged.
  - `crates/slicer-wasm-host/src/marshal/native.rs` `commit_native_finalization_response`: same extraction before `apply_to`, same drain call after, same normalized error. The native leg already clones into `candidate` before `apply_to`; the drain operates on `candidate` and only assigns `*layers = candidate` on full success.
- Verify: `cargo test -p slicer-wasm-host --lib -- finalization_drain 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-13 passes and both legs produce identical normalized errors on every drain failure mode.

## Step 17: Add the both-transport parity contract test (AC-14)

- Objective: prove native and WASM legs produce byte-identical results across the full seven-case matrix through real dispatch.
- Surface:
  - Test-only, config-gated `drain_case` extension of `crates/slicer-wasm-host/test-guests/sdk-finalization-guest/src/lib.rs` (user-approved; Deviations item 7). When `drain_case` is absent every pre-existing config path and default behavior is unchanged. When present the new path returns before the default witness loop so shared-index inputs reach the drain. Cases: 1=dense, 2=ADR-0059 shared, 3=gapped, 4=composed (`insert_synthetic_layer_after` + legacy append), 5=empty, 6=multiple appends, 7=overflow, 8=order-lock rejection (AC-18), 9=ID exhaustion (AC-15).
  - New `crates/slicer-wasm-host/tests/contract/finalization_legacy_drain_parity_tdd.rs`, registered in `crates/slicer-wasm-host/tests/contract/main.rs`.
  - Drives the extended `sdk-finalization-guest` through the existing both-transport harness (`WasmRuntimeDispatcher` + `compiled_guest("sdk-finalization-guest")` for WASM, `__slicer_native_entry()` for native) across all seven AC-14 cases plus the AC-18 order-lock and AC-15 ID-exhaustion drain failure modes.
  - Success cases: compare the two legs' `Vec<LayerCollectionIR>` field-by-field and assert the expected appended identities/rows. Error cases: compare normalized error messages for equality, assert the expected drain-error fragment (proving the drain was reached), and verify caller layers unchanged.
  - Unit `legs_agree` tests in `finalization_drain.rs` cover the same matrix without the WASM round-trip.
- Verify: `cargo test -p slicer-wasm-host --test contract -- finalization_legacy_drain_parity 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-14 passes with all nine contract tests green (seven AC-14 cases + order-lock + ID-exhaustion).

## Step 18: Fix `RecordedLayerAddress` to resolve by predecessor identity (AC-16)

- Objective: resolve recorded ops by `global_layer_index` identity, not by vec position, so gapped and shared-index streams resolve correctly.
- Surface:
  - `crates/slicer-sdk/src/traits.rs` `RecordedLayerAddress`: store predecessor `global_layer_index` identities (not vec positions). `note_insert` records the resolved predecessor identity; `resolve` returns `Option<u32>` and folds chronologically with strict `cur > predecessor → checked_add(1)`, returning `None` on overflow so no call site can wrap to layer `0`.
  - `MergeOp::InsertSynthLayer` arm: resolve `idx` as a pre-insert predecessor identity, find the row's current position by identity lookup (`layers.iter().position(|l| l.global_layer_index == resolved_identity)`), derive `insert_pos = position + 1`, and note the predecessor identity.
  - `ModifyEntity`, `SortLayer`, `InsertEntityAt`, `SetEntityOrder`, and the annotations loop: resolve before identity lookup. Unknown or overflowing identities fail closed with no mutation; position-style recordings on gapped streams return the arm's typed error. `SortLayer` is the explicit exception: its pre-existing unknown-layer zero-mutation no-op is retained, documented, and pinned rather than changed to a new error.
  - AC-17 shared-pair guard: `renumber_rows_for_insert` rejects before mutation when `rows[insert_pos].global_layer_index == rows[insert_pos - 1].global_layer_index` (the `[0, 1, 1]` shape); the `InsertSynthLayer` arm maps that to `FinalizationApplyError::SharedPairCollision`, with no row shifted.
  - `crates/slicer-sdk/tests/finalization_builder_tdd.rs`: add an `ac16_`-filtered matrix covering every op and the annotations loop on gapped and shared-stream fixtures, position-style negative cases, and `u32::MAX` overflow at every resolver call site; existing dense AC-1/2/3/AC-N1 tests remain compatible. Shared fixtures retain the ADR-0059 pair while targeting unique recorded identities.
- Verify: `cargo test -p slicer-sdk --test finalization_builder_tdd -- ac16_ 2>&1 | tee target/test-output.log | tail -5` (non-zero pass count required), then `cargo test -p slicer-sdk --test finalization_builder_tdd 2>&1 | tee target/test-output.log | tail -5`
- Done when: AC-16 and AC-17 pass and all existing `finalization_builder_tdd` tests remain green.

## Step 19: Rebuild guests and re-check freshness

- Objective: the `slicer-sdk` and `slicer-wasm-host` sources changed in Steps 15–18, so artifacts must be rebuilt before host-integration tests are trusted.
- Surface: none — `cargo xtask build-guests`.
- Verify: `cargo xtask build-guests 2>&1 | tee target/test-output.log | tail -20` then `cargo xtask build-guests --check; echo "exit=$?"`.
- Done when: the check prints `exit=0`.

## Step 20: Close the gates (expanded)

- Objective: the full verification list passes end to end, including AC-12..AC-18.
- Surface: none beyond Step 14's docs.
- Verify: every line of the packet's Verification section, in order, ending with `cargo xtask test --summary --workspace`.
- Done when: every gate is green, including the AC-12..AC-18 targeted commands.
