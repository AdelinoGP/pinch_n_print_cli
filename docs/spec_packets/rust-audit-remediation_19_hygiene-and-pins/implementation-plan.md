# Implementation Plan: hygiene-and-pins

Ordering: the deletion steps are grouped by blast radius, cheapest and most isolated first, so a mistake in one never has to be untangled from another. Steps 1–9 are single-crate edits; 1, 3, 5, 6, 8 and 9 land in crates the guest fingerprint covers, so each marks every core-module guest stale, while 2, 4 and 7 do not. Step 9b is the approved integrated-registry override and is host-side only; by itself it marks no guest stale. Steps 10–12 are the three `slicer-core` / `slicer-runtime` dead-surface deletions, ordered smallest fan-out first so the compile wall from step 10 is isolated. Steps 13–14 are the two guest-module `process()` retirements. Steps 15–17 are the two doc sentences and the property. Step 18 is the closure sweep. The parent rebases this branch after packet 17 and owns the resulting full guest rebuild and fresh acceptance matrix.

Three facts govern the whole plan:

- **`crates/slicer-core/src/**`, `crates/slicer-macros/src/**`, `crates/slicer-schema/src/**` and `crates/slicer-ir/src/**` are inside the path-dependency closure that `cargo xtask build-guests --check` fingerprints** — each guest reaches all four through `slicer-sdk`'s ordinary dependencies, and the walk continues into what those pull in (`slicer-config`, `slicer-scad`, `vendor/clipper2-rust`). `slicer-model-io` and `slicer-scheduler` are **not** in the walk: both are `[dev-dependencies]` of `slicer-core`, and the walk covers dependencies, target-specific dependencies and build-dependencies but never dev-dependencies (`crates/slicer-core/Cargo.toml` says so in the comment explaining why `slicer-scad` is a dev edge there). **`crates/slicer-runtime/src/**`, `crates/slicer-helpers/src/**` and `crates/slicer-wasm-host/src/**` are not** (`slicer-sdk` depends on none of them), and `slicer-wasm-host` is only a `[dev-dependencies]` edge of the four support modules — `traditional-support`, `traditional-support-planner`, `tree-support`, `tree-support-planner` — which the walk never follows (AGENTS.md §Guest WASM Staleness). Steps 1, 3, 5, 6, 8–11, 13 and 14 each mark every core-module guest stale; steps 2, 4, 7, 12 and 15 do not. Any guest test failure before a rebuild is not evidence about the change. Judged by exit code: `0` fresh, `1` stale (rebuild), `3` infrastructure error (not clean).
- **Every deletion is verified by absence plus one live behaviour.** A file that no longer mentions a symbol proves only that nobody greps it; each step's Verify names a test that exercises what remains.
- **No step edits `docs/specs/rust-audit-remediation-plan.md` or `docs/specs/rust-audit-remediation-census.json`.** The three census corrections and the one confirmation recorded in `packet.spec.md` §Why are the packet's disposition of record; the census rows stay as the audit wrote them.

## Step 1: Retire `LLM-04`'s stale attributes and the "Step 1 / TDD RED" comment

- Objective: Stop five live functions from advertising themselves as dead-code placeholders from a step that has since landed.
- Surface:
  - `crates/slicer-core/src/algos/paint_segmentation/mod.rs`: delete the `#[allow(dead_code)]` attribute above `ShellParams` (`:2356`), `region_key_for_chain` (`:2368`), `ext_abs_mm` (`:2389`), `shell_params_from_config` (`:2423`), and `resolve_shell_params` (`:2471`). Replace the three-line "Placeholder-behaviour stubs (Step 1 / TDD RED) … Step 2 replaces the bodies" header with a comment stating what the block now is: per-`variant_chain` shell-config resolution reached from `partition_painted_regions` (the function `execute_paint_segmentation` delegates to), which calls `resolve_shell_params` (`:1761`); `region_key_for_chain`'s two lookup tiers both go through `resolve_shell_params`.
  - The file's other two `#[allow(dead_code)]` attributes — `:470` (`run_kernel_for_layer`) and `:690` (`segments_to_expolygons`) — are **not** in this step; they belong to the dead functions step 11 deletes.
  - Do **not** touch the function bodies, `resolve_shell_params`'s ladder, or `DEFAULT_NOZZLE_DIAMETER_MM`. Only the five attributes and the comment block change.
- Fallout: if `-D warnings` reports any of the five as genuinely unused, the census is wrong about that one and it must be re-verified before deleting anything — do not re-add the attribute to silence it.
- Verify: `cargo clippy -p slicer-core --features host-algos --all-targets -- -D warnings 2>&1 | tee target/test-output.log` and `cargo test -p slicer-core --features host-algos --lib -- paint_segmentation 2>&1 | tee target/test-output.log`
- Done when: AC-5 passes and those five functions carry no `#[allow(dead_code)]`; the file's remaining two attributes are the ones step 11 removes with their functions.

## Step 2: Rename `LLM-01`'s counter and correct the doc that names it

- Objective: Stop a monotonic counter from presenting itself as a UUID generator.
- Surface:
  - `crates/slicer-helpers/src/import/step.rs`: rename `uuid_v4` to `step_import_object_id`, update its doc comment to say it returns a process-local monotonic id from an `AtomicU64` formatted `step-import-{n:016x}`, and update the one call site in the `ObjectMesh` construction inside `polygon_to_mesh_ir`.
  - `docs/02_ir_schemas.md`: the `assemble_object` paragraph's "builds its `ObjectMesh` inline with a `uuid_v4` id" sentence names the new symbol.
- Fallout: none — the value's format and its uniqueness semantics are unchanged, and `crates/slicer-helpers/tests/import_step_tdd.rs` asserts behaviour, not the identifier spelling.
- Verify: `cargo test -p slicer-helpers --test import_step_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-1 passes with no test edit.

## Step 3: Delete `BeadCountError::InvalidGraph`

- Objective: Remove a documented-unreachable error variant before it is mistaken for a contract.
- Surface:
  - `crates/slicer-core/src/skeletal_trapezoidation/bead_count.rs`: delete the `InvalidGraph(String)` variant, its `Display` arm, and the "Reserved for future stricter validation" paragraph in its doc. Keep `CentralityNotRun` and the `Error` impl.
- Fallout: any `match` over `BeadCountError` becomes single-armed; `crates/slicer-core/tests/bead_count.rs` is the place a `match` would surface.
- Verify: `cargo test -p slicer-core --features host-algos --test bead_count 2>&1 | tee target/test-output.log`
- Done when: AC-7 passes.

## Step 4: Delete `SupportAggregationResult::duplicates`, its code-`1202` emission, and `push_slice_regions`' dead `map_space`

- Objective: Remove a field nothing writes, whose emptiness two assertions read as evidence, and a parameter that is constant `false` at every call site and whose branch is therefore unreachable. Both are `slicer-wasm-host` hygiene deletions with no output change, so they share a step and one test cycle.
- Surface:
  - `crates/slicer-wasm-host/src/support_aggregation.rs`: delete the `duplicates` field (and the long "Currently unreachable by construction" doc block with it), the host-local `DuplicateSupportPlanEntry` struct, the `diagnostics.extend(aggregate.duplicates.iter().map(...))` block that emits code `1202`, and the field's initializer in `aggregate_support_plans`.
  - `crates/slicer-wasm-host/tests/contract/support_plan_validation.rs`: delete the bare `assert!(result.duplicates.is_empty())` in the family-ownership test and the `assert!(result.duplicates.is_empty(), "same-family repeats are not duplicates: …")` in the same-family-union test. Neither is replaced by a weaker assertion — the surrounding `retained.len()`, `demand_ids`, and `degraded` assertions already carry both contracts.
  - Keep `slicer_ir::BlackboardError::DuplicateSupportPlanEntry` (`crates/slicer-ir/src/stage_io.rs`) untouched; it is a different type covering a different seam.
  - `crates/slicer-wasm-host/src/dispatch.rs`: delete `push_slice_regions`'s trailing `map_space: bool` parameter (`:2387`) and collapse the `if map_space { … } else { … }` assignment (`:2433`) to `data.region_id = region.region_id.to_string();`. Then drop the trailing argument at all five call sites: the `"Layer::Infill"` arm's literal `false` (`:695`) and the four `stage_id == "Layer::Infill"` expressions at `:866`, `:999`, `:1088`, and `:1157`.
  - Leave the `map_space_region_id` calls at `:2698` (`resolve_region_tool_index`), `:2729` (`indexed_region_origin`), and `crates/slicer-wasm-host/src/marshal/native.rs:476` alone. That is where the paint-variant identity mapping actually runs, and it is why removing the branch costs nothing: `push_slice_regions` delivers raw `region.region_id` values, and the `source_origin` it inserts into `indexed_region_origins` is already built from the unmapped `view.key.region_id`.
- Fallout: `SupportAggregationResult` drops from **eight** public fields to **seven** and therefore **stays** in `cargo xtask check-literals`' watched-type set (every `pub` struct with five or more named fields, `xtask/src/check_literals.rs:201`); do not plan around the gate losing interest, and remove no waiver — the crate's only literal of it, the `degraded: true, ..SupportAggregationResult::default()` fallback at `:280`, is a struct-update expression and names no field. The `map_space` removal moves no test text (`crates/slicer-wasm-host/tests/contract/surface_group_resolution_tdd.rs` mentions `push_slice_regions` only in its module doc) and marks no guest stale, because `slicer-wasm-host` is only a `[dev-dependencies]` edge of the four support modules.
- Verify: `cargo test -p slicer-wasm-host --test contract -- support_plan 2>&1 | tee target/test-output.log`, `cargo test -p slicer-wasm-host --test unit 2>&1 | tee target/test-output.log`, and `cargo test -p slicer-runtime --test contract 2>&1 | tee target/test-output.log`
- Done when: AC-6, AC-16 and AC-N4 pass, no `1202` remains in `crates/slicer-wasm-host`, and `rg -n 'map_space\b' crates/slicer-wasm-host/src/dispatch.rs` returns nothing.

## Step 5: Replace `MX-018`'s WIP PROBE note

- Objective: A production comment that reads as an unfinished experiment is replaced by one that states the invariant.
- Surface:
  - `modules/core-modules/traditional-support-planner/src/lib.rs`, the aggressive-rasterizer (`agg`) arm: the `// WIP PROBE (packet 241, step 10) … Do not restore the clamp; see the step-10 root-cause probe.` block becomes a statement of the rule it is guarding — the propagation carry and the printed area are the rasterizer's own output, the asymmetric clamp was deliberately removed, and the territory bar below is re-applied to both extractions because it must hold on emitted geometry. Drop the reference to a probe artifact that is not in the repository.
  - Touch no code in this arm.
- Fallout: none.
- Verify: `cargo check -p traditional-support-planner 2>&1 | tee target/test-output.log`
- Done when: the file contains no `WIP` or `PROBE` text and still compiles.

## Step 6: Correct `MX-013`'s doc/signature mismatch and its constant binding

- Objective: Make `pitches_mm`'s doc describe the tuple it returns, and stop threading a constant through a name.
- Surface:
  - `modules/core-modules/traditional-support/src/lib.rs` `TraditionalSupport::pitches_mm`: the doc currently ends "`(interface_flow_spacing_mm, top_pitch_mm, bottom_pitch_mm)`" while the signature returns `Result<(f32, f32, f32, f32, f32), ModuleError>`. Restate it as the five values in return order: interface width, interface flow spacing, body pitch, top-interface pitch, bottom-interface pitch, with the units of each.
  - `TraditionalSupport::run_support`: delete `let speed_factor = 1.0;` and pass `1.0` at its single `fill_expolygon` call site. The module-level doc at the top of the file already states "Support paths carry the neutral `speed_factor = 1.0`", which is the one place the invariant belongs.
- Fallout: packet 17 replaces `pitches_mm`'s **body**. This step edits only the doc block above it and `run_support`. Land packet 17 first or rebase; do not fold a body change in here.
- Verify: `cargo test -p traditional-support --lib -- pitches_mm 2>&1 | tee target/test-output.log`
- Done when: AC-10's sibling assertions for `traditional-support` hold — the doc names five values and no `speed_factor` binding remains in `run_support` — and the module's tests are green.

## Step 7: Rewrite `X-LLM-01`'s `census_exemptions` and name `X-INC-02`'s exit codes

- Objective: Turn a working-but-opaque annotation scan into a readable one, and give the property runner's exit codes names.
- Surface:
  - `xtask/src/properties/executor.rs::census_exemptions`: replace the `Option<String>` accumulator (`name = … .or_else(|| Some(format!("<annotation before `{next}`>")))` followed by `names.insert(name.unwrap_or_else(…))`) with a direct push per annotation: a matched `proptest_` name, else the `<annotation before \`…\`>` marker, else `<annotation at end of file>` when the scan ends first. Keep `lines.by_ref()` only if the loop still needs it; a `while let` over one iterator is enough.
  - `xtask/src/properties/executor.rs`: add named constants for the two exit codes the selector uses — the usage-error code `2` and the infrastructure/missing-evidence code `1` — and pass them at every `selection_error(...)` call site. `normalize_status` keeps its `0`/`1..=255`/`1` semantics unchanged and its literals are not part of this change.
- Fallout: the exit-code **values** are documented in `docs/testing/properties.md` §Execution, replay and failure workflow ("usage errors return `2` before any gate or child runs"; a failed child, an unrepresentable status, or missing evidence returns `1`). If a constant's value changes, that paragraph changes with it — it must not.
- Verify: `cargo test -p xtask --bin xtask -- properties::executor 2>&1 | tee target/test-output.log`
- Done when: AC-14 and AC-N1 pass.

## Step 8: Turn `LLM-10`'s native-glue fallback into a compile error

- Objective: An unsupported or host-only stage method must fail the guest's own build instead of emitting a runtime `unreachable!()` into a slice. That is already the case today for `run_paint_segmentation`: `slicer_schema::STAGES` carries `PrePass::PaintSegmentation` (`method: "run_paint_segmentation"`, `wit_export: ""`, `wit_dir: ""`, `wit_package: ""`), a host-built-in stage with no WIT export, and the `PrePass::` arm list names only six of the tier's seven methods — so the fallback at `crates/slicer-macros/src/lib.rs:454` is reachable now, not only in future.
- Surface:
  - `crates/slicer-macros/src/lib.rs`, `generate_slicer_module_impl`: extract the `match stage_method_literal { … }` that produces each family's native-entry `body` into a helper returning `Option<TokenStream2>` — one per family (`Layer::` with its eight arms, `PrePass::` with six, and the `PostPass::` selector arm if it carries the same fallback). Each `_ => quote! { unreachable!() }` becomes `None`, and for trait impls (`trait_ident.is_some()`, covering all real SDK modules) the caller emits `quote! { compile_error!(#message); }` naming the stage id and method and suppresses the native entry, so the failure is at expansion with the offending pair in the message while detection-only inherent stage-marker/test impls remain compilable (Deviation D-2). Emit that `compile_error!` as a **sibling item** of the cfg-gated native entry, never as the entry's body: the entry carries `#[cfg(all(not(target_arch = "wasm32"), not(test)))]`, so a token inside it would be cfg'd away in `wasm32` builds and the error would never fire there.
  - `crates/slicer-macros/src/slicer_module_expansion_tests.rs`: add a roster test that iterates `slicer_schema::STAGES` filtered to guest-exportable stages (`!stage.wit_export.is_empty()`) and asserts a `Some` arm for every `Layer::` and `PrePass::` stage method in that set — all eight `LayerModule` methods and the six arm-bearing `PrePass` methods — plus a negative case asserting `None` for the deliberately mismatched pair `("Layer::Infill", "run_no_such_method")` and for the host-only row (`wit_export.is_empty()`, today `PrePass::PaintSegmentation`), whose `None` is the compile error.
- Fallout: the helper takes the identifiers the `match` already binds (`self_ty`, `stage_id_literal`, `stage_method_literal`, and the request type per family); keep each arm's `quote!` body byte-identical so no emitted glue changes. A change in emitted tokens is a change to every guest's native entry, which is why the roster test is driven by `STAGES` and not by a hand-written list. Export names stay derived from `qualified_export_for_stage_id` (ADR-0006).
- Verify: `cargo test -p slicer-macros --lib -- slicer_module_expansion_tests 2>&1 | tee target/test-output.log` and `cargo test -p slicer-macros --test binding_surface_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-9 passes and no `unreachable!` token is emitted by the native-entry selection.

## Step 9: Delete `LLM-08`'s `exports` triple

- Objective: Remove a field that restates `stage_export` inside the same struct, and the one-variant enum behind it.
- Surface:
  - `crates/slicer-schema/src/lib.rs`: delete `ExportKind`, `ExportBinding`, and `SlicerModuleSchema::exports`. Update `SlicerModuleSchema`'s doc so it no longer claims to emit "the detected stage export, if any (0 or 1 entries)" through a list.
  - `crates/slicer-macros/src/lib.rs`: delete `stage_binding_tokens` and the `exports: &[ #stage_binding_tokens ]` field initializer in the emitted `SLICER_MODULE_SCHEMA` const. Leave `wit_exports`, `__slicer_wit_exports`, `__slicer_binding_schema_json` (whose `"wit_exports"` key is independent of this field), and `__slicer_module_schema` untouched.
  - `crates/slicer-macros/tests/binding_surface_tdd.rs`: replace `assert_eq!(s.exports.len(), 1)` plus the `ExportBinding` equality with an assertion that `s.stage_export` is the expected kebab-case export; replace `assert_eq!(s.exports.len(), 0)` with `assert_eq!(s.stage_export, "")`; and replace the `world_roster` loop's `schema.exports.len()` / `schema.exports[0].name` pair with `schema.stage_export`. Drop the `use slicer_schema::{ExportBinding, ExportKind, SlicerModuleSchema};` imports down to `SlicerModuleSchema`.
- Fallout: every `#[slicer_module]` expansion loses one field initializer, so a macro-expansion snapshot test that compares token text would move — `crates/slicer-macros/src/slicer_module_expansion_tests.rs` inspects worlds and glue, not the schema const, so it should not. Do not touch the twenty-one `modules/core-modules/*/tests/slicer_module_binding_tdd.rs` files: they read `__slicer_module_schema().stage_export`, which stays.
- Verify: `cargo test -p slicer-macros --test binding_surface_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-8 passes.

## Step 9b: Apply the approved integrated-registry override deletion

- Objective: remove the public inventory/family taxonomy without losing the ADR-0056 external-override or roster coverage, and make the manifest plus `STAGES` the only family authority.
- Baseline first: on the pre-Step-9b commit, run and retain both `cargo test -p slicer-integrated-modules <configuration> -- --list` and the corresponding execution for these ten configurations, with `CARGO_BUILD_JOBS=2` and separate logs plus the combined `target/test-output.log`: (1) no features; (2) `traditional-support-planner` only; (3) `raft-default` only; (4) `classic-perimeters,arachne-perimeters,tree-support-planner`; (5) that hybrid set plus `traditional-support-planner`; (6) that hybrid set plus `raft-default`; (7) the legacy 22-feature set (all registry features except those two); (8) legacy 22 plus `traditional-support-planner`; (9) legacy 22 plus `raft-default`; and (10) `--all-features` (24). Use `--list` to prove which tests each cfg actually compiles. Do not relax or cfg-out an assertion to make a configuration green.
- Surface:
  - `crates/slicer-integrated-modules/src/lib.rs`: delete `integrated_inventory()`, `IntegratedModuleInventory`, `StageFamily`, and the `integrated_registry!` `$family` field. Convert all 24 rows to `(feature, manifest, module, id, origin)` while leaving `integrated_registrations()` and `native_entries()` signatures and emitted behavior unchanged. Migrate `prepared_entries_tests` to the native/registration roster. Rewrite `full_coverage_tests` to use native entries and registration manifests, including `full_coverage_native_entry_families_match_manifest_stage_ids`: resolve each manifest `[stage]` id through `slicer_schema::stage_by_id` -> `StageSpec.tier_id` -> `NativeStageEntry::{Layer,Prepass,Finalization,Postpass}`; never use string prefixes. Guard nonempty entries and equal entry/registration counts. Add `full_coverage_roster_count_matches_cargo_feature_table`, parsing only the crate manifest's `[features]` table, counting `dep:` entries independently, comparing both roster lengths, and pinning 24 with a comment naming packet 62's next bump.
  - Add `feature = "traditional-support-planner"` and `feature = "raft-default"` to `full_coverage_tests`' `cfg(all(...))`, so all 24 features are listed. Add `not(feature = "traditional-support-planner")` and `not(feature = "raft-default")` to both `integrated_registrations_are_empty_by_default` and `hybrid_pilot_tests`, leaving every assertion in those sibling gates unchanged. Record this intentional narrowing in packet Deviations D-1.
  - `crates/slicer-runtime/tests/integration/full_coverage_external_override_tdd.rs`: port 1:1 onto `native_entries()` as roster driver, retaining every manifest/staging/binding assertion, especially external provenance, absent native entry, and present WASM component. Name ADR-0056 external-shadow-dispatches-WASM and future-row roster completeness in the header.
  - `docs/adr/0056-integrated-modules-native-dispatch.md`: append the approved amendment with the original registry-contract sentence quoted verbatim, the failed ADR-0064 condition, the user's explicit override, and the manifest+`STAGES` owner. Amend draft packet 62's plan to five-field rows/no `StageFamily`, and packet 19's Why/Scope/ADR conformance/Open Questions/Deviations D-1. Leave `docs/specs/rust-audit-remediation-census.json` unchanged.
- Verify: rerun the identical ten configurations and diff their `--list` rosters and execution results against baseline; run `cargo check/test -p slicer-integrated-modules --all-features`, `cargo test -p slicer-runtime --test integration -- full_coverage_external_override`, the full runtime integration target, workspace `cargo check --workspace --all-targets`, `cargo xtask check-test-quality`, and every original packet-19 gate. The integrated-modules edit alone marks no guest stale; the remaining packet edits require the parent’s post-rebase full `cargo xtask build-guests` followed by `--check` exit 0.
- Done when: AC-17, AC-18, AC-N5, AC-N6, and AC-N7 pass; the current 24-row manifest/tier equivalence and Cargo feature count are non-vacuous; the before/after matrix is explained; and no new external consumer of the deleted public API exists.

## Step 10: Delete `LLM-03`'s vestigial rib surface

- Objective: Delete a no-op pass and its two payload types, whose own doc claims call sites that no longer exist.
- Surface:
  - `crates/slicer-core/src/skeletal_trapezoidation/rib.rs`: delete `build_quad_rib_topology`, `RibError`, `RibData`, and rewrite the module doc's bullet list to describe what the file now owns — `EdgeType` and nothing else — while keeping the packet-113c supersession narrative that explains why rib insertion lives in `from_polygons`.
  - `crates/slicer-core/src/skeletal_trapezoidation/graph.rs`: delete the `pub rib: RibData` field, the `use super::rib::{EdgeType, RibData}` down to `EdgeType`, and the `rib: RibData::default(),` initializer inside `from_polygons`. Touch nothing about `transferEdge`, `makeRib`, `beading_propagation`, or `vertices`/`edges` construction (ADR-0034).
  - `crates/slicer-core/src/skeletal_trapezoidation/mod.rs`: drop `build_quad_rib_topology`, `RibData`, and `RibError` from the `pub use rib::{…}` line.
  - `crates/slicer-core/src/arachne/pipeline.rs`: keep its comment naming the retired pass; it is the record of why `from_polygons` owns rib insertion.
  - `docs/adr/0034-arachne-faithful-graph-construction.md` §Consequences: one sentence recording that the vestigial names were retired and that `EdgeType` and the interleaved-rib port are unchanged.
- Fallout: fifteen hand-built `SkeletalTrapezoidationGraph` literals in `crates/slicer-core/tests/` lose their `rib:` line — six in `propagation.rs`, two in `centrality.rs`, two in `arachne_construction_transition_ends_splits.rs`, and one each in `arachne_beading_is_odd_semantics.rs`, `arachne_stitch_perimeter_index_bead_index.rs`, `arachne_construction_apply_transitions_mirror_fix.rs`, `arachne_beding_propagation_side_table.rs`, and `arachne_construction_insert_node_rib_split.rs` — plus the `Self { … }` initializer in `from_polygons` (`graph.rs:768`). The struct drops from six public fields to five and therefore **stays** in `cargo xtask check-literals`' watched-type set (every `pub` struct with five or more named fields); do not plan around a count change, and remove no `// exhaustive:` waiver — all fifteen test literals are struct-update expressions ending in `..Default::default()`, so none of them is flagged and none carries a waiver.
- Verify: `cargo test -p slicer-core --features host-algos --test propagation 2>&1 | tee target/test-output.log`, `cargo test -p slicer-core --features host-algos --test centrality 2>&1 | tee target/test-output.log`, and `cargo test -p slicer-core --features host-algos --test arachne_construction_transition_ends_splits 2>&1 | tee target/test-output.log`
- Done when: AC-2 passes and `cargo xtask check-literals` is clean.

## Step 11: Delete `LLM-03`'s `run_kernel_for_layer` and `segments_to_expolygons`

- Objective: Remove a 90-line `#[allow(dead_code)]` kernel that has had no caller since the B-4 cell-decomposition path replaced it, and the dead helper beside it.
- Surface:
  - `crates/slicer-core/src/algos/paint_segmentation/mod.rs`: delete `run_kernel_for_layer` (`:470`, behind `#[cfg(feature = "host-algos")]`) and its doc comment. Its one `PNP_PAINTSEG_NOPRUNE` read goes with it; the identical read inside the live prune step of `execute_paint_segmentation` (`:1164`) stays, and must remain the only occurrence.
  - Same file: delete `segments_to_expolygons` (`:690`) and its doc comment. It has **zero** call sites anywhere in the workspace (`rg` it before and after — confirm with `rg -n 'segments_to_expolygons' crates modules xtask`), and its "used only by the `#[cfg(not(feature = "host-algos"))]` stub path" doc describes a caller that does not exist. The `segments_to_expolygons_by_color` function above it is a different function with two live call sites and stays.
  - Leave `pub mod colorize`, `pub mod triangle_intersect`, `pub mod painted_line_collection`, `pub mod voronoi_graph`, `pub mod voronoi_prune`, and `pub mod extract_segments` declared. `execute_paint_segmentation`'s cell-decomposition path (`:1115`–`:1172`) consumes all six, so nothing is orphaned; deleting them is a paint-pipeline API decision outside this packet.
- Fallout: with both functions gone the file carries **zero** `#[allow(dead_code)]` attributes (step 1 removed the other five), which is the state AC-5 asserts. If any submodule attribute turns out to have been justified only by the deleted pair, retire it here and record it under `## Deviations` on close.
- Verify: `cargo test -p slicer-core --features host-algos --lib -- paint_segmentation 2>&1 | tee target/test-output.log`
- Done when: AC-3 and AC-5 pass — `PNP_PAINTSEG_NOPRUNE` appears once, neither deleted function remains, and the file holds no `#[allow(dead_code)]`.

## Step 12: Delete `LLM-03`'s `slice_postprocess` cluster

- Objective: Remove the whole no-op paint-annotation module, since every item in it is reachable only from the stub.
- Surface:
  - `crates/slicer-runtime/src/slice_postprocess.rs`: delete the file. It contains `SlicePostProcessPaintAnnotationRequest`, `…Result`, `…Warning`, `…WarningReason`, `…Error`, `paint_annotation_warning_to_progress_event`, `paint_annotation_warnings_to_progress_events`, and `execute_slice_postprocess_paint_annotation`; the last has no caller, the two converters have none, and four of the five data types (`…Request`, `…Result`, `…Warning`, `…WarningReason`) are reached only by those three.
  - `crates/slicer-runtime/src/lib.rs`: delete the unconditional `pub mod slice_postprocess;` declaration (`:33` — it is a plain `pub mod`, not module-private, so there is no conditional case to weigh) and the whole `pub use slice_postprocess::{…};` block (`:205`).
  - `crates/slicer-runtime/src/layer_executor.rs`: delete the `LayerExecutionError::PaintAnnotation` variant, its `source: SlicePostProcessPaintAnnotationError` field, its `Display` arm, and the `use crate::slice_postprocess::SlicePostProcessPaintAnnotationError;` import. The variant is never constructed anywhere in the workspace.
  - `crates/slicer-runtime/src/progress_events.rs`: the doc comment that names `SlicePostProcessPaintAnnotationWarningReason` loses that named example.
  - `docs/04_host_scheduler.md` §`DeterministicConflict` Timing (`:1615`, `:1625–1631`): remove the stale `SlicePostProcessPaintAnnotationError::DeterministicConflict` type citation so the scheduler doc does not name a deleted enum.
- Fallout: `SlicePostProcessPaintAnnotationError` disappears; `crates/slicer-runtime/tests/e2e/cube_4color_modifier_part_e2e_tdd.rs` mentions the retired v1 function only in a comment and follows. A `match` arm elsewhere on `LayerExecutionError::PaintAnnotation` would surface as a non-exhaustive-match error — none exists today, so if one appears, the census missed a consumer and that consumer is inspected before the arm is deleted.
- Verify: `cargo test -p slicer-runtime --lib 2>&1 | tee target/test-output.log` and `! rg -q 'SlicePostProcessPaintAnnotationError' docs/04_host_scheduler.md`
- Done when: AC-4 passes and `cargo check --workspace --all-targets` is clean.

## Step 13: Port `MX-019`'s skirt-brim tests onto `run_finalization`, then delete `SkirtBrim::process`

- Objective: Keep every assertion the legacy path carries, expressed against the live path, then delete the method.
- Surface:
  - `modules/core-modules/skirt-brim/tests/skirt_brim_tdd.rs`: replace each `sb.process(&mut layers).unwrap()` with `sb.run_finalization(&views, &mut output, &config)`, where `views` is `layers.into_iter().map(LayerCollectionView::new).collect::<Vec<_>>()` built from the same fixtures and `output` is a fresh `FinalizationOutputBuilder`. Assertions move from the mutated `layers[0].ordered_entities` to `output.entity_pushes()` — and, for the prepend assertion that `skirt_brim_tdd.rs` owns, to the post-`apply_to` layer, since `push_entity_to_layer` records priority `0` and `apply_to` performs the sort.
  - Per ADR-0064, keep only tests that name a regression input; the list is in `packet.spec.md` §Design notes. A test whose assertion is already carried by `modules/core-modules/skirt-brim/tests/finalization_live_tdd.rs` is retired rather than ported.
  - `modules/core-modules/skirt-brim/src/lib.rs`: delete `pub fn process`, its doc comment, and the `// TODO(packet-41)` comment inside it. Rewrite the two comments that advertise the legacy path — `GeneratedEntity`'s "both the legacy `process()` path and `run_finalization`", and the `#[slicer_module]` block's "The legacy `process()` helper remains for tests but is no longer called on the live host path" — to describe `run_finalization` alone.
- Fallout: `crates/slicer-sdk` is unchanged; `LayerCollectionView::new(LayerCollectionIR)` and `FinalizationOutputBuilder::entity_pushes` are the existing contract. The `#[allow(clippy::ptr_arg)]` on the deleted method goes with it.
- Verify: `cargo test -p skirt-brim --test skirt_brim_tdd --test finalization_live_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-10's skirt half passes and the binary reports the same test count it reported before the port, less only the tests retired under ADR-0064.

## Step 14: Port `MR-011`'s wipe-tower tests onto `run_finalization`, then delete `WipeTower::process`

- Objective: Same shape as step 13, against a module whose live path inserts rather than pushes.
- Surface:
  - `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs`: replace each `wt.process(&mut layers).unwrap()` with `wt.run_finalization(&views, &mut output, &config)`. Count tower entities through `output.merge_ops()` filtered on `MergeOp::InsertEntityAt` with `path.role == ExtrusionRole::WipeTower` — **not** through `entity_pushes()`, which `insert_entity_at` does not feed. Reuse the shape of `wipe_tower_inserts_total` in `modules/core-modules/wipe-tower/tests/finalization_live_tdd.rs` rather than writing a second one.
  - Keep the flush-into/minimal-purge totals (`[11, 35, 4, 4, 11, 2]`, matching base verbatim) unchanged. `WipeTower::absorbed_flush_volume` reads the layer's ordered entities, and `run_finalization` reads the immutable `LayerCollectionView` where `process()` cloned the same slice before appending — the absorbed volume is identical by construction. A moved total means the port is wrong.
  - `modules/core-modules/wipe-tower/src/lib.rs`: delete `pub fn process` with its doc comment, `#[allow(clippy::ptr_arg)]`, and `// TODO(packet-41)` comment.
- Fallout: `tower_at_configured_position` asserted point coordinates out of the mutated layer; it must read `path.points` out of the `MergeOp::InsertEntityAt` record instead, with the same `[tower_x, tower_x + tower_width]` bound.
- Verify: `cargo test -p wipe-tower --test wipe_tower_tdd --test finalization_live_tdd --test bed_bounds_tdd 2>&1 | tee target/test-output.log` after `cargo xtask build-guests` (steps 10–11 marked the guests stale)
- Done when: AC-11 passes and the flush-into totals are unchanged.

## Step 15: Write and register the `BUG-23` differential property

- Objective: Pin `certify_disjoint` against exact Clipper2 across adversarial near-contact geometry, as a registered property, with measured profiles.
- Surface:
  - `crates/slicer-wasm-host/src/support_overlap/property_tests.rs` (new): the property and its charter body. Declared from `crates/slicer-wasm-host/src/support_overlap.rs` as two stacked attributes — `#[cfg(test)]` then `#[cfg(feature = "property_testing")]` on separate lines, never `#[cfg(all(...))]`, because `xtask`'s literal scanner recognises only an exact `#[cfg(test)]`.
  - The test is `proptest_support_overlap_certificate_matches_clipper`. For each generated pair it asserts `PreparedOverlap::new(a).overlaps(&PreparedOverlap::new(b)) == clipper_positive_overlap(a, b)` and the mirror direction, then classifies the deciding path exactly as the existing `check()` helper in `support_overlap.rs`'s `#[cfg(test)] mod tests` does, and accumulates a per-path count.
  - Generators, in raw `i64` workspace units, never millimetres: ring counts and hole nesting from the profile's `bounds`; coordinates within `max_abs_units` and inside `MAX_CERTIFIED_COORD`; separations drawn from `{> BOUNDARY_MARGIN_UNITS, == BOUNDARY_MARGIN_UNITS, 1..3 units, exactly touching}` so both the certificate's `true` arm and its fallback arms are exercised; reversed windings; and one variant where a ring's vertex lies inside the other operand's fill.
  - A coverage witness asserted by the test: at least one accepted case was decided by `certify_disjoint` (not the bounding-box path, not Clipper2). A run where every case falls through to Clipper2 is a generator defect, not a pass.
  - A mutation control, kept as a `#[test]` beside the property in the same module: with `certify_disjoint` forced to answer `true` for every pair, the property must fail. The direction is not interchangeable — forcing `false` sends every pair down the Clipper2 path, which is always correct, so the control would pass while proving nothing; forcing `true` is what violates "never `true` when Clipper2 reports overlap", so it is the mutation that can be seen.
  - `test-properties.toml`: one `[[property]]` record with the exact keys and values in `packet.spec.md` §Design notes (`id = "H-SUPPORT-OVERLAP"`, `target_kind = "lib"`, `target_name = "slicer_wasm_host"`, `production_symbol = "slicer_wasm_host::support_overlap::PreparedOverlap::overlaps"`, `requires_host_algos = true`, `generator_version = 1`), plus `[property.routine]` and `[property.extended]` tables whose every schema key from `docs/testing/properties.md` §Registry schema is present.
  - `docs/testing/properties.md`: a `## H-SUPPORT-OVERLAP` charter with the eleven subsections in the order `H-SUPPORT-TERRITORY` uses.
  - `docs/testing/proptest-rollout-evidence.md`: one row in the property ledger (same columns as the `H-SUPPORT-TERRITORY` row) and the host-family rollup row's family list.
- New contract: the registry record above, and the charter anchor `docs/testing/properties.md#h-support-overlap`.
- Fallout: the registry census fails a discovered `proptest_*` with no record (`unregistered_property_test`) and a record with no executed test (`missing_property_execution`), so the module, the record, and the charter cannot land separately. `slicer-wasm-host`'s `property_testing` feature already exists and already gates `tests/property_prepass.rs`; this record uses the same feature on the lib target.
- Verify: `cargo xtask test --summary --properties --property H-SUPPORT-OVERLAP --tier routine 2>&1 | tee target/test-output.log`
- Done when: AC-12 and AC-N2 pass, and the recorded profile numbers are the pilot's measured values — run the routine and extended shapes on the Windows development machine, then record `cases`, `bounds`, `max_shrink_iters`, `max_default_size_range`, and the wall times the way `docs/testing/properties.md` §Measured profiles records every other property. Do not copy `H-SUPPORT-TERRITORY`'s figures.

## Step 16: Write the `BUG-15` trust-boundary section

- Objective: Record that `post_process` executes host commands by design and where the trust boundary is.
- Surface:
  - `docs/15_config_keys_reference.md`: a hand-written section **outside** the three `<!-- BEGIN GENERATED: … -->` blocks, stating that `post_process` runs the platform shell (`cmd /C` on Windows, `$SHELL -c` elsewhere) with the `<output>.pp` working-copy path as the final argument; that this is canonical `PostProcessor.cpp::run_post_process_scripts` parity and not a hardening gap; that `crates/slicer-runtime/src/run.rs::run_post_process_script` is the implementation; and that the trust boundary is configuration the user authored, with `DEV-206` clause (a) — model-supplied `post_process` values are refused — named as the mechanism that keeps a downloaded model from arming it.
  - Do not edit the generated `post_process` row or `docs/config/host-keys.toml`'s `note`: the row already ends with the `DEV-206` citation, and both are generated or doc-locked.
- Fallout: `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` reads `docs/config/host-keys.toml` only, so a docs/15 prose section does not disturb it. `cargo xtask gen-config-docs --check` compares only text between the generated markers.
- Verify: `cargo xtask gen-config-docs --check` and `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock 2>&1 | tee target/test-output.log`
- Done when: AC-15 passes.

## Step 17: Write the `INC-02` asymmetry sentence

- Objective: Say in the architecture doc what the existing pin already enforces.
- Surface:
  - `docs/04_host_scheduler.md`, at the two-bullet enforcement list that today reads "Every host read call checks requested path/semantic against `module.ir_reads`. Every output-builder commit checks written path against `module.ir_writes`.": add one sentence — reads match at `ir_root` granularity because materialising an SDK view touches every field label of a root, so exact-string read matching is unsatisfiable by an honest manifest, while writes are exact because a module names the fields it commits. The doc does not mention `ir_root` today, which is why the docs-impact anchor in `packet.spec.md` keys on it.
  - Add no test. `reads_match_at_root_granularity_writes_do_not` and `read_of_an_undeclared_root_is_still_flagged` in `crates/slicer-scheduler/tests/contract/core_module_ir_access_contract_tdd.rs` already carry both halves, with the rationale in their doc comments.
- Fallout: none.
- Verify: `cargo test -p slicer-scheduler --test scheduler_contract -- reads_match_at_root_granularity_writes_do_not 2>&1 | tee target/test-output.log`
- Done when: AC-N3 passes.

## Step 18: Closure sweep

- Objective: Prove the tree is clean under every gate the packet touches, after the guest artifacts are refreshed.
- Surface: no files; this step runs commands and records results.
- Verify, in this order:
  - `cargo xtask build-guests --check` (exit `0`; `1` means rebuild and retry, `3` is an infrastructure error and is not clean)
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality` (enforce mode, no `--report`)
  - `cargo xtask gen-config-docs --check`
  - `cargo test -p slicer-core --features host-algos --no-fail-fast 2>&1 | tee target/test-output.log`
  - `cargo xtask test --summary --properties --property H-SUPPORT-OVERLAP --tier routine`
  - `cargo check/test -p slicer-integrated-modules --all-features` and the AC-N7 ten-configuration before/after matrix with `--list` evidence.
  - `cargo test -p slicer-runtime --test integration -- full_coverage_external_override` and the full integration target.
- Done when: every command above is green and the only workspace-wide test run, if the closure gate needs one, is `cargo xtask test --summary --workspace` executed after all of the above. In this early parallel lane, omit the unbounded workspace closure and full guest rebuild; the parent runs them after rebasing onto packet 17, followed by a fresh `cargo xtask build-guests --check` exit 0.
