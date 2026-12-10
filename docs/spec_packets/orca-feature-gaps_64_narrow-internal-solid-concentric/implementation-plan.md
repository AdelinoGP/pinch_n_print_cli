# Implementation Plan: narrow-internal-solid-concentric

**Ordering.** Steps 1–3 are independent of packet `orca-feature-gaps_12_infill-pattern-holder-mapping`. Step 5 needs packet 12 implemented (`claim:internal-solid-fill`, the `should_emit(InternalSolidInfill)` arm, `monotonic-infill`, `fill_lines`). Re-derive those names from the tree before Step 5. Step 5 also needs packet 12's native `MeshSource`: D4's seam origin is the object XY bbox centre from `slicer_sdk::host::object_bounds`, and without `NativeMeshSource` that call returns `HostUnavailable` under native dispatch and the holders fail fatally.

**Test discipline.**
- **Logging.** Every `cargo test` tees to `target/test-output.log`, and every narrow command ends in `rg 'test result: ok\. [1-9]'`.
- **Expected values.** Hand-derive them from the cited canonical function. Each test comment names that function (file + function, no line numbers).
- **Quality gate.** Tests comply with `docs/22_test_quality.md`: no self-referential oracle and no success-only assertion. Each geometric AC bounds the plausible wrong implementation from both sides.
- **Literals.** Test literals of watched structs (`InfillRegion`, `LinesParams`, `ArachneParams`) use `..` or an `// exhaustive:` waiver. Production literals stay exhaustive.

**Porting.** Read the oracle files in the spec's OrcaSlicer references, through a subagent, before porting. Every new ported file carries the `docs/ORCASLICER_ATTRIBUTION.md` header.

## Step 1: `slicer_core` kernels (ungated)

- Objective: port the split, the vibration filter, `chain_points`, `thick_polyline_to_extrusion_paths_2`, `clip_end` and `to_thick_polyline` as pure geometry that every guest can compile.
- `chain_points` and the three `variable_width` primitives are shared with packet 14 (tolerance 0.05 mm, width `w̄ + h(1 − π/4)`, `clip_end` in millimetres). Whichever of packets 14 and 64 lands first creates each one; the other consumes it unchanged — no signature, field or arithmetic divergence. Do not fork the kernels.
- Surface:
  - **New `crates/slicer-core/src/narrow_solid.rs`.**
    - `SplitBranch`, `NarrowSplit`, `split_solid_surface` and `raw_emitter_clip_domain` (spec D2, D3).
    - Private ports of `filter_vibrating_extrusions` and `LineNode` (`can_line_note_be_removed`, `propagate_line_node_remove`), and the `TracedPoly` reconstruction.
    - A private sorted line/edge intersection and point-in-ExPolygon helper in place of `AABBTreeLines::LinesDistancer`.
    - Use `slicer_core::polygon_ops::{offset2_ex, opening, offset_with_miter_limit, union_ex, intersection_ex, difference_ex}` with `OffsetJoinType::Miter`. The miter limit matches canonical's `DefaultMiterLimit` (packet 63 D4 uses `3.0`).
  - **New `crates/slicer-core/src/shortest_path.rs`.** `chain_points` ports `chain_points` (`ShortestPath.cpp`) with `start_near = None`.
  - **New `crates/slicer-core/src/variable_width.rs`.** Three primitives, all shared with packet 14 (create-if-absent / consume-unchanged):
    - `thick_polyline_to_extrusion_paths_2` ports the function of the same name (`VariableWidth.cpp`):
      - per-vertex widths in, so a line's `a_width` / `b_width` are consecutive vertex widths;
      - the `ceil(Δ/tol)` sub-line split, the `max(|max_w − b_w|, |min_w − b_w|) ≤ tol` grouping, and the `SCALED_EPSILON` skip;
      - constant point width `flow_to_width(w̄, h)` per group.
    - `clip_end(thick: &mut ThickPolyline, distance_mm: f64)` ports `Polyline::clip_end` (`Polyline.cpp`) onto the per-point-width `ThickPolyline`. **The argument is millimetres** and the function converts once inside with `mm_to_units` (`crates/slicer-ir/src/slice_ir.rs`); no caller passes port units. `distance_mm <= 0.0` clips nothing. The inserted terminal point takes the width of the retained point it was clipped toward (canonical leaves `width` untouched; this is the port's stated choice for the per-point model, and it only affects the final width group).
    - `to_thick_polyline(line: &ExtrusionLine) -> ThickPolyline` ports `Arachne::to_thick_polyline` (`Arachne/utils/ExtrusionLine.hpp`): one output point and one width per junction.
  - **`crates/slicer-core/src/lib.rs`.** Add three `pub mod` lines, **not** under `#[cfg(feature = "host-algos")]`.
- New contract:
  ```rust
  pub enum SplitBranch { GeometricCore, LineBased { line_direction_rad: f64 } }
  pub struct NarrowSplit { pub normal: Vec<ExPolygon>, pub narrow: Vec<ExPolygon> }
  pub fn split_solid_surface(expolygons: &[ExPolygon], spacing_mm: f64, branch: SplitBranch) -> NarrowSplit;
  pub fn raw_emitter_clip_domain(split: &NarrowSplit, spacing_mm: f64) -> Vec<ExPolygon>;
  pub fn chain_points(points: &[Point2], start_near: Option<Point2>) -> Vec<usize>;
  pub fn thick_polyline_to_extrusion_paths_2(thick: &ThickPolyline, role: ExtrusionRole, layer_height_mm: f32, z: f32, tolerance_mm: f32) -> Vec<ExtrusionPath3D>;
  pub fn clip_end(thick: &mut ThickPolyline, distance_mm: f64);
  pub fn to_thick_polyline(line: &ExtrusionLine) -> ThickPolyline;
  ```
  `line_direction_rad` is the world direction of the holder's scan lines on this layer. `split_solid_surface` returns `narrow` empty and `normal == union_ex(expolygons)` when nothing is narrow.
- **Verify the feature gate before trusting the run.**
  1. The new test file must not carry `#![cfg(feature`.
  2. No `required-features` entry may be added for it.
  3. Confirm with `rg -n 'narrow_solid_split_tdd' crates/slicer-core/Cargo.toml`, which must print nothing.
- Verify:
  - New `crates/slicer-core/tests/narrow_solid_split_tdd.rs` (auto-discovered) covers AC-1, AC-2 and AC-3.
  - `variable_width.rs`'s `mod tests` covers the grouping/split rule, `clip_end` (a 3-point polyline clipped by half of its last segment ends at the midpoint with the retained point's width; clipping past the first point leaves fewer than 2 points; `distance_mm = 0.0` is a no-op) and `to_thick_polyline` (a 3-junction `ExtrusionLine` gives 3 points with the junction widths in order).
  - `narrow_solid.rs`'s `mod tests` covers `filter_vibrating_extrusions` with **exact counts** on hand-built section lists (an all-long set → 0 removed; a run of 5 short sections → all 5 removed), which is AC-2's `φ = 0` arm made checkable.
  - `shortest_path.rs`'s `mod tests` covers `chain_points` order on a hand-built point set (`start_near = None`).
  - `cargo test -p slicer-core --test narrow_solid_split_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-core --lib -- variable_width shortest_path narrow_solid 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- Done when: AC-1–AC-3 are green, `cargo check -p slicer-core --target wasm32-unknown-unknown` compiles the three modules, and `cargo xtask build-guests --check` reports the expected staleness (exit 1) until Step 6 rebuilds.

## Step 2: `slicer_sdk::concentric_internal`

- Objective: port `FillConcentricInternal::fill_surface_extrusion` per narrow ExPolygon over the Arachne host service (spec D4).
- Surface:
  - New `crates/slicer-sdk/src/concentric_internal.rs`, with a `pub mod` line in `crates/slicer-sdk/src/lib.rs`.
  - `concentric_arachne_params` is the **single** realization of the D4 table, written out field by field with canonical citations. `fill_concentric_internal` builds through it and must not restate the table. **Create-if-absent / consume-unchanged:** packet 14's `concentric-infill` declares the same function; whichever packet lands first creates it, the other extracts it from the inline call site without changing any field and calls it. Packet 14's field-by-field comparison AC is the guard. `fill_concentric_internal` passes `wall_transition_length_mm = 0.4`; packet 14 passes `1.0·nozzle`.
  - It then calls `slicer_sdk::host::generate_arachne_walls(&[narrow], &params)` and takes the first tuple element (`getToolPaths()`, not `inner_contour`).
  - Then the ExtrusionLine-to-thick-polyline conversion through `slicer_core::variable_width::to_thick_polyline`, rotation to the vertex nearest `params.seam_origin` (canonical `last_pos`, never updated; the fill performs **no** host read), `slicer_core::variable_width::clip_end(&mut thick, params.loop_clipping_mm)`, validity drop (`< 2` points), `chain_points` reorder, and `thick_polyline_to_extrusion_paths_2` with tolerance `0.05` mm.
  - **The seam origin is an argument, not a host call.** `params.seam_origin` is the object's XY bbox centre in world millimetres, computed by the holder from `slicer_sdk::host::object_bounds` (spec D4: canonical `last_pos = (0,0)` is that point because `Print.hpp`'s `trafo_centered()` slices every object in a frame pretranslated by `-m_center_offset`). `fill_concentric_internal` must not call `object_bounds` itself, and must not default the origin to `(0,0)`.
  - **Verify two facts before porting.** Confirm whether the port's Arachne junction `width` is spacing-domain (`crates/slicer-core/src/arachne/pipeline.rs`, `generate_toolpaths`). Confirm `WallSequence::InnerOuter` (the D4 table value) reproduces canonical `getToolPaths()` order; `min_width` needs no confirmation because `remove_small_lines` ignores it (spec D4 marks the field inert). Record both in code comments.
- New contract:
  ```rust
  pub struct ConcentricInternalParams { pub spacing_mm: f64, pub layer_height_mm: f64, pub nozzle_diameter_mm: f64, pub loop_clipping_mm: f64, pub seam_origin: Point2, pub z: f32 }
  pub fn concentric_arachne_params(min_spacing_mm: f64, nozzle_mm: f64, layer_height_mm: f64, loops_count: u32, wall_transition_length_mm: f64) -> slicer_sdk::host::ArachneParams;
  pub fn fill_concentric_internal(narrow: &ExPolygon, params: &ConcentricInternalParams) -> Result<Vec<ExtrusionPath3D>, String>;
  ```
  The returned paths carry `role = InternalSolidInfill` and `order_lock = None`. The caller assigns one tag per call (spec D4). `seam_origin` is a field, not a host read: the caller resolves it once per object with `slicer_sdk::host::object_bounds` and maps `HostUnavailable` to `ModuleError::fatal(ERR_OBJECT_BOUNDS_UNAVAILABLE, …)` (spec D4, AC-N3).
- Verify:
  - New `crates/slicer-sdk/tests/concentric_internal_tdd.rs` (auto-discovered; slicer-sdk's self dev-dependency enables `host-algos` natively) covers AC-4 and AC-5. Every test declares the seam origin as a literal and installs no host: the fill never reads `object_bounds`, so a test that needed `MockHost` would be a bug.
  - `cargo test -p slicer-sdk --test concentric_internal_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- Done when: AC-4 and AC-5 are green, including the object-bbox seam-start (non-zero world offset, distinct from the bed origin and from the strip's own bbox centre), double-conversion and `nozzle_diameter` falsifiers.

## Step 3: the narrow-polygon channel (IR, WIT, SDK, macro, host, both legs)

- Objective: carry each holder's narrow polygons from `Layer::Infill` to `Layer::InfillPostProcess` (spec D6).
- Surface:
  - `crates/slicer-ir/src/slice_ir.rs`:
    - `InfillRegion` gains `#[serde(default)] pub narrow_internal_solid_fill: Vec<ExPolygon>`;
    - `CURRENT_INFILL_IR_SCHEMA_VERSION` gets a minor bump, with a doc comment naming the field.
  - `crates/slicer-schema/wit/deps/ir-types.wit`:
    - `infill-output-builder` gains `push-narrow-internal-solid-fill: func(polygons: list<ex-polygon>) -> result<_, string>`;
    - `prior-infill-region` gains `narrow-internal-solid-fill: list<ex-polygon>`;
    - the package line becomes `package slicer:ir-handles@2.0.0;` (spec D6: a record field addition is a breaking shared-type change, so ADR-0045 majors it).
    - In the same step: `crates/slicer-schema/wit/deps/layer-infill-postprocess/layer-infill-postprocess.wit` majors to `package slicer:layer-infill-postprocess@2.0.0;` (its exported `run` parameter carries the changed record); every `use` / `import slicer:ir-handles/ir-handles@1.0.0` line under `crates/slicer-schema/wit/deps/**` moves to `@2.0.0` (`rg -l 'ir-handles@1\.0\.0' crates/slicer-schema/wit` re-derives the importer list; do not trust a frozen count); `crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit`'s `include slicer:layer-infill-postprocess/infill-postprocess-module@1.0.0;` becomes `…@2.0.0;` while its own `package slicer:layer-preparation@1.0.0;` line is untouched (spec D6: ADR-0045 majors only the package that changed, and no guest export name is qualified by `layer-preparation`'s version); `crates/slicer-schema/src/lib.rs`'s `Layer::InfillPostProcess` `wit_package` becomes `slicer:layer-infill-postprocess@2.0.0`; every `"slicer:ir-handles/ir-handles@1.0.0"` key in the `bindgen!` `with:` maps of `crates/slicer-wasm-host/src/host.rs`, `crates/slicer-wasm-host/src/preparation_bindings.rs` and `crates/slicer-wasm-host/tests/contract/preparation_pilot_host.rs` becomes `slicer:ir-handles/ir-handles@2.0.0` (`rg -n 'ir-handles@1\.0\.0' crates/slicer-wasm-host/src crates/slicer-wasm-host/tests/contract/preparation_pilot_host.rs` re-derives the sites; every listed file must end with none); `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` pins both versions. `crates/slicer-macros/src/lib.rs` derives the nested dep package name from the `package` line, so only its comments that spell `ir-handles@1.0.0` need touching (re-grep; no hardcoded selector). `layer-infill` stays at its current `@2.0.0`: the changed package is `slicer:ir-handles` (the resource's declaration and its `with:` selector), while `layer-infill`'s own `run` signature still names only `own<infill-output-builder>` and the same records. Do not restate this as "additive"; it is ADR-0045's "majors only the package that changed", and `layer-infill`'s own `1.0.0 → 2.0.0` move (packet `layer-module-preparation_01`) is the precedent.
  - `crates/slicer-sdk/src/builders.rs` `InfillOutputBuilder`:
    - `push_narrow_internal_solid_fill`, with fields `narrow_internal_solid_fill` and `narrow_internal_solid_fill_origins` (mirroring `raft_fill` / `raft_fill_origins`);
    - a `#[doc(hidden)]` getter;
    - update `new()`.
    - Also `crates/slicer-sdk/src/test_support/capture.rs` (`InfillOutputCapture` mirrors the builder; add the polygon bucket and its accessor) and any `InfillRegion` fixture helper in `crates/slicer-sdk/src/test_support/fixtures.rs` (there is no `InfillRegion` literal there today; grep at implementation time).
  - `crates/slicer-wasm-host/src/marshal/accumulators.rs` `InfillOutputCollected`: add `narrow_internal_solid_fill: Vec<Vec<ExPolygon>>` and its parallel origins list, beside `raft_fill` / `raft_fill_origins`. This is the container the host builder pushes into; missing it compiles the builder against nothing.
  - `crates/slicer-macros/src/lib.rs`:
    - the guest drain that forwards builder content (beside the `raft_fill` forwarding);
    - the `PriorInfillRegion` → `slicer_ir::InfillRegion` conversion.
  - `crates/slicer-wasm-host/src/host.rs`: the host builder resource gains `push_narrow_internal_solid_fill` beside `push_raft_fill`, and the `PriorInfillRegion` construction site.
  - `crates/slicer-wasm-host/src/marshal/out.rs`: `convert_infill_output` routes the polygons to the origin's `InfillRegion`, minting the region if absent, and the `prior-infill-region` builder carries the field.
  - `crates/slicer-wasm-host/src/marshal/native.rs`: the native response to `InfillIR` path does the same.
  - `crates/slicer-wasm-host/src/dispatch.rs` `deconstruct_layer_ctx` and `marshal/native.rs` `commit_native_layer_response`: the emptiness predicates count the new field.
  - `crates/slicer-runtime/src/layer_executor.rs` `merge_infill_ir`: extend the field.
- Fallout:
  - **Production `InfillRegion { … }` literals** gain the field. Re-derive the list at implementation time with `rg -n 'InfillRegion \{' --type rust` across `crates/` and `modules/`; do not rely on a count.
  - **Test literals:** add `..` or an `// exhaustive:` waiver, then run `cargo xtask check-literals`.
  - **Tests pinning WIT shape or version:**
    - `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` (both package versions and the `prior-infill-region` import);
    - `crates/slicer-runtime/tests/contract/infill_postprocess_contract_tdd.rs`;
    - `crates/slicer-runtime/tests/contract/dispatch_infill_output_tdd.rs` (the infill-output builder dispatch cases; its `InfillRegion` literals and builder expectations);
    - `crates/slicer-wasm-host/tests/contract/infill_postprocess_empty_commit_tdd.rs` (its emptiness cases).
  - **Stage/package pins:** `crates/slicer-schema/src/lib.rs` (`wit_package`), `crates/slicer-wasm-host/src/host.rs` (`with:` selectors), `crates/slicer-schema/wit/README.md`, `docs/03_wit_and_manifest.md`, `docs/11_operational_governance_and_acceptance_gate.md` (spec D6, AC-13).
  - **Dragon-curve WIT snapshot.** `crates/slicer-schema/tests/dragon_curve_wit_snapshot_tdd.rs` compares the vendored copies byte for byte (`dragon_curve_vendored_wit_matches_canonical` for the dep files and `dragon_curve_world_matches_canonical` for the world file). Copy canonical `crates/slicer-schema/wit/deps/{ir-types.wit,common.wit,support-queries/support-queries.wit}` into `modules/community-modules/dragon-curve/wit/deps/{ir-types/ir-types.wit,common/common.wit,support-queries/support-queries.wit}`, and copy canonical `crates/slicer-schema/wit/deps/layer-infill/layer-infill.wit` over `modules/community-modules/dragon-curve/wit/layer-infill.wit` (it carries the `ir-handles@2.0.0` import after the bump). **Then rebuild `dragon-curve.wasm` with `make` in that directory.** The required toolchain is installed on this machine and is the Makefile's own pin: `moon 0.1.20260807 (4da23f8)` / `moonc v0.10.7`, `wit-bindgen-cli 0.60.0`, `wasm-tools 1.250.0` (verified with `moon --version`, `wit-bindgen --version`, `wasm-tools --version`). A refreshed text snapshot with an un-rebuilt artifact is not closure: the artifact embeds its WIT world, and `build-guests` does not cover this module (its walk is `modules/core-modules` and `crates/slicer-wasm-host/test-guests`), so nothing else will catch the stale binary.
  - **Docs:** `docs/02_ir_schemas.md` states the InfillIR schema version literally on its "Current schema_version:" line; update that line and its "Prior versions:" tail in Step 6, and assert the new literal (spec Docs impact), not just the field name.
- Verify:
  - New `crates/slicer-wasm-host/tests/contract/infill_narrow_internal_solid_channel_tdd.rs` covers AC-10. Register `mod infill_narrow_internal_solid_channel_tdd;` in `crates/slicer-wasm-host/tests/contract/main.rs`, because the binary is aggregated and an unregistered file compiles to zero tests. Model it on `infill_postprocess_empty_commit_tdd.rs`.
  - `cargo test -p slicer-wasm-host --test contract infill_narrow_internal_solid_channel 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-wasm-host --test contract 2>&1 | tee target/test-output.log`
  - AC-13: `cargo test -p slicer-runtime --test contract -- wit_drift_detection 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`, plus every `rg` version check in AC-13 (including the `layer-preparation.wit` include pin and the two `! rg -q …@1.0.0` sweeps).
  - `cargo test -p slicer-schema --test dragon_curve_wit_snapshot_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo check --workspace --all-targets`
- Done when: AC-10 and AC-13 are green, the version pins agree across WIT, the stage table, the `layer-preparation` include and the host selectors and the drift test, `dragon-curve.wasm` is rebuilt from the refreshed snapshot, and the existing infill contract suites are green.

## Step 4: `infill-linker` re-emits the bucket

- Objective: honour ADR-0028's full re-emit contract for the new bucket (spec D6).
- Surface:
  - `modules/core-modules/infill-linker/src/lib.rs` and/or `src/orchestrate.rs`, wherever regions are re-emitted through `begin_region`.
  - For each prior region with a non-empty `narrow_internal_solid_fill`, call `begin_region` with its full identity and then `push_narrow_internal_solid_fill(prior.narrow_internal_solid_fill.clone())`, once per region. This applies even when the region's paths were moved to a `majority_owner`.
  - Locked-path passthrough and the ADR-0063 carve are unchanged.
- Verify:
  - New `modules/core-modules/infill-linker/tests/narrow_internal_solid_passthrough_tdd.rs` (standalone; precedent `ironing_passthrough_tdd.rs`) covers the first half of AC-11.
  - `cargo test -p infill-linker --test narrow_internal_solid_passthrough_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p infill-linker 2>&1 | tee target/test-output.log`
- Done when: the bucket round-trips verbatim and every pre-existing linker test is green.

## Step 5: holders, keys and padding

- Objective: wire the split, the concentric fill and the channel into the three internal-solid holders, with the keys (spec D2–D5).
- Surface:
  - **Manifests** `modules/core-modules/{rectilinear-infill,gyroid-infill,monotonic-infill}/*.toml`:
    - identical `[config.schema.detect_narrow_internal_solid_infill]` tables (`bool`, `default = true`, `denied_scopes = ["tool"]`, `display`, `group = "Strength"`);
    - identical `[config.schema.seam_gap]` tables (`float_or_percent`, `base_key = "nozzle_diameter"`, `default = "10%"`, `min = 0.0`, no `max`, `denied_scopes = ["tool"]`; canonical `PrintConfigDef::init_fff_params` sets `def->min = 0` on this `coFloatOrPercent` and no `def->max`). Canonical declares `seam_gap` in `PrintRegionConfig`; it is statable at object/layer/modifier/paint scopes, never at `tool`. Packet 14 declares the identical table — same fields, same `min = 0.0` — so whichever lands first creates it and the other adds nothing (spec Open questions);
    - a `nozzle_diameter` table copied exactly from `modules/core-modules/wave-overhangs/wave-overhangs.toml`, without `default` if it is a `HOST_RUNTIME_KEYS` row by then. Skip it where a manifest already declares an identical one.
  - **Module code**, in each holder's `run_infill`:
    1. Build `G` from the sources packet 12 gates on `should_emit(InternalSolidInfill)` (spec D2).
    2. Read the key from the region's config view, falling back to the module `ConfigView`. Compute `s` and the branch: `rectilinear-infill` uses `LineBased` with the world direction of the scan lines it emits on that layer (`base_angle` and its own alternation, ticket 250); `monotonic-infill` uses `LineBased` with `deg2rad(solid_infill_direction) + layer_angle`; `gyroid-infill` uses `GeometricCore`.
    3. If the key is `false`, or `narrow` is empty, take today's emission path unchanged.
    4. Otherwise emit the pattern over `normal`. `monotonic-infill` passes it to `fill_lines`; rectilinear and gyroid clip their output to `raw_emitter_clip_domain`.
    5. Resolve the seam origin **once per object, and only after step 3's early return** (a region with no narrow area keeps today's behaviour and gains no new host read): `let bounds = slicer_sdk::host::object_bounds(region.object_id()).map_err(|e| ModuleError::fatal(ERR_OBJECT_BOUNDS_UNAVAILABLE, e.to_string()))?;` then `let seam_origin = Point2::from_mm((bounds.min.x + bounds.max.x) * 0.5, (bounds.min.y + bounds.max.y) * 0.5);` (`BoundingBox3`/`Point3` are millimetres). `HostUnavailable` is fatal (spec D4, AC-N3); never fall back to the region bbox, the fill bbox or `(0,0)`.
    6. Then, per narrow ExPolygon, call `fill_concentric_internal`, passing `seam_origin` and `loop_clipping_mm` from `seam_gap` in `ConcentricInternalParams`. Assign one `OrderLockAllocator` tag from the invocation's single allocator, and `push_solid_path` each path.
    7. Finally call `push_narrow_internal_solid_fill(split.narrow)`.

    **Each holder adds two module-local error codes.** None of the three holds a module-local `ModuleError` code today (neither `rectilinear-infill` nor `gyroid-infill` calls `ModuleError::fatal`, and `monotonic-infill` does not exist yet — packet 12 creates it), so each declares `const ERR_NEGATIVE_SPACING: u32 = 1;` (the `modules/core-modules/arachne-perimeters/src/lib.rs` precedent, same name and same `line_width_to_spacing` mapping) and `const ERR_OBJECT_BOUNDS_UNAVAILABLE: u32 = 2;` (the name packet 12 uses). Both are `ModuleError::fatal`, never non-fatal: a non-fatal error is committed as a degraded success that drops the layer's fill.

    **Spacing.** `let s = slicer_core::flow::line_width_to_spacing(width_f32, height_f32).map_err(|e| ModuleError::fatal(ERR_NEGATIVE_SPACING, e.to_string()))? as f64;` where `width_f32` is `resolve_role_width(InternalSolidInfill, …)` and `height_f32` is `effective_layer_height` (spec D5). A non-positive spacing aborts the slice; do not clamp or fall back to the raw width.

    **Fatal reads.** Read `seam_gap` and `nozzle_diameter` with `require_*`. Reject a raw percent `seam_gap` (`Percent`, `FloatOrPercent { is_percent: true }`, or a `String` ending in `%`) as fatal (AC-N2); `require_float` accepts the string form by stripping `%`, so the check must happen on the raw `ConfigValue` before the typed read. `detect_narrow_internal_solid_infill` is read with `require_bool`, which is fatal on a non-bool (AC-N2).
  - **`crates/slicer-gcode/src/serialize.rs`:** delete `("seam_gap", "10%")` from `ORCA_CONFIG_PADDING`. The CONFIG_BLOCK line moves from the padding percent twin to the resolved absolute millimetres (`; seam_gap = 0.04` at `nozzle_diameter = 0.4`), which is an intended spelling/value change (spec D5, N8). If `CONFIG_BLOCK_ACCEPTED_TARGET` margin arithmetic in that file's doc comments cites a count, re-derive it. The e2e canary measures accepted pairs.
- Fallout:
  - **Manifest and schema pins.** Tests that pin a holder manifest's key set or count, e.g. `config_schema` tests under each module's `tests/`. Grep `rg -n 'thick_internal_bridges|config_schema' modules/core-modules/{rectilinear,gyroid,monotonic}-infill/tests`.
  - **Registry census.** `crates/slicer-config/tests/registry_census_tdd.rs`: **no edit.** It pins `HOST_RUNTIME_KEYS.len() == 56` only; the two new keys are manifest-declared, not host-runtime rows, so neither the count nor any other assertion in that file moves.
  - **Generated doc.** `docs/15_config_keys_reference.md`, regenerated in Step 6.
  - **Baselines.** Integrated parity baselines covering internal-solid slivers move (spec D8). Re-record them with provenance (`git rev-parse HEAD`, uncommitted changes, profile/features, `CARGO_TARGET_DIR`), per README gotcha 9.
- Verify:
  - New `tests/narrow_internal_solid_tdd.rs` in each of the three holders (standalone) covers AC-6, AC-7 (gyroid), AC-8 (all three), AC-N1 and AC-N2 (rectilinear), and AC-N3 (`-- object_bounds`: the missing-bounds fatal plus its success control).
  - New `crates/slicer-config/tests/narrow_internal_solid_registry_tdd.rs` covers AC-12 over the real manifests, through `assemble_registry` → `resolve_scope_stack` → `validate_extension`. It uses `ConfigScope::Object`, never the retired `ConfigBoundsIndex::check` path.
  - Commands, each followed by `| rg 'test result: ok\. [1-9]'`:
    - `cargo test -p rectilinear-infill --test narrow_internal_solid_tdd 2>&1 | tee target/test-output.log`
    - `cargo test -p gyroid-infill --test narrow_internal_solid_tdd 2>&1 | tee target/test-output.log`
    - `cargo test -p monotonic-infill --test narrow_internal_solid_tdd 2>&1 | tee target/test-output.log`
    - `cargo test -p slicer-config --test narrow_internal_solid_registry_tdd 2>&1 | tee target/test-output.log`
    - `cargo test -p rectilinear-infill 2>&1 | tee target/test-output.log`, then the same for `-p gyroid-infill` and `-p monotonic-infill`.
- Done when: AC-6–AC-8, AC-12, AC-N1, AC-N2 and AC-N3 are green, and every pre-existing holder test is green or re-baselined with provenance.

## Step 6: gap-fill obligation, e2e, docs, guests, gates

- Objective: close the packet-63 obligation, prove the change end to end, and land the docs.
- Surface:
  - **Conditional on `modules/core-modules/infill-gap-fill/` existing (spec D7):**
    - the `InternalSolidInfill` group domain becomes `D ∖ N`;
    - coverage candidates are clipped to `(E ⊕ b) ∖ N`;
    - the module re-pushes the bucket verbatim per region.
    - New `modules/core-modules/infill-gap-fill/tests/narrow_internal_solid_exclusion_tdd.rs` covers the second half of AC-11, including the negative control.

    If the module does not exist, make no edit. Packet 63's implementer owns it (spec Open questions).
  - **E2E.** New `crates/slicer-runtime/tests/e2e/narrow_internal_solid_e2e_tdd.rs` covers AC-9, plus `mod narrow_internal_solid_e2e_tdd;` in `crates/slicer-runtime/tests/e2e/main.rs` (aggregated). Model the model and config helpers on `wave_overhang_bridge_fill_e2e_tdd.rs`. Derive the rib's mesh width from the port's wall inset so that its fill-area width is 0.6 mm, and assert that width from the committed `SliceIR` bucket before asserting the G-code.
  - **Docs** (spec Docs impact):
    - `docs/02_ir_schemas.md` § InfillIR: the bucket, the re-emit duty, **and the version line** — its "Current schema_version:" line moves `1.2.0 → 1.3.0` and the "Prior versions:" tail gains `1.2.0`. Assert the new literal after the bump (`rg -q 'Current schema_version: 1\.3\.0'`), not just the field name, or a stale line passes.
    - `docs/03_wit_and_manifest.md` (builder method, record field, and every `slicer:ir-handles@1.0.0` prose spelling updated to `2.0.0`, plus the `slicer:layer-infill-postprocess@2.0.0` stage pin);
    - `crates/slicer-schema/wit/README.md` and `docs/11_operational_governance_and_acceptance_gate.md` (package pins);
    - an ADR-0028 amendment;
    - `docs/DEVIATION_LOG.md` row `D-104f-CONCENTRIC-INFILL-NO-ARACHNE`: record the `FillConcentricInternal` half-close (row stays **Open**; the `FillConcentric` half is packet 14's), the `slicer_sdk::concentric_internal` seam, and that `arachne_parity_pipeline_concentric_infill_uses_arachne` remains ignored, quarantined and not passing (spec D8). Update the `QUARANTINED_TESTS` comment in `xtask/src/test.rs` to record the half-close (the roster entry and its skip filter stay). Then `cargo xtask check-deviations` regenerates `docs/07_implementation_status.md`; never hand-edit it;
    - `cargo xtask gen-config-docs` to regenerate `docs/15_config_keys_reference.md`.
  - **Guests.** Run `cargo xtask build-guests`.
- Verify:
  - `cargo xtask build-guests --check; echo "exit=$?"` must print `exit=0` before any guest or e2e failure is interpreted.
  - `cargo test -p slicer-runtime --test e2e narrow_internal_solid 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` (the CONFIG_BLOCK canary)
  - `cargo test -p slicer-runtime --test contract 2>&1 | tee target/test-output.log`
  - `cargo xtask gen-config-docs --check`, `cargo xtask check-deviations --check`, the spec Docs-impact `rg -q` checks, `cargo xtask check-literals`, `cargo xtask check-fmt` and `cargo xtask check-test-quality --report`.
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - **Rule 8.** Run the live differential (spec D9, cases 1–9) and paste the version, the commands and the per-case port-vs-Orca table into the closure record. Where the installed binary and the oracle disagree, record both and file a ticket.
  - **Closure only.** Dispatch `cargo xtask test --summary --workspace` to a sub-agent with a `FACT pass/fail` return, after every narrow command is green.
- Done when: every AC is green, guests are fresh (exit 0), the docs checks pass, and the Rule 8 table is recorded.
