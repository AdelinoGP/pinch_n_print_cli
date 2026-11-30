---
packet: orca-feature-gaps_53_support-base-pattern-holder
status: draft
---

# Traditional support base-pattern claim holders

## Goal

Make `support_base_pattern` select a real traditional-support body filler through the claim seam: `default` / `rectilinear` / `hollow` / `lightning` dispatch to a constant-angle line holder, `rectilinear-grid` dispatches to a per-layer alternating-angle line holder, the family renderer keeps the interface and raft roles, and a configured pattern with no loaded holder fails startup validation instead of silently producing a hollow body.

## Why

`support_base_pattern` is declared on `traditional-support-planner` (`modules/core-modules/traditional-support-planner/traditional-support-planner.toml`) and read into `SupportPlanner` (`modules/core-modules/traditional-support-planner/src/lib.rs::from_config`), but its only use is a `traditional-base-pattern:<value>` string on `SupportPlanEntry::capabilities`. Nothing consumes that capability. The only body filler is `TraditionalSupport::fill_expolygon` (`modules/core-modules/traditional-support/src/lib.rs`), which `TraditionalSupport::run_support` runs for every body role at `support_angle + 90°` on odd layers, so every value produces the same geometry.

Canonical is not uniform (see §OrcaSlicer references): `default` and `rectilinear` draw every layer at `support_angle`; only `rectilinear-grid` alternates `support_angle` / `support_angle + 90°` by layer; `honeycomb` uses `FillHoneycomb`; and normal supports degrade `hollow` and `lightning` to the same line filler with a warning. This port therefore currently implements canonical's grid schedule under every value, including its `rectilinear` default.

The map's Authoring rule 4 (Q3) makes alternative behaviours modules holding claims, not an enum branch inside one module. Ticket 37 returned this holder/module seam to ticket 135; ticket 153 ruled master's declaration and `traditional-base-pattern` capability stay. This packet is that seam.

## Scope

- In:
  - A `traditional-base-pattern:<value>` claim namespace recognised by per-region support dispatch.
  - `traditional-support-body`: a `Layer::Support` module holding `support-family:traditional` plus `traditional-base-pattern:default`, `:rectilinear`, `:hollow` and `:lightning`, emitting body paths at a constant `support_angle`.
  - `traditional-support-body-grid`: the same seam for `traditional-base-pattern:rectilinear-grid`, emitting body paths at `support_angle + 90°` on odd layers.
  - Removing `SupportBody` emission from `traditional-support`; it keeps the interface and raft roles.
  - Shared scan-fill kernel and body-pitch helper in `slicer-core`, used by the renderer and both holders.
  - Startup validation that every effective traditional `support_base_pattern` value has a loaded holder.
  - Accumulating `OrderedEventCollection`s across modules in one `Layer::Support` stage so the renderer's interface anchors and a holder's body anchors both survive.
  - An ADR-0059 Ruling 5 recording pattern-scoped body writers.
  - Tests, docs, `slicer-integrated-modules` registration, guest rebuild.
- Out:
  - A honeycomb holder (`FillHoneycomb`). It stays unimplemented; selecting it is the fatal validation case. Returned to the queue as its own ticket.
  - `support_base_pattern` for the tree/organic family (`lightning` / `hollow` there). The tree renderer is unchanged.
  - `support_interface_pattern` and interface fill holders (packet `orca-feature-gaps_16_support-interface-fill-claim-holders`).
  - `support_angle`'s 60.0-vs-canonical-0.0 default (`key-correction-inventory.md` DEFAULT-MISMATCH); separate work.
  - Canonical's `Print::validate` warning text for `hollow` / `lightning` on normal supports; no warning is emitted (recorded in Design notes).
  - New config keys, IR/WIT changes, `CONFIG_BLOCK` edits, or default changes to `support_base_pattern_spacing`.

## Depends on

None.

## Design notes

### Canonical dispatch, restated from the reference checkout

`SupportParameters::SupportParameters` (`Support/SupportParameters.hpp`) resolves `base_fill_pattern` once: `smpHoneycomb` selects `ipHoneycomb`; `support_density > 0.95 || with_sheath` selects `ipRectilinear`; everything else selects `ipSupportBase` (a `FillRectilinear` subclass whose body lines are chained within the layer). `SupportCommon.cpp::generate_support_toolpaths` builds `angles = {base_angle}` and appends `interface_angle = support_angle + 90°` **only** for `smpRectilinearGrid`; `filler->angle = angles[support_layer_id % angles.size()]`. `SupportParameters` sets both angles once from `support_angle`. `Fill::new_from_type` (`Fill/FillBase.cpp`) maps the pattern enum to the filler class.

Consequences this packet owns: `default`, `rectilinear` and `rectilinear-grid` share one line algorithm and differ only in the per-layer angle schedule; `hollow` (`smpNone`) and `lightning` are warning-only degradations on normal supports and run the line filler; `honeycomb` is the only different class.

### The claim seam

- A holder declares `[claims].holds = ["support-family:traditional", "traditional-base-pattern:<value>", …]`. It does **not** hold `support-generator`.
- `module_claims_match_active_region` (`crates/slicer-scheduler/src/execution_plan.rs`) gains a pattern dimension. A module declaring any `traditional-base-pattern:<value>` claim matches only a region whose resolved `support_base_pattern` equals one of its values; a module with no pattern claim stays pattern-agnostic. The family check is unchanged.
- `traditional-support` keeps `support-generator` + `support-family:traditional` and remains the family's sole renderer, so `validate_support_family_pairing` and `validate_claim_conflicts` are untouched.
- `LayerStageCommit::Support` already merges multiple writers in one stage (`crates/slicer-runtime/src/layer_executor.rs::apply`): same-family entries append; cross-family overlapping entries are dropped. Interface and body paths land in separate `SupportOutputCollected` buckets (`support_paths` vs `interface_paths`), so the split does not reorder G-code within a role.

**Why not a shared `claim:support-base-fill` claim.** `dedup_same_claim_modules_typed` (`crates/slicer-scheduler/src/execution_plan.rs`) drops every module that loses a shared `(stage, claim)` pair, except `FILL_CLAIM_IDS`, `support-generator`, family-scoped `support-planner`, and `support-family:` claims. A shared claim would drop one holder at load. Distinct pattern claims are the `support-family:<id>` precedent and need no dedup exception.

**Why not a new holder config key.** The four `*_fill_holder` keys are typed `ResolvedConfig` string fields; adding a fifth changes the postcard layout frozen by `RegionMapIR` (`crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`). `support_base_pattern` already names the behaviour and is ruled to stay, so it is the selector; no second selector and no IR-version bump.

### Renderer split and the default change

`TraditionalSupport::run_support` stops filling `SupportPlanRole::SupportBody`. It keeps `regularize_entry_roles`, the interface roles and the `RaftRelated` body-pitch arm. The default line holder carries the moved body code and the same pitch/regularization; the grid holder is the same code with the per-layer angle schedule. Because the line holder must be canonical (constant angle), the `rectilinear` default changes on odd layers from today's alternating angle to the constant `support_angle`. That is a parity correction, not an incidental regression; it is measured in the implementation plan and re-pinned in the moved tests. `support_base_pattern_spacing` semantics are unchanged.

The renderer's `fill_expolygon` (`modules/core-modules/traditional-support/src/lib.rs`) and the holders share a new pure kernel in `slicer-core`: geometry only, no config, no `ModuleError`. `slicer_core::support_regularize` already owns `body_density`, `interface_density` and `regularize_entry_roles`; add the kernel and a `support_pitches` helper there.

### Anchored off-grid entries

Both the renderer and a holder can propose one `OrderedEventCollection` per dispatch (`LayerCollectionBuilder::set_anchored_event_collection`). `apply`'s `LayerStageCommit::AnchoredEvents` arm currently calls `LayerArena::set_anchored_event_collections`, which replaces the previous module's collections. Change the commit arm to take and extend; keep the setter's replace semantics for other callers. Without this, one of the two modules' off-grid support silently disappears.

### Validation

`run.rs` already builds `default_resolved_config` and `resolved_configs_map` before `validate_startup_dag_with_configured_holders`. Add `validate_support_base_pattern_holders(modules, patterns)` in `crates/slicer-scheduler/src/validation.rs` and a `SchedulerError::UnmatchedSupportBasePatternHolder { pattern, candidates }` variant. The runtime collects the distinct effective values from the default plus every target where support is enabled and `select_support_family` resolves to `traditional`, and fails with the existing fatal validation channel (`VALIDATION_CLAIM_HOLDER_CODE`) when a value has no loaded `Layer::Support` module holding `support-family:traditional` + the matching pattern claim. `honeycomb` is therefore the named unimplemented value. Tree-family and support-disabled configs are skipped, so a tree print carrying `support_base_pattern = honeycomb` is not rejected.

The planner still stamps its global value on `SupportPlanEntry::capabilities`. Dispatch and validation use the effective per-region config; with no sub-print override the two agree. A per-object override selects the holder correctly because the plan body region is pattern-independent; the capability is provenance, not the selector.

### Recorded divergence (diagnostic-only)

Canonical warns (`Print::validate`: "The Lightning base pattern is not supported by this support type; Rectilinear will be used instead." and the Hollow equivalent) and then runs the line filler. This packet runs the line filler for both but emits no warning; the startup path has no non-fatal warning channel at this seam. Recorded rather than silently dropped.

### ADR conformance

ADR-0059 makes a family an atomic planner-renderer pair and the host the sole multi-writer merge point. The new holder is neither a second planner nor a second `support-generator` renderer: it is a pattern-scoped body writer inside the same family, admitted by the existing merge. Add Ruling 5 to `docs/adr/0059-support-families-and-anchored-entities.md` recording that role, the pattern-claim dispatch rule, and the fatal unmatched-pattern rule.

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number.

- `Support/SupportParameters.hpp` `SupportParameters::SupportParameters`: `base_fill_pattern` selection (`smpHoneycomb` → `ipHoneycomb`; `support_density > 0.95 || with_sheath` → `ipRectilinear`; else `ipSupportBase`), `base_angle` and `interface_angle = support_angle + 90°`.
- `Support/SupportCommon.cpp` `generate_support_toolpaths`: the angle list is `{base_angle}` for every value and gains `interface_angle` only for `smpRectilinearGrid`; `filler->angle = angles[support_layer_id % angles.size()]`.
- `Fill/FillBase.cpp` `Fill::new_from_type`: the pattern-enum → filler-class mapping.
- `Fill/FillHoneycomb.cpp` `FillHoneycomb::_fill_surface_single` and `Fill/FillHoneycomb.hpp` `_layer_angle`: hex cell pitch `spacing / density`, open wall polylines; the three-direction rotation is inert for support because the support path never sets `Fill::layer_id`. Not implemented by this packet; it is the named unimplemented value.
- `Fill/FillRectilinear.cpp` `FillSupportBase::fill_surface` and `_layer_angle`: the line filler the holders reproduce (`_layer_angle` pinned to `0.f`; the externally supplied angle is the schedule).
- `Print.cpp` `Print::validate`: the non-tree warning text for `lightning` and `hollow`, and the fact that both still run the line filler.

Parity evidence, per value: `default`, `rectilinear`, `hollow` and `lightning` reach the constant-angle line holder; `rectilinear-grid` reaches the alternating-angle holder; the body pitch equals `support_base_pattern_spacing + flow spacing`; `honeycomb` is unimplemented and fatal on selection. Pin each with invariant tests over emitted body path angles, path counts and the region boundary, never with golden G-code.

## Acceptance criteria

- **AC-1** Loading the real core-module set yields two `Layer::Support` modules whose `[claims].holds` are `support-family:traditional` plus the pattern claims listed in Scope, and neither holds `support-generator`; `cargo test -p slicer-runtime --test support_base_pattern_dispatch -- holder_manifests`
- **AC-2** With `support_base_pattern = "rectilinear"`, body paths on two consecutive layers are parallel at the same angle (`support_angle`); with `"rectilinear-grid"`, layer 1's body paths are perpendicular to layer 0's. `cargo test -p traditional-support-body --test body_fill_tdd` and `cargo test -p traditional-support-body-grid --test grid_fill_tdd`
- **AC-3** At `support_base_pattern_spacing = 2.5` vs `5.0` (0.4 mm width, 0.2 mm layer height) the measured body pitch equals `spacing + flow spacing` within 1 unit through the selected holder, and the `5.0` run emits fewer lines than the `2.5` run. `cargo test -p traditional-support-body --test body_fill_tdd -- spacing_`
- **AC-4** `traditional-support` emits no `SupportIR` entry with role `SupportBody` and still emits the interface roles for the same plan; `cargo test -p traditional-support --test traditional_support_tdd`
- **AC-5** A slice whose effective traditional `support_base_pattern` is `honeycomb` fails startup with `SchedulerError::UnmatchedSupportBasePatternHolder { pattern: "honeycomb", .. }` and never reaches module dispatch. `cargo test -p slicer-runtime --test support_base_pattern_dispatch -- honeycomb_is_fatal`
- **AC-6** Removing the holder module from the loaded set makes the default `rectilinear` config fail with the same structured error instead of emitting interface-only support. `cargo test -p slicer-runtime --test support_base_pattern_dispatch -- missing_default_holder_is_fatal`
- **AC-7** An off-grid plan entry produces interface anchored entities from `traditional-support` and body anchored entities from the selected holder, and the committed arena contains both collections. `cargo test -p slicer-runtime --test executor -- anchored_collections_accumulate_across_support_modules`
- **AC-N1** Neither holder manifest declares a config key named `support_base_pattern`; the planner's existing declaration is unchanged. `! rg -l 'config\.schema\.support_base_pattern\]' modules/core-modules/traditional-support-body*/*.toml`
- **AC-N2** With `enable_support = false`, or with `support_family = "tree"` / a tree `support_type`, `support_base_pattern = "honeycomb"` does not produce the unmatched-holder error. `cargo test -p slicer-runtime --test support_base_pattern_dispatch -- honeycomb_ignored_off_family`
- **AC-N3** A `rectilinear-grid` region and a `rectilinear` region in the same slice emit body paths from different holder modules and neither holder receives the other's region. `cargo test -p slicer-runtime --test support_base_pattern_dispatch -- per_region_pattern_isolation`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report`
- `cargo test -p traditional-support-body --test body_fill_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p traditional-support-body-grid --test grid_fill_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p traditional-support --test traditional_support_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test support_base_pattern_dispatch 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests --check` (judge by exit code; then `cargo xtask build-guests` and re-run the affected dispatch test)

## Docs impact

- `docs/adr/0059-support-families-and-anchored-entities.md` § Amendments: add Ruling 5 (pattern-scoped body writers). Check: `rg -q 'pattern-scoped body' docs/adr/0059-support-families-and-anchored-entities.md`
- `docs/03_wit_and_manifest.md` § Support-family claims: add the `traditional-base-pattern:<value>` namespace, the holder contract (family claim + pattern claims, no `support-generator`), and the fatal unmatched-pattern rule. Check: `rg -q 'traditional-base-pattern' docs/03_wit_and_manifest.md`
- `docs/04_host_scheduler.md` § Support-generator selection / Planner-Renderer Pairing: state that a family may have pattern-scoped body writers alongside its renderer, and that dispatch filters them by the resolved `support_base_pattern`. Check: `rg -q 'pattern-scoped body' docs/04_host_scheduler.md`
- `docs/15_config_keys_reference.md` regenerated only if the new manifests' copied key rows change a generated value; no new row is added. Check: `cargo xtask gen-config-docs` reports no diff.
- `docs/DEVIATION_LOG.md`: no row. The `hollow` / `lightning` warning omission changes no sliced output and is recorded in this packet's Design notes; the missing honeycomb holder is a queue item, not a divergence.
- `crates/slicer-integrated-modules` gains both modules under their own features; `crates/pnp-cli/Cargo.toml` gains `integrated-traditional-support-body` and `integrated-traditional-support-body-grid` forwarding features so `xtask/src/dist.rs`'s derived `integrated-<name>` plan validates.

## Open questions

None. Honeycomb is returned to the queue as its own holder packet; `support_angle`'s default is recorded as a separate `key-correction-inventory.md` finding.
