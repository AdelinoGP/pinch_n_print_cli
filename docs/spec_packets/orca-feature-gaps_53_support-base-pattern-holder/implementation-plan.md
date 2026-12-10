# Implementation Plan: orca-feature-gaps_53_support-base-pattern-holder

Implement only after `orca-feature-gaps_61_honeycomb-support-body-holder` is `status: implemented`. Every symbol this plan consumes from 61 (`support_base_fill_holder`, `claim:support-base-fill`, `slicer_core::support_fill`) exists only after that packet lands; re-derive each name from the tree before Step 1 and adopt 61's names if they differ.

The whole packet is one module plus its registration. Steps 1–3 leave the tree compiling at every point: Step 1 adds a crate nothing depends on, Step 2 registers it behind a feature, Step 3 adds the dispatch test.

Coordination with ticket 213's other support packets: this packet adds no `HOST_RUNTIME_KEYS` row and changes no existing module's fingerprint — `support_base_fill_holder`, `claim:support-base-fill` recognition and `slicer_core::support_fill` all arrive with packet 61, which owns those edits and the `host_runtime_rows_are_exact` literal. `docs/15_config_keys_reference.md` is regenerated here, by 16, 17 and 65 as well: regenerate after the last of them lands, never hand-merge the generated file.

## Step 1: Create the `traditional-support-body-grid` module

- Objective: a `Layer::Support` holder that emits canonical's grid body scan fill, with nothing else changed.
- Surface:
  - `modules/core-modules/traditional-support-body-grid/Cargo.toml` (new): mirror `modules/core-modules/traditional-support-body/Cargo.toml` (packet 61's default holder) — dependencies on `slicer-sdk`, `slicer-schema`, `slicer-ir`, `slicer-core`, the `[[test]]` target for `body_grid_tdd`, and the `cfg(target_arch = "wasm32")` `wit-bindgen` block.
  - `modules/core-modules/traditional-support-body-grid/traditional-support-body-grid.toml` (new): `[stage] id = "Layer::Support"`; `[claims].holds = ["support-family:traditional", "claim:support-base-fill"]`; `[ir-access]` reads the same set packet 61's `traditional-support-body` declares (`SliceIR`, `PaintRegionIR`, `SupportPlanIR`) and `writes = ["SupportIR"]`; `[config.schema.*]` tables copied verbatim from `traditional-support-body` (`enable_support`, `support_angle`, `support_base_pattern_spacing`, `support_style`, `line_width`, `support_line_width`, `nozzle_diameter`, `layer_height`) with no `default` added to any host key.
  - `modules/core-modules/traditional-support-body-grid/src/lib.rs` (new): `GridSupportBody` implementing `LayerModule::from_config` and `LayerModule::run_support`. Copy `traditional-support-body`'s structure and change exactly two things: the angle (`support_angle.to_radians() + (layer_index % 2) as f64 * std::f64::consts::FRAC_PI_2`) and the doc comment that names the canonical formula. Everything else — `regularize_entry_roles` over the entry, the `closing_ex` + `-0.5 * s` inset, `slicer_core::support_fill::support_pitches` for body density and spacing, `fill_rectilinear`, `push_support_path`, the off-grid `OrderedEventCollection` path — is byte-for-byte the sibling's, so a diff of the two files shows the angle and the manifest name only.
- New contract: none (the module consumes packet 61's `slicer_core::support_fill::{fill_rectilinear, support_pitches, SupportPitches}` unchanged).
- Fallout: none — a new crate in the workspace with no dependents yet.
- Verify: `cargo build -p traditional-support-body-grid` and `cargo test -p traditional-support-body-grid --test body_grid_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-2 and AC-4 pass on the new test binary alone (layer-0/2 direction 45°, layer-1/3 direction 135°, off-grid collection at layer 1), and AC-N3's two negative cases (`enable_support = false`, tree-typed region) pass in the same file.

## Step 2: Register the module in the integrated build and the CLI feature set

- Objective: the module is loadable as an integrated native module and shippable in the guest build.
- Surface:
  - `crates/slicer-integrated-modules/Cargo.toml`: add the optional path dependency `traditional-support-body-grid` and a feature of the same name that enables `dep:traditional-support-body-grid` (mirror the `support-surface-ironing` rows).
  - `crates/slicer-integrated-modules/src/lib.rs`: `#[cfg(feature = "traditional-support-body-grid")] use traditional_support_body_grid::GridSupportBody;`, the embedded manifest `include_str!` beside the sibling's, and one row in the `integrated_registry!` invocation — `("traditional-support-body-grid", TRADITIONAL_SUPPORT_BODY_GRID_MANIFEST, GridSupportBody, "com.core.traditional-support-body-grid", "integrated://traditional-support-body-grid", Layer)`.
  - `crates/pnp-cli/Cargo.toml`: `integrated-traditional-support-body-grid = ["slicer-integrated-modules/traditional-support-body-grid"]`, so `xtask/src/dist.rs`'s derived `integrated-<name>` plan resolves.
  - `modules/core-modules/traditional-support-body-grid/tests/slicer_module_binding_tdd.rs` (new): the manifest-ingest assertion AC-1 names, modelled on `modules/core-modules/traditional-support/tests/slicer_module_binding_tdd.rs`.
- Fallout: the `#[cfg(all(test, not(feature = ...)))]` exclusion lists at the end of `crates/slicer-integrated-modules/src/lib.rs` — add the new feature only if a "no modules enabled" test asserts the empty inventory and starts failing.
- Verify: `cargo test -p traditional-support-body-grid --test slicer_module_binding_tdd 2>&1 | tee target/test-output.log`; `cargo build -p pnp-cli --features integrated-traditional-support-body-grid`
- Done when: AC-1 passes, and `cargo xtask build-guests --check` exits 0 after `cargo xtask build-guests` (AC-5).

## Step 3: Prove holder dispatch changes the layer, not the plan

- Objective: the configured `support_base_fill_holder` selects the grid holder and the sliced geometry changes accordingly.
- Surface:
  - `crates/slicer-runtime/tests/executor/support_base_fill_holder_switches_body_angle_schedule.rs` (new) and its `mod` line in `crates/slicer-runtime/tests/executor/main.rs` (an unregistered file never compiles — README gotcha 4).
  - Model the fixture on `crates/slicer-runtime/tests/executor/live_layer_support_tdd.rs`: one 20 × 20 × 10 mm plate, `enable_support = true`, `support_type = "normal(auto)"`, `support_angle = 45`. Run it twice, once per holder name, and compare committed `SupportIR` per layer — assert **layer 0 identical across holders** (`base_angle` in both), **layer 1 directionally different** (`135°` from the grid holder, `45°` from the default holder), layers 0 and 1 different from each other inside the grid run, and the two runs' `SupportPlanIR` byte-identical. A cross-holder assertion at layer 0 is unsatisfiable on this fixture; do not add one.
- Verify: `cargo test -p slicer-runtime --test executor support_base_fill_holder_switches_body_angle_schedule 2>&1 | tee target/test-output.log`
- Done when: AC-3 passes — layer 0 identical across the two holders, layer 1 different (135° vs 45°), and `SupportPlanIR` identical run to run — and AC-N1's two validation failures are asserted in the same test (typo name → `UnmatchedClaimHolder`; a loaded module without the claim → `ClaimHolderDoesNotDeclareClaim`).

## Step 4: Documentation and closure evidence

- Objective: the claim/`docs` surfaces and the Rule 8 differential are complete.
- Surface:
  - `docs/03_wit_and_manifest.md` § Support-family claims, `docs/04_host_scheduler.md`'s claim-holder dispatch section, and `docs/adr/0059-support-families-and-anchored-entities.md` Ruling 5 — one paragraph/sentence each, per the packet's Docs impact checks.
  - `cargo xtask gen-config-docs` for the regenerated owner columns in `docs/15_config_keys_reference.md`.
  - The Rule 8 differential against the installed `orca-slicer.exe` on a synthetic plate with `support_base_pattern = rectilinear_grid` and default `support_base_pattern_spacing`; record it in the ticket Answer.
- Fallout: `docs/15_config_keys_reference.md` is generated; never hand-edit it.
- Verify: the three `rg -q` checks in Docs impact, plus `cargo xtask gen-config-docs --check`.
- Done when: all four docs checks pass and the differential table is in the ticket.
