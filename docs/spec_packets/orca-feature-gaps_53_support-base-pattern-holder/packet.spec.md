---
packet: orca-feature-gaps_53_support-base-pattern-holder
status: implemented
---

# Traditional support grid body holder

## Goal

Ship `traditional-support-body-grid`, a `Layer::Support` module that holds `["support-family:traditional", "claim:support-base-fill"]` and emits raw support body scan fill at `support_angle` on even support layers and `support_angle + 90°` on odd ones, so canonical's `smpRectilinearGrid` angle schedule becomes a selectable holder on packet 61's ADR-0076 seam instead of the unconditional behaviour every traditional body layer carries today.

## Why

Canonical `generate_support_toolpaths` (`Support/SupportCommon.cpp`) builds its body angle list as `angles { base_angle }` and appends `interface_angle` **only** when `support_base_pattern == smpRectilinearGrid`, then selects with `filler->angle = angles[support_layer_id % angles.size()]`. Every other value (`smpDefault`, `smpRectilinear`, `smpLightning`, `smpNone`/hollow) resolves to one constant `support_angle`, and only `smpHoneycomb` changes the filler class at all (`SupportParameters::SupportParameters` picks `ipHoneycomb` for it and `ipSupportBase`/`ipRectilinear` otherwise). This port inverts that: `TraditionalSupport::run_support` (`modules/core-modules/traditional-support/src/lib.rs`) adds `90°` on every odd layer for every value, so re-implemented, the whole family prints canonical's grid schedule and canonical's own `smpDefault` geometry is unavailable.

Two rulings since the 2026-11-27 draft of this packet changed the answer. [ADR-0076](../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md) retired the draft's value-keyed `traditional-base-pattern:<value>` selector and undeclares `support_base_pattern`, and [ticket 170](../../specs/orca-feature-gap/issues/170-author-packet-honeycomb-support-body-holder.md) rewrote draft packet `orca-feature-gaps_61_honeycomb-support-body-holder` to define the `claim:support-base-fill` / `support_base_fill_holder` seam itself, split the constant-angle default holder (`traditional-support-body`) out of the renderer, and add the honeycomb holder on that same seam. What is left of this packet is exactly one thing: the alternating-angle holder. Everything the old draft also carried — the seam, the undeclaration, the shared scan-fill kernel, the multi-writer `Layer::Support` accumulation, the ADR-0059 Ruling 5 — is packet 61's, and this packet consumes it rather than rebuilding it.

The directory keeps its historical `support-base-pattern-holder` name because tickets 135 and 213, the map and packet 61 link to that path; the packet itself is the grid holder. The old draft's selector design is recorded here as retired so a later reader does not re-derive it: matching holder modules by a `traditional-base-pattern:<value>` capability string on `SupportPlanEntry::capabilities` is dead. Selection is the `support_base_fill_holder` extension key alone, resolved through `module_id_matches_holder` (`crates/slicer-scheduler/src/validation.rs`).

## Scope

- In:
  - New module `modules/core-modules/traditional-support-body-grid/` (`Layer::Support`, `[claims].holds = ["support-family:traditional", "claim:support-base-fill"]`, no `support-generator`), emitting raw `SupportPlanRole::SupportBody` scan fill through packet 61's `slicer_core::support_fill` kernel at canonical's grid angle schedule.
  - Off-grid `SupportPlanEntry` handling through `LayerCollectionBuilder::set_anchored_event_collection`, matching every other traditional body holder.
  - Registration in `crates/slicer-integrated-modules` (Cargo dependency, feature, `use`, `INTEGRATED_MODULES` row, manifest include) plus the `crates/pnp-cli` `integrated-traditional-support-body-grid` forwarding feature.
  - Test binary `body_grid_tdd` the module owns, plus one dispatch test in `crates/slicer-runtime/tests/executor/` proving the configured holder changes layer geometry.
  - `docs/03_wit_and_manifest.md` § Support-family claims and `docs/04_host_scheduler.md` holder-dispatch section updates; `docs/adr/0059-support-families-and-anchored-entities.md` Ruling 5 gains this holder in the body-writer list packet 61 creates.
- Out:
  - The `support_base_fill_holder` key, the `claim:support-base-fill` recognition plumbing, the `slicer_core::support_fill` kernel, the `AnchoredEvents` accumulation in `crates/slicer-runtime/src/layer_executor.rs`, the `traditional-support-body` constant-angle holder, the honeycomb holder, and the `support_base_pattern` undeclaration — all packet `orca-feature-gaps_61_honeycomb-support-body-holder`.
  - `support_interface_pattern` / interface fill holders (`orca-feature-gaps_16_support-interface-fill-claim-holders`) and the contact-loop pass (`orca-feature-gaps_15_support-interface-spacing-and-loops`).
  - Canonical's bed-resting first-layer flange for every traditional body holder ([ticket 242](../../specs/orca-feature-gap/issues/242-port-traditional-support-base-flange-first-layer.md)).
  - `smpLightning` / `smpNone` (canonical draws them with the same `FillSupportBase` as the rectilinear values, so they need no module — see Design notes) and `smpHoneycomb` (packet 61).
  - The tree family: `support_base_fill_holder` is a traditional-family key; the tree planner and renderer are untouched.

## Depends on

- `orca-feature-gaps_61_honeycomb-support-body-holder` (`status: draft`, rewritten 2026-12-07 by [ticket 170](../../specs/orca-feature-gap/issues/170-author-packet-honeycomb-support-body-holder.md)): this packet consumes its `support_base_fill_holder` `HOST_RUNTIME_KEYS` row, its `claim:support-base-fill` recognition in `dedup_same_claim_modules_typed` / `validate_claim_conflicts` / `configured_fill_holders` / `module_receives_slice_region` / `support_carrier_regions`, its `LayerStageCommit::AnchoredEvents` accumulation, and its `slicer_core::support_fill::{fill_rectilinear, support_pitches, SupportPitches}` kernel. **Implementation must wait for 61.** The seam is re-checked at claim time: if 61 lands with a different key name, claim name, or kernel shape, this packet adopts 61's names rather than re-defining them, and its own AC-1/AC-2 wording is corrected to match.
- Ticket 213's 2026-12-07 delta is the reason this is a dependency and not a rewrite of 61: 61 is the seam owner; this packet is one holder on it.
- Rulings checked at authoring (preflight item 6): ADR-0076 is accepted and unimplemented; ticket 170 (61's rewrite) is resolved; ticket 242 defers the traditional bed-flange for every body holder (not this packet); ticket 253's `Layer::SupportPostProcess` same-stage cycle does not touch `Layer::Support` writers.

## Design notes

### Canonical algorithm (oracle `OrcaSlicerDocumented`, `Support/SupportCommon.cpp`)

- Body angles: `std::vector<float> angles { support_params.base_angle }; if (config.support_base_pattern == smpRectilinearGrid) angles.push_back(support_params.interface_angle);` where `base_angle = deg2rad(support_angle)` and `interface_angle = deg2rad(support_angle + 90.)` (`Support/SupportParameters.hpp`).
- Selection: `filler->angle = angles[support_layer_id % angles.size()]`. `support_layer_id` is the **support** layer index, which includes the raft band (`support_raft_layers` offset), not the object layer index.
- Spacing: `filler->spacing = support_material_flow.spacing()` and `density = min(1, spacing / (support_base_pattern_spacing + spacing))`; `FillSupportBase::fill_surface` (`Fill/FillRectilinear.cpp`) turns that into a real line spacing of `spacing / density`, which is `support_base_pattern_spacing + spacing`.
- `smpLightning` and `smpNone` (config string `hollow`) never reach a different filler **at the densities and sheath settings this family ships**: `SupportParameters`' constructor assigns `base_fill_pattern = smpHoneycomb ? ipHoneycomb : (support_density > 0.95 || with_sheath ? ipRectilinear : ipSupportBase)`, so `smpLightning`/`smpNone` resolve to `ipSupportBase` only while `support_density <= 0.95` and `with_sheath` (`tree_support_wall_count > 0`) is false; above that density or with a sheath they take the same `ipRectilinear` branch every pattern without `smpHoneycomb` takes, which is `FillRectilinear`'s `FillSupportBase` sibling and still one filler class, not a per-value module. Canonical's `Print::validate` emits a *warning* for them on normal supports but substitutes nothing. The port therefore leaves both values unimplemented and un-declared — an Orca profile carrying `support_base_pattern = lightning` slices with the configured holder, silently, per ADR-0076's consequence clause. The conclusion (no separate module per value) holds under either branch; only the "always `ipSupportBase`" phrasing was too strong.

### Module contract

- `traditional-support-body-grid` reads `support_angle`, `support_base_pattern_spacing`, `support_style`, `line_width`, `support_line_width`, `nozzle_diameter`, `layer_height`, `enable_support` from its own `[config.schema]` (the same tables `traditional-support` and packet 61's `traditional-support-body` declare, copied verbatim so registry seeding matches; no `default` on any host key).
- Emit path per `SupportPlanRole::SupportBody` region of a plan entry whose `anchor_layer_index` matches the dispatched layer: `closing_ex` + half-spacing inset exactly as packet 61's `traditional-support-body` does, then `slicer_core::support_fill::fill_rectilinear(expoly, spacing_units, angle_rad)` with `angle_rad = support_angle.to_radians() + (layer_index % 2) * FRAC_PI_2`.
- `layer_index` is `run_support`'s first argument, the global layer index, which is canonical's `support_layer_id` in this tree because raft layers occupy global indices `0..support_raft_layers-1` (`SupportContactParams::raft_layers` documents the same convention in `crates/slicer-core/src/algos/overhang_annotation.rs`). Use its parity, never `anchor_layer_index % 2` — the tree renderer's `vertical` flag does the latter and would desynchronise the two families.
- The parity is applied to the angle only. Density, spacing, line width, inset and the regularized role partition are computed exactly as in `traditional-support-body` so the two holders differ in one visible property (direction per layer). A reviewer must be able to diff them.
- `ExtrusionRole::SupportMaterial` on every emitted path, `speed_factor = 1.0` (the host emitter selects `support_speed`, ticket 168).
- No interface, raft, sheath or linking work: those are `traditional-support`, the interface holders, and `support-linker`.

### Interaction with the other holders

`support_base_fill_holder` default stays `"traditional-support-body"` (packet 61). Selecting `"traditional-support-body-grid"` is therefore always a non-default, behaviour-changing choice, which is what AC-3 asserts. Two body holders holding the same claim must not be de-duplicated to one or fail the conflict pass; that exemption is packet 61's, and this packet's AC-1 only checks that the new module is *inside* it.

## Acceptance criteria

- **AC-1** — the module's manifest declares `[stage] id = "Layer::Support"`, `[claims].holds = ["support-family:traditional", "claim:support-base-fill"]` with no `support-generator` entry, and `[ir-access]` reads the same set packet 61's `traditional-support-body` declares (`SliceIR`, `PaintRegionIR`, `SupportPlanIR`) while writing `SupportIR`; the manifest ingests through `load_modules_from_roots_with_integrated` as `com.core.traditional-support-body-grid`. `mkdir -p target && cargo test -p traditional-support-body-grid --test slicer_module_binding_tdd 2>&1 | tee target/test-output.log` and `grep -q 'test result: ok' target/test-output.log`
- **AC-2** — over a 10 × 10 mm `SupportBody` plan region with `support_angle = 45`, `line_width = 0.4`, `layer_height = 0.2`, `support_base_pattern_spacing = 2.5`, the emitted path direction on `layer_index = 0`, `2` is 45° and on `layer_index = 1`, `3` is 135° (each measured modulo 180°), and the two layer groups have equal path counts. `cargo test -p traditional-support-body-grid --test body_grid_tdd 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-3** — with `support_base_fill_holder = "traditional-support-body-grid"` and `support_angle = 45`, the committed support-body geometry differs from the `"traditional-support-body"` run (packet 61's constant-angle default) in exactly the way the angle schedule predicts, asserted per layer: **layer 0 is identical** between the two runs (both at `support_angle`, `base_angle`), **layer 1 differs** (`135°` from the grid holder vs `45°` from the default holder), and layer 0 and layer 1 differ from each other inside the grid run. Asserting that layer 0 differs across holders is unsatisfiable on this fixture and would push an implementer to change the wrong layer — packet 61's default emits `support_angle` on every layer, so layer 0 is the one layer the two holders must agree on. The same run's `SupportPlanIR` is byte-identical between the two holder selections (the holder changes geometry, not planning). `cargo test -p slicer-runtime --test executor support_base_fill_holder_switches_body_angle_schedule 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-4** — a plan entry whose `anchor_z` is off-grid at support layer 1 emits its body paths through `LayerCollectionBuilder::set_anchored_event_collection` (one collection, `anchor_global_layer_index` equal to the entry's) with the 135° direction, and the on-grid route for the same layer is untouched. `cargo test -p traditional-support-body-grid --test body_grid_tdd 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-5** — `cargo xtask build-guests --check` exits 0 after the new module is registered in `crates/slicer-integrated-modules`, proving the new module's guest WASM is fresh rather than stale (run `cargo xtask build-guests` first if it reports staleness). The exit status is the assertion, so the criterion is the bare command and fails the packet when non-zero: `cargo xtask build-guests --check`
- **AC-N1** — configuring `support_base_fill_holder = "traditional-support-body-grid-typo"` fails startup validation with `SchedulerError::UnmatchedClaimHolder { claim: "claim:support-base-fill", .. }`, and pointing the key at a loaded module that does not hold the claim fails with `SchedulerError::ClaimHolderDoesNotDeclareClaim`; neither slice produces a hollow support body. `cargo test -p slicer-runtime --test executor support_base_fill_holder_switches_body_angle_schedule 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-N2** — no manifest in `modules/core-modules/` declares a `[config.schema.support_base_pattern]` table and no manifest carries a `traditional-base-pattern:` capability (the retired value-keyed selector must not return), asserted over the **parsed** manifests in `crates/slicer-config/tests/registry_census_tdd.rs` — it already enumerates every module manifest through `manifest_paths` → `parse_real_manifests`, so add a test that walks the parsed `[config.schema]` keys and every `[claims].holds` entry and fails naming the offending manifest. A text grep cannot tell an absent table from an unparsed one. `cargo test -p slicer-config --test registry_census_tdd -- no_module_declares_support_base_pattern 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-N3** — with `enable_support = false`, or with a per-region `support_type = "tree(auto)"`, the grid holder receives no region and writes nothing, so selecting it never leaks traditional body geometry into a disabled or tree slice. `cargo test -p traditional-support-body-grid --test body_grid_tdd 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report`
- `cargo test -p traditional-support-body-grid --test body_grid_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p traditional-support-body-grid --test slicer_module_binding_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor support_base_fill_holder_switches_body_angle_schedule 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test registry_census_tdd -- no_module_declares_support_base_pattern 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests --check` (judge by exit code; if stale, `cargo xtask build-guests` and re-run the executor test)
- Closure evidence under Authoring Rule 8: a live differential against the installed `orca-slicer.exe` on a synthetic 20 × 20 × 10 mm plate with `support_base_pattern = rectilinear_grid`, `support_angle = 45`, `support_base_pattern_spacing = 2.5`, comparing per-layer support line direction at layers 0–3 against this holder; the command, version, model and per-case table go into the ticket's Answer, not into this packet.

## Docs impact

- `docs/03_wit_and_manifest.md` § Support-family claims: state that the traditional family has one body-fill claim with several holders (`traditional-support-body`, `traditional-support-body-grid`, `traditional-support-body-honeycomb`), that each holds `support-family:traditional` + `claim:support-base-fill`, and that selection is the `support_base_fill_holder` extension key. Check: `rg -q 'traditional-support-body-grid' docs/03_wit_and_manifest.md`
- `docs/04_host_scheduler.md` § Claim Resolution with Runtime Disable Rules and § Support-generator selection (retained family candidates, per-region pairing): record that `claim:support-base-fill` is dispatched per region by holder name and that the grid holder's only difference from the default holder is the per-layer angle parity. Check: `rg -q 'claim:support-base-fill' docs/04_host_scheduler.md`
- `docs/adr/0059-support-families-and-anchored-entities.md` Ruling 5 (added by packet 61): extend the body-writer list with `traditional-support-body-grid`. Check: `rg -q 'traditional-support-body-grid' docs/adr/0059-support-families-and-anchored-entities.md`
- `docs/15_config_keys_reference.md` regenerates through `cargo xtask gen-config-docs`; the new module adds no new key, only new owner columns. Check: `cargo xtask gen-config-docs --check`

## Open questions

None.

## Closure evidence

### Gate verdicts (closure pass)

- `cargo xtask build-guests --sync-locks`: exit 0 (`synced 59 lockfile(s), skipped 27 root-workspace member(s)`); generated `modules/core-modules/traditional-support-body-grid/wit-guest/Cargo.lock`
- `cargo xtask build-guests`: exit 0 (`built 86 guest(s)`)
- `cargo xtask build-guests --check`: exit 0 (AC-5; all guests fresh)
- `cargo xtask gen-config-docs`: exit 0 (`670 module keys, 167 host keys, 35 Orca deviation(s)`)
- `cargo xtask gen-config-docs --check`: exit 0
- `cargo build --workspace`: exit 0
- `cargo check --workspace --all-targets`: exit 0
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm`: exit 0
- `cargo clippy --workspace --all-targets -- -D warnings`: exit 0
- `cargo xtask check-literals`: exit 0 (0 violations, watchlist 248 types)
- `cargo xtask check-test-quality`: exit 0 (0 findings, enforce mode)
- `cargo xtask check-fmt`: exit 0 (92 packages clean)
- `cargo test -p traditional-support-body-grid --test body_grid_tdd`: 4 passed (AC-2, AC-4, AC-N3, spacing parity)
- `cargo test -p traditional-support-body-grid --test slicer_module_binding_tdd`: 2 passed (AC-1: binding surface + manifest ingest as `com.core.traditional-support-body-grid`)
- `cargo test -p slicer-runtime --test executor support_base_fill_holder_switches_body_angle_schedule`: 3 passed (AC-3, AC-N1, AC-N3 runtime negatives)
- `cargo test -p slicer-config --test registry_census_tdd -- no_module_declares_support_base_pattern`: 1 passed (AC-N2; 11 filtered)
- `cargo test -p slicer-integrated-modules --features integrated-all`: 5 passed (roster count 42, full coverage)
- `cargo test -p slicer-scheduler --test scheduler_integration core_modules_directory_is_discoverable_and_all_load`: 1 passed (42 core modules)
- Docs impact checks: `rg -q 'traditional-support-body-grid' docs/03_wit_and_manifest.md`, `rg -q 'claim:support-base-fill' docs/04_host_scheduler.md`, `rg -q 'traditional-support-body-grid' docs/adr/0059-support-families-and-anchored-entities.md` all exit 0.

### Rule 8 live differential (OrcaSlicer 2.5.1 vs PnP)

- **OrcaSlicer version:** `; generated by OrcaSlicer 2.5.1 on 2026-12-28 at 13:42:08` (`C:\Program Files\OrcaSlicer\orca-slicer.exe`).
- **Model:** synthetic `target/rule8/pkt53/plate_20x20x10_legs.stl` — a 20 × 20 × 10 mm plate (z = 3..13 mm) resting on four 3 × 3 × 3 mm corner legs (overhang around the full perimeter above z = 3 mm).
- **OrcaSlicer command:** `"C:\Program Files\OrcaSlicer\orca-slicer.exe" --slice 0 --load-settings "<vendor BBL machine>;<vendor BBL process with overrides>" --load-filaments "<Bambu PLA Basic @BBL X1C>" --outputdir target/rule8/pkt53/orca_out --logfile target/rule8/pkt53/orca_log.txt target/rule8/pkt53/plate_20x20x10_legs.stl`.
- **OrcaSlicer process overrides:** `layer_height = 0.2`, `initial_layer_print_height = 0.2`, `line_width = 0.4`, `support_line_width = 0.4`, `enable_support = 1`, `support_type = normal(auto)`, `support_style = grid`, `support_angle = 45`, `support_base_pattern_spacing = 2.5`, `support_object_xy_distance = 0.35`, `support_interface_bottom_layers = 0`, `support_interface_top_layers = 2`, `support_raft_layers = 0`, `support_base_pattern = rectilinear-grid`, `independent_support_layer_height = 0`.
- **PnP command:** `target\debug\pnp_cli.exe slice --model target\rule8\pkt53\plate_20x20x10_legs.stl --config target\rule8\pkt53\pnp_config.json --output target\rule8\pkt53\pnp.gcode --module-dir modules\core-modules --no-default-module-paths`.
- **PnP config:** the same numeric settings, `nozzle_diameter = 0.4`, `filament_diameter = 1.75`, `support_base_fill_holder = "traditional-support-body-grid"`, `support_area_rasterizer = "agg"` (canonical rasterization, matching packet 61's differential).
- **Measurement:** per layer, all extruded `Support` body moves ≥ 2 mm long; dominant direction is the length-weighted circular mean of the dominant 1° bin; `share` is that bin's length share of long body moves.

| layer (z mm) | Orca body direction | Orca share | PnP body direction | PnP share | Δ | verdict |
|---|---|---|---|---|---|---|
| 0 (0.2) | 135.00° | 80.1% | 45.00° | 84.6% | 90° | known divergence: canonical bed-resting first-layer flange prints `support_angle + 90°` (ticket 242, explicitly out of scope); the grid holder's even-layer schedule is 45° |
| 1 (0.4) | 135.00° | 62.8% | 135.00° | 88.3% | 0.0° | matches (odd layer → `support_angle + 90°`) |
| 2 (0.6) | 45.00° | 62.8% | 45.00° | 86.1% | 0.0° | matches (even layer → `support_angle`) |
| 3 (0.8) | 135.00° | 63.0% | 135.00° | 88.3% | 0.0° | matches (odd layer → `support_angle + 90°`) |

Layers 1–3 match OrcaSlicer's `smpRectilinearGrid` alternation exactly (odd 135°, even 45° at `support_angle = 45`); layer 0 differs only by the deferred first-layer flange (ticket 242). PnP's raw body paths are connected on the boundary by `support-linker`, so orthogonal boundary connectors are present alongside the dominant scan lines; the dominant scan direction is unambiguous (86–88% length share). Scripts and raw G-code: `target/rule8/pkt53/run_pkt53.py`, `result.json`, `orca.gcode`, `pnp.gcode` (scratch, not committed). Review artifact: `D:\slicerProject\review_artifacts\gcode\pkt53-support-body-grid.gcode`.
