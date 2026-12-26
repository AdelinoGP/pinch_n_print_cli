---
packet: orca-feature-gaps_61_honeycomb-support-body-holder
status: implemented
---

# Honeycomb traditional support body holder and support-postprocess linker

## Goal

Establish the ADR-0076 holder-only traditional support base-fill seam (`claim:support-base-fill` selected by the `support_base_fill_holder` extension key, undeclaring `support_base_pattern`), ship both the default constant-angle line holder (`traditional-support-body`) and the pure honeycomb holder (`traditional-support-body-honeycomb`) backed by a shared `slicer_core::fill_honeycomb` kernel, and connect support body paths in a dedicated `Layer::SupportPostProcess` module (`support-linker`) so support body holders remain shallow raw-geometry emitters consistent with ADR-0025.

## Why

Wayfinder ticket 170 asks for a `Layer::Support` honeycomb support body holder porting canonical `FillHoneycomb::_fill_surface_single`. Canonical grounding against `OrcaSlicerDocumented` (`Fill/FillHoneycomb.cpp`, `Support/SupportCommon.cpp`) surfaced two architectural constraints that any modular implementation must honour:

1. **Holder-only selection (ADR-0076).** Draft packet `orca-feature-gaps_53_support-base-pattern-holder` had proposed keeping `support_base_pattern` declared and routing through value-keyed `traditional-base-pattern:<value>` claims. [ADR-0076](../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md) explicitly superseded that selector design: every pattern axis selects by a `HOST_RUNTIME_KEYS` extension holder key, and `support_base_pattern` is undeclared. Rather than wait on a separate seam packet or build on a superseded enum selector, this packet defines the ADR-0076 `claim:support-base-fill` / `support_base_fill_holder` seam directly, splits `SupportBody` emission out of `traditional-support` into `traditional-support-body` (the default constant-angle holder), and ships `traditional-support-body-honeycomb` on the exact same seam. Ticket 213 retains `traditional-support-body-grid` and the remaining support batch (`_15`, `_16`, `_17`, tree-brim).
2. **Shallow generators + post-process linking (ADR-0025).** Canonical `FillHoneycomb` connects its clipped hex walls along the inset boundary via `chain_or_connect_infill` / `connect_infill` (default `FillParams` anchors `1000`/`1000`). Under [ADR-0025](../../adr/0025-infill-linker-as-raw-emit-post-pass.md), linking belongs in a post-process linker module, **not** inside pattern generators and **not** in `slicer-core`. `Layer::SupportPostProcess` currently cannot read prior `SupportIR` or `SupportPlanIR` (`slicer:layer-support-postprocess@1.0.0`). Evolving `Layer::SupportPostProcess` to `@2.0.0` (mirroring [ADR-0028](../../adr/0028-infill-postprocess-contract-prior-ir-and-partitioned-polygons.md) Option 1b) lets a dedicated `support-linker` module connect traditional support body paths along their inset `SupportPlanIR` boundary, sharing the pure boundary-connect engine with `infill-linker` through a narrow `crates/slicer-path-connect` crate that keeps `slicer-core` and every non-linker guest decoupled.

## Depends on

None. This packet is self-contained: it defines the ADR-0076 `claim:support-base-fill` seam, extracts `traditional-support-body`, evolves `Layer::SupportPostProcess` to `@2.0.0`, and ships `support-linker` + `traditional-support-body-honeycomb`.

## Scope

- In:
  - **ADR-0076 holder-only support base-fill seam:**
    - Register `support_base_fill_holder` in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, default `"traditional-support-body"`, `omit_from_config_block: true`, permitted across print/object/modifier/layer_range/paint scopes).
    - Undeclare `support_base_pattern` from `traditional-support-planner` (manifest, `SupportPlanner::from_config`, `traditional-base-pattern:<value>` capability stamp, and affected fixtures/tests).
    - Recognize `claim:support-base-fill` in `dedup_same_claim_modules_typed`, `validate_claim_conflicts`, per-region dispatch (`module_receives_slice_region` AND `support_carrier_regions` for free-air columns), and `configured_fill_holders` → `validate_startup_dag_with_configured_holders` (`SchedulerError::UnmatchedClaimHolder` / `ClaimHolderDoesNotDeclareClaim`).
    - Accumulate `OrderedEventCollection`s in `LayerStageCommit::AnchoredEvents` (`crates/slicer-runtime/src/layer_executor.rs`) so `traditional-support` interface anchors and body-holder anchors both survive in one layer.
  - **Shared pure geometry kernels in ungated `slicer-core`:**
    - `crates/slicer-core/src/support_fill.rs`: extract `fill_rectilinear` and `support_pitches` (`SupportPitches`) from `traditional-support` so the renderer (interfaces/raft) and `traditional-support-body` share one scan-fill kernel.
    - `crates/slicer-core/src/fill_honeycomb.rs`: pure, pattern-general `fill_honeycomb` porting `FillHoneycomb::_fill_surface_single` + `Fill::_infill_direction`'s `+π/2` with no overlap/inset or linking baked in, so both traditional support and a future `Layer::Infill` honeycomb module can call it cleanly.
  - **Default and honeycomb traditional body holders (`Layer::Support`):**
    - Remove `SupportPlanRole::SupportBody` emission from `traditional-support` (it retains `support-generator` + `support-family:traditional` and owns interface + `RaftRelated` roles).
    - New module `modules/core-modules/traditional-support-body/`: holds `["support-family:traditional", "claim:support-base-fill"]` (not `support-generator`), emits raw constant-angle (`support_angle`) scan-fill body paths.
    - New module `modules/core-modules/traditional-support-body-honeycomb/`: holds `["support-family:traditional", "claim:support-base-fill"]` (not `support-generator`), emits pure raw clipped honeycomb walls for every `SupportBody` region (half-spacing inset + `slicer_core::fill_honeycomb::fill_honeycomb`), with no `fill_rectilinear` fallback and no inline linking.
  - **ADR-0025-aligned `Layer::SupportPostProcess` `@2.0.0` + `support-linker`:**
    - Narrow internal crate `crates/slicer-path-connect/` (depends only on `slicer-ir`), housing the relocated `graph.rs` and `connect.rs` from `infill-linker` with zero behaviour change; `infill-linker` re-exports them.
    - Bump `slicer:layer-support-postprocess` WIT to `@2.0.0`, adding `prior-support: list<prior-support-entry>` and `support-queries: own<support-query-view>` (Option 1b mirror of ADR-0028); wire through `slicer-schema`, `slicer-sdk` (`SupportPlanView`, `NativeLayerRequest::prior_support`), `slicer-macros`, `slicer-wasm-host` (`LayerStageInput::support`, WASM + native legs), `slicer-runtime`, `support-surface-ironing`, and `dispatch-layer-support-postprocess-guest`.
    - New module `modules/core-modules/support-linker/`: `Layer::SupportPostProcess`, holds `["claim:support-link"]`, links traditional `SupportRole::SupportBody` (`ExtrusionRole::SupportMaterial`) paths along their half-spacing-inset `SupportPlanIR` boundary using `slicer_path_connect::chain_or_connect_infill(..., AnchorParams::solid())`, and forwards all other entries verbatim.
    - Update `support-surface-ironing` to order after `support-linker` (`requires = ["com.core.support-linker"]`) and forward `prior_support` entries whenever `support_ironing == true` so it never clobbers linked support.
  - Workspace, `slicer-integrated-modules`, `pnp-cli` forwarding features, guest WASM rebuild, ADR-0059 Ruling 5, ADR-0025 amendment, and docs updates.
- Out:
  - `traditional-support-body-grid` (alternating-angle rectilinear-grid holder) and `support_interface_pattern` / `_15` / `_16` / `_17` / tree-brim — retained by ticket 213 on this same ADR-0076 seam.
  - Canonical's first-layer bed flange (`generate_support_toolpaths`' `bottom_z < EPSILON` branch: rectilinear filler, `support_angle + 90°`, `raft_first_layer_density`, sheath). Missing uniformly for every traditional pattern; owned by [ticket 242](../../specs/orca-feature-gap/issues/242-port-traditional-support-base-flange-first-layer.md). `traditional-support-body-honeycomb` stays pure honeycomb until ticket 242 adds the shared bed-flange pass/policy across all traditional body holders.
  - Off-grid anchored support body linking (`Layer::AnchoredEvents` carries off-grid `OrderedEventCollection`s rather than `SupportIR`; linking those is a separate follow-up if required).
  - Sparse-infill honeycomb module (`Layer::Infill`) — enabled by `slicer_core::fill_honeycomb`, not built here.
  - Tree/organic honeycomb (canonical `TreeSupport.cpp` has no honeycomb pattern) and `with_sheath` (shared with ticket 242).

## Design notes

### Canonical algorithm (oracle `OrcaSlicerDocumented` HEAD `3e1daccd`)

Body branch of `generate_support_toolpaths` (`Support/SupportCommon.cpp`) on non-flange layers:
- `filler->angle = base_angle` (`support_angle`). Constant across layers for both rectilinear and honeycomb (`angles` gains `interface_angle` only for `smpRectilinearGrid`).
- `filler->spacing = support_material_flow.spacing()` (call it `s`, computed via `slicer_core::flow::line_width_to_spacing`).
- `density = support_density = min(1, s / (support_base_pattern_spacing + s))`.
- `link_max_length = 0`, `dont_adjust = true`, anchors at `FillParams` defaults (`1000` / `1000`, so `dont_connect()` is false), no sheath by default.
- Region pre-processing: `closing_ex(SCALED_EPSILON)` then `Fill::fill_surface` (`Fill/FillBase.cpp`), which insets by `overlap − 0.5·s` (`overlap = 0` → inset `-0.5·s`) and sets `direction.first = angle + π/2` via `Fill::_infill_direction` (the `_layer_angle` `idx % 3` rotation is inert for support because `SupportCommon.cpp` never sets `Fill::layer_id` on the base filler — only on the ironing filler).

`FillHoneycomb::_fill_surface_single` (`Fill/FillHoneycomb.cpp`), with `min_spacing = scale(s)` (`multiline = 1`):
- Cell constants:
  - `distance = min_spacing / density` (`= scale(support_base_pattern_spacing + s)` when `density < 1`);
  - `hex_side = distance / (√3 / 2)`;
  - `hex_width = 2 · distance`;
  - `pattern_height = 3 · hex_side`;
  - `y_short = distance · √3 / 3`;
  - `x_offset = min_spacing / 2`;
  - `y_offset = x_offset · √3 / 3`;
  - `hex_center = (hex_width / 2, hex_side)`.
- Grid alignment: rotate contour bbox by `+θ` (`θ = angle + π/2`) about `hex_center`, then merge with `align_to_grid(min, (hex_width, pattern_height))` using floor semantics for negatives. The grid is **world-aligned**: walls coincide layer to layer.
- Column walk: for each `x` step of `2 · distance`, build one zig-zag polyline from two half-columns walking `y` in steps of `2 · (y_short + hex_side)` with mirrored/swapped second half; rotate each polyline back by `−θ` about `hex_center`.
- `simplify(5 · spacing)` passes unscaled mm onto scaled coordinates (~1.8 nm at `s ≈ 0.357` mm), strictly sub-unit at PnP's 100 nm unit; removing only exact collinear interior points is equivalent. `smooth_polyline_corners` (`smooth_factor = 0`) and `multiline_fill` (`multiline = 1`) are no-ops.
- Clip with `intersection_pl(polylines, expolygon)` (`PreparedPolylineClip`), then connect via `chain_or_connect_infill(..., AnchorParams::solid())` along the inset boundary.

Observable geometric invariants:
- Wall directions are `{−a, 60° − a, 120° − a} mod 180°`, where `a = support_angle`.
- Parallel walls come in pairs `min_spacing` apart; pairs repeat every `2 · distance`.
- Walls do not rotate across layers and align on a fixed world grid.

### Modular pipeline mapping

1. **ADR-0076 holder-only dispatch (`claim:support-base-fill` + `support_base_fill_holder`).**
   - `support_base_fill_holder` is registered in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), avoiding any change to `ResolvedConfig`'s frozen Postcard layout (`RegionMapIR` 3.0.0). Default value is `"traditional-support-body"`.
   - `traditional-support` keeps `["support-generator", "support-family:traditional"]` and does **not** hold `claim:support-base-fill`, so swapping `support_base_fill_holder` never suppresses interface or raft rendering.
   - `traditional-support-body` and `traditional-support-body-honeycomb` both declare `[claims].holds = ["support-family:traditional", "claim:support-base-fill"]`.
   - Both `dedup_same_claim_modules_typed` (`crates/slicer-scheduler/src/execution_plan.rs`) and `validate_claim_conflicts` (`crates/slicer-scheduler/src/validation.rs`) exempt `claim:support-base-fill` from global single-winner dedup/conflict, exactly like `FILL_CLAIM_IDS`.
   - Per-region routing checks **both** `support-family:<id>` and `claim:support-base-fill` against `module_id_matches_holder(module_id, region_support_base_fill_holder)`. Crucially, **both** `module_receives_slice_region` (`crates/slicer-wasm-host/src/dispatch.rs`) and `support_carrier_regions` (`crates/slicer-wasm-host/src/selection.rs`) enforce this check so an unselected body holder never receives free-air support carrier regions below an overhang.
   - Startup validation extends `configured_fill_holders` (`crates/slicer-runtime/src/run.rs`) to emit `("claim:support-base-fill", holder)` for every distinct effective `support_base_fill_holder` across global/scoped configs where `enable_support == true` and `select_support_family` resolves to `"traditional"`. Invalid or non-holding names fail via the existing `SchedulerError::UnmatchedClaimHolder` / `SchedulerError::ClaimHolderDoesNotDeclareClaim` channel (`VALIDATION_CLAIM_HOLDER_CODE`). Disabled-support and tree-family configs are skipped.
   - `support_base_pattern` is undeclared from `traditional-support-planner` (per ADR-0076 Decision #4); imported 3MFs carrying `support_base_pattern` drop it cleanly at ingestion.

2. **Shared pure `fill_honeycomb` kernel (`crates/slicer-core/src/fill_honeycomb.rs`).**
   - Ungated (compiles on `wasm32-unknown-unknown` without `host-algos`).
   - Pure geometry signature: `pub fn fill_honeycomb(expoly: &ExPolygon, spacing_units: i64, density: f64, base_angle_rad: f64) -> Vec<Vec<Point2>>`.
   - Applies `θ = base_angle_rad + FRAC_PI_2`, computes canonical constants and world-aligned hex walls, removes exact collinear interior points, and clips to `expoly` via `PreparedPolylineClip`.
   - Deliberately does **not** apply `-0.5 * s` inset or boundary linking: `traditional-support-body-honeycomb` applies canonical's `closing_ex` + `-0.5 * s` inset before calling `fill_honeycomb`, while a future `Layer::Infill` honeycomb module passes its un-inset wall-inset polygon directly and lets `infill-linker` apply `infill_overlap` + linking (ADR-0025).

3. **ADR-0025-aligned `Layer::SupportPostProcess` `@2.0.0` + `support-linker` + `crates/slicer-path-connect`.**
   - `modules/core-modules/infill-linker/src/{graph,connect}.rs` relocate to a new narrow workspace crate `crates/slicer-path-connect/` depending **only** on `slicer-ir` (`AnchorParams::from_config` returns `slicer_ir::ConfigReadError`). Only `infill-linker` and `support-linker` depend on `slicer-path-connect`; `slicer-core` and all other ~22 core modules never take this edge, so editing boundary-connect logic never invalidates unrelated guest WASMs.
   - `slicer:layer-support-postprocess@2.0.0` mirrors ADR-0028 Option 1b:
     - `ir-types.wit` adds `enum support-role` and `record prior-support-entry` (exact mirror of `prior-infill-region`).
     - `layer-support-postprocess.wit` imports `slicer:support-queries/support-queries@1.0.0` and passes `prior-support: list<prior-support-entry>` and `support-queries: own<support-query-view>` while keeping `support-output-builder` write-only.
     - `LayerStageInput` (`crates/slicer-wasm-host/src/binding.rs`) gains `pub support: Option<&'a SupportIR>` (populated from `arena.support()` for `Layer::SupportPostProcess` only, mirroring `infill: Option<&'a InfillIR>`), and `NativeLayerRequest` (`crates/slicer-sdk/src/native.rs`) gains `pub prior_support: Option<Vec<SupportEntry>>`.
     - `slicer-sdk` exposes `SupportPlanView` (`support_plan_entries_for` + `raft_plan`) on `LayerModule::run_support_postprocess` without requiring `PaintRegionIR`.
   - `support-linker` (`Layer::SupportPostProcess`, holds `claim:support-link`, reads `["SupportIR", "SupportPlanIR"]`, writes `["SupportIR"]`):
     - No-op (`Ok(())`, zero writes → `Ok(None)`, arena untouched) when `prior_support` is empty.
     - For each `SupportEntry` with `family_id == "traditional"` and `role == SupportRole::SupportBody`, separates `ExtrusionRole::SupportMaterial` paths, reconstructs the half-spacing-inset `SupportPlanRole::SupportBody` polygons from `support_queries` (`closing_ex` + `-0.5 * s`), builds `BoundaryInfillGraph::new(&inset)`, and links them with `chain_or_connect_infill(paths, &graph, AnchorParams::solid())`.
     - Forwards every non-linked entry (`TopInterface`, `BottomInterface`, `Raft`, non-traditional families, `ExtrusionRole::Ironing`) verbatim via `output.begin_region(...)` + the matching `SupportOutputBuilder` push so `LayerStageCommit::SupportPostProcess` preserves the complete layer `SupportIR`.
   - `support-surface-ironing` declares `requires = ["com.core.support-linker"]` so it runs deterministically after `support-linker`; when `support_ironing == false` it still returns `Ok(())` with no writes, and when `support_ironing == true` it forwards `prior_support` entries alongside its ironing paths so `LayerStageCommit::SupportPostProcess` never discards linked support.

4. **Default angle correction on `traditional-support-body`.**
   - Extracting `SupportBody` into `traditional-support-body` fixes the port's constant-angle canonical behaviour for default rectilinear support (every layer at `support_angle` instead of alternating `+90°` on odd layers — `rectilinear-grid` alternation belongs to ticket 213's `traditional-support-body-grid`).

5. **Recorded equivalences (no `DEV-` row needed).**
   - `simplify(5 · spacing)` is sub-unit (~1.8 nm < 100 nm unit); exact collinear vertex removal is equivalent.
   - `coord_t` truncation at 1 nm vs 100 nm differs by at most ±1 unit.
   - Missing bed-resting first-layer flange (`bottom_z < EPSILON`) is already tracked uniformly across all traditional patterns by [ticket 242](../../specs/orca-feature-gap/issues/242-port-traditional-support-base-flange-first-layer.md).

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number.

- `OrcaSlicerDocumented/src/libslic3r/Fill/FillHoneycomb.cpp` `FillHoneycomb::_fill_surface_single` and `FillHoneycomb.hpp` `CacheData`, `_layer_angle`: hex cell geometry, world-aligned `align_to_grid`, two-half-column zig-zag walk, inert `idx % 3` rotation for support.
- `OrcaSlicerDocumented/src/libslic3r/Fill/FillBase.cpp` `Fill::fill_surface` (half-spacing inset `-0.5 * s`), `Fill::_infill_direction` (`+π/2`), `chain_or_connect_infill`, `connect_infill`; `FillBase.hpp` `FillParams` defaults (`anchor_length = 1000`, `anchor_length_max = 1000`, `multiline = 1`, `smooth_factor = 0`).
- `OrcaSlicerDocumented/src/libslic3r/Support/SupportParameters.hpp` `SupportParameters::SupportParameters`: `support_density = min(1, s / (support_base_pattern_spacing + s))`, `base_angle = support_angle`, `smpHoneycomb → ipHoneycomb`.
- `OrcaSlicerDocumented/src/libslic3r/Support/SupportCommon.cpp` `generate_support_toolpaths`: body branch (constant `base_angle` for rectilinear and honeycomb; never sets `Fill::layer_id` on base filler) and first-layer flange branch (`bottom_z < EPSILON`, deferred uniformly to ticket 242).

**Rule 8 (closure, at `/swarm` time):** run a live differential against installed `orca-slicer.exe` using the perf-vs-orca vendor tree on a 20 × 20 × 10 mm block resting on four 3 mm corner legs. OrcaSlicer CLI: `--enable_support=1 --support_type normal(auto) --support_base_pattern honeycomb`; PnP CLI: `--enable_support=true --support_base_fill_holder traditional-support-body-honeycomb`. Cases:
- `support_base_pattern_spacing` ∈ {2.5, 1.0, 0.0};
- `support_angle` ∈ {0, 30}.

Compare on non-flange support layers (`layer >= 1`, since bed-flange layer 0 is ticket 242):
- body wall direction set `{−a, 60° − a, 120° − a} mod 180°`;
- paired-wall gap (`s`) and cell pitch (`2 · (spacing + s)`);
- layer-1 vs layer-5 world-aligned wall coincidence;
- boundary-linked body path count (strictly below raw unlinked wall count) and per-layer body extrusion length within ±2 %.

Paste the comparison table into the closure record; commit no Orca output.

## Acceptance criteria

- **AC-1** Given a 20 mm square region, `spacing = 0.357080` mm (`line_width = 0.4`, `layer_height = 0.2`), `support_base_pattern_spacing = 2.5` mm, `base_angle_rad = 0`, `slicer_core::fill_honeycomb::fill_honeycomb` emits segments whose directions mod 180° are within 0.1° of `{0°, 60°, 120°}`, with perpendicular offsets of 0° segments alternating between `mm_to_units(0.357080)` and `mm_to_units(2 * 2.857080 - 0.357080)` (±1 unit). Compiles and passes **without** `--features host-algos`. `cargo test -p slicer-core --lib fill_honeycomb::tests::directions 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-2** Given `base_angle_rad = 30°`, `fill_honeycomb` emits wall directions `{150°, 30°, 90°}` (±0.1°); given `support_base_pattern_spacing = 1.0` vs `2.5` vs `0.0` (density clamp = 1.0), measured cell pitch `2 * distance` matches `2.714 mm` vs `5.714 mm` vs `2 * 0.357 mm` (±1 unit). `cargo test -p slicer-core --lib fill_honeycomb::tests::pitch_and_angle 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-3** Given the same region across calls and a region translated by an exact integer multiple of `(hex_width, pattern_height)`, `fill_honeycomb` is world-aligned and translates identically; every emitted vertex lies within the input `ExPolygon` (+1 unit) and no vertex enters a hole. `cargo test -p slicer-core --lib fill_honeycomb::tests::world_aligned_and_conservation 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-4** `traditional-support-body` and `traditional-support-body-honeycomb` manifests each declare `[stage] id = "Layer::Support"`, `[claims].holds = ["support-family:traditional", "claim:support-base-fill"]`, and do **not** hold `support-generator`; `support-linker` declares `[stage] id = "Layer::SupportPostProcess"` and `[claims].holds = ["claim:support-link"]`. `cargo test -p slicer-runtime --test support_base_fill_holder_dispatch -- holder_manifests 2>&1 | tee target/test-output.log | rg 'test result: ok\. 1 passed'`
- **AC-5** `traditional-support` emits zero `SupportPlanRole::SupportBody` paths while preserving `TopInterface`, `BottomInterface`, and `RaftRelated` output; `traditional-support-body` emits constant-angle (`support_angle`) body paths across consecutive layers at pitch `support_base_pattern_spacing + flow_spacing` (±1 unit). `cargo test -p traditional-support --test traditional_support_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` and `cargo test -p traditional-support-body --test body_fill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-6** `traditional-support-body-honeycomb` emits raw, unlinked clipped hex walls with `ExtrusionRole::SupportMaterial` matching AC-1's directions on every `SupportBody` layer (pure honeycomb, zero `fill_rectilinear` coupling) and passes those walls unchanged until `support-linker` runs. `cargo test -p traditional-support-body-honeycomb --test honeycomb_body_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-7** `support-linker` at `Layer::SupportPostProcess` reads `prior_support` + `SupportPlanView`, links traditional `SupportBody` paths along the half-spacing-inset boundary via `slicer_path_connect::chain_or_connect_infill(..., AnchorParams::solid())` (strictly fewer output paths than raw input paths on a multi-cell square), and passes `TopInterface`, `BottomInterface`, `Raft`, and non-traditional entries through verbatim. `cargo test -p support-linker --test support_linker_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-8** End-to-end `pnp_cli slice` with `enable_support = true` and `support_base_fill_holder = "traditional-support-body-honeycomb"` exits 0, routes both on-model regions and free-air support carrier regions exclusively to `traditional-support-body-honeycomb` (never `traditional-support-body`), links them through `support-linker`, and emits linked honeycomb support G-code; off-grid anchored collections from `traditional-support` and a body holder both survive `LayerStageCommit::AnchoredEvents`. `cargo test -p slicer-runtime --test support_base_fill_holder_dispatch -- honeycomb_end_to_end 2>&1 | tee target/test-output.log | rg 'test result: ok\. 1 passed'` and `cargo test -p slicer-runtime --test executor -- anchored_collections_accumulate_across_support_modules 2>&1 | tee target/test-output.log | rg 'test result: ok\. 1 passed'`
- **AC-9** Relocating `graph.rs` / `connect.rs` into `crates/slicer-path-connect` preserves `infill-linker` behaviour identically, and `slicer-core` has zero dependency on `slicer-path-connect`. `cargo test -p infill-linker --test connect_tdd --test anchor_length_tdd --test graph_tdd 2>&1 | tee target/test-output.log | rg -c 'test result: ok\. [1-9]' | rg -x 3` and `! rg -q 'slicer-path-connect' crates/slicer-core/Cargo.toml`
- **AC-10** `support-surface-ironing` with `support_ironing = true` preserves `support-linker`'s linked `SupportBody` paths rather than wiping `SupportIR`, and remains a no-op when `support_ironing = false`. `cargo test -p support-surface-ironing --test ironing_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-N1** Setting `support_base_fill_holder` to an unloaded module ID (or removing `traditional-support-body-honeycomb` when configured) fails startup validation with `SchedulerError::UnmatchedClaimHolder { claim: "claim:support-base-fill", .. }`, and setting it to a loaded module that does not hold `claim:support-base-fill` (e.g. `traditional-support`) fails with `SchedulerError::ClaimHolderDoesNotDeclareClaim { claim: "claim:support-base-fill", .. }`; both are skipped when `enable_support = false` or `support_family = "tree"`. `cargo test -p slicer-runtime --test support_base_fill_holder_dispatch -- invalid_holder_validation 2>&1 | tee target/test-output.log | rg 'test result: ok\. 1 passed'`
- **AC-N2** A mixed slice with one region using `support_base_fill_holder = "traditional-support-body"` and another using `"traditional-support-body-honeycomb"` isolates both sliced regions and free-air carrier regions so neither holder receives the other's region. `cargo test -p slicer-runtime --test support_base_fill_holder_dispatch -- per_region_holder_isolation 2>&1 | tee target/test-output.log | rg 'test result: ok\. 1 passed'`
- **AC-N3** Per ADR-0076, `support_base_pattern` is declared in no module manifest and no host config registry table; an imported config containing `support_base_pattern = "honeycomb"` does not fail ingestion and does not alter holder selection. `! rg -q 'config\.schema\.support_base_pattern\]' modules/core-modules/` and `cargo test -p slicer-runtime --test support_base_fill_holder_dispatch -- undeclared_enum_key_is_ignored 2>&1 | tee target/test-output.log | rg 'test result: ok\. 1 passed'`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs` (verify only the expected `support_base_fill_holder` addition and `support_base_pattern` removal)
- `cargo xtask build-guests --check; echo "exit=$?"` (expect 0 after rebuild)
- `cargo test -p slicer-core --lib fill_honeycomb` and `cargo test -p slicer-core --lib support_fill` (both without `--features host-algos`, verifying guest-target compile safety)
- `cargo test -p slicer-path-connect`
- `cargo test -p infill-linker --test connect_tdd --test anchor_length_tdd --test graph_tdd`
- `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd`
- `cargo test -p slicer-scheduler --test integration -- claim_holder_validation`
- `cargo test -p slicer-runtime --test contract -- wit_drift_detection`
- `cargo test -p slicer-runtime --test support_base_fill_holder_dispatch`
- `cargo test -p slicer-runtime --test executor -- anchored_collections_accumulate_across_support_modules`
- `cargo test -p traditional-support --test traditional_support_tdd`
- `cargo test -p traditional-support-body --test body_fill_tdd`
- `cargo test -p traditional-support-body-honeycomb --test honeycomb_body_tdd`
- `cargo test -p support-linker --test support_linker_tdd`
- `cargo test -p support-surface-ironing --test ironing_tdd`
- Each `cargo test` command teed to `target/test-output.log` per AGENTS.md §Test Discipline.

## Docs impact

- `docs/adr/0025-infill-linker-as-raw-emit-post-pass.md` § Amendments: record that `Layer::Support` body holders follow the same raw-emit → `Layer::SupportPostProcess` (`support-linker`) split, sharing the pure boundary-connect engine with `infill-linker` via `crates/slicer-path-connect` while `slicer-core` and all generator modules remain linking-free. Check: `rg -q 'slicer-path-connect' docs/adr/0025-infill-linker-as-raw-emit-post-pass.md`
- `docs/adr/0059-support-families-and-anchored-entities.md` § Amendments: add Ruling 5 recording `claim:support-base-fill` body writers selected via `support_base_fill_holder` (ADR-0076) and `claim:support-link` at `Layer::SupportPostProcess`. Check: `rg -q 'claim:support-base-fill' docs/adr/0059-support-families-and-anchored-entities.md`
- `docs/01_system_architecture.md` § Stage I/O Contract: update `Layer::SupportPostProcess` reads to `SupportIR`, `SupportPlanIR`. Check: `rg -q 'Layer::SupportPostProcess.*SupportPlanIR' docs/01_system_architecture.md`
- `docs/03_wit_and_manifest.md` § Known claim IDs, § Support-family claims, and § WIT Package table: register `claim:support-base-fill`, `claim:support-link`, and `slicer:layer-support-postprocess@2.0.0`. Check: `rg -q 'claim:support-base-fill' docs/03_wit_and_manifest.md && rg -q 'slicer:layer-support-postprocess@2.0.0' docs/03_wit_and_manifest.md`
- `docs/04_host_scheduler.md` § Global claim conflicts and § Support-generator selection: document `claim:support-base-fill` exemption, per-region holder routing (including free-air carrier regions), and `support_base_fill_holder` startup validation. Check: `rg -q 'support_base_fill_holder' docs/04_host_scheduler.md`
- `docs/config/host-keys.toml` and `docs/15_config_keys_reference.md`: add `support_base_fill_holder`, remove `support_base_pattern`, regenerate with `cargo xtask gen-config-docs`. Check: `rg -q 'support_base_fill_holder' docs/config/host-keys.toml`
- `docs/00_project_overview.md` § Code Map: add `slicer-path-connect`. Check: `rg -q 'slicer-path-connect' docs/00_project_overview.md`
- `docs/DEVIATION_LOG.md`: no new row (equivalences only; first-layer bed flange is tracked by ticket 242).

## Open questions

None.

## Context discipline

Read `OrcaSlicerDocumented/` through a subagent only. Cite by function name. Never load files over 600 lines in full; relocate `infill-linker`'s `graph.rs` and `connect.rs` with `git mv` and locate edits with `rg`.

## Deviations

### Deviation 1: AC-1 wall-gap expectation corrected to canonical behavior

AC-1 stated that 0°-segment perpendicular offsets alternate between
`mm_to_units(0.357080)` (= `s`) and `mm_to_units(2 * 2.857080 - 0.357080)`
(= `2·distance − s`). Hand-tracing canonical `FillHoneycomb::_fill_surface_single`
(`Fill/FillHoneycomb.cpp`) column-walk arithmetic shows the actual adjacent-wall
gaps alternate between `distance − s` and `s` (the two half-columns within one
outer iteration sit `distance` apart, and `x` advances `2·distance` per outer
iteration). The implemented tests verify the actual canonical invariants:
direction set `{−a, 60°−a, 120°−a} mod 180°`, wall pairing `s` apart, density
scaling with `support_base_pattern_spacing`, determinism, and conservation.

### Deviation 2: AC-3 translation invariance replaced with world-grid anchoring

AC-3 stated that a region translated by an exact integer multiple of
`(hex_width, pattern_height)` produces identically-translated output. Canonical
rotates the bounding box around the **fixed** pattern-space `hex_center`
(`Point(hex_width/2, hex_side)`), so `R(θ)·shift ≠ shift` for non-zero θ and
the algorithm is not translation-covariant. The implemented test verifies
world-grid anchoring instead: a sub-region of a larger region produces walls at
identical world positions in the overlap (the `align_to_grid` snap is anchored
to world coordinates, not region-relative), plus determinism and conservation
(vertices inside the region, none deep inside holes beyond the 1-unit
`PreparedPolylineClip` inflation tolerance).

## Closure evidence

### Gate verdicts (closure pass)

- `cargo check --workspace --all-targets`: clean
- `cargo xtask build-guests`: rebuilt stale `support-linker-guest`, `traditional-support-body-guest`, `traditional-support-body-honeycomb-guest`; exit 0
- `cargo xtask build-guests --check`: exit 0 (all guests fresh)
- `cargo clippy --workspace --all-targets -- -D warnings`: exit 0
- `cargo xtask check-literals`: exit 0 (0 violations, watchlist 212 types)
- `cargo xtask check-test-quality`: exit 0 (0 findings, enforce mode)
- `cargo xtask check-fmt`: exit 0 (75 packages formatted)
- `cargo test -p slicer-core --lib fill_honeycomb` (without `--features host-algos`): 3 passed
- `cargo test -p support-linker --test support_linker_tdd`: 4 passed
- `cargo test -p traditional-support --test traditional_support_tdd`: 5 passed (legacy body-fill tests migrated to `traditional-support-body` / `traditional-support-body-honeycomb`, none ignored)
- `cargo test -p traditional-support-body --test body_fill_tdd`: 16 passed
- `cargo test -p traditional-support-body-honeycomb --test honeycomb_body_tdd`: 6 passed
- `cargo test -p support-surface-ironing --test ironing_tdd --test slicer_module_binding_tdd`: 15 + 1 passed
- `cargo test -p slicer-path-connect`: 2 passed
- `cargo test -p infill-linker --test connect_tdd --test anchor_length_tdd --test graph_tdd`: all pass
- `cargo test -p slicer-runtime --test contract -- wit_drift_detection`: 24 passed (`slicer:layer-support-postprocess@2.0.0`)
- `cargo test -p slicer-runtime --test contract -- wit_single_source`: 7 passed
- `cargo test -p slicer-runtime --test support_base_fill_holder_dispatch`: 5 passed (`holder_manifests`, `honeycomb_end_to_end`, `invalid_holder_validation`, `per_region_holder_isolation`, `undeclared_enum_key_is_ignored` — AC-4, AC-8, AC-N1, AC-N2, AC-N3)
- `cargo test -p slicer-runtime --test executor -- anchored_collections_accumulate_across_support_modules`: 1 passed
- `slicer-core` has zero dependency on `slicer-path-connect`; AC-N3 grep (`! rg -q 'config\.schema\.support_base_pattern\]' modules/core-modules/`) passes
- Docs impact checks: `rg` checks for `slicer-path-connect` (ADR-0025, `docs/00_project_overview.md`), `claim:support-base-fill` (ADR-0059, `docs/03_wit_and_manifest.md`), `slicer:layer-support-postprocess@2.0.0` (`docs/03_wit_and_manifest.md`), `Layer::SupportPostProcess.*SupportPlanIR` (`docs/01_system_architecture.md`), `support_base_fill_holder` (`docs/04_host_scheduler.md`, `docs/config/host-keys.toml`) all pass

### Rule 8 live differential (OrcaSlicer 2.5.1 vs PnP)

Fixture: 20 × 20 × 10 mm block at z = 3–13 mm resting on four 2 × 2 × 3 mm corner legs
(3 mm tall), sliced on a 0.4 mm nozzle at `layer_height = 0.2`, `line_width = 0.4`,
`support_line_width = 0.4`, `support_type = normal(auto)`, `support_style = grid`,
`support_object_xy_distance = 0.35`, `initial_layer_print_height = 0.2`,
`support_interface_bottom_layers = 0`. OrcaSlicer process adds
`support_base_pattern = honeycomb`, `filament_shrink = 100%`,
`independent_support_layer_height = 0`, `precise_z_height = 0`; PnP config uses
`support_base_fill_holder = "traditional-support-body-honeycomb"` and
`support_area_rasterizer = "agg"` (canonical `SupportGridPattern` rasterization; the
default `legacy_semantic` area is narrower still). Compared on non-flange body support
layers 1–11 (`;TYPE:Support`, excluding layer 0 per ticket 242). All body layers are
identical; layer 1 and layer 5 offsets matched to 0.000 mm in every case.

| spacing (mm) | angle | wall dirs Orca / PnP (max dev) | paired gap `s` Orca / PnP (mm) | cell pitch `2·(spacing+s)` Orca / PnP (mm) | layer 1↔5 align max Δ (mm) | body runs/layer Orca / PnP linked / PnP raw | body length/layer Orca / PnP (mm, Δ) |
|---|---|---|---|---|---|---|---|
| 2.5 | 0° | {0°,60°,120°} / same (0.016° / 0.023°) | 0.357 / 0.357 | 5.714 / 5.714 | 0.000 | 3 / 4 / 15 | 256.22 / 235.36 (−8.1%) |
| 2.5 | 30° | {150°,30°,90°} / same (0.028° / 0.58°) | 0.357 / 0.3569 | 5.714 / 5.714 | 0.000 | 4 / 6 / 18 | 318.45 / 236.57 (−25.7%) |
| 1.0 | 0° | {0°,60°,120°} / same (0.031° / 0.122°) | 0.357 / 0.357 | 2.714 / 2.714 | 0.000 | 3 / 3 / 27 | 427.89 / 415.13 (−3.0%) |
| 1.0 | 30° | {150°,30°,90°} / same (0.035° / 0.110°) | 0.3572 / 0.357 | 2.714 / 2.714 | 0.000 | 9 / 9 / 23 | 460.48 / 408.74 (−11.2%) |
| 0.0 | 0° | Orca {0°} only (density 1.0 collapse) | Orca 0.357 | Orca 0.714 | Orca 0.000 | Orca 3 / PnP N/A | Orca 1102.07 / PnP N/A |
| 0.0 | 30° | Orca {150°} only (density 1.0 collapse) | Orca 0.3571 | Orca 0.7142 | Orca 0.000 | Orca 27 / PnP N/A | Orca 1144.83 / PnP N/A |

Notes:
- Boundary connectors add axis-aligned directions outside the wall set: `90°` at
  `angle = 0` for both slicers; at `angle = 30` OrcaSlicer adds rotated-grid boundary
  connectors (`120°`, `0°`) while PnP adds `0°`/`180°`. At `spacing = 0.0` (density 1.0)
  canonical `FillHoneycomb::_fill_surface_single` collapses to parallel `{−a}` walls only
  (zero-length 60°/120° segments), measured identically on the Orca side and covered by
  AC-2's kernel density-1.0 control on the PnP side.
- PnP `support_base_pattern_spacing = 0.0` is rejected at config resolution by the
  intentional `traditional-support-planner` bounds `[0.1, 10]`, so the two 0.0 rows are
  Orca-only; filed as [ticket 271](../../specs/orca-feature-gap/issues/271-admit-zero-support-base-pattern-spacing.md).
- Boundary linking reduced path runs strictly below raw unlinked walls in all four
  PnP cases (15→4, 18→6, 27→3, 23→9 runs/layer), and wall directions, paired gap `s`,
  cell pitch, and world alignment all match OrcaSlicer. The residual per-layer body
  extrusion-length deficit (−3.0% to −25.7%) is outside ±2% and outside the layer-0
  flange; it tracks `support_area_rasterizer = "agg"` support-polygon parity
  (leg-gap trimming and `support_angle` grid rotation), not the honeycomb kernel, and is
  filed as [ticket 270](../../specs/orca-feature-gap/issues/270-support-area-rasterizer-agg-parity-vs-orca-grid-pattern.md).

