---
packet: orca-feature-gaps_63_infill-gap-fill
status: implemented
---

# Fill-side gap fill as a `Layer::InfillPostProcess` pass gated by `gap_fill_target`

## Goal

A new core module `infill-gap-fill` (`com.core.infill-gap-fill`, `Layer::InfillPostProcess`, ordered after `infill-linker`) ports canonical `Fill::_create_gap_fill` over the linked solid fill, scoped by the new key `gap_fill_target` (`everywhere` / `topbottom` / `nowhere`, default `nowhere`) and filtered by the already-live `filter_out_gap_fill`.

## Why

Canonical runs gap fill on the fill side as well as on the wall side. `Fill::fill_surface_extrusion` (`Fill/FillBase.cpp`) ends every solid-surface fill with `Fill::_create_gap_fill`. That function takes the area the fill lines did not cover and keeps the part whose width falls in a fixed band. It runs a medial axis over that part, drops chains shorter than `filter_out_gap_fill`, and appends `erGapFill` paths. `gap_fill_target` (`PrintConfig.cpp`, `enum GapFillTarget`) gates this pass and nothing else. The `PrintConfig.cpp` tooltip says the classic perimeter generator's gap fill "is not controlled by this setting".

The port has no fill-side pass. `ExtrusionRole::GapFill` is produced only by `classic-perimeters`, which is the canonical `PerimeterGenerator::process_classic` wall-side gap fill. `gap_fill_target` exists today only as an `ORCA_CONFIG_PADDING` row (`crates/slicer-gcode/src/serialize.rs`). Ticket 212 (Packet Queue row 3) splits this work out of legacy draft `orca-feature-gaps_12_infill-pattern-holder-mapping` (`_12(b)`, 158 triage row 12).

Re-grounding showed that the legacy `_12` design for this part fails in four places:

- **It would not load.** The draft declares `reads = ["InfillIR", …]`, `writes = ["InfillIR"]` and `requires = []`, on the same stage and with the same access as `infill-linker`. `build_intra_stage_dag` (`crates/slicer-scheduler/src/dag.rs`) adds `EdgeReason::IrWriteRead` edges in both directions between such a pair. `load_live_modules_for_plan` (`crates/slicer-wasm-host/src/execution_plan_live.rs`) then fails with `LiveModuleLoadError::Cycle`.
- **It is not order-insensitive.** Under ADR-0025, the paths present before the linker are raw, unclipped, bbox-expanded segments, and the linker removes short polylines. Coverage only reaches its final form after linking, so gap fill must run after `infill-linker`.
- **Two of its workarounds are unnecessary.**
  - The legacy `GapFill` passthrough in `infill-linker` (legacy DIV-7) is not needed once gap fill runs after the linker.
  - The "no length filter" divergence (legacy DIV-5) is also unnecessary: `filter_out_gap_fill` is already live in-tree, and canonical applies it inside `_create_gap_fill`.
- **It could not tell top from internal solid.** A `top_solid_fill` bucket at shell depth ≥ 1 is canonical `stInternalSolid`: `solid_fill_role` relabels it in `rectilinear-infill` and `gyroid-infill`. `PerimeterRegionView` does not carry the shell index, so the `topbottom` scope was not decidable.

This packet does not change the legacy `_12` directory's status. Another agent is re-authoring that directory in place for `_12(a)`, and ticket 212's Packet Queue records the split.

## Scope

- In:
  - `slicer_core::polygon_ops::offset_open_polylines`: an open-polyline offset with square joins and butt ends. It is the port of canonical `offset(Polyline, delta)` with defaults `jtSquare` / `etOpenButt`, used by `ExtrusionPath::polygons_covered_by_spacing`.
  - Four additive accessors on WIT `perimeter-region-view` (`slicer:ir-handles@1.0.0`, `crates/slicer-schema/wit/deps/ir-types.wit`), each mirroring `slice-region-view`: `z`, `effective-layer-height`, `top-shell-index`, `bottom-shell-index`. Wired through the wasm and native legs, the SDK view, the macro shim and `PerimeterRegionViewBuilder`.
  - Native-leg fix: `set_enriched_fields` in `native_infill_postprocess_regions` (`crates/slicer-wasm-host/src/marshal/native.rs`) never sets `internal_solid_fill`, so that bucket is empty natively today. This packet adds the call (AC-N3).
  - Scheduler: extend packet 60's named same-stage read-modify-write exemption predicate to `Layer::InfillPostProcess` on `InfillIR`. Ordering then comes from packet 60's `compatibility.after`.
  - The new core module `modules/core-modules/infill-gap-fill/` with these parts:
    - manifest, guest crate, tests;
    - workspace, `slicer-integrated-modules` and `pnp-cli` registration;
    - config key `gap_fill_target`;
    - shared reads of `filter_out_gap_fill`, `infill_overlap` and the four role line-width keys.
  - Delete the `("gap_fill_target", "nowhere")` row from `ORCA_CONFIG_PADDING`. A key that becomes registry-declared must lose its padding twin in the same change (systemic finding S4, `docs/specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md` §1).
  - Amendments to ADR-0077 and ADR-0028, plus doc updates.
- Out:
  - Wall-side gap fill (`classic-perimeters`). Canonical does not gate it on `gap_fill_target`, and it stays as it is.
  - `gap_infill_speed` / emitter speed. Already live (`DefaultGCodeEmitter`'s `ExtrusionRole::GapFill` arm, `crates/slicer-gcode/src/emit.rs`). Small-perimeter speed belongs to ticket 220 (reference only).
  - Narrow-island wall-width classification (ticket 224, reference only). It changes the solid areas this pass receives, but not the pass itself.
  - `top_surface_density` / `bottom_surface_density` (ticket 221 item `14(a)`) and `elefant_foot_layers_density` (ticket 227). Both feed canonical's `params.density >= 1` gate. Until they land, every solid group has density 1 (see Open questions `[FWD]`).
  - Tool selection for fill-side `GapFill` under non-default `*_filament_id`: ticket [252](../../specs/orca-feature-gap/issues/252-fill-side-gap-fill-tool-selection.md).
  - Merging gap-fill domains across sibling regions with identical fill parameters (canonical `group_fills`): ticket [251](../../specs/orca-feature-gap/issues/251-gap-fill-cross-region-surface-merge.md).
  - The same cross-module read-modify-write cycle on `Layer::SupportPostProcess` (`support-linker` + `support-surface-ironing`, packet 61): ticket [253](../../specs/orca-feature-gap/issues/253-support-postprocess-same-stage-ir-cycle.md).

## Depends on

- Packet `orca-feature-gaps_60_prepass-slice-postprocess-seams` (`docs/spec_packets/orca-feature-gaps_60_prepass-slice-postprocess-seams/`, `status: draft`). This packet consumes two of its exports:
  - the manifest key `compatibility.after`, which is soft and intra-stage, carried next to `requires_modules`;
  - the named predicate that generalises `is_postpass_filter_stage` across `build_intra_stage_dag` / `build_global_dag` (`crates/slicer-scheduler/src/dag.rs`) and `compute_serial_edges_for_stage` (`crates/slicer-scheduler/src/instrumentation.rs`).

  Implementation must wait until packet 60 is `implemented`. Without it the two read-modify-write modules on `Layer::InfillPostProcess` cannot load together. Before Step 3, re-derive the predicate's final name and shape from `crates/slicer-scheduler/src/dag.rs`. No ADR or issue supersedes packet 60. ADR-0077 is Accepted and ticket 225 is resolved.
- Tickets 220 and 224: by reference only (see Out).

## Design notes

### D1. Rule 4 trigger test and ADR-0076

`gap_fill_target` restricts **one** algorithm to a subset of surfaces. It does not choose between separate implementations. Under the map's Rule 4 trigger test (2026-09-01 grilling Q8), it is a module branching internally over a mode it implements itself, like `seam_position` or `wall_sequence`. It is not a cross-module algorithm selection. So ADR-0076's holder-only rule does not apply: `gap_fill_target` is an ordinary `enum` key declared on `infill-gap-fill`'s manifest, not a holder key and not a `HOST_RUNTIME_KEYS` entry. Gap fill as a whole is still replaceable: the module holds a distinct `claim:infill-gap-fill`, so a community module can provide that claim in its place. That is the Rule 4 seam. No new `ResolvedConfig` field is added: new typed fields change `RegionMapIR`'s frozen postcard layout (systemic finding S8, `docs/specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md` §1).

### D2. Stage, claim, manifest and ordering

The `infill-gap-fill.toml` manifest:

```toml
[module]
id = "com.core.infill-gap-fill"

[stage]
id = "Layer::InfillPostProcess"

[ir-access]
reads  = ["InfillIR", "PerimeterIR", "RegionMapIR"]
writes = ["InfillIR"]

[claims]
holds    = ["claim:infill-gap-fill"]
requires = []

[compatibility]
after = ["com.core.infill-linker"]
```

The `[ir-access]` sets mirror `infill-linker`. `crates/slicer-scheduler/tests/contract/core_module_ir_access_contract_tdd.rs` pins `["InfillIR", "PerimeterIR", "RegionMapIR"]` as the upstream read set for this stage. `layer-parallel-safe = true`.

- **Ordering is required, not incidental.** `infill-linker` and `infill-gap-fill` both read and write `InfillIR`. Step 3 adds the pair (`Layer::InfillPostProcess`, `InfillIR`) to packet 60's self-cycle exemption predicate, so the mutual `IrWriteRead` edges are not emitted. `after = ["com.core.infill-linker"]` then provides the one ordering edge.
  - The hint is soft: if a fork replaces the linker under another id, nothing fails at load.
  - `compatibility.requires` would be wrong in both respects. It is hard, and it adds an `ExplicitRequires` edge *on top of* the two `IrWriteRead` edges, so the cycle remains.
- **Rejected alternative: declare a narrow write.** One option was to declare `writes = ["InfillIR.regions.solid_infill"]`, which breaks the cycle through `build_intra_stage_dag`'s exact-path match. It is rejected for three reasons:
  - Under ADR-0028's full-replacement contract the module re-emits every bucket.
  - The host `infill-output-builder` push methods (`InfillOutputBuilderData` impl, `crates/slicer-wasm-host/src/host.rs`) record coarse `"InfillIR"` writes.
  - `validate_undeclared_access` matches writes exactly. `coarse_write_rejected_against_narrow_manifest` pins that a narrow declaration must not authorise a coarse write.

  The narrow declaration would therefore misstate what the module writes.
- **Module-by-module composition already holds.** The per-module loop in `execute_single_layer_inner` (`crates/slicer-runtime/src/layer_executor.rs`) builds `LayerStageInput { infill: arena.infill(), .. }` for each module, and applies that module's `LayerStageCommit::InfillPostProcess` before the next module runs. `infill-gap-fill` therefore receives the linker's committed `InfillIR` as `prior_infill`.
- **Compatible with ADR-0025 Decision 2.** That decision makes "a single `Layer::InfillPostProcess` module (the infill-linker) … the only place infill path connection happens". `infill-gap-fill` connects, clips and chains nothing.
  - It re-emits the linker's paths verbatim.
  - It appends new `GapFill` chains derived from area the linked fill left uncovered.
  - Linking therefore stays single-owner, and the stage gains a second occupant with a different responsibility.
  - The ADR-0028 amendment (Docs impact) records this reading.
- **Amend ADR-0077.** Decision 3 scopes the exemption to two PrePass stages. Amend it to add `Layer::InfillPostProcess`, and record why: it is a replace-commit read-modify-write stage that now has two core occupants. Cross-reference the amendment from ADR-0028.

### D3. View accessors

Add four accessors to `perimeter-region-view` (WIT), each mirroring `slice-region-view`: `z: func() -> f32`, `effective-layer-height: func() -> f32`, `top-shell-index: func() -> option<u8>` and `bottom-shell-index: func() -> option<u8>`.

The host fills the four values at the same two enrichment points that already copy the partitioned buckets: `push_infill_postprocess_regions` (`crates/slicer-wasm-host/src/dispatch.rs`) and `native_infill_postprocess_regions` (`crates/slicer-wasm-host/src/marshal/native.rs`).

- **Shell indices and `effective-layer-height`** come from the matching `SlicedRegion` fields `top_shell_index`, `bottom_shell_index` and `effective_layer_height`.
- **`z`** has no `SlicedRegion` field. It comes from the current layer's `SliceIR.z`, the same value `slice-region-view.z` already receives:
  - **WASM leg.** `dispatch_layer_call` (`crates/slicer-wasm-host/src/dispatch.rs`) already takes `layer_z: f32` and passes it to `sliced_region_to_data_with_prepared`. Thread it into `push_infill_postprocess_regions` as a new `layer_z: f32` parameter.
  - **Native leg.** `native_infill_postprocess_regions` already receives `input: &LayerStageInput` and `layer_index`. It computes `input.slice.filter(|slice| slice.global_layer_index == layer_index).map_or(0.0, |slice| slice.z)`, the same expression the native layer-request builder in `crates/slicer-wasm-host/src/marshal/native.rs` uses for its `layer_z`.

Every other stage that builds a `PerimeterRegionData` leaves the four at their defaults: `0.0` and `None`.

The change is additive and needs no package version bump. The precedent is `raft-fill`, added to `perimeter-region-view` by commit `c49f3410` under `slicer:ir-handles@1.0.0`. ADR-0028's Future-Reviewer note ("no fields without a concrete consumer") is satisfied: `infill-gap-fill` needs each of the four.

- `effective-layer-height` is the canonical `flow.height()` used in spacing and in width conversion. The global `layer_height` key is wrong under layer-range overrides and on the first layer.
- The shell indices decide whether a solid group is canonical `stTop` / `stBottom` or `stInternalSolid` (D5).
- `z` stamps the emitted paths. Wall-less sub-regions have no walls to read it from.

### D4. Algorithm (canonical `Fill::_create_gap_fill`, arithmetic written out)

The pass runs once per region of `prior_infill`, joined to its `PerimeterRegionView` on full identity (`object_id`, `region_id`, `variant_chain`). For each **solid group** `G` of the region (D5):

1. **Domain.** `D = union_ex(the group's bucket polygons)`. These are the partitioned, no-overlap buckets, which correspond to canonical `no_overlap_expolygons`. ADR-0025 makes the linker, not the buckets, apply the wall overlap.
2. **Coverage**, from canonical `ExtrusionPath::polygons_covered_by_spacing(10)` (`ExtrusionEntity.cpp`):
   - For each clipped piece belonging to an ExPolygon (step 3), compute the offset `offset_open_polylines(piece, 0.5·spacing(w, h) + ε)`. Here `w` is the path's point width, `h = effective_layer_height`, and `spacing(w, h) = w − h·(1 − π/4)` (`slicer_core::flow::line_width_to_spacing`).
   - `ε` is canonical `scaled_epsilon = 10` nm, which is 0.1 port units. That is sub-unit, so `ε = 0` is used and recorded as an equivalence.
3. **Per ExPolygon `E` of `D`, with per-`E` coverage.** Canonical computes coverage per ExPolygon, not per group:
   - `Layer::make_fills` (`Fill/Fill.cpp`) loops over `surface_fill.expolygons` and sets `f->no_overlap_expolygons = intersection_ex(surface_fill.no_overlap_expolygons, {expoly})` for each one.
   - `Fill::fill_surface_extrusion` (`Fill/FillBase.cpp`) builds a fresh `ExtrusionEntityCollection` for each call. So `_create_gap_fill`'s `out->polygons_covered_by_spacing` sees only that ExPolygon's own lines.

   The port reproduces this by clipping, not by assigning whole segments.

   - **Why clip, and why across regions.** Under ADR-0025's 2026-07-01 amendment, `infill-linker` union-links same-config wall-sharing sibling regions.
     - `link_union_group` → `link_paths` → `link_paths_against` → `link_paths_without_offset` (`modules/core-modules/infill-linker/src/orchestrate.rs`) clips every member's raw segments against the group's **union** boundary, offset by `ExPolygonWithOffset::for_infill_overlap`.
     - The merged polylines go to the bucket of the majority-length region (`majority_owner`).
     - So a line stored in region A's bucket can run straight through region B's ExPolygon, with **no vertex** on the A/B boundary. A modifier region B nested inside A is the typical case.
     - Assigning a whole segment to one ExPolygon, by its midpoint or otherwise, would drop that line's coverage from every other ExPolygon it crosses. Gap fill would then print over it.
   - **Candidate paths.** Every prior solid path whose role equals the group role, from **every region of the same `object_id` on the layer**, not only the region being processed.
   - **Clip band `b`.** The linker lets its own lines reach `b` beyond a bucket. `ExPolygonWithOffset::for_infill_overlap` (`modules/core-modules/infill-linker/src/offset.rs`) offsets the boundary by `aoffset = (infill_overlap − 0.5) · spacing_mm`.
     - For the solid bucket, `spacing_mm` is the region's `line_width` (`solid_spacing_mm: line_width` in `orchestrate_infill`). The sparse bucket uses `line_width / density` (ticket 254), but the gap-fill groups never use the sparse bucket.
     - So `b = max(0, (infill_overlap − 0.5) · line_width_E)`.
       - `infill_overlap` is read from the module config, as `InfillLinker::from_config` does.
       - `line_width_E` is the `line_width` of `E`'s region, from its region config and otherwise the module config, as `orchestrate_infill` does.
     - At defaults (`0.45`, `0.4`) `b = max(0, −0.02) = 0`. Its upper bound is `0.5 · line_width`, from the manifest bound `infill_overlap ≤ 1.0`.
   - **Per-`E` pieces.** Clip every candidate path to `E ⊕ b` with `slicer_core::polygon_ops::clip_polylines`, using `slicer_core::polygon_ops::offset_with_miter_limit` (`OffsetJoinType::Miter`, miter limit `3.0`) for the `⊕ b`; skip the offset when `b = 0`. Each resulting piece is offset as one open polyline (step 2), which keeps canonical's square joins at its interior vertices.
   - **Coverage `C_E`** is the union of the step-2 offsets of `E`'s pieces.
     - A line that physically crosses `E` covers it, whichever region's bucket stores it (AC-15).
     - A neighbouring ExPolygon's line that only comes near `E` is excluded unless it lies within `b` of `E`.
   - **Bound against AC-14.** In AC-14 case 1, `E1`'s line lies `0.16` mm from `E2`. It stays excluded while `b < 0.16`, i.e. `infill_overlap < 0.5 + 0.16 / line_width` (`0.9` at `line_width = 0.4`). AC-14 runs at the default `b = 0`.
     - At larger `infill_overlap`, a same-role line within `b` of `E` counts toward `E`. That is the linker's own extension band (AC-13).
     - It departs from canonical's strictly per-expoly `eec` only when two same-role ExPolygons sit within `b` of each other's lines. Same-role ExPolygons that touch are unioned into one, so they are separated by walls or by another role's area. This bounded case is recorded under ticket 251 (D8).
   - **Skip `E` when no piece has positive length inside `E` itself**, not merely inside the `b` band. Canonical calls `_create_gap_fill` only inside `if (!polylines.empty() || !thick_polylines.empty())`, so a surface that received no fill lines gets no gap fill, even when a neighbour's coverage reaches into it.
   - Otherwise `U = difference_ex([E], C_E)`.
4. **Band**, with `s = spacing(w_role, h)`:
   - `w_role` is the role's resolved width: `resolve_role_width(role, layer_index == 0, false, ctx)`. `RoleWidthContext` takes `line_width`, `initial_layer_line_width`, `top_surface_line_width` and `internal_solid_infill_line_width`, the same keys `RectilinearInfill::from_config` reads (D6).
   - **Widths arrive absolute.** `resolve_scope_stack` (`crates/slicer-config/src/resolution.rs`) runs `expand_automatic_values`, whose `ExpansionResolver::expand_key` (`crates/slicer-config/src/lib.rs`) rewrites values before any module sees them:
     - `line_width = 0` becomes `1.125 × nozzle_diameter`;
     - every percent value of a key with a `base_key` becomes absolute (`absolute_like` → `FloatOrPercent { is_percent: false }` or `Float`), using the configured nozzle.

     So no production path delivers an unexpanded percent width to this module. The module needs no `nozzle_diameter` read and declares none.
   - **Key types.** `line_width` is `float` in `rectilinear-infill.toml`; `initial_layer_line_width`, `top_surface_line_width` and `internal_solid_infill_line_width` are `float_or_percent` with `base_key = "nozzle_diameter"`.
   - **Reading the values.** The module accepts `Float`, `Int` and `FloatOrPercent { is_percent: false }`. `0.0` stays the auto sentinel, which `resolve_role_width` falls through to `line_width`.
   - **Fatal cases.**
     - A `FloatOrPercent { is_percent: true }`, a `Percent` or a percent-suffixed `String` is a fatal `ModuleError` naming the key. It can only mean the host expansion contract was bypassed (AC-N4).
     - A resolved role width `≤ 0` is likewise fatal.
   - **Ticket 239 not copied.** `RectilinearInfill::from_config`'s fixed `nozzle_diameter: 0.4` (ticket [239](../../specs/orca-feature-gap/issues/239-fix-rectilinear-infill-hardcoded-nozzle-diameter.md)) is not copied. It is moot here because no nozzle base is used.
   - `min = 0.2 · s · (1 − INSET_OVERLAP_TOLERANCE) = 0.12 · s`, with `INSET_OVERLAP_TOLERANCE = 0.4` (`libslic3r.h`, defined locally in the module with that citation). `max = 2 · s`.
   - `gaps = difference_ex(opening_ex(U, min/2), offset2_ex(U, −max/2, +max/2 + ClipperSafetyOffset))`.
   - Both calls use `OffsetJoinType::Miter` with miter limit `3.0` (canonical `DefaultJoinType` / `DefaultMiterLimit`).
   - `ClipperSafetyOffset = 10` nm is sub-unit, so `+0` is used and recorded as an equivalence.
5. **Medial axis.** For each gap ExPolygon:
   - Simplify with `slicer_sdk::contour_resolution::douglas_peucker(gap, 12.5)`. Canonical uses `SCALED_RESOLUTION · 0.1 = 0.0125 mm / 1e-6 · 0.1 = 1250` nm, which is 12.5 port units.
   - Run `slicer_sdk::host::medial_axis(gap, min, max)` with widths in mm.
6. **Length filter.** Drop every chain whose total length is `< filter_out_gap_fill` mm. This uses the region's value, matching canonical `params.config`.
7. **Emit**, by porting `thick_polyline_to_extrusion_paths_2` (`VariableWidth.cpp`, reached through `variable_width`). The tolerance is `scale_(0.05)` = 0.05 mm.
   - Thick lines shorter than `SCALED_EPSILON` (100 nm, 1 unit) are skipped.
   - Consecutive lines are grouped while `max(|max_w − b_w|, |min_w − b_w|) ≤ tol`. A line whose own `|a_w − b_w| > tol` is first split into `ceil(Δ/tol)` equal sub-lines with linearly interpolated widths.
   - Each group becomes one `ExtrusionPath3D` with constant point width `w̄ + h·(1 − π/4)`, i.e. `slicer_core::flow::flow_to_width(w̄, h)`. Here `w̄` is the length-weighted mean of `(a_w + b_w)/2`.
   - `ExtrusionPath3D` fields (the struct has only `points`, `role`, `speed_factor`, `tool_index` and `order_lock`): `role = ExtrusionRole::GapFill`, `speed_factor = 1.0` (`gap_infill_speed` reaches the emitter directly; ticket 134 precedent), `tool_index = None`, `order_lock = None`.
   - `Point3WithWidth` fields on every point: `z = view.z()`, `width` as above, `flow_factor = 1.0`, `overhang_quartile = None`, `dist_to_top_mm = 0.0`, `overhang_distance_mm = None`. These are the defaults `slicer_ir::variable_width` sets, with `z` stamped.
   - Pushed with `push_solid_path` after the region's re-emitted solid paths, matching canonical `out->append(gap)` after the fill entities.
   - Read the oracle function in full before porting it, and hand-derive the expected values in tests from it.

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`). Every band constant above is relative to `s`. The two absolute constants, `douglas_peucker` 1250 nm and the 0.05 mm width tolerance, are converted above.

### D5. Surface classification and gating

Canonical `_create_gap_fill` returns early when `gap_fill_target == gftNowhere`. It also returns early when `surface_type == stInternalSolid && gap_fill_target != gftEverywhere`. It emits nothing for bridge roles (`!is_bridge(params.extrusion_role)`) or when `params.density < 1`.

The port classifies each region's buckets as follows. The shell-index rule mirrors `solid_fill_role` in `rectilinear-infill` / `gyroid-infill`.

| Bucket (`PerimeterRegionView`) | Condition | Group role | Canonical surface | `nowhere` | `topbottom` | `everywhere` |
|---|---|---|---|---|---|---|
| `top_solid_fill` | `top_shell_index` ∈ {`None`, `Some(0)`} | `TopSolidInfill` | `stTop` | – | ✓ | ✓ |
| `bottom_solid_fill` | `bottom_shell_index` ∈ {`None`, `Some(0)`} | `BottomSolidInfill` | `stBottom` | – | ✓ | ✓ |
| `top_solid_fill` / `bottom_solid_fill` | shell index `Some(n ≥ 1)` | `InternalSolidInfill` | `stInternalSolid` | – | – | ✓ |
| `internal_solid_fill` | always | `InternalSolidInfill` | `stInternalSolid` | – | – | ✓ |
| `bridge_areas` | always | bridge roles | bridge | – | – | – |
| `sparse_infill_area` | always | `SparseInfill` | `stInternal`, density < 1 | – | – | – |

- All `InternalSolidInfill` buckets of a region form **one** group, because canonical `group_fills` merges same-parameter `stInternalSolid` surfaces before filling.
- Sparse at 100 % is excluded on purpose. Canonical `LayerRegion::prepare_fill_surfaces` converts every `stInternal` surface to `stInternalSolid` at `sparse_infill_density == 100`, so an `stInternal` surface never reaches `_create_gap_fill` with density 1.
- `gap_fill_target` and `filter_out_gap_fill` are read from the region's config view (`PerimeterRegionView::config`), falling back to the module `ConfigView`.
- Canonical reads `gap_fill_target` from `PrintObjectConfig`. Reading it per region also honours modifier, layer-range and paint overrides. This is a **recorded divergence with rationale** under Rule 4 and ADR-0069's permissive default: a per-region scope that Orca lacks. `denied_scopes = ["tool"]`, because gap scope is not a filament property.
- An unknown `gap_fill_target` string is a fatal `ModuleError` that names the value and the three accepted values. Precedent: the `retract_mode` arm in `path-optimization-default`. The registry's `validate_extension` (`crates/slicer-config/src/resolution.rs`) checks only that an `enum` value is a string, not that it is in the domain.

### D6. Config keys (Rule 1 disposition)

| Key | Status | Owner | Decision point | Canonical consumer |
|---|---|---|---|---|
| `gap_fill_target` | **new**: `type = "enum"`, `values = ["everywhere", "topbottom", "nowhere"]`, `default = "nowhere"`, `denied_scopes = ["tool"]` | `infill-gap-fill` | per-group scope gate (D5) | `Fill::_create_gap_fill` (`Fill/FillBase.cpp`); `enum GapFillTarget` / `gap_fill_target` def (`PrintConfig.cpp`, default `gftNowhere`) |
| `filter_out_gap_fill` | already live in `classic-perimeters`; this packet adds a second declarer with a table identical to `classic-perimeters.toml`'s | `infill-gap-fill` (shared) | fill-side length filter (D4.6) | `Fill::_create_gap_fill`'s `remove_if` |
| `line_width`, `initial_layer_line_width`, `top_surface_line_width`, `internal_solid_infill_line_width` | already live; second declarer with tables identical to `rectilinear-infill.toml`'s | `infill-gap-fill` (shared) | band spacing `s` (D4.4); `line_width` also sizes the clip band `b` (D4.3) | `params.flow` (`Layer::make_fills` → `layerm.flow(...)`) |
| `infill_overlap` | already live in `infill-linker`; second declarer with a table identical to `infill-linker.toml`'s | `infill-gap-fill` (shared) | clip band `b` for coverage pieces (D4.3), mirroring the linker's line extent | canonical line extent beyond `no_overlap_expolygons`: `Fill::fill_surface`'s `offset_ex(surface->expolygon, overlap − 0.5·spacing)` (`Fill/FillBase.cpp`) |

- **Dead-in-canonical check (Rule 3).** `gap_fill_target` is read inside the slicing pipeline, in `Fill::_create_gap_fill`. The installed binary's CONFIG_BLOCK carries `gap_fill_target = nowhere`, as recorded in `docs/specs/_OLD/perf-vs-orca/evidence/orca-rig-repair/appendix-benchy-classic-off-orca-2.5.0-beta.txt`.
- **Padding twin (158 §1, S4).** `ORCA_CONFIG_PADDING` has `("gap_fill_target", "nowhere")`, and Step 4 deletes it, in the same step that declares the key. `filter_out_gap_fill` has no padding row.
- **Default divergence.** The `filter_out_gap_fill` default stays at PnP's `0.5` (canonical `0`). This is pre-existing and already listed in `docs/15_config_keys_reference.md`'s generated orca-deviations table. The Rule 8 differential sets the key explicitly.
- **Rule 1.** Each key has an AC at a non-default value, and the pass has a conservation assertion (AC-1):
  - `gap_fill_target`: AC-2, AC-5;
  - `filter_out_gap_fill`: AC-3;
  - `top_surface_line_width`, `internal_solid_infill_line_width`, `initial_layer_line_width` and `line_width`: AC-12;
  - `infill_overlap`: AC-13;
  - the absolute-width read contract: AC-N4.

### D7. Re-emit contract (ADR-0028 Amendment 2026-07-01, item 2)

The module emits the **complete** replacement `InfillIR`. For every `prior_infill` region it:

1. calls `begin_region(object_id, region_id, variant_chain)`;
2. re-pushes every `sparse_infill`, `solid_infill` and `ironing` path, verbatim and in order;
3. appends its `GapFill` paths.

Under `nowhere`, or when no group qualifies, the output equals `prior_infill`.

- **Order locks.** Locked paths are re-emitted unchanged, so `validate_infill_order_locks` holds. `remap_order_locks_to_global` (`crates/slicer-sdk/src/order_lock.rs`) leaves global (bit-63) tags untouched, which keeps the second commit's equality exact (AC-8).
- **Unused buckets.** `internal_bridge_infill` is never populated by `convert_infill_output` (`crates/slicer-wasm-host/src/marshal/out.rs`), and `infill-linker` does not re-emit raft groups. This module matches the linker on both points.
- **Path optimisation.** Gap paths go through `path-optimization-default` like every other infill path. This is the port's equivalent of canonical's export-time chaining. Canonical `chain_points` over `gaps_ex` only pre-orders that chaining, so it is an equivalence, not a divergence.

### D8. Recorded equivalences and divergences

- **Equivalences (no `DEV-` row):**
  - `scaled_epsilon` / `ClipperSafetyOffset` are sub-unit (D4).
  - Closed gap chains are emitted as paths, not `ExtrusionLoop`. The port's `InfillIR` has no loop entity, and only seam and ordering differ.
  - Clipper2 `JoinType::Square` stands in for Clipper1 `jtSquare` with miter limit 0. Rule 8 confirms the coverage outcome.
- **Divergence with rationale (Rule 4):** per-region `gap_fill_target` (D5).
- **Known divergence, ticket 252:** fill-side `GapFill` tool selection. `feature_tool_for_role` (`crates/slicer-runtime/src/layer_executor.rs`) maps `GapFill` to the outer-wall selector, a branch-analogy ruling from ticket 46 that assumed wall-side gap fill. Canonical `LayerTools::extruder` (`GCode/ToolOrdering.cpp`) resolves the solid collection instead. A collection mixing `erTopSolidInfill` and `erGapFill` has role `erMixed`, which resolves to `internal_solid_filament_id`. Output differs only with a non-default `*_filament_id`.
- **Known divergence, ticket 251:** `group_fills` merges same-parameter surfaces across regions before `_create_gap_fill`.
  - **Handled here:** *coverage* crosses region boundaries by clipping (D4.3). Every same-role line of the object is clipped to `E ⊕ b`, so a line the linker merged into a sibling's bucket covers every ExPolygon it physically crosses. Gap fill never prints over it, including for a modifier nested inside its parent (AC-15).
  - **Bounded approximation:** when `infill_overlap > 0.5`, a same-role line within `b = (infill_overlap − 0.5) · line_width` of `E` counts as `E`'s coverage (D4.3, AC-13). Canonical's per-expoly `eec` would ignore it.
  - **Remains:** the gap *domain* is still per region. A strip along the shared boundary of two same-parameter siblings, which canonical would fill as one merged surface, can still receive gap fill on each side. That includes butt-end slivers where a crossing line is clipped at an oblique boundary; their extent is bounded by the coverage half-width over the tangent of the crossing angle.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness). Step 2's WIT change makes every guest that imports `slicer:ir-handles` stale. Step 1 touches `slicer-core`, which every guest depends on.

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`, HEAD `3e1daccd`) through a subagent. Cite by function name, never by line number. The new module's source files carry the porting header from `docs/ORCASLICER_ATTRIBUTION.md`.

- `src/libslic3r/Fill/FillBase.cpp`:
  - `Fill::_create_gap_fill`: target gate, `density >= 1` gate, band, `douglas_peucker`, `medial_axis`, length filter, `is_bridge` exclusion.
  - `Fill::fill_surface_extrusion`: the `!polylines.empty()` guard around the call.
- `src/libslic3r/Fill/Fill.cpp`:
  - `Layer::make_fills`: per-expoly `no_overlap_expolygons`; `params.flow`; `params.density` per surface; `bridge_density` / `internal_bridge_density` / `elefant_foot_layers_density` overrides.
  - `group_fills`: same-parameter surface merging and the role assignment for `stTop` / `stBottom` / `stInternalSolid`.
- `src/libslic3r/ExtrusionEntity.cpp` `ExtrusionPath::polygons_covered_by_spacing`: offset of `0.5 · spacing + scaled_epsilon`; bridge flow is not reached.
- `src/libslic3r/ClipperUtils.hpp` / `.cpp`: `offset(const Polyline&, …)` defaults `DefaultLineJoinType = jtSquare`, `DefaultLineMiterLimit = 0`, `DefaultEndType = etOpenButt`; `opening_ex` / `offset2_ex` defaults `jtMiter` and `3`; `ClipperSafetyOffset = 10`.
- `src/libslic3r/VariableWidth.cpp` `variable_width` → `thick_polyline_to_extrusion_paths_2`: the 0.05 mm grouping and `flow.with_width(w + h·(1 − π/4))`.
- `src/libslic3r/LayerRegion.cpp` `LayerRegion::prepare_fill_surfaces`: at density 100 %, `stInternal` becomes `stInternalSolid`.
- `src/libslic3r/Fill/FillConcentricInternal.cpp` `FillConcentricInternal::fill_surface_extrusion` and `Fill/FillRectilinear.cpp` `FillLockedZag::fill_surface_extrusion`: overrides that never call `_create_gap_fill` (FWD).
- `src/libslic3r/PrintConfig.cpp`: `gap_fill_target` def (tooltip: wall-side gap fill not controlled) and `filter_out_gap_fill` def; `PrintConfig.hpp` `enum GapFillTarget`.
- `src/libslic3r/GCode/ToolOrdering.cpp` `LayerTools::extruder`: ticket 252.

**Rule 8 (closure, at `/swarm` time).** Run a live differential against the installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`. Record its version and the oracle HEAD.

- **Presets.** Use `target/orca-vendor`, prepared by `docs/specs/_OLD/perf-vs-orca/evidence/orca-rig-repair/prepare_orca_vendor.ps1 -RepoRoot <abs path>`. Set the same keys on both CLIs.
- **Isolation.** Use `wall_generator = arachne` on both sides. Arachne emits no `GapFill` in either slicer, so every `;TYPE:Gap infill` block is fill-side. This also isolates the run from ticket 224, which is open in `classic-perimeters`. One extra classic case checks coexistence only.
- **Models**, synthetic and written by the closure script:
  - **M1:** a five-point star prism, outer R 15 mm, inner R 6 mm, height 3 mm. Its acute tips leave unextruded solid area.
  - **M2:** a 40 × 10 mm triangular-footprint prism with a 10° apex, height 6 mm, `top_shell_layers = bottom_shell_layers = 4`. Internal-solid layers are present.
  - **M3:** a 30 × 1.6 × 2 mm rib. Its solid strip width after walls falls inside the band.
- **Cases:**
  - `gap_fill_target` ∈ {`nowhere`, `topbottom`, `everywhere`} on M1–M3;
  - `filter_out_gap_fill` ∈ {`0`, `0.5`, `3.0`} on M1 with `everywhere`;
  - `initial_layer_line_width = 0.5` on M1, the first-layer flow boundary;
  - `layer_height = 0.3` on M3, the `h·(1 − π/4)` conversion.
- **Compare per layer:**
  - the set of layers carrying `;TYPE:Gap infill`;
  - count and total extruded length of Gap infill moves;
  - min and max emitted width, derived from E per mm.
- **Acceptance.** Layer sets match exactly. Under `topbottom`, M2's internal-solid-only layers carry no gap fill. Length agrees within the closure's stated threshold; ±10 % is proposed, as a threshold choice rather than a measured figure. Every disagreement is explained or filed (Rule 8, Rule 9).
- **Records.** Paste the table into the closure record. Commit no Orca output.

## Acceptance criteria

All `cargo test` commands tee to `target/test-output.log` (shown once below). Read results from that file, never by re-running.

- **AC-1** (main path, conservation; hand-derived from `Fill::_create_gap_fill`)
  - **Fixture F1.** Region with `top_solid_fill = [x∈[0,10], y∈[−0.5,0.5]]` mm, `top_shell_index = Some(0)`, `effective_layer_height = 0.2`, `z = 1.0`, `top_surface_line_width = 0.4`, `gap_fill_target = "everywhere"`, `filter_out_gap_fill = 0.5`, and one prior `TopSolidInfill` path (0,0)→(10,0) of width 0.4.
  - **Derived values.** `s = 0.4 − 0.2·(1 − π/4) = 0.357080` mm. Coverage is `|y| ≤ 0.178540`. Uncovered strips are `0.321460` wide; `min = 0.042850`, `max = 0.714159`.
  - **Expected output.** `run_infill_postprocess` outputs exactly 2 `ExtrusionRole::GapFill` paths in the region's solid bucket.
    - Interior vertices lie at `|y| = 0.339270 ± 0.005`.
    - Each path is 9.0–10.0 mm long.
    - Interior point width is `0.321460 + 0.042920 = 0.364380 ± 0.005`.
    - `z == 1.0` and `speed_factor == 1.0`.
  - **Conservation.** Every gap vertex lies inside F1 and outside coverage (`|y| > 0.178540`). The uncovered area `F1 − (coverage ∪ gap-path spacing footprints)` is ≤ 10 % of its pre-pass value, which is `6.4292` mm².
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- f1_everywhere_fills_both_strips 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-2** (`gap_fill_target` scope; one layer, regions A–G, one object). Every role width key is set to `0.4`. Region *k* (A = 0, B = 1, …) is F1 translated by `+20·k` mm in x. The regions are spatially disjoint, so D4.3's object-wide clipping gives each `E` only its own region's line. Each region is F1-shaped and has a prior path of the role named:
  - A: top, `Some(0)`, `TopSolidInfill`;
  - B: top, `Some(2)`, `InternalSolidInfill`;
  - C: `internal_solid_fill`, `InternalSolidInfill`;
  - D: bottom, `Some(0)`, `BottomSolidInfill`;
  - E: `bridge_areas`, `BridgeInfill`;
  - F: `sparse_infill_area`, `SparseInfill`;
  - G: top, `Some(0)`, **no** prior path.

  Expected `GapFill` path counts:

  | `gap_fill_target` | A | B | C | D | E | F | G |
  |---|---|---|---|---|---|---|---|
  | `nowhere` | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
  | `topbottom` | 2 | 0 | 0 | 2 | 0 | 0 | 0 |
  | `everywhere` | 2 | 2 | 2 | 2 | 0 | 0 | 0 |

  `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- target_scope_matrix`
- **AC-3** (`filter_out_gap_fill`). F1 plus a second top ExPolygon `x∈[20,21.5]` with its own prior path (20,0)→(21.5,0), so its gap chains are ≤ 1.5 mm long. Expected `GapFill` path counts: 4 at `filter_out_gap_fill = 0.0`, 4 at `0.5`, and 2 at `3.0`. At `3.0` both survivors are the F1 chains, each longer than 9 mm. `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- length_filter_drops_short_chains`
- **AC-4** (width conversion and grouping, D4.7).
  - **Height.** F1 at `effective_layer_height = 0.3`: `s = 0.335619`, coverage `|y| ≤ 0.167810`, strip `0.332190`. Interior width is `0.332190 + 0.064381 = 0.396571 ± 0.005`, which differs from AC-1's `0.364380`.
  - **Grouping.** The ported grouping helper, given the `ThickPolyline` (0,0,w 0.10)→(10,0,w 0.32) and `h = 0.2`, emits ≥ 3 paths with these properties:
    - each path has constant width;
    - widths strictly increase;
    - each width equals its group's length-weighted mean thickness `+ 0.042920` (±1e-4);
    - the summed path length is `10.0` mm (±1 unit).
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- width_conversion`
- **AC-5** (per-region config; B translated `+20` mm in x, so the regions are disjoint). Global `gap_fill_target = "everywhere"`. Region A's config view sets `"nowhere"`, region B's sets nothing. Expected `GapFill` counts: A 0, B 2 (B is an F1 clone with a top bucket at `Some(0)`). `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- region_config_overrides_target`
- **AC-6** (re-emit contract). The prior regions carry sparse paths (one with a global, bit-63 `order_lock`; `validate_infill_order_locks` inspects `sparse_infill`), solid paths and ironing paths, plus a non-empty `variant_chain`.
  - Under `nowhere`, every output region equals its prior region bucket by bucket, path for path, in order, with the `variant_chain` identity preserved.
  - Under `everywhere`, the output equals the prior plus only appended `GapFill` paths.
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- reemits_prior_verbatim`
- **AC-7** (load order, real manifests).
  - Parse `modules/core-modules/{infill-linker,infill-gap-fill}/*.toml`, then run `build_intra_stage_dag("Layer::InfillPostProcess", …)` and `topological_sort`.
  - The result is `["com.core.infill-linker", "com.core.infill-gap-fill"]`, with no cycle, in both manifest load orders.
  - `cargo test -p slicer-scheduler --test scheduler_contract -- infill_postprocess_ordering`
- **AC-8** (runtime chain). This test is a contract test and uses `DispatchFixtureHarness`.
  - **Setup.** Run the real `com.core.infill-linker` bundle, then the real `com.core.infill-gap-fill` bundle, on one arena over raw solid segments covering a 10 × 1 mm top bucket.
  - **Under `nowhere`.** The committed `InfillIR` after gap fill equals (`PartialEq`) the commit after the linker alone.
  - **Under `everywhere`.** The commit contains ≥ 1 `GapFill` path in that region's `solid_infill`. Every non-`GapFill` path equals the linker's commit.
  - `cargo test -p slicer-runtime --test contract -- infill_gap_fill_chain`
- **AC-9** (end to end; e2e binary).
  - **Setup.** Slice an in-test-generated M1 star prism with `pnp_cli slice` and `wall_generator = "arachne"`, `top_shell_layers = bottom_shell_layers = 4`.
  - **`nowhere`:** emits zero `;TYPE:Gap infill` blocks.
  - **`everywhere`:** emits ≥ 1 such block (asserted, not assumed), including ≥ 1 on a layer that has `;TYPE:Internal solid infill` but neither `;TYPE:Top surface` nor `;TYPE:Bottom surface`.
  - **`topbottom`:** emits ≥ 1 block, and every layer with a Gap infill block also has `;TYPE:Top surface` or `;TYPE:Bottom surface`.
  - **CONFIG_BLOCK.** It reads `; gap_fill_target = everywhere` under `everywhere`. That is the effective value; the deleted padding twin would print `nowhere`.
  - **If the fixture produces no gap fill**, adjust the generated model (star proportions or shell count), never the assertion.
  - `cargo test -p slicer-runtime --test e2e -- gap_fill_target_e2e`
- **AC-10** (registry path, not the retired `ConfigBoundsIndex::check` adapter: 158 §1, S3). `assemble_registry` over the real core manifests yields:
  - `gap_fill_target`: type `enum`, values exactly `["everywhere", "topbottom", "nowhere"]` (the canonical `GapFillTarget` keys), default `"nowhere"`, `tool` in its `denied_scopes`;
  - `filter_out_gap_fill`: declared by both `classic-perimeters` and `infill-gap-fill`, with no `RegistryLoadError`.

  `cargo test -p slicer-config --test registry_census_tdd -- gap_fill_target`
  - **Default and Object scope through `resolve_scope_stack`.** Over that registry, a `ScopedConfig` that never states the key resolves `gap_fill_target` to `"nowhere"`. A `ConfigScope::Object` statement of `"everywhere"` resolves to `"everywhere"` for that object's target only. `cargo test -p slicer-config --test resolver_validation_tdd -- gap_fill_target_resolves_default_and_object_scope`
- **AC-11** (`offset_open_polylines`, canonical `etOpenButt` + `jtSquare`). The polyline (0,0)→(10,0) mm with `delta = 0.2` yields one ExPolygon equal to the rectangle `[0,10] × [−0.2,0.2]`, ±1 unit, with no cap beyond the endpoints. An L-polyline (0,0)→(10,0)→(10,10) with `delta = 0.2` yields area `7.993137 ± 0.001` mm². The derivation goes in the test comment:
  - the two butt-ended bands are `4.0 + 4.0`;
  - minus the inner overlap `[9.8,10] × [0,0.2]`, which is `0.04`;
  - plus the convex-corner square join `δ² − δ²(√2 − 1)² = 0.04 − 0.006863`.

  Square joins are cut perpendicular to the bisector at distance δ, in both Clipper1 `jtSquare` and Clipper2 `JoinType::Square`. A round join or square ends would change the area. The helper compiles and passes without `--features host-algos`. `cargo test -p slicer-core --lib offset_open_polylines`
- **AC-12** (band boundaries and the four width keys; hand-derived from `Fill::_create_gap_fill`'s `min` / `max`).
  - **Fixture B(W, w).** One region with `top_shell_index = Some(0)`, `h = 0.2` and `gap_fill_target = "everywhere"`.
    - Top bucket `[0,10] × [−0.17, c + W]` mm, with `c = 0.5 · (w − 0.042920)`, the coverage half-width.
    - One prior path (0,0)→(10,0) of width `w`, matching the role's resolved width, as the holder would emit it.
    - The lower bucket edge lies inside coverage, so the only uncovered strip is the upper one, of width exactly `W`.
  - **Band edges at `w = 0.4`.** `s = 0.357080`, `min = 0.12 · s = 0.042850`, `max = 2 · s = 0.714159`. Expected `GapFill` path counts:
    - `W = 0.050` (just inside `min`) → 1;
    - `W = 0.036` (just outside `min`) → 0;
    - `W = 0.700` (just inside `max`) → 1;
    - `W = 0.730` (just outside `max`) → 0.
  - **The `max` edge moved by each width key.** At `w = 0.45`, `s = 0.407080` and `max = 0.814159`, so `W = 0.730` gives 1 path; the same strip gives 0 at `w = 0.4`. One case per key, each changing only that key from `0.4` to `0.45`:
    - `top_surface_line_width`, on a top `Some(0)` region;
    - `internal_solid_infill_line_width`, on a top `Some(2)` region. The role is `InternalSolidInfill`, and `top_surface_line_width` stays `0.4`, which proves the role reads its own key;
    - `initial_layer_line_width`, at `layer_index = 0`. At `layer_index = 1` the same config gives 0;
    - `line_width`, with every role width at the `0.0` auto sentinel.
  - **What it catches.** A wrong `min` or `max` factor, a wrong role-to-key mapping, or a missing first-layer branch each flips at least one count.
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- band_boundaries_and_width_keys`
- **AC-13** (`infill_overlap` → clip band `b`, D4.3).
  - **Setup.** One region (top `Some(0)`, `h = 0.2`, every width `0.4`, `line_width = 0.4`, `gap_fill_target = "everywhere"`) with two ExPolygons:
    - `E1 = [0,10] × [−0.5, 0.05]`, with path (0,0)→(10,0);
    - `E2 = [0,10] × [0.1, 0.55]`, with path (0,0.42)→(10,0.42);
    - both of width `0.4`, so `c = 0.178540`.
  - **`infill_overlap = 0.45` (default).** `b = max(0, −0.05 · 0.4) = 0`.
    - `E2`'s pieces are its own line only, so `C_E2 = [0.241460, 0.598540]`.
    - The uncovered strip is `[0.1, 0.241460]`, `0.141460` wide, which yields 1 path. Its spine is at `y = 0.170730 ± 0.005`, with width `0.141460 + 0.042920 = 0.184380 ± 0.005`.
    - `E2`'s top edge `0.55 < 0.598540`, so there is no upper strip.
  - **`infill_overlap = 1.0`.** `b = 0.5 · 0.4 = 0.2`.
    - `E2 ⊕ 0.2 = [−0.2, 10.2] × [−0.1, 0.75]` contains `E1`'s whole line, so `C_E2` gains `|y| ≤ 0.178540`.
    - The uncovered strip is `[0.178540, 0.241460]`, `0.062920` wide (inside `[min = 0.042850, max = 0.714159]`), which yields 1 path. Its spine is at `y = 0.210000 ± 0.005`, with width `0.105840 ± 0.005`.
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- infill_overlap_sizes_clip_band`
- **AC-14** (per-ExPolygon coverage; canonical per-expoly `no_overlap_expolygons` and fresh entity collection).
  - **Setup.** One top group (`Some(0)`) with two ExPolygons, `E1 = [0,10] × [−0.5, 0.15]` and `E2 = [0,10] × [0.16, 0.6]`, and one prior path (0,0)→(10,0) of width `0.4`. It lies inside `E1` and `0.16` mm from `E2`, so with `b = 0` its clip to `E2` is empty, although its coverage (`|y| ≤ 0.178540`) reaches into `E2`.
  - **Expected.** Exactly 1 `GapFill` path, in `E1`'s lower strip at `y ≈ −0.339270`. No `GapFill` vertex has `y > 0.155`.
    - `E2` has no piece inside it, so it is skipped.
    - `E1`'s upper part is fully covered.
  - **Counterfactual.** A region-wide coverage `C` with an `E ∩ C` skip test yields 2 paths.
  - **Case 2: a neighbour reaching into an ExPolygon that has its own path.** `E2 = [0,10] × [0.16, 0.95]` has its own path (0,0.75)→(10,0.75) of width 0.4. Re-derived from `polygons_covered_by_spacing`, with `c = 0.178540`:
    - **Per-`E` coverage of `E2`** is `[0.571460, 0.928540]`.
    - **The lower strip** `[0.16, 0.571460]` is `0.411460` wide, inside the band, so it yields exactly 1 path. Its spine is at `y = 0.365730 ± 0.005`, and its interior width is `0.411460 + 0.042920 = 0.454380 ± 0.005`.
    - **The upper sliver** `[0.928540, 0.95]` is `0.021460` wide, below `min = 0.042850`, so it yields none.
    - **Counterfactual.** Region-wide coverage, which lets `E1`'s line reach `y = 0.178540`, would shrink the strip to `0.392920` and give width `0.435840` at `y = 0.375`. A width check at ±0.005 separates the two.
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- coverage_is_per_expolygon`
- **AC-15** (linker-merged lines crossing wall-sharing siblings; ADR-0025 Amendment 2026-07-01). All cases use `h = 0.2`, `gap_fill_target = "everywhere"`, defaults `infill_overlap = 0.45` and `line_width = 0.4` (so `b = 0`), and top `Some(0)` with width `0.4`, giving `c = 0.178540`. Region A is `region_id = 1`, `wall_source_region_id = None`. Region B is `region_id = 2`, `wall_source_region_id = Some(1)`, same object.
  - **Case 1: side by side, single segment with no boundary vertex.**
    - **Setup.**
      - `E_A = [0,4] × [−0.5,0.5]` and `E_B = [4,10] × [−0.2,0.75]`.
      - A's solid bucket holds the linker-merged single segment (0,0)→(10,0). Its midpoint (5,0) lies in `E_B`, and it has no vertex at `x = 4`.
      - B's bucket holds (4,0.42)→(10,0.42).
    - **Expected pieces.** Clipping gives `E_A` the piece (0,0)→(4,0) and `E_B` the piece (4,0)→(10,0).
    - **Expected for `E_B`.** Coverage is `|y| ≤ 0.178540` plus `[0.241460, 0.598540]`. Exactly 2 `GapFill` paths:
      - spine `y = 0.210000 ± 0.005`, width `0.062920 + 0.042920 = 0.105840 ± 0.005`;
      - spine `y = 0.674270 ± 0.005`, width `0.151460 + 0.042920 = 0.194380 ± 0.005`;
      - none from the lower sliver `[−0.2, −0.178540]`, whose `0.021460` width is below `min = 0.042850`.
    - **Expected for `E_A`.** Exactly 2 `GapFill` paths at `|y| = 0.339270 ± 0.005`, width `0.364380 ± 0.005`.
    - **Both sides.** No `GapFill` segment of either region passes within `|y| < 0.173540`, i.e. `c − 0.005`.
    - **Counterfactuals.**
      - *Midpoint assignment* gives the whole segment to `E_B`, so `E_A` has no piece and emits 0 paths.
      - *Own-bucket coverage only* leaves `E_B`'s `[−0.2, 0.241460]` (`0.441460` wide) uncovered, and puts a spine at `y ≈ 0.020730`, inside A's line.
  - **Case 2: modifier B nested inside A (a ring).**
    - **Setup.**
      - `E_A` has contour `[2,8] × [4,6]` and hole `[3,7] × [4.2,5.8]`; `E_B = [3,7] × [4.2,5.8]`.
      - A's bucket holds the linker-merged single segment (2,5)→(8,5), whose midpoint (5,5) lies in `E_B`, plus its own segment (2.5,4)→(2.5,6).
      - B's bucket is empty.
    - **Expected pieces.** `E_A` gets (2,5)→(3,5), (7,5)→(8,5) and (2.5,4)→(2.5,6). `E_B` gets (3,5)→(7,5).
    - **Expected for `E_A`.**
      - Coverage is `|y − 5| ≤ 0.178540` over `x ∈ [2,3] ∪ [7,8]`, plus `x ∈ [2.321460, 2.678540]`.
      - So the left block's uncovered strip `[2.678540, 3] × [4, 4.821460]` (`0.321460` wide) joins the `0.2`-thick bottom band `[3,7] × [4,4.2]`, and both are inside the band. `E_A` therefore emits ≥ 1 `GapFill` path.
      - No `E_A` `GapFill` **segment** intersects `([2,3] ∪ [7,8]) × [4.826460, 5.173540]` (A's line coverage shrunk by 0.005). The check is a segment–rectangle intersection test, because a straight medial-axis spine may have no vertex inside the rectangle.
    - **Expected for `E_B`.** Its piece covers `|y − 5| ≤ 0.178540`. It emits exactly 2 paths, from the strips `[4.2, 4.821460]` and `[5.178540, 5.8]`, each `0.621460` wide and inside `max = 0.714159`. No `E_B` `GapFill` segment intersects `[3,7] × [4.826460, 5.173540]`.
    - **Counterfactual.** Midpoint assignment gives the crossing segment wholly to `E_B`. `E_A` keeps only the vertical segment, so the left-block strip `[2.678540, 3] × [4, 6]` stays uncovered through `y = 5`. Its spine at `x ≈ 2.839` then crosses the forbidden rectangle and prints over A's extruded line.
  - `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- linker_merged_lines_cover_every_crossed_expolygon`
- **AC-N1** (enum domain). `gap_fill_target = "sometimes"` makes `run_infill_postprocess` return a fatal `ModuleError` whose message contains `sometimes`, `everywhere`, `topbottom` and `nowhere`, and nothing is pushed. `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- rejects_unknown_target`
- **AC-N2** (ordering edge is load-bearing; exemption is scoped).
  - **(a)** The AC-7 pair with `infill-gap-fill`'s `after` removed sorts `com.core.infill-gap-fill` first, under packet 60's `(priority, module id)` tie-break.
  - **(b)** Two synthetic modules that both read and write `PerimeterIR` on `Layer::PerimetersPostProcess` still fail `validate_cycles` with `SchedulerError::CyclicDependency`.

  `cargo test -p slicer-scheduler --test scheduler_contract -- infill_postprocess_ordering_negative`
- **AC-N3** (accessor values on both legs; native `internal_solid_fill` gap closed).
  - **Off-stage defaults.** `perimeter_region_to_data` (`crates/slicer-wasm-host/src/marshal/in_.rs`) leaves the four new accessors at `0.0` / `None`, the same as the `Layer::PerimetersPostProcess` dispatch.
  - **Fixture for the `Layer::InfillPostProcess` enrichment.** Layer `SliceIR.z = 0.6`, `effective_layer_height = 0.3`, `top_shell_index = Some(3)`, `bottom_shell_index = Some(1)`, and a non-empty `internal_solid_fill`.
  - **Native leg.** `native_infill_postprocess_regions` yields exactly those values, including the `internal_solid_fill` polygons. Today that bucket is always empty natively, because `set_enriched_fields` never calls `set_internal_solid_fill`. `cargo test -p slicer-wasm-host --test contract -- infill_postprocess_view_identity`
  - **WASM leg, and both legs agree.** Extend the `sdk-infill-postprocess-view-guest` test guest (`crates/slicer-wasm-host/test-guests/sdk-infill-postprocess-view-guest/src/lib.rs`) to report `z`, `effective_layer_height`, both shell indices and `internal_solid_fill`. `actual_sdk_infill_postprocess_guest_and_native_observe_donor_projection` (`crates/slicer-wasm-host/tests/contract/sdk_view_transport_parity_tdd.rs`) then asserts the WASM observation equals the native one and equals the fixture values above. `cargo test -p slicer-wasm-host --test contract -- actual_sdk_infill_postprocess_guest_and_native_observe_donor_projection`
- **AC-N4** (absolute-width contract, D4.4). Each of `top_surface_line_width`, `internal_solid_infill_line_width` and `initial_layer_line_width` supplied to the module as `ConfigValue::FloatOrPercent { value: 112.5, is_percent: true }` makes `run_infill_postprocess` return a fatal `ModuleError` naming that key, and nothing is pushed. The same key as `FloatOrPercent { value: 0.45, is_percent: false }` is accepted and gives AC-12's `0.45` result. `cargo test -p infill-gap-fill --test infill_gap_fill_tdd -- unexpanded_percent_width_is_fatal`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report` (fix or waive findings in touched tests)
- `cargo xtask gen-config-docs --check` (after regenerating; expect only the `gap_fill_target` row and the added `infill-gap-fill` declarer)
- `cargo xtask build-guests --check; echo "exit=$?"` (expect `0` after `cargo xtask build-guests`)
- `mkdir -p target && cargo test -p infill-gap-fill 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- `cargo test -p slicer-core --lib offset_open_polylines` (no `host-algos`, which proves the helper builds for guests) and `cargo test -p slicer-core --features host-algos --no-fail-fast` (the arachne suite is unaffected)
- `cargo test -p slicer-scheduler --test scheduler_contract`
- `cargo test -p slicer-config --test registry_census_tdd` and `cargo test -p slicer-config --test resolver_validation_tdd`
- `cargo test -p slicer-wasm-host --test contract -- infill_postprocess` and `cargo test -p slicer-wasm-host --test contract -- actual_sdk_infill_postprocess_guest_and_native_observe_donor_projection`
- `cargo test -p slicer-runtime --test contract -- infill_postprocess` and `cargo test -p slicer-runtime --test contract -- wit_drift`
- `cargo test -p slicer-runtime --test e2e -- gap_fill_target_e2e` and `cargo test -p slicer-runtime --test e2e -- wedge_per_region_config_delivery_structural_canary` (padding/registry disjointness)
- `cargo test -p infill-linker` (no linker behaviour change)
- Closure only, after every command above is green: `cargo xtask test --summary --workspace`, dispatched to a sub-agent with a `FACT pass/fail` return. A default-config slice must not move, because `nowhere` is the default.

## Docs impact

- `docs/adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md`: new `## Amendment` adding `Layer::InfillPostProcess` / `InfillIR` to the Decision 3 self-cycle exemption, with `infill-gap-fill` `after` `infill-linker` as the motivating pair. `rg -q 'Layer::InfillPostProcess' docs/adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md`
- `docs/adr/0028-infill-postprocess-contract-prior-ir-and-partitioned-polygons.md`: new `## Amendment` covering five points. `rg -q 'com.core.infill-gap-fill' docs/adr/0028-infill-postprocess-contract-prior-ir-and-partitioned-polygons.md && rg -q 'ADR-0025.*Decision 2|Decision 2.*ADR-0025' docs/adr/0028-infill-postprocess-contract-prior-ir-and-partitioned-polygons.md`
  - **Correct the 2026-07-01 amendment, item 3.** It says "Per-region *config* remains invisible at this stage … a single global `ConfigView`". That is no longer true: since packet 131, `perimeter-region-view.config` is populated for this stage. The wasm leg resolves it in the `config` accessor through `indexed_region_origins` (`crates/slicer-wasm-host/src/host.rs`), and the native leg calls `PerimeterRegionView::set_config` in `native_infill_postprocess_regions`. `infill-gap-fill`'s per-region `gap_fill_target` (D5, AC-5) depends on it.
  - **Cross-reference ADR-0025 Decision 2.** Its "single `Layer::InfillPostProcess` module" is the single owner of path *connection*. `infill-gap-fill` connects nothing; it re-emits the linked paths and appends `GapFill` chains, so linking stays single-owner.
  - Multiple modules compose module-by-module on this stage.
  - `perimeter-region-view` gains `z`, `effective-layer-height`, `top-shell-index` and `bottom-shell-index`, with `infill-gap-fill` as the concrete consumer.
  - The re-emit obligation applies to every occupant.
- `docs/03_wit_and_manifest.md`: § Known claim IDs gains a `claim:infill-gap-fill` row in the non-fill table, and the `perimeter-region-view` bullet list gains the four accessors. `rg -q 'claim:infill-gap-fill' docs/03_wit_and_manifest.md && rg -q 'top-shell-index' docs/03_wit_and_manifest.md`
- `docs/01_system_architecture.md`: the `Layer::InfillPostProcess` stage block and its Stage I/O Contract row add `com.core.infill-gap-fill` (GapFill over linked solid fill, after the linker). `rg -q 'com.core.infill-gap-fill' docs/01_system_architecture.md`
- `docs/04_host_scheduler.md`: wherever packet 60 documents the self-cycle exemption and soft ordering, add `Layer::InfillPostProcess`. `rg -q 'com.core.infill-gap-fill' docs/04_host_scheduler.md`
- `docs/02_ir_schemas.md` § CONFIG_BLOCK padding: drop `gap_fill_target` from the example list of cosmetic padding keys, because it is now registry-emitted. `! rg -q 'gap_fill_target' docs/02_ir_schemas.md`
- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs`. `rg -q 'gap_fill_target' docs/15_config_keys_reference.md`
- `docs/DEVIATION_LOG.md`: no new row. D8 lists equivalences and two ticketed divergences. If Rule 8 surfaces an unexplained divergence, re-derive the next ID with `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1` at that moment, and only with human sign-off.

## Open questions

- [FWD] **Ticket 221 (item `14(a)`).** When it lands `top_surface_density` / `bottom_surface_density`, `infill-gap-fill` must skip a top or bottom group whose density is < 1. This is canonical's `params.density >= 1`, with `params.density = top_surface_density / bottom_surface_density` set in `group_fills`. Whoever lands 221 adds the read here.
- [FWD] **Ticket 227.** When `elefant_foot_layers_density` lands, solid groups on layers `1..=elefant_foot_compensation_layers` take the manipulated density from `Layer::make_fills`, and `infill-gap-fill` must skip them when it is < 1.
- [FWD] **Queue row 4 (`_12(c)`, narrow-internal-solid concentric).** Canonical `FillConcentricInternal::fill_surface_extrusion` never calls `_create_gap_fill`. When narrow internal-solid polygons are filled concentrically inside the `claim:top-fill` holder, this pass must exclude them, and that packet must expose how. One option is a distinct marker or role on those paths so that the D4.3 coverage test can skip their ExPolygons.
- [FWD] **WIT package version (ADR-0045).** Step 2 keeps `slicer:ir-handles@1.0.0` for the four additive host-provided accessors, following the `raft-fill` precedent (commit `c49f3410`). If ADR-0045 practice at implementation time requires a minor bump (`@1.1.0`) for additive imports, follow it, and update the version pins in `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` in the same step.
- [FWD] **Queue row 2 (`_13`).** If `*_line_width` keys are re-typed or re-based, `infill-gap-fill`'s shared declarations and its `RoleWidthContext` construction must change in the same step, or the registry reports a type disagreement.

## Context discipline

Read `OrcaSlicerDocumented/` only through a subagent. Do not edit anything under `docs/spec_packets/orca-feature-gaps_12_infill-pattern-holder-mapping/`, which is being re-authored concurrently.

## Closure record

**Status.** Implemented on `pkt/63-next`. Every acceptance criterion above is green, and every gate in § Verification ran in this worktree.

**Rule 8 differential.** Installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` — the G-code it writes is headed `generated by OrcaSlicer 2.5.1`. Oracle `OrcaSlicerDocumented` HEAD `3e1daccd`. Presets: `target/orca-vendor` (`Bambu Lab X1 Carbon 0.4 nozzle` machine, `0.20mm Standard @BBL X1C` process, `Generic PLA` filament), materialised by `prepare_orca_vendor.ps1`. Closure script: `target/rule8-gap-fill/run_differential.py` (models, runs, parser, table); raw evidence in `target/rule8-gap-fill/results.json` and `table.md`. No Orca output is committed.

Matched keys pinned identically on both sides (`--key=value` overrides on the Orca CLI, the same keys in the `pnp_cli --config` JSON): `wall_generator=arachne`, `wall_loops=2`, `top_shell_layers=4`, `bottom_shell_layers=4`, `layer_height=0.2`, `initial_layer_print_height=0.2`, `sparse_infill_density=20`, `line_width=outer_wall_line_width=inner_wall_line_width=initial_layer_line_width=top_surface_line_width=internal_solid_infill_line_width=0.4`, `brim_width=0`, `skirt_loops=0`, `enable_arc_fitting=0`, `elefant_foot_compensation=0`, `filter_out_gap_fill=0.5`. `arachne` on both sides means no wall-side `Gap infill` exists, so every gap block is fill-side.

Metric: per layer, the set of layers carrying a `Gap infill` block, the number of E-carrying moves, the total extruded filament length, and the min/max bead width derived from E per mm (`width = E * pi * (1.75/2)^2 / (length * layer_height)`). Orca labels the feature `; FEATURE: Gap infill` and starts layers with `; CHANGE_LAYER`; `pnp_cli` uses `;TYPE:Gap infill` and `;LAYER_CHANGE`. Both are parsed.

| case | layers (Orca) | layers (PnP) | moves O/P | E mm O/P | w_min O/P | w_max O/P |
|---|---|---|---|---|---|---|
| M1 nowhere | — | — | 0/0 | 0.0/0.0 | — | — |
| M1 topbottom | 0,14 | 0,14 | 17/443 | 0.042/7.095 | 0.058/0.090 | 0.215/0.256 |
| M1 everywhere | 0,1,2,3,11,12,13,14 | 0,1,2,3,12,13,14 | 133/1431 | 1.499/23.112 | 0.058/0.082 | 0.350/0.256 |
| M2 nowhere | — | — | 0/0 | 0.0/0.0 | — | — |
| M2 topbottom | — | 0,29 | 0/408 | 0.0/4.886 | —/0.086 | —/0.206 |
| M2 everywhere | 1,2,3,26,27,28 | 0,1,2,3,27,28,29 | 6/1444 | 0.806/16.389 | 0.350/0.085 | 0.350/0.221 |
| M3 nowhere / topbottom / everywhere | — | — | 0/0 | 0.0/0.0 | — | — |
| M1 filter 0.0 | 0,1,2,3,11,12,13,14 | 0,1,2,3,12,13,14 | 162/1499 | 1.545/23.184 | 0.055/0.082 | 0.350/0.359 |
| M1 filter 3.0 | 1,2,3,11,12,13 | 0,1,2,3,12,13,14 | 18/1050 | 1.030/21.245 | 0.165/0.082 | 0.350/0.256 |
| M1 first-layer width 0.5 | 0,1,2,3,11,12,13,14 | 0,1,2,3,12,13,14 | 134/1238 | 1.511/19.691 | 0.064/0.082 | 0.350/0.282 |
| M3 layer height 0.3 | — | — | 0/0 | 0.0/0.0 | — | — |

**Agreements.**

- `gap_fill_target = nowhere` produces zero fill-side gap fill on both slicers for all three models — the canonical default, and the reason a default-config slice does not move.
- M3 (the 1.6 mm rib) produces no gap fill on either slicer in any case: after walls the remaining solid strip is fully covered.
- M1 `topbottom` produces exactly the same layer set on both slicers (`{0, 14}`): the first and last layers, i.e. exactly the exposed bottom/top surfaces.
- `filter_out_gap_fill = 3.0` reduces the population on both slicers, and on Orca it removes layer 0 and the last layer entirely (only longer chains survive).
- `layer_height = 0.3` on M3 and the first-layer width case both keep the same layer sets per slicer.

**Disagreements, explained.**

1. **PnP emits 15-70x more gap-fill material than Orca on M1/M2.** Root cause measured in this session, not guessed: PnP's solid fill emits lines whose perpendicular spacing is `0.406 mm` while each line's point width is `0.400 mm` (M2, layer 3, 98 lines at 45 degrees; width min/median/max `0.399/0.400/0.401`; adjacent-line offsets `0.405/0.406/0.407`). Canonical couples the two: `Layer::make_fills` fills with `flow.with_spacing(distance)`, so an emitted line's width is `distance + h * (1 - PI/4)`, and `ExtrusionPath::polygons_covered_by_spacing` — whose band is `0.5 * (w - h * (1 - PI/4))` per side — then covers exactly the spacing. PnP keeps `width = line_width` while `_adjust_solid_spacing` widens the spacing, so every pair of adjacent solid lines leaves a `~0.049 mm` sliver. That sliver sits above this pass's `min = 0.12 * s = 0.0428` and is therefore reconstructed as a gap-fill chain on every solid layer. The gap-fill pass is faithful; the input fill geometry is not. This is a fill-holder width/spacing coupling gap, not a change this packet makes, so no `DEV-` row is filed (D8 is unchanged). **Rule 9 deferral candidate:** file a packet for "solid fill emits `width = line_width` while spacing is the adjusted spacing, so fill-side gap fill reconstructs a sliver between every pair of solid lines", with the measurement above as the acceptance hook.
2. **Layer-set deltas follow from (1).** M1's layer 11 and M2's one-layer offset at each end are layers where PnP's sliver population crosses `min` and Orca's does not; M2 `topbottom` fills `{0, 29}` on PnP only because PnP's exposed layers carry those slivers. Same root cause, same deferral candidate.
3. **The proposed ±10 % length tolerance is not met on M1/M2.** Given (1), the two slicers are not comparing the same uncovered area, so length agreement cannot be a closure criterion until the holder coupling lands. Layer sets, the `nowhere` identity, the `topbottom` scope on M1 and the `filter_out_gap_fill` direction all agree, and the pass's own arithmetic is pinned exactly by AC-1 to AC-15.

**Review artifacts** (not committed; for human visual check): `D:\slicerProject\review_artifacts\gcode\pkt63-gap-fill-off.gcode` (wedge, `gap_fill_target = nowhere`, 0 `;TYPE:Gap infill` blocks) and `D:\slicerProject\review_artifacts\gcode\pkt63-gap-fill-on.gcode` (same model and config with `gap_fill_target = everywhere`, 175 `;TYPE:Gap infill` blocks). Both carry the effective value in the `CONFIG_BLOCK`, which is the proof that the deleted padding twin no longer shadows the registry value.

**Default-config invariance evidence.** AC-8 (`infill_gap_fill_chain_nowhere_is_identity`) asserts the committed `InfillIR` equals the linker's commit exactly, AC-9 asserts a `nowhere` slice emits zero gap blocks, and the Rule 8 `nowhere` rows above are empty on both slicers. Those three checks replace a byte diff against a pre-step build (which would need a second full workspace build); they pin the same property — `nowhere` is the default and changes nothing.

**Step-5 negative runs recorded.** Each AC was watched red against the broken variant the implementation plan names: no coverage subtraction (AC-1), a wrong `min` factor and a wrong `max` factor (AC-12: the `W = 0.036` / `0.730` pair), dropping the `stInternalSolid` gate (AC-2), dropping the `h * (1 - PI/4)` term (AC-4), region-wide coverage (AC-14 case 1: 2 paths; case 2: width `0.435840`), coverage from the region's own paths only and midpoint assignment (AC-15 case 1: a spine at `y ~ 0.0207`, `E_A` 0 paths), `b` hardcoded to 0 (AC-13 at `infill_overlap = 1.0`: width `0.184380` instead of `0.105840`), and accepting a percent width (AC-N4). Two fixture drifts were found and fixed while doing this: the skip test must not drop band-only pieces from coverage (AC-13), and first-layer role resolution masks `top_surface_line_width` at `layer_index = 0`, so those fixtures run at layer 1.

**Extra work not in the plan.** The selected-transport native enrichment (`native_transport_infill_postprocess_regions`, `crates/slicer-wasm-host/src/marshal/native.rs`) is a second, parallel copy of the legacy `set_enriched_fields`; it needed the same five fields, otherwise the native leg and the WASM leg disagreed on the new accessors.
