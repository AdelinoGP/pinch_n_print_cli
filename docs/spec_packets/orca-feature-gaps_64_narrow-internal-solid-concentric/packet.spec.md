---
packet: orca-feature-gaps_64_narrow-internal-solid-concentric
status: implemented
---

# Narrow internal-solid detection with a concentric override inside every internal-solid holder

## Goal

Every `claim:internal-solid-fill` holder (`rectilinear-infill`, `gyroid-infill`, `monotonic-infill`) splits its region's internal-solid area with a port of canonical `split_solid_surface`. It fills the normal part with its own pattern and the narrow part with a port of canonical `FillConcentricInternal`, gated by `detect_narrow_internal_solid_infill` (default `true`). The narrow polygons are published as an `InfillIR` polygon bucket, so `infill-gap-fill` can skip them.

## Why

Canonical `group_fills` (`Fill/Fill.cpp`) runs `split_solid_surface` on every `stInternalSolid` surface fill when `detect_narrow_internal_solid_infill` is set. That split yields a normal part and a narrow part:

- When the narrow part is empty, nothing changes.
- When the normal part is empty, the whole fill switches to `ipConcentricInternal`.
- Otherwise the narrow ExPolygons move to a new `SurfaceFill` with the same parameters and `pattern = ipConcentricInternal`.

`FillConcentricInternal::fill_surface_extrusion` fills that part with Arachne variable-width loops. It overrides `Fill::fill_surface_extrusion`, so it never reaches `Fill::_create_gap_fill`. The port has none of this. The key appears nowhere under `crates/` or `modules/`, and it has no `ORCA_CONFIG_PADDING` or `ORCA_CONFIG_REJECTED_KEYS` row. Every internal-solid sliver is therefore scan-filled.

Ticket 212 (Packet Queue row #4) splits this work out of the legacy `_12` draft (its `_12(c)` part, triage row 12 in `docs/specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md`). Re-grounding showed that the legacy design (legacy `design.md` DIV-8 and DIV-9, `requirements.md` In-Scope item 6, recovered from `git show HEAD:`) fails in five places:

1. **It applied the geometric-core branch to every pattern.** Canonical uses that branch only for patterns that are not line-based. For `ipRectilinear`, `ipMonotonic`, `ipMonotonicLine` and `ipAlignedRectilinear` it takes a line-based branch instead. That branch has a 4·s threshold rather than 2·s. It is direction-dependent, and it includes an anti-vibration filter. Canonical's default internal-solid pattern (`monotonic`) and the port's default holder (`rectilinear-infill`) both take the line-based branch, so the legacy "divergence" changed the most common case. Map Rule 4 permits only divergences that are better than canonical, and this one is coarser.
2. **It used fixed-spacing concentric offsets.** Canonical uses `Arachne::WallToolPaths`, which fills the narrow thickness exactly with variable-width beads.
3. **Its premise is stale.** It said the port has no internal-solid domain and that `claim:top-fill` owns that domain. Packet `orca-feature-gaps_12_infill-pattern-holder-mapping` creates `claim:internal-solid-fill` and gates every `InternalSolidInfill` emission on it.
4. **It said nothing about the linker, order locks, or gap fill.**
5. **It did not say where the narrow area's fill comes from.** It did not show that no area leaves the region (map Notes: "When porting an override model onto a partition model, name where the unclaimed area goes").

## Scope

- In:
  - `slicer_core::narrow_solid`, an ungated geometry kernel. It ports `split_solid_surface` (both branches), `filter_vibrating_extrusions` (`Fill/Fill.cpp`, with its `LineNode` helpers) and the normal-part clip domain for raw emitters.
  - `slicer_core::shortest_path::chain_points`, ungated. It ports `chain_points` (`ShortestPath.cpp`), used by `reorder_by_shortest_traverse`.
  - `slicer_core::variable_width::{thick_polyline_to_extrusion_paths_2, clip_end, to_thick_polyline}`, ungated. The first ports the function of the same name (`VariableWidth.cpp`); `clip_end(thick: &mut ThickPolyline, distance_mm: f64)` ports canonical `Polyline::clip_end` (`Polyline.cpp`) onto the per-point-width `ThickPolyline`; `to_thick_polyline(line: &ExtrusionLine) -> ThickPolyline` ports `Arachne::to_thick_polyline` (`Arachne/utils/ExtrusionLine.hpp`). All three are **create-if-absent / consume-unchanged** with packet 14 (see Depends on).
  - `slicer_sdk::concentric_internal`, which ports `FillConcentricInternal::fill_surface_extrusion` over `slicer_sdk::host::generate_arachne_walls`, and the shared `concentric_arachne_params` builder that packet 14's `concentric-infill` also consumes.
  - The narrow-polygon channel:
    - `InfillRegion.narrow_internal_solid_fill` (IR);
    - `infill-output-builder.push-narrow-internal-solid-fill` and the `prior-infill-region.narrow-internal-solid-fill` field (WIT);
    - the SDK builder method;
    - both marshal legs, commit merging, and both legs' emptiness predicates.
  - `infill-linker` re-emits that bucket verbatim (ADR-0028 full re-emit contract).
  - Integration into `rectilinear-infill`, `gyroid-infill` and `monotonic-infill`.
  - Keys:
    - `detect_narrow_internal_solid_infill` (new);
    - `seam_gap` (new registry declaration; its `ORCA_CONFIG_PADDING` row is deleted);
    - `nozzle_diameter` (shared reader).
  - A conditional `infill-gap-fill` exclusion edit (D7).
  - The WIT major-version migration (`slicer:ir-handles@2.0.0`, `slicer:layer-infill-postprocess@2.0.0`) and every pin/consumer listed in D6 and AC-13.
  - The ADR-0028 amendment, the `D-104f` deviation-row update, docs, and the guest rebuild.
- Out:
  - Merging same-setting sibling regions before the split. Canonical `group_fills` merges first and then splits; the port splits per region. Filed by 212 as [ticket 264](../../specs/orca-feature-gap/issues/264-narrow-internal-solid-split-across-sibling-regions.md).
  - Arachne parameters taken from the minimum nozzle over all extruders. Canonical `FillConcentricInternal` uses `*min_element(nozzle_diameter.values)`; the port reads the region's scalar `nozzle_diameter`. Filed by 212 as [ticket 265](../../specs/orca-feature-gap/issues/265-min-nozzle-across-extruders-for-concentric-arachne.md). Output is identical on single-nozzle machines.
  - Wall-side `seam_gap` loop clipping (`GCode::extrude_loop`): [ticket 214](../../specs/orca-feature-gap/issues/214-reauthor-retraction-and-scarf-seam.md) (scarf/seam re-authoring).
  - Narrow-island wall classification in `classic-perimeters`: [ticket 224](../../specs/orca-feature-gap/issues/224-restore-canonical-narrow-island-classification.md), reference only. That is a different canonical rule (`PerimeterGenerator.cpp`). It changes the solid areas this packet receives, not the split.
  - Changing default holders: [ticket 246](../../specs/orca-feature-gap/issues/246-rule-canonical-default-fill-holders.md). Rectilinear's line direction and alternation: [ticket 250](../../specs/orca-feature-gap/issues/250-rectilinear-infill-layer-alternation-and-anchor.md). The split follows whatever direction the holder emits.
  - Canonical's void-extension `stInternalSolid` fill (`has_internal_voids` in `group_fills`): [ticket 247](../../specs/orca-feature-gap/issues/247-bridge-and-void-solid-pattern-coupled-to-top-pattern.md).
  - The `infill-gap-fill` module itself: packet `orca-feature-gaps_63_infill-gap-fill`. This packet does not amend that packet; see D7.

## Depends on

- `orca-feature-gaps_12_infill-pattern-holder-mapping` (`status: draft`). This packet consumes:
  - `claim:internal-solid-fill` and `SliceRegionView::should_emit(ExtrusionRole::InternalSolidInfill)` mapped to it. **Today `should_emit` has no `InternalSolidInfill` arm** (`crates/slicer-sdk/src/views.rs`): the `_ => return true` fallthrough emits every `InternalSolidInfill` path regardless of held claims. Packet 12 adds the arm, and only then is AC-7's `top_shell_index = Some(0)` / `Some(1)` domain auditable as a held-claims gate;
  - `com.core.monotonic-infill` and `slicer_core::fill_lines::{fill_surface_by_lines, LinesParams}`;
  - the ADR-0025 amendment that lets a module clip to a canonical pattern-specific boundary.

  Implementation must wait until packet 12 is `implemented`. Before Step 5, re-derive those symbol names and shapes from the tree. Ticket 212's row #1 record says packet 12 carries a known AC-7 false-green that is fixed during `/swarm`. This packet does not rely on AC-7.
- `orca-feature-gaps_14_top-bottom-surface-keys` (`status: draft`; sibling, no ordering constraint). It shares five things with this packet: `slicer_core::shortest_path::chain_points`, `slicer_core::variable_width::{thick_polyline_to_extrusion_paths_2, clip_end, to_thick_polyline}`, the `seam_gap` declaration (including its canonical `min = 0` bound) and padding-row deletion, and `slicer_sdk::concentric_internal::concentric_arachne_params`. Whichever lands first creates each one; the other consumes it unchanged — same signature, same field set, same arithmetic, no reordering. Do not edit packet 14; its author is tightening its side.
- `orca-feature-gaps_63_infill-gap-fill` (`status: draft`): no dependency. D7 states the obligation for whichever of the two packets lands second.
- ADRs grepped and read for the touched seams. Each is conformed to, not merely cited:
  - 0023 (`boostvoronoi` crate choice, degeneracy handling): the concentric fill calls the existing `slicer_core::arachne` pipeline built on that crate; this packet adds no Voronoi code and no second Arachne.
  - 0025 (raw emit, linker containment): the normal parts of `rectilinear-infill` and `gyroid-infill` are clipped to the pattern-specific boundary packet 12's amendment permits.
  - 0027 (gyroid multi-role holder): `gyroid-infill` keeps its `claim:internal-solid-fill` role and gains the split inside its own `run_infill`.
  - 0028 (InfillPostProcess re-emit contract; amended here): `infill-linker` re-emits the new polygon bucket verbatim, and the amendment records the bucket.
  - 0035 (Arachne emission/transitions are faithful algorithm-level ports): the port calls the faithful `slicer_core::arachne` emission; it does not re-implement junctions, transitions, `removeSmallLines` or `simplify`.
  - 0036 (`LimitedBeadingStrategy` faithful port): `max_bead_count = 2·loops_count` is the even cap canonical computes; no beading code changes here.
  - 0043 (Arachne widths derive from canonical flows; `ArachneParams` may be built directly): this packet builds `ArachneParams` directly from canonical `min_spacing`, not from user Arachne keys, and applies spacing→width exactly once.
  - 0044 (the world version is a changelog annotation, not identity; typed shared packages are the enforcement channel): the version moved here is the shared package `slicer:ir-handles`, not a `wit-world` annotation.
  - 0045 (per-stage versioned packages): the `prior-infill-region` field addition is a shared-type break, so `slicer:ir-handles` majors to `@2.0.0` and the stage whose `run` parameter carries the record, `slicer:layer-infill-postprocess`, majors to `@2.0.0` (D6, AC-13). The `layer-preparation` package's `include` of that stage world moves with it while `layer-preparation` itself keeps `@1.0.0`, and `layer-infill` keeps `@2.0.0`: only the package that changed majors. Every guest is rebuilt; no dual-version adapter.
  - 0062 / 0063 (order lock, self-clipping): one tag per narrow ExPolygon; the linker passes the locked paths through.
  - 0069 (scope eligibility is a per-key deny list): `detect_narrow_internal_solid_infill` and `seam_gap` are canonical `PrintObjectConfig` / `PrintRegionConfig` keys and deny `tool`; `nozzle_diameter` keeps its existing denials.
  - 0076 (holder-only pattern selection; conformance);
  - 0077 (no touched seam).

## Design notes

### D1. Seam decision: a shared kernel called inside each holder, not a host split

The narrow split depends on the pattern. Canonical `split_solid_surface` chooses its branch from `fill.params.pattern`. The line-based branch rotates the polygon by the fill's own line angle (`base_angle = params.angle + π/2`, plus the per-layer alternation) before it reconstructs normal areas from scan sections.

The port has two seams that could host the split:

- **A host-side split** of the partition into a new `SlicedRegion` sub-bucket (`sync_perimeter_infill_areas_into_slice`, `crates/slicer-runtime/src/region_partition.rs`) would need the holder's pattern class and its line direction. That means a host-side table from holder name to behaviour. ADR-0076 holder-only selection and Rule 4 ("not as host-side special cases") both forbid such a table, and a community holder could not take part in it. **Rejected.**
- **A separate holder** for the narrow part is impossible. The claim seam is per region, and the narrow part is a sub-region of one region's internal-solid area (map Note on internal-solid, ticket 35). **Rejected.**

**Chosen:** the split and the concentric fill are shared kernels (`slicer_core::narrow_solid`, `slicer_sdk::concentric_internal`). Every internal-solid holder calls them, passing its own branch and line direction. A community holder opts in by calling them and declaring the key. Rule 4's trigger test does not fire. The concentric override is a geometry-driven branch inside the holder, as it is in canonical. It is not a user choice between modules.

### D2. Which area is split, and where every part goes (partition conservation)

**The domain.** Per region, `G = union_ex` of every polygon the holder emits as `InternalSolidInfill`. Under packet 12 that means three sources:

- `top_solid_fill` when `top_shell_index` is `Some(n ≥ 1)`;
- `bottom_solid_fill` when `bottom_shell_index` is `Some(n ≥ 1)`;
- the whole `internal_solid_fill` bucket.

They are unioned because canonical `group_fills` merges same-parameter `stInternalSolid` surfaces into one `SurfaceFill` and unions them before splitting. The port's union is `union_ex`: canonical applies its `ClipperSafetyOffset` (10 nm) to that union, which is sub-unit here and therefore dropped as a recorded equivalence (see Unit handling below). Splitting each bucket separately would call two adjacent strips, each 0.6 mm wide, narrow, when together they are a 1.2 mm area (AC-7). Exposed depth-0 top and bottom surfaces are never split (canonical guard: `surface_type != stInternalSolid`).

**The split** (`split_solid_surface`, written out):

- **Spacing.** `s = slicer_core::flow::line_width_to_spacing(w, h)`, where `w = resolve_role_width(InternalSolidInfill, …)` and `h = effective_layer_height`. This is canonical `fill.params.spacing = flow.spacing()`, whatever pitch the holder's own lines use.
- **Geometric-core branch** (holders whose canonical pattern is not line-based: `gyroid-infill`). Per ExPolygon `E`:
  - `core = intersection(E, offset2_ex(E, −s, +s, Miter, 3.0))` (canonical's `opening(E, s, s)` with miter joins; in-tree `slicer_core::polygon_ops::opening` takes one distance, so spell it via `offset2_ex`);
  - if `core` is empty, the whole `E` is narrow;
  - otherwise `narrow ∪= E ∖ core` and `normal ∪= E ∩ core`.

  This is an exact partition. An area narrower than 2·s is narrow.
- **Line-based branch** (`rectilinear-infill`, `monotonic-infill`), with input `φ`, the direction of the scan lines the holder emits on this layer:
  1. `aligning = π/2 − φ`. This equals canonical `−base_angle + π` with `base_angle = φ + π/2`, mod π. Rotate `E` by `aligning` (the scan lines become vertical) and take `bb = extents(E)`.
  2. `inner = intersection(E, opening(E, 2s, 3s))`, i.e. `offset2_ex(E, −2s, +3s)` with miter joins, then `inner = offset(inner, −(0.5·s − overlap))`. Here `overlap = 0`: `SurfaceFillParams::overlap` defaults to `0.` and `group_fills` never sets it.
  3. Place vertical lines at `x_i = bb.min.x + i·s` for `i < n`, where `n = ceil((bb.max.x − bb.min.x)/s)` (canonical computes it in scaled integer units as `(w_units + s_units − 1) / s_units`, the same ceiling). Canonical also builds one extra line at `bb.min.x + n·s + 0.5·s`, but it pushes that line past index `n` while both the line loop and the section loop run `i < n`, so the extra line is never read. It is canonical dead code; the port does not need it and must not include it in the section scan. Each section between consecutive intersections with `inner`'s edges is kept when its midpoint is inside `inner` and `|Δy| > s`.
  4. Apply `filter_vibrating_extrusions`:
     - `MAX_LINE_LENGTH_TO_FILTER = 4 mm`;
     - `MAX_SKIPS_ALLOWED = 2`;
     - `MIN_DEPTH_FOR_LINE_REMOVING = 5`;
     - propagation and removal exactly as `can_line_note_be_removed` / `propagate_line_node_remove`.
  5. Reconstruct `normal_areas` from the sections:
     - widen each section by `±0.5·s` in y;
     - run the `TracedPoly` lows/highs walk, with reconnection when the squared distance is `< (2s)²`, else a `±0.5·s` x-step. Copy canonical's candidate choice exactly: the distance test and the appended points use `candidates_begin->a` / `candidates_begin->b`, not the loop's `candidate`, even when `candidates_begin` is already in `used_segments`;
     - close a `TracedPoly` when `!segment_added`, i.e. when no **unused** candidate remains in the `upper_bound` y-range. Canonical's comment calls this "zero or multiple overlapping segments", but the code closes on the absence of an unused candidate in range, not on a count of overlaps.
  6. Rotate back by `−aligning`. Then `normal_ex` is canonical's `normal_fill_areas_ex = union_safety_offset_ex(normal_fill_areas)`, realized in the port as `union_ex(normal_areas)` with the 0-unit offset of Unit handling; `narrow = diff_ex(E_all, normal_ex)`.
  7. **Merge step.** Each narrow ExPolygon whose `offset_ex(−0.5·s)` is empty, and which intersects `normal_ex` after `offset_ex(+0.3·s)`, moves into `normal_ex`.
  8. If `narrow` is empty, there is no split. Otherwise `normal = intersection_ex(offset_ex(normal_ex, +0.5·s), E_all)`.

  The branch keeps each feature that the scan lines cross with long, stable sections. A strip narrower than 4·s is narrow everywhere beyond about `s` from a wider area. A wider strip is narrow when the lines cross it in a run of more than five short sections, which is the anti-vibration filter (AC-2).
- **Unit handling.** Canonical constants are relative to `s` or absolute in mm (4 mm). Convert them with `mm_to_units`. Canonical's `split_solid_surface` `normal_fill_areas_ex` (step 6) calls `union_safety_offset_ex`, which applies `ClipperSafetyOffset` (10 nm, sub-unit), so the port uses `union_ex` (0-unit offset) and records that as an equivalence (as packet 63 D4 did); `group_fills`' same-parameter merge uses plain `union_ex` with no offset, so the port is identical there. The port has no `AABBTreeLines::LinesDistancer`. Sorted line/edge intersections plus a point-in-ExPolygon test are equivalent, because the only queries are `intersections_with_line<true>` (sorted) and `outside(midpoint) < 0`.

**Where every part goes (conservation).**

- `normal ∪ narrow = G` exactly, on both branches.
- The core branch is a partition: `normal ∩ narrow = ∅`.
- The line-based branch overlaps by design. `normal ∩ narrow` lies within `0.5·s` of the narrow boundary (canonical's "expand the normal infills to avoid gaps").
- Both parts stay in the **same region, under the same claim, with the same role** (`InternalSolidInfill`, canonical `erSolidInfill`), and the same module fills them:
  - the holder's own pattern fills `normal`;
  - `slicer_sdk::concentric_internal` fills `narrow`.
- No area is handed to another region, claim, or holder, and none is dropped. AC-3 and AC-8 assert the area identity and the per-part path coverage.
- With the key `false`, or `narrow` empty, the holder emits exactly what it emits today (AC-N1).

### D3. Normal-part emission per holder

- **`monotonic-infill` (self-clipping, order-locked).** It passes `normal` to `slicer_core::fill_lines::fill_surface_by_lines` in place of the bucket polygons. The kernel applies canonical's own inset (`ExPolygonWithOffset`), so this is canonical-exact.
- **`rectilinear-infill` (scan segments clipped to the input ExPolygon) and `gyroid-infill` (raw waves).**
  - These rely on the linker for the wall-side inset (ADR-0025). At the normal/narrow interface there is no bucket boundary, so the linker would not inset. In the gyroid case it would also leave waves in the narrow area, because the linker clips to the whole bucket.
  - Each therefore clips its normal-part output to `raw_emitter_clip_domain(split, s) = offset(normal, −0.5·s) ∪ (normal ∖ offset(narrow, +0.5·s))`. This is the module-side pattern-specific boundary that packet 12's ADR-0025 amendment permits.
  - At the interface the result is canonical's `Fill::fill_surface` inset `−0.5·s`. That is `normal_ex`'s boundary on the line-based branch and `core ⊖ 0.5·s` on the core branch.
  - Wall-side boundaries keep their pre-packet linker semantics.
- **Grouping is conditional.** When `narrow` is non-empty, the normal part is emitted over the union-derived `normal`, not per bucket. All three sources share one role, so the role partition is unchanged.

### D4. Narrow-part fill: `slicer_sdk::concentric_internal::fill_concentric_internal`

This ports `FillConcentricInternal::fill_surface_extrusion`. It runs per narrow ExPolygon `N`.

- **Fill domain.** Canonical fills `no_overlap_expolygons ∩ N`. The port's buckets are already no-overlap (packet 63 D4.1), so the domain is `N`.
- **Loop count.** `loops_count = max(bbox(N.contour).w, .h) / s + 1`, using integer division, then cast to `u32` for the builder. It is a cap only, so the 1 nm versus 100 nm rounding is an equivalence.
- **Arachne call.** `slicer_sdk::host::generate_arachne_walls(&[N], &concentric_arachne_params(s, d, h, loops_count, 0.4))`. Take the first tuple element, which corresponds to canonical `getToolPaths()`, not `inner_contour`.
- **Shared parameter builder.** The table below is realized once, in
  `pub fn slicer_sdk::concentric_internal::concentric_arachne_params(min_spacing_mm: f64, nozzle_mm: f64, layer_height_mm: f64, loops_count: u32, wall_transition_length_mm: f64) -> slicer_sdk::host::ArachneParams`.
  `fill_concentric_internal` builds through it with `wall_transition_length_mm = 0.4`. Packet 14's `concentric-infill` (`FillConcentric`) consumes the same builder unchanged with `wall_transition_length_mm = 1.0·nozzle`; the two callers must never restate the table. **Create-if-absent / consume-unchanged:** whichever of packets 14 and 64 lands first creates the builder; the other extracts it (if it already exists inline) without changing any field, then calls it. Packet 14's AC that compares `concentric_arachne_params(s, 0.6, 0.2, n, 0.4)` with this table field by field is the cross-packet guard.

  | Field | Value | Canonical source |
  |---|---|---|
  | `optimal_width`, `preferred_bead_width_outer` | `s` | `bead_width_0 = bead_width_x = min_spacing` |
  | `max_bead_count` | `2·loops_count` | `WallToolPaths::generate` |
  | `distribution_count` | `1` | |
  | `transition_filter_dist` | `0.25·d` | `wall_transition_filter_deviation` (see the name collision below) |
  | `min_central_distance` | `0` | |
  | `min_length_factor` | `0.5` | |
  | `min_width` | `s` | inert: `remove_small_lines` ignores its `_min_width` argument and derives the length threshold per line from that line's own minimum junction width (`crates/slicer-core/src/arachne/remove_small.rs`), so this field changes nothing; `s` is passed only so the struct's shape matches every other `ArachneParams` call |
  | `print_thin_walls` | `true` | `fill_outline_gaps` |
  | `min_feature_size` | `0.25·d` | |
  | `min_bead_width`, `initial_layer_min_bead_width` | `0.85·d` | |
  | `layer_height` | `h` | |
  | `wall_transition_length` | `0.4` mm | |
  | `wall_transition_angle` | `10°` in radians | |
  | `outer_wall_offset` | `0` | `wall_0_inset` |
  | `is_initial_layer`, `is_bottom_layer`, `is_topmost_layer` | `false` | `is_top_or_bottom_layer = false` |
  | `smallest_line_segment_squared` | `0.25` mm² | `meshfix_maximum_resolution() = 0.5` mm |
  | `allowed_error_distance_squared` | `0.000625` mm² | `meshfix_maximum_deviation() = 0.025` mm |
  | `maximum_extrusion_area_deviation` | the SDK default | |
  | `wall_sequence` | `WallSequence::InnerOuter` | `getToolPaths()` order: `reorder_by_region_order(..., matches!(wall_sequence, WallSequence::OuterInner))` in `crates/slicer-core/src/arachne/pipeline.rs` passes `false` for `InnerOuter`, which is canonical's order |

  Here `d` is `nozzle_diameter`. These values are local to this call; canonical builds its own `WallToolPathsParams` here and ignores the user's Arachne keys.

  **Name collision (N4).** The port field `ArachneParams::transition_filter_dist` is **not** canonical `WallToolPaths::generate`'s fixed `transition_filter_dist = 100 mm`. It carries canonical `allowed_filter_deviation`, i.e. `WallToolPathsParams::wall_transition_filter_deviation` (`0.25·d`). The fixed 100 mm is already hardcoded as `TRANSITION_FILTER_DIST_UNITS` inside `crates/slicer-core/src/arachne/pipeline.rs` and must not be passed in. This is the same mapping the existing `ArachneParams` doc comment records; do not "correct" the field to 100.
- **Required reads before porting.** Read `WallToolPaths::removeSmallLines` and `crates/slicer-core/src/arachne/pipeline.rs` first. `remove_small_lines` takes `_min_width` and never reads it (per-line width drives the threshold), so the `min_width` row above is inert — do not "fix" canonical `removeSmallLines` behaviour by wiring it up. Re-confirm that `WallSequence::InnerOuter` reproduces `getToolPaths()` order (`reorder_by_region_order(..., matches!(wall_sequence, WallSequence::OuterInner))` passes `false` for `InnerOuter`).
- **Seam start.** Each closed line becomes a thick polyline through `slicer_core::variable_width::to_thick_polyline`. Canonical rotates it to start at the vertex nearest its fixed `last_pos = Point(0, 0)` and never updates `last_pos` (`FillConcentricInternal::fill_surface_extrusion`).
  - **What canonical `(0, 0)` is.** OrcaSlicer slices every `PrintObject` in a centred local frame. `PrintObject.cpp` sets `m_center_offset = Point::new_scale(bbox_center.x(), bbox_center.y())` from the object's XY bounding box, `Print.hpp`'s `trafo_centered()` pretranslates by `-m_center_offset` before any layer is sliced, and `PrintObject.cpp`'s object-instance pass shifts each instance back by `+m_center_offset`. So in canonical, `(0, 0)` **is** the XY centre of the object's bounding box — not the bed origin, and not the fill's own bbox.
  - **The port's value.** PnP's layer coordinates are world-space, so the same point is resolved by the existing host query and passed in: `seam_origin = Point2::from_mm((bounds.min.x + bounds.max.x) * 0.5, (bounds.min.y + bounds.max.y) * 0.5)` with `bounds = slicer_sdk::host::object_bounds(region.object_id())?` (`BoundingBox3` carrying `Point3` in millimetres). It is a field of `ConcentricInternalParams`, computed by the caller.
  - **Where the read happens.** In the holder, not in this fill: `fill_concentric_internal` receives `seam_origin` and performs no host read. `HostUnavailable` from `object_bounds` becomes `ModuleError::fatal(ERR_OBJECT_BOUNDS_UNAVAILABLE, …)` — the packet 11/12/14 pattern — because a non-fatal error is committed as a degraded success with no fill. AC-N3 is the negative criterion.
  - **No new channel.** `slicer_sdk::host::object_bounds` already exists, and packet 12 adds `NativeMeshSource` so it answers under native dispatch. This packet adds no WIT channel and no `ObjectMesh` field.
- **Seam gap.** `slicer_core::variable_width::clip_end(&mut thick, distance_mm = loop_clipping)` applies to every polyline, with `loop_clipping = seam_gap` (absolute mm; see D5). `clip_end` takes **millimetres** and converts once inside (`mm_to_units`), so no caller passes port units. A value `≤ 0` clips nothing, as canonical `Polyline::clip_end` does. Results with fewer than 2 points are dropped (canonical `is_valid()`). This is the same shared primitive packet 14's `concentric-infill` uses; whichever packet lands first creates it.
- **Ordering.** Then `reorder_by_shortest_traverse`, which is `chain_points` over the start points.
- **Widths.** `thick_polyline_to_extrusion_paths_2` with `tolerance = 0.05` mm. Each group gets constant point width `w̄ + h·(1 − π/4)` (`flow_to_width`).
  - Before porting, confirm that the port's Arachne junction width is spacing-domain, as canonical's is (`variable_width` adds `h(1 − π/4)` exactly once). If the port's junction widths are extrusion widths, convert back once rather than twice. AC-5 catches double conversion.
- **Path fields.** `role = InternalSolidInfill`, `z = view.z()`, `speed_factor = 1.0`, `tool_index = None`.
- **Order lock.** Each narrow ExPolygon's paths share **one order-lock tag**. The tag comes from the holder's invocation-wide `OrderLockAllocator` (`crates/slicer-sdk/src/order_lock.rs`), the same instance `monotonic-infill` uses for its own locks.

  This is canonical's `coll_nosort->no_sort = true` (`FillConcentricInternal::no_sort()`): an atomic sequence in authored order, which is exactly the ADR-0062 contract. It also gives the right linker treatment. Under ADR-0063 the linker passes locked paths through, neither clipping nor linking them (`orchestrate.rs`, the `order_lock.is_some()` partition). It then differences untagged fill of the region by their swept footprint (`swept_footprint_polygons`). Canonical never links or clips concentric-internal loops either.
- **Self-clipping obligation (ADR-0063).** Every swept footprint lies in `N ⊕ (0.5·h·(1 − π/4) + 1 unit)` (AC-4). That margin is the flow-model overhang every extrusion has: the outer bead's spacing edge sits on `N`'s boundary. `N` lies inside the region's internal-solid area.
- **Loops.** Closed loops are emitted as paths. `InfillIR` has no loop entity, as packet 63 D8 records.
- **Emitter.** Locked paths bypass D-P and seam clipping in the emitter (ADR-0062; packet 31's AC-N2 plans the same). So the `seam_gap` clip has to be applied here.

### D5. Keys (Rule 1 disposition)

| Key | Status | Owner | Decision point | Canonical consumer |
|---|---|---|---|---|
| `detect_narrow_internal_solid_infill` | new: `type = "bool"`, `default = true`, `denied_scopes = ["tool"]`, identical table on all three holders | the three internal-solid holders | split gate (D2): `false` → no split, today's output | `group_fills` (`Fill/Fill.cpp`): `layer.object()->config().detect_narrow_internal_solid_infill`; `PrintConfig.cpp` coBool default `true`, `PrintObjectConfig` |
| `seam_gap` | new registry declaration: `type = "float_or_percent"`, `base_key = "nozzle_diameter"`, `default = "10%"`, `min = 0.0`, no `max`, `denied_scopes = ["tool"]` | the three holders (shared) | concentric `clip_end` length (D4) | `Layer::make_fills`: `f->loop_clipping = scale_(layerm->region().config().seam_gap.get_abs_value(surface_fill.params.flow.nozzle_diameter()))`; `FillConcentricInternal::fill_surface_extrusion` `clip_end`; `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declares `seam_gap` as `coFloatOrPercent` with `def->min = 0`, and `PrintConfig.hpp` places it in `PrintRegionConfig` |
| `nozzle_diameter` | shared reader; table copied exactly from `wave-overhangs.toml` (omit `default` if it has become a `HOST_RUNTIME_KEYS` row by then) | the three holders | Arachne `min_bead_width` / `min_feature_size` / filter deviation (D4) | `FillConcentricInternal::fill_surface_extrusion`'s `min_nozzle_diameter` |

- **Dead-in-canonical (Rule 3).**
  - `detect_narrow_internal_solid_infill` is read in `group_fills`, and the installed binary's CONFIG_BLOCK carries `detect_narrow_internal_solid_infill = 1` (`docs/specs/_OLD/perf-vs-orca/evidence/orca-rig-repair/appendix-benchy-classic-off-orca-2.5.0-beta.txt`).
  - `seam_gap` is read by `Layer::make_fills`, and the same appendix carries `seam_gap = 10%`.
- **Padding and rejection (S4).** The key has no row in either list. `seam_gap` has `("seam_gap", "10%")` in `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`), and Step 5 deletes it in the same step that declares the key. Packet 14 declares the same `seam_gap` table: whichever of packets 14 and 64 lands first declares the key and deletes the padding row; the other adds an identical table, asserts no `TypeDisagreement`, and finds the row already gone. Neither key is in `ORCA_CONFIG_REJECTED_KEYS`. Bools serialize as `1`/`0` (`ConfigValue::Bool` arm in `serialize.rs`).
- **Values arrive absolute.** `seam_gap` percent values become absolute mm through `expand_automatic_values` (`ExpansionResolver::expand_key`, `crates/slicer-config/src/lib.rs`), using the region's `nozzle_diameter`. Packet 63 D4.4 has the same contract and the same fatal rule. A `FloatOrPercent { is_percent: true }`, `Percent` or percent `String` reaching the module is a fatal `ModuleError` naming `seam_gap`. `ConfigView::require_float` rejects the first two but accepts a percent `String` by stripping `%`, so the holder must reject the raw `String`-with-`%` form explicitly before the typed read; do not resolve it.
- **Spacing is fallible (N5).** `slicer_core::flow::line_width_to_spacing(width: f32, layer_height: f32) -> Result<f32, NegativeSpacingError>`. Both inputs are already `f32` (`resolve_role_width` returns `f32`; `SliceRegionView::effective_layer_height` returns `f32`). The holder maps `NegativeSpacingError` to `ModuleError::fatal(ERR_NEGATIVE_SPACING, e.to_string())` (the `arachne-perimeters` `optimal_width` precedent) and widens the returned `f32` spacing to `f64` for the split. A non-positive spacing is slice-fatal, never clamped and never replaced by the raw width.
- **`min = 0.0`, no `max`.** Canonical `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declares `seam_gap` as `coFloatOrPercent` with `def->min = 0` and no `def->max`. The manifest tables carry exactly that bound in all three holders, and packet 14's `seam_gap` table carries the same one (see Open questions). It is a non-negativity floor only: a negative value is rejected during scope validation, never clamped.
- **Reading.** Each holder reads the key from the region's config view (`SliceRegionView::config()`), falling back to the module `ConfigView`. Canonical reads `layerm->region().config().seam_gap`, i.e. per **region**. Reading per region also honours modifier, layer-range and paint scopes. This is a recorded equivalence, not a divergence: the region config is canonical's own source.
- **CONFIG_BLOCK spelling change (N8, intended).** Deleting the `("seam_gap", "10%")` padding row and declaring the key moves the block line from the literal percent (`; seam_gap = 10%`, a padding twin) to the resolved absolute millimetres the module consumes (`; seam_gap = 0.04` at `nozzle_diameter = 0.4`). OrcaSlicer's `coFloatOrPercent` loader resolves both spellings identically to 0.04 mm; the emitted value is the effective one. The accepted-pair count is unchanged while the registry projection emits the key (it should always do so: the declaration has a default, so it is present in `raw_config` and the padding dedup suppressed the twin); if the e2e canary's margin moves, Step 5 re-derives `CONFIG_BLOCK_ACCEPTED_TARGET` from the real block instead of adjusting the target.
- **Ownership hand-off to ticket 214.** `seam_gap` becomes registry-declared here. The scarf/seam re-authoring must declare an identical table if it adds a reader. If it promotes the key to `HOST_RUNTIME_KEYS`, it drops the three holders' `default` (S9).
- **Rule 1.** Each key has an AC at a non-default value, and the geometric pass has conservation ACs:
  - `detect_narrow_internal_solid_infill`: AC-6, AC-7, AC-9, AC-N1;
  - `seam_gap`: AC-5, AC-12;
  - `nozzle_diameter`: AC-5;
  - conservation: AC-3, AC-8;
  - the `object_bounds` seam origin (not a key): the fatal path is AC-N3, the value is AC-4/AC-5.
- **ADR-0076 conformance.** The key is a bool, not a pattern enum. `ipConcentricInternal` is not user-selectable in canonical and is no holder here.

### D6. The narrow-polygon channel (`InfillIR`)

The narrow split runs inside the holder at `Layer::Infill`. `infill-gap-fill` runs at `Layer::InfillPostProcess` after the linker, and needs the exact narrow area.

- **Why not a path marker.** An `order_lock` alone cannot mark it, because `monotonic-infill` locks its normal paths too. A new role or path field was rejected by ADR-0062's own analysis, and it would also lose the polygon.
- **The channel.** The holder publishes the polygons it filled concentrically:
  - **IR.** `slicer_ir::InfillRegion` gains `#[serde(default)] pub narrow_internal_solid_fill: Vec<ExPolygon>` (`crates/slicer-ir/src/slice_ir.rs`). This is an additive minor bump of `CURRENT_INFILL_IR_SCHEMA_VERSION`; tests assert the field, not a literal version.
  - **WIT** (`crates/slicer-schema/wit/deps/ir-types.wit`):
    - `infill-output-builder` gains `push-narrow-internal-solid-fill: func(polygons: list<ex-polygon>) -> result<_, string>`, routed by `set-current-origin` like `push-raft-fill`;
    - `prior-infill-region` gains `narrow-internal-solid-fill: list<ex-polygon>`. ADR-0028 Amendment 2026-07-01 item 1 says the parameter "mirrors `InfillIR`'s region buckets".
    - **Version (ADR-0045, decided here; N1).** Adding a field to an existing record is a **breaking shared-type change**, not the additive `raft-fill` case: the `raft-fill` commit added methods and a new record, and at that time `slicer:ir-handles` was unversioned. Per ADR-0045's rejection of "stay `@1.x` forever", the package majors to `package slicer:ir-handles@2.0.0;`. The stage whose exported `run` carries the record in its parameter type, `slicer:layer-infill-postprocess`, majors to `package slicer:layer-infill-postprocess@2.0.0;`. Every `use`/`import slicer:ir-handles/ir-handles@1.0.0` line under `crates/slicer-schema/wit/deps/**`, the stage table entry in `crates/slicer-schema/src/lib.rs`, the host `with:` resource selectors in `crates/slicer-wasm-host/src/host.rs` and `crates/slicer-wasm-host/src/preparation_bindings.rs`, the pins in `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs`, the dragon-curve vendored snapshot (`crates/slicer-schema/tests/dragon_curve_wit_snapshot_tdd.rs`, `modules/community-modules/dragon-curve/wit/`), and the prose pins in `crates/slicer-schema/wit/README.md`, `docs/03_wit_and_manifest.md` and `docs/11_operational_governance_and_acceptance_gate.md` move with it. `crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit` moves too, but only its include line (next bullet). All guests rebuild; no dual-version adapter. AC-13 watches the versions.
    - **`layer-preparation` does not major.** That file's `include slicer:layer-infill-postprocess/infill-postprocess-module@1.0.0;` becomes `…@2.0.0;`, but the `layer-preparation` package's own surface — `preparation-types`, `plan-access`, `prepare` — is untouched, and no export name a built guest ships is qualified by `slicer:layer-preparation`'s version: the included world's export is named by the stage package (`slicer:layer-infill-postprocess/infill-postprocess@2.0.0`). ADR-0045's clarification (2026-10-11) states the rule: "a breaking change majors only the package that changed". The tree already measures this disposition: `layer-preparation.wit` has sat at `@1.0.0` while including `layer-infill/infill-module@2.0.0` and `layer-support/support-module@2.0.0`.
    - **`layer-infill` does not major either.** It does not stay at `@2.0.0` because a resource-method addition is "additive" — in the component model a resource's method list is part of the imported interface's type, and `push-narrow-internal-solid-fill` changes the `infill-output-builder` instance that this stage imports. It stays because the changed package is `slicer:ir-handles` (the resource is declared there, and its `with:` selector moves to `ir-handles@2.0.0`), while `layer-infill`'s own exported `run` still names only the resource *type* `own<infill-output-builder>` and the same records. That is ADR-0045's clarification again: "a breaking change majors only the package that changed". The precedent is measured in this tree: `layer-infill` majored `1.0.0 → 2.0.0` in packet `layer-module-preparation_01` when its **own** `run` signature gained the `support-query-view` / `lightning-query-view` parameters, not when a package it imported moved.
  - **SDK.** `slicer_sdk::builders::InfillOutputBuilder::push_narrow_internal_solid_fill(&mut self, polygons: Vec<ExPolygon>) -> Result<(), String>`, with a parallel origin list like `raft_fill_origins`.
  - **Host.**
    - `convert_infill_output` (`crates/slicer-wasm-host/src/marshal/out.rs`) assigns the polygons to the origin's region.
    - The WASM host builder impl (`crates/slicer-wasm-host/src/host.rs`, beside `push_raft_fill`) and the native leg (`crates/slicer-wasm-host/src/marshal/native.rs`) both carry it.
    - The macro drain and the `PriorInfillRegion` → `InfillRegion` conversion (`crates/slicer-macros/src/lib.rs`) carry it.
  - **Emptiness.** Both producer-boundary emptiness predicates, `deconstruct_layer_ctx` (`crates/slicer-wasm-host/src/dispatch.rs`) and `commit_native_layer_response` (`marshal/native.rs`), count it. This is the raft-fill lesson in ADR-0028's Amendment 2026-09-29.
- **Commit semantics.**
  - **`Layer::Infill`.** `merge_infill_ir` (`crates/slicer-runtime/src/layer_executor.rs`) extends the field like the path buckets. One holder holds the claim per region, so there is one writer.
  - **`Layer::InfillPostProcess`.** The arm stays replace under ADR-0028's full re-emit contract. Every post-process module re-pushes the bucket verbatim, as `ironing` is re-pushed. `infill-linker` does so here (Step 4). The ADR-0028 amendment records that the contract now covers this polygon bucket.
- **Consumers.** No other consumer reads the field. The emitter, path optimizer and visual debug are unchanged; `InfillRaftRegion` is the precedent for polygon data in `InfillIR`.

### D7. What `infill-gap-fill` must add (fulfils packet 63's `[FWD]` queue row 4)

Canonical never runs `_create_gap_fill` on a concentric-internal fill. The normal part's `_create_gap_fill` sees only the normal expolygons and lines (per-expoly `no_overlap_expolygons`). Packet 63's module must add three things:

1. **Domain.** For the `InternalSolidInfill` group of a region (packet 63 D4.1 / D5), use `D′ = D ∖ N`, where `N = union_ex(prior region's narrow_internal_solid_fill)`.
2. **Coverage.** In D4.3, clip candidates to `(E ⊕ b) ∖ N` instead of `E ⊕ b`. Concentric paths then contribute nothing, and normal lines running into `N` do not count there.
   - **Equivalence argument, measured by Rule 8 case 7.** On the line-based branch, canonical's normal expolygon extends `0.5·s` into `N`. In canonical that strip is covered by the normal lines' own coverage, so it never yields a gap there. Excluding it is therefore output-equivalent.
3. **Re-emit.** In D7, re-push the bucket verbatim per region, alongside its path buckets, with `push_narrow_internal_solid_fill`.

**Which packet makes the edit.** If `modules/core-modules/infill-gap-fill/` exists in the tree when this packet is implemented, this packet makes the edit and proves it (AC-11). Otherwise packet 63's implementer makes it, and AC-11's assertions become that packet's.

**Filed hand-off (map Rule 9).** The obligation is filed as [ticket 267](../../specs/orca-feature-gap/issues/267-infill-gap-fill-exclude-narrow-internal-solid.md), which names this packet, packet 63 and the "whichever lands second" rule. AC-11's conditional arms and this section cite that ticket; do not open a second one.

### D8. Recorded equivalences and divergences

- **Equivalences** (no `DEV-` row):
  - `ClipperSafetyOffset` and the 10 nm scaled epsilon are sub-unit;
  - the LinesDistancer substitute (D2);
  - the `loops_count` rounding (D4);
  - closed loops emitted as paths (D4);
  - `overlap = 0` (D2).
- **Divergence with rationale (Rule 4).** `detect_narrow_internal_solid_infill` is read per region rather than per object (D5). `seam_gap` is not a divergence: canonical reads `layerm->region().config().seam_gap`.
- **Known divergences, each with a ticket.**
  - Per-region split instead of canonical's cross-region merge: [ticket 264](../../specs/orca-feature-gap/issues/264-narrow-internal-solid-split-across-sibling-regions.md).
  - Scalar `nozzle_diameter` instead of the minimum over all extruders: [ticket 265](../../specs/orca-feature-gap/issues/265-min-nozzle-across-extruders-for-concentric-arachne.md).
  - Cross-expolygon `chain_points` reorder within one role polygon list (D4's per-ExPolygon chain): [ticket 266](../../specs/orca-feature-gap/issues/266-concentric-cross-expolygon-reorder.md).
  - Wall-side `seam_gap`: [ticket 214](../../specs/orca-feature-gap/issues/214-reauthor-retraction-and-scarf-seam.md).
- **Deviation row `D-104f-CONCENTRIC-INFILL-NO-ARACHNE` (half-closed here).** The open row (`docs/DEVIATION_LOG.md`) covers both `FillConcentric.cpp` and `FillConcentricInternal.cpp`. This packet closes the `FillConcentricInternal` half: `fill_concentric_internal` routes through `generate_arachne_walls` / `slicer_core::arachne`. The `FillConcentric` surface-pattern half stays open and belongs to packet 14's `concentric-infill`. At closure, edit the row's Rationale, Status and Affected section to record exactly that split: the affected section names `crates/slicer-sdk/src/concentric_internal.rs` and the still-open `FillConcentric` surface half owned by packet 14. Keep the row **Open** until both halves land; whichever of packets 14 and 64 lands second closes it. Leave `docs/07_implementation_status.md` to the `cargo xtask check-deviations` regeneration. The Status cell carries the phrase `half-closed by orca-feature-gaps_64` so the Docs-impact check is stable.
  - **The `#[ignore]`d test does not start passing.** `arachne_parity_pipeline_concentric_infill_uses_arachne` (`crates/slicer-runtime/tests/arachne_parity.rs`) is a source-grep proxy: it requires `run.rs` to contain both `run_arachne_pipeline` and `"concentric"`, or a holder source file to contain `run_arachne_pipeline` / `generate_arachne_walls`. After this packet the Arachne call lives in `crates/slicer-sdk/src/concentric_internal.rs`, so the predicate stays false. It remains `#[ignore]`d and in `QUARANTINED_TESTS` (`xtask/src/test.rs`). Do not un-ignore it and do not claim it green; the `FillConcentricInternal` half is proved by AC-4, AC-6 and AC-8 instead. The row edit records the test's continued quarantine and its now-stale coverage.
- **Intended default output change** (the key ships at canonical's `true`). On any layer with an internal-solid sliver, concentric loops replace scan lines over the narrow part. Parity baselines covering such geometry move in this packet. Re-record them with provenance per README gotcha 9. Prints with no narrow internal-solid area are byte-identical (AC-N1).

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`). The split constants are relative to `s`, except `MAX_LINE_LENGTH_TO_FILTER = 4 mm`, the Arachne lengths in D4 (mm) and the `0.05` mm width tolerance.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness). Step 1 touches `slicer-core` and Step 3 touches the WIT, `slicer-ir`, `slicer-sdk` and `slicer-macros`, so every guest goes stale. Steps 4–5 edit four core modules.

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

### D9. Rule 8: canonical functions and live-differential plan

**Canonical functions per decision point:**

| Decision point | Canonical function |
|---|---|
| gate | `group_fills` (`Fill/Fill.cpp`) |
| split | `split_solid_surface`, `filter_vibrating_extrusions`, `can_line_note_be_removed`, `propagate_line_node_remove` (`Fill/Fill.cpp`) |
| narrow fill | `FillConcentricInternal::fill_surface_extrusion` (`Fill/FillConcentricInternal.cpp`) |
| Arachne setup | `WallToolPaths::WallToolPaths` / `generate` / `removeSmallLines` (`Arachne/WallToolPaths.cpp`). `generate` hardcodes `transition_filter_dist = 100 mm` and passes the configured `wall_transition_filter_deviation` as `allowed_filter_deviation`; the port's `ArachneParams::transition_filter_dist` carries the latter, and the fixed 100 mm is `TRANSITION_FILTER_DIST_UNITS` in `crates/slicer-core/src/arachne/pipeline.rs` (D4) |
| width grouping | `variable_width` / `thick_polyline_to_extrusion_paths_2` (`VariableWidth.cpp`) |
| ordering | `chain_points` (`ShortestPath.cpp`) |
| seam gap | `Layer::make_fills` `loop_clipping` (`Fill/Fill.cpp`) |

**Live differential** (closure, by the implementer). Run against `C:\Program Files\OrcaSlicer\orca-slicer.exe`:

- Presets come from `target/orca-vendor` via `prepare_orca_vendor.ps1 -RepoRoot <abs path>`, version-gated.
- Pin `--layer_height 0.2 --internal_solid_infill_line_width 0.45 --wall_loops 1 --top_shell_layers 5`, so `s = 0.45 − 0.2·(1 − π/4) = 0.40708` mm.
- The synthetic models are a 20 × 20 × 3 mm block with one rib. Size the rib so that its **fill-area** width, after the wall inset, is the target width: re-derive the inset from the port's walls and record it.
- Pattern pairs: Orca `--internal_solid_infill_pattern {rectilinear, monotonic, gyroid}` against port `--config internal_solid_fill_holder={rectilinear-infill, monotonic-infill, gyroid-infill}`.

| # | Case | Compare |
|---|---|---|
| 1 | Rib fill width 0.6 mm (< 2s), each pattern, key `1` vs `0` | Whether the rib is concentric (closed or seam-clipped `;TYPE:Internal solid infill` loops); bead count across the rib |
| 2 | Rib 0.80 / 0.83 mm, gyroid | Core-branch boundary at 2s = 0.814 |
| 3 | Rib 1.2 mm (2s–4s), rectilinear vs gyroid | Line-based narrow vs core normal |
| 4 | Rib 1.7 mm and 2.5 mm, monotonic, `--solid_infill_direction 0` vs `90` | Direction dependence (vibration filter) |
| 5 | Rib only (no square) | All-narrow branch: the whole fill is concentric |
| 6 | `--seam_gap 0.2` vs default `10%` | Loop end-gap |
| 7 | If packet 63 is landed: `--gap_fill_target everywhere` on case 1 | No `;TYPE:Gap infill` inside the rib on either side |
| 8 | `--nozzle_diameter 0.6` on a 0.12 mm sliver fixture | Bead present or absent |
| 9 | Case 1's 0.6 mm rib, loop start vertex/phase | Work in world millimetres, which both outputs share. Take the object's XY bbox centre `C` (the same point in both, since both place the object identically). Canonical `last_pos` is fixed `(0,0)` in the **centred object frame** (`Print.hpp` `trafo_centered()`, `PrintObject.cpp` `m_center_offset`), which is `C` in world coordinates. Compare the first closed `;TYPE:Internal solid infill` loop: its start point's offset from `C`, and its index in the loop's own cyclic vertex list. Require the same index, and the same offset within 1 unit; where the two vertex sets differ in resolution, record both start points and both nearest-to-`C` vertices instead of an index. A start at the vertex nearest world `(0,0)` — the bed origin — or at the loop's own bbox centre is the failure this case catches |

Paste the version, the commands and a per-case port-vs-Orca table into the closure record. Rectilinear's direction differs per ticket 250. For case 4 use monotonic, whose direction is canonical (packet 12). Case 9 is the Rule 8 witness for D4's seam start: canonical `last_pos = (0,0)` in the centred object frame is the object XY bbox centre in world coordinates, resolved through `slicer_sdk::host::object_bounds`.

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read the oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (HEAD `3e1daccd`), `src/libslic3r/` only, through a subagent. Cite by function name, never by line number. Every new ported file carries the porting header from `docs/ORCASLICER_ATTRIBUTION.md`.

- `Fill/Fill.cpp`:
  - `group_fills`: key gate, `stInternalSolid` guard, the three outcomes (no narrow, all narrow, split into a new `SurfaceFill` with copied `params`, `region_id_group` and `no_overlap_expolygons`).
  - `split_solid_surface`: both branches (D2).
  - `filter_vibrating_extrusions`, `LineNode`, `can_line_note_be_removed`, `propagate_line_node_remove`.
  - `Layer::make_fills`: `loop_clipping`, per-expoly `no_overlap_expolygons`, `use_arachne` for `ipConcentricInternal`.
- `Fill/FillConcentricInternal.cpp` / `.hpp`: `fill_surface_extrusion` (D4) and `no_sort() == true`.
- `Arachne/WallToolPaths.cpp` / `.hpp`: the constructor, `generate` (`max_bead_count = 2·inset_count`, fixed `transition_filter_dist = 100 mm`, and `wall_transition_filter_deviation` passed as `allowed_filter_deviation`), `removeSmallLines`, `WallToolPathsParams` defaults, `fill_outline_gaps`, `meshfix_*`.
- `VariableWidth.cpp`: `thick_polyline_to_extrusion_paths_2`, `variable_width`.
- `ShortestPath.cpp` / `.hpp`: `chain_points`, `reorder_by_shortest_traverse`.
- `PrintConfig.cpp` / `.hpp`: `detect_narrow_internal_solid_infill` (coBool `true`, `PrintObjectConfig`); `seam_gap` (coFloatOrPercent, `PrintRegionConfig`).

## Acceptance criteria

The split fixtures (AC-1–AC-3) are in world coordinates in mm, use miter joins, and use `s = 0.40708` mm (`w = 0.45`, `h = 0.2`). The base fixture is `T`: the square `[0,20]²` plus a rib `[20,30] × [9.15, 10.85]` (1.7 mm). Variants replace the rib height with 0.80, 0.83 or 1.2 mm, centred on `y = 10`.

- **AC-1** Geometric-core branch (`SplitBranch::GeometricCore`, hand-derived from `opening(E, s, s)`):
  - rib height 0.80 mm (< 2s = 0.81416): `narrow` covers the rib (`|area(narrow ∩ rib) − 8.0| ≤ 0.01` mm²), and `area(normal ∖ square) ≤ 0.01`;
  - rib height 0.83 mm (> 2s): `area(narrow) ≤ 0.01` mm²;
  - the rib alone (no square, 0.6 mm): `normal` is empty and `narrow` equals the input (area 6.0 ± 0.001).

  `cargo test -p slicer-core --test narrow_solid_split_tdd -- core_branch 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-2** Line-based branch (`SplitBranch::LineBased { line_direction_rad }`) on `T`, the 1.7 mm rib:
  - **`φ = 0`** (lines parallel to the rib):
    - `area(narrow ∩ {x ≥ 23}) ≤ 0.05 · 11.9` mm²;
    - no rib-crossing section is removed: each one runs the rib's full 10 mm of `x` (20 → 30) less the `−2s`/`+3s` reconstruction at the `x = 20` junction and `0.5·s` at `x = 30`, i.e. ≥ 9.5 mm — far past `MAX_LINE_LENGTH_TO_FILTER = 4 mm`, so `can_line_note_be_removed` never marks a line short and the removal run depth stays 0, below `MIN_DEPTH_FOR_LINE_REMOVING = 5`. `narrow_solid.rs`'s `mod tests` asserts the filter's exact keep/remove counts on hand-built section lists (all-long → 0 removed; a run of 5 short sections → all 5 removed), so this arm is not prose-only.
  - **`φ = π/2`** (lines across the rib):
    - `narrow ⊇ rib ∩ {x ≥ 23}`, i.e. `area((rib ∩ {x ≥ 23}) ∖ narrow) ≤ 0.01` mm²;
    - the 1.29 mm sections run longer than `MIN_DEPTH_FOR_LINE_REMOVING = 5` short lines from the square's long lines, so the anti-vibration filter removes them.
  - **Rib height 1.2 mm**, any φ: `narrow ⊇ rib ∩ {x ≥ 22}`, because 1.2 < 4s and `opening(2s, 3s)` deletes it. Only a stub survives: the square edge eroded by 2s and dilated by 3s reaches `x = 20 + s`. Shrinking by `0.5·s` and then widening the sections by `0.5·s` keeps `normal_ex` at `x ≤ 20 + s ≈ 20.41`, and the margin to 22 absorbs the reconstruction steps. The core branch on the same input gives `area(narrow) ≤ 0.01`.

  These cases falsify a single-branch port, an ignored φ, and a missing vibration filter.

  `cargo test -p slicer-core --test narrow_solid_split_tdd -- line_branch 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-3** Conservation, on every AC-1 and AC-2 case:
  - `|area(normal ∪ narrow) − area(G)| ≤ 1e-4 · area(G)`;
  - core branch: `area(normal ∩ narrow) ≤ 1e-4 · area(G)`;
  - line-based branch: `area((normal ∩ narrow) ∖ (narrow ∖ offset(narrow, −(0.5·s + 1 unit)))) ≤ 1e-3 · area(G)`, i.e. the overlap lies in narrow's `0.5·s` rim. The tolerance admits only miter-corner excess;
  - `raw_emitter_clip_domain ⊆ normal`;
  - core branch: `area(raw_emitter_clip_domain ∩ offset(narrow, +0.5·s − 1 unit)) ≤ 1e-4 · area(G)`;
  - line-based branch: `area(raw_emitter_clip_domain ∩ narrow) ≤ 1e-3 · area(G)`. Here the clip domain ends at the narrow boundary, which is canonical's normal-line centreline end.

  `cargo test -p slicer-core --test narrow_solid_split_tdd -- conservation 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-4** Concentric fill footprint, on a narrow strip `[100, 110] × [100, 100 + W]` with W = 0.80 mm, `h = 0.2`, `s = 0.40708`, `nozzle_diameter = 0.4`, inside an object whose bounds are `min = (100, 100)`, `max = (130, 160)` so the object's XY bbox centre — canonical `(0,0)` in the centred object frame, and therefore `params.seam_origin` — is `(115, 130)`. The strip is at a non-zero world offset: the vertex nearest `(115, 130)` sits at the strip's `x ≈ 110` end, while the vertex nearest world `(0, 0)` sits at the `x ≈ 100` end (if Arachne emits a mid-strip junction, the strip's own bbox centre `(105, 100.4)` is distinct too):
  - every point of every path lies inside the strip;
  - every swept footprint (point width, round caps) lies inside `strip ⊕ (0.5·0.2·(1 − π/4) + 1 unit)`. That margin is the flow model's spacing-to-width overhang;
  - every path has role `InternalSolidInfill` and `order_lock = Some(_)`, one tag for the whole ExPolygon;
  - at the cross-section `x = 105`, the spacing-domain widths `(width − 0.2·(1 − π/4))` of the crossing paths sum to `W ± 0.05` mm, because Arachne fills the thickness exactly. A fixed-pitch offset fill fails this.
  - the test declares the seam origin `(115, 130)` as a literal (it is not computed by the code under test) and asserts the loop's start vertex is the one nearest it; it also asserts that the vertex nearest `(0, 0)` and the one nearest `(105, 100.4)` are different vertices from the start, so the assertion cannot pass vacuously.

  `cargo test -p slicer-sdk --test concentric_internal_tdd -- footprint 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-5** Concentric parameters on the AC-4 strip (object bounds `min = (100, 100)`, `max = (130, 160)`, so `seam_origin = (115, 130)`):
  - **seam start and gap.** Run the AC-4 strip twice with opposite seam origins: (a) object bounds `min = (100, 100)`, `max = (130, 160)` (`seam_origin = (115, 130)`, nearest the `x = 110` end), and (b) object bounds `min = (80, 100)`, `max = (110, 160)` (`seam_origin = (95, 130)`, nearest the `x = 100` end). At least one emitted path derives from a closed Arachne line (`count ≥ 1`). On run (a), each closed loop's `points[0]` equals its own vertex nearest `(115, 130)` (`points[0].x ≥ 109`, distinct from the bed-origin `(0, 0)` candidate at `x ≈ 100`); on run (b), `points[0]` flips to the vertex nearest `(95, 130)` (`points[0].x ≤ 101`). A port that never rotates (leaving Arachne's emission order intact) or hardcodes world `(0, 0)` fails at least one of the two runs. `clip_end` trims only the end. Its end-to-start Euclidean gap is `seam_gap ± 1 unit`, at `seam_gap = 0.04` mm (`10%` of 0.4) and at `0.2` mm. The last edge is straight and longer than 0.2 mm.
  - **width conversion.** A single-bead sliver `[100, 110] × [100, 100.38]` yields point width `≈ w̄ + 0.2·(1 − π/4)` with `w̄ ∈ [0.34, 0.38]`. This is the spacing-to-width conversion applied once; applying it twice adds `0.0429` again.
  - **`nozzle_diameter`.** A 0.12 mm sliver (`[100, 110] × [100, 100.12]`) yields at least one path at `nozzle_diameter = 0.4` (`min_feature_size = 0.10 < 0.12`) and none at `0.6` (`0.15 > 0.12`).

  `cargo test -p slicer-sdk --test concentric_internal_tdd -- params 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-6** `gyroid-infill` (core branch) on a region whose `internal_solid_fill` is `T` with a 0.6 mm rib, held claims `{claim:internal-solid-fill}`, key `true`:
  - the locked `InternalSolidInfill` paths lie in the rib (`x ≥ 20`);
  - no unlocked `InternalSolidInfill` point lies inside `offset(rib ∩ {x ≥ 20}, −1 unit)`;
  - `push_narrow_internal_solid_fill` received exactly `split.narrow` (area 6.0 ± 0.01).

  `cargo test -p gyroid-infill --test narrow_internal_solid_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-7** Domain union (`gyroid-infill`). The region has `top_shell_index = Some(1)`, `top_solid_fill = [0, 0.6] × [0,10]` and `internal_solid_fill = [0.6, 1.2] × [0,10]`, so the union is 1.2 > 2s. With key `true` it yields no locked paths and no narrow push. A per-bucket split would call both strips narrow. With `top_shell_index = Some(0)` the top strip is exposed, so it is never split and emits `TopSolidInfill` over `[0, 0.6] × [0,10]`; the 0.6 mm `internal_solid_fill` strip is still split on its own, so it comes back **narrow** — `push_narrow_internal_solid_fill` receives that strip (area 6.0 ± 0.01 mm²) and the locked concentric paths lie in it, with no unlocked `InternalSolidInfill` path crossing it. That pairing is the discriminator: the same key and the same strip are narrow alone but normal when the exposed top strip is unioned in.

  `cargo test -p gyroid-infill --test narrow_internal_solid_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-8** Coverage, i.e. no area unclaimed, per holder on the AC-6 fixture:
  - every sample of the rib's centreline `y = 10`, `x ∈ {21, 21.5, …, 29}`, lies in the swept footprint of some locked path;
  - every point of a 1 mm grid over `[1,19]²` lies in the swept footprint of some unlocked `InternalSolidInfill` path.

  Run for `rectilinear-infill` (line-based, `φ` = its emitted direction), `gyroid-infill` and `monotonic-infill`. For `monotonic-infill`, the concentric tags are distinct from its monotonic tags.

  `cargo test -p rectilinear-infill --test narrow_internal_solid_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`; the same filter for `-p gyroid-infill` and `-p monotonic-infill --test narrow_internal_solid_tdd`.
- **AC-9** End to end through the real registry. A 20 × 20 × 3 mm block with a 10 mm rib, with fill-area width 0.6 mm and `top_shell_layers = 5`:
  - With defaults (`detect_narrow_internal_solid_infill = true`), on a deep-shell layer at least 90 % of the `;TYPE:Internal solid infill` extrusion length at `x ≥ rib start + 1 mm` runs within 5° of the rib axis. The concentric beads run along the rib.
  - With defaults, at most 5 % of that length runs within 5° of the rectilinear line direction (45° at the default `infill_direction`).
  - With `detect_narrow_internal_solid_infill = false`, at least 40 % of it runs within 5° of 45°. By hand: 0.85 mm scan segments against ≈ 0.64 mm contour connectors gives ≈ 57 %.
  - The CONFIG_BLOCK carries `detect_narrow_internal_solid_infill = 1` (and `0` in the second run) and `seam_gap = ` its resolved value.
  - The e2e canary in `slice_end_to_end_tdd.rs` still passes: no padding row names a registry key, and the accepted-pair count is `≥ CONFIG_BLOCK_ACCEPTED_TARGET`.

  `cargo test -p slicer-runtime --test e2e narrow_internal_solid 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-10** The channel works on both legs:
  - a `Layer::Infill` output with narrow polygons under origin `(o, r, chain)` commits `InfillRegion { narrow_internal_solid_fill: polys, .. }` on the WASM leg (`deconstruct_layer_ctx`) and on the native leg (`commit_native_layer_response`), and the two are equal;
  - `merge_infill_ir` of two `Layer::Infill` outputs for one region concatenates the field;
  - an `InfillPostProcess` output that carries only narrow polygons is **not** the empty case on either leg;
  - `prior-infill-region` round-trips the field.

  `cargo test -p slicer-wasm-host --test contract infill_narrow_internal_solid_channel 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-11** Re-emit and gap fill.
  - `infill-linker` given a prior region with `narrow_internal_solid_fill = P` emits that region with the field equal to `P`, verbatim, and passes the locked concentric paths through unchanged (points, widths, order, tag).
  - **Conditional (D7).** If `modules/core-modules/infill-gap-fill/` exists, then with `gap_fill_target = everywhere`, on a region whose internal-solid group is `T` (0.6 mm rib) with the concentric paths present:
    - no `GapFill` point lies in `N` (the rib);
    - the module re-emits `P` verbatim;
    - removing `N` from the prior makes gap fill appear in the rib, as the negative control.

  `cargo test -p infill-linker --test narrow_internal_solid_passthrough_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`; conditionally `cargo test -p infill-gap-fill --test narrow_internal_solid_exclusion_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-12** Registry and padding:
  - the real registry declares `detect_narrow_internal_solid_infill` (`bool`, default `true`, `denied_scopes = ["tool"]`) and `seam_gap` (`float_or_percent`, `base_key = "nozzle_diameter"`, default `10%`, `min == Some(0.0)`, `max == None`, `denied_scopes = ["tool"]`) with no `TypeDisagreement` across the three holders;
  - `seam_gap` resolves to `0.04` mm at `nozzle_diameter = 0.4` and `0.06` at `0.6` after `expand_automatic_values`, so the `10%` default is live rather than inert; a resolved negative value is rejected at `ConfigScope::Object` by the `min = 0.0` bound, not clamped;
  - `ORCA_CONFIG_PADDING` has no `seam_gap` entry, asserted through the e2e canary's disjointness check;
  - `resolve_scope_stack` with `detect_narrow_internal_solid_infill = false` at `ConfigScope::Object` for one object resolves `false` there and `true` for the other.

  `cargo test -p slicer-config --test narrow_internal_solid_registry_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-N1** Identity where nothing is narrow. Each holder emits output equal, path by path, to the same module with the key `false`:
  - on a plain 20 × 20 internal-solid square with key `true`;
  - on any region whose only solid areas are depth-0 top or bottom.

  On the AC-6 fixture with key `false`, the module emits no locked `InternalSolidInfill` path, makes no `push_narrow_internal_solid_fill` call, and has at least one unlocked scan segment with a point inside the rib. That last check is the control proving the gate is real.

  `cargo test -p rectilinear-infill --test narrow_internal_solid_tdd -- identity 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-N2** Fatal value contract. A `seam_gap` reaching a holder as `FloatOrPercent { is_percent: true }` or as the percent `String` `"10%"` returns a fatal `ModuleError` naming `seam_gap` (D5); the literal float `0.04` and the non-percent `String` `"0.04"` are accepted. A `detect_narrow_internal_solid_infill` reaching the holder as `ConfigValue::Int(1)` returns a fatal `ModuleError` naming that key (`ConfigView::require_bool`). None is a silent fallback.

  `cargo test -p rectilinear-infill --test narrow_internal_solid_tdd -- fatal 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-N3** Fatal seam origin. With a `MockHost` installed that has **no** `object_bounds` value (`MockHost::new().install()`; `MockHost`'s `bounds` is `None` and every mesh query returns `None`, so `slicer_sdk::host::object_bounds` returns `Err(HostUnavailable)`), `rectilinear-infill` run on the AC-6 fixture returns a fatal `ModuleError` carrying `ERR_OBJECT_BOUNDS_UNAVAILABLE` and naming `object_bounds`. It emits no path and makes no `push_narrow_internal_solid_fill` call. The control: the same fixture with `MockHost::new().with_object_bounds(BoundingBox3 { min: Point3 { x: 0.0, y: 0.0, z: 0.0 }, max: Point3 { x: 20.0, y: 20.0, z: 3.0 } }).install()` succeeds, so the arm fails for the missing read and not for an unrelated setup error. Neither a region-bbox nor a bed-origin fallback may stand in for the missing bounds.

  `cargo test -p rectilinear-infill --test narrow_internal_solid_tdd -- object_bounds 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-13** WIT version decision (ADR-0045, D6). `crates/slicer-schema/wit/deps/ir-types.wit` declares `package slicer:ir-handles@2.0.0;`; `crates/slicer-schema/wit/deps/layer-infill-postprocess/layer-infill-postprocess.wit` declares `package slicer:layer-infill-postprocess@2.0.0;`; no file under `crates/slicer-schema/wit/` contains `ir-handles@1.0.0` or `layer-infill-postprocess@1.0.0`; `crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit` includes `slicer:layer-infill-postprocess/infill-postprocess-module@2.0.0` while keeping `package slicer:layer-preparation@1.0.0;` (D6's "majors only the package that changed"); the `Layer::InfillPostProcess` entry in `crates/slicer-schema/src/lib.rs` names `slicer:layer-infill-postprocess@2.0.0`; and the resource selectors in `crates/slicer-wasm-host/src/host.rs`, `crates/slicer-wasm-host/src/preparation_bindings.rs` and `crates/slicer-wasm-host/tests/contract/preparation_pilot_host.rs` name `slicer:ir-handles/ir-handles@2.0.0`. The drift pins in `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` assert the same two versions.

  `cargo test -p slicer-runtime --test contract -- wit_drift_detection 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`; plus `rg -q 'ir-handles@2.0.0' crates/slicer-schema/wit/deps/ir-types.wit`, `rg -q 'layer-infill-postprocess@2.0.0' crates/slicer-schema/src/lib.rs`, `rg -q 'layer-infill-postprocess/infill-postprocess-module@2.0.0' crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit`, `! rg -q 'ir-handles@1.0.0' crates/slicer-schema/wit`, `! rg -q 'layer-infill-postprocess@1.0.0' crates/slicer-schema/wit`, `! rg -q 'ir-handles@1.0.0' crates/slicer-wasm-host/src/host.rs`, `! rg -q 'ir-handles@1.0.0' crates/slicer-wasm-host/src/preparation_bindings.rs`, and `! rg -q 'ir-handles@1.0.0' crates/slicer-wasm-host/tests/contract/preparation_pilot_host.rs`.

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`, `cargo xtask check-fmt`, `cargo xtask check-test-quality --report` (fix or waive findings in touched code)
- `cargo xtask build-guests` then `cargo xtask build-guests --check; echo "exit=$?"` (must be `exit=0`)
- `cargo xtask gen-config-docs --check`
- `cargo xtask check-deviations` (regenerates the `docs/07` view from the edited deviation row), then `cargo xtask check-deviations --check`
- Every AC command above. Each ends in `rg 'test result: ok\. [1-9]'`, which exits 1 on a zero-test green.
- Existing suites that the channel and the default change touch:
  - `cargo test -p infill-linker 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-wasm-host --test contract 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract 2>&1 | tee target/test-output.log` (includes `wit_drift_detection_tdd.rs`, `infill_postprocess_contract_tdd.rs`)
- Closure only, after every narrow command is green: `cargo xtask test --summary --workspace`, dispatched to a sub-agent with a `FACT pass/fail` return.

## Docs impact

- `docs/02_ir_schemas.md` § InfillIR: the `narrow_internal_solid_fill` bucket, the new minor schema version, and the re-emit duty. The section states the version literally on its "Current schema_version:" line (1.2.0 before this packet), so the bump changes that line and the "Prior versions:" tail; scope the negative check to the InfillIR line so `MeshIR`'s own `1.2.0` line does not trigger a false failure. Check: `rg -q 'narrow_internal_solid_fill' docs/02_ir_schemas.md && rg -q 'Current schema_version: 1\.3\.0\*\* \(authoritative source: .CURRENT_INFILL' docs/02_ir_schemas.md && ! rg -q 'Current schema_version: 1\.2\.0\*\* \(authoritative source: .CURRENT_INFILL' docs/02_ir_schemas.md`
- `docs/03_wit_and_manifest.md` (near the `push-raft-fill` / `prior-infill-region` text, in the per-stage package table, and every `slicer:ir-handles` prose spelling): the builder method, the record field, `slicer:ir-handles@2.0.0`, and `slicer:layer-infill-postprocess@2.0.0` (both its file-tree comment and its stage-table row). Check: `rg -q 'push-narrow-internal-solid-fill' docs/03_wit_and_manifest.md && ! rg -q 'ir-handles@1\.0\.0' docs/03_wit_and_manifest.md && ! rg -q 'layer-infill-postprocess@1\.0\.0' docs/03_wit_and_manifest.md`
- `crates/slicer-schema/wit/README.md`: the package-version comment lines for `ir-handles` and `layer-infill-postprocess` (the file lives under `crates/slicer-schema/wit`, so AC-13's `! rg -q` sweeps cover it). Check: `rg -q 'ir-handles@2.0.0' crates/slicer-schema/wit/README.md && rg -q 'layer-infill-postprocess@2.0.0' crates/slicer-schema/wit/README.md && ! rg -q 'layer-infill-postprocess@1\.0\.0' crates/slicer-schema/wit/README.md`
- `docs/11_operational_governance_and_acceptance_gate.md`: the `slicer:layer-infill-postprocess@1.0.0` stage pin. Check: `rg -q 'layer-infill-postprocess@2.0.0' docs/11_operational_governance_and_acceptance_gate.md && ! rg -q 'layer-infill-postprocess@1\.0\.0' docs/11_operational_governance_and_acceptance_gate.md`
- `docs/adr/0028-infill-postprocess-contract-prior-ir-and-partitioned-polygons.md` § Amendment (new): the full re-emit contract covers the `narrow_internal_solid_fill` polygon bucket. Its producer is the `Layer::Infill` internal-solid holder; it is mirrored in `prior-infill-region`; it is counted by both emptiness predicates. Check: `rg -q 'narrow_internal_solid_fill' docs/adr/0028-infill-postprocess-contract-prior-ir-and-partitioned-polygons.md`
- `docs/DEVIATION_LOG.md` row `D-104f-CONCENTRIC-INFILL-NO-ARACHNE`: keep the row **Open**, record the `FillConcentricInternal` half-close (owner of the `FillConcentric` half: packet 14), the `slicer_sdk::concentric_internal` seam, and that `arachne_parity_pipeline_concentric_infill_uses_arachne` remains `#[ignore]`d, quarantined, and not passing (D8). Do not hand-edit `docs/07_implementation_status.md`; regenerate it with `cargo xtask check-deviations`. Check: `rg -q 'half-closed by orca-feature-gaps_64' docs/DEVIATION_LOG.md && cargo xtask check-deviations --check`
- `docs/15_config_keys_reference.md`: regenerated only (`cargo xtask gen-config-docs`). Check: `rg -q 'detect_narrow_internal_solid_infill' docs/15_config_keys_reference.md && rg -q 'seam_gap' docs/15_config_keys_reference.md`

## Open questions

- [FWD] **Packet 63 ordering (D7).** Whichever of packets 63 and 64 lands second makes the three `infill-gap-fill` additions in D7 and carries AC-11's conditional assertions. Filed as [ticket 267](../../specs/orca-feature-gap/issues/267-infill-gap-fill-exclude-narrow-internal-solid.md).
- [FWD] **Packet 14 `seam_gap` table (aligned).** Packet 14 declares the same `seam_gap` row and its Open questions carry "Packet 64's `seam_gap` table must carry the same `min = 0`". Both sides now do: `float_or_percent`, `base_key = "nozzle_diameter"`, `default = "10%"`, `min = 0.0`, no `max`, `denied_scopes = ["tool"]`. Whichever packet lands first creates the row; the other adds nothing, asserts no `TypeDisagreement` and finds the padding row already gone. If the two tables ever diverge, `min` is the field to check first.
- [FWD] **Packet 14 shared primitives.** `variable_width::{clip_end, to_thick_polyline}` and `concentric_arachne_params` are create-if-absent / consume-unchanged with packet 14. `clip_end` takes `distance_mm: f64` and converts inside; no caller passes port units. Do not fork any of them.
- [FWD] **Packet 63 reuse (optional).** Packet 63 D4.7 ports `thick_polyline_to_extrusion_paths_2` module-locally. If this packet lands first, the implementer may call `slicer_core::variable_width::thick_polyline_to_extrusion_paths_2` instead. The semantics are identical: tolerance 0.05 mm, width `w̄ + h(1 − π/4)`.
- [FWD] **Ticket 246.** When the default internal-solid holder changes to `monotonic-infill`, default prints take the line-based branch through `monotonic-infill`. No change here.

## Closure record

### Implemented surface

- `crates/slicer-core/src/narrow_solid.rs`: `SplitBranch`, `NarrowSplit`, `split_solid_surface`
  (both canonical branches of `Fill/Fill.cpp::split_solid_surface`, plus
  `filter_vibrating_extrusions` / `can_line_note_be_removed` / `propagate_line_node_remove`
  and the `TracedPoly` reconstruction) and `raw_emitter_clip_domain`; ungated.
  `shortest_path::chain_points` and `variable_width::{clip_end, to_thick_polyline,
  thick_polyline_to_extrusion_paths_2}` were already landed by packet 14 and are consumed unchanged.
- `crates/slicer-sdk/src/concentric_internal.rs`: `fill_concentric_internal` and
  `ConcentricInternalParams` added beside packet 14's `concentric_arachne_params`.
  Canonical `WallToolPaths::generate` returns empty toolpaths when the preprocessed
  outline has non-positive area; `EmptyAfterPreprocess` from `generate_arachne_walls`
  therefore maps to `Ok(Vec::new())` (not a fatal error), with regression test
  `params_degenerate_sliver_yields_no_paths_not_an_error`.
- Channel: `InfillRegion.narrow_internal_solid_fill` (InfillIR `1.3.0`), WIT
  `push-narrow-internal-solid-fill` + `prior-infill-region.narrow-internal-solid-fill`,
  `slicer:ir-handles@2.0.0` + `slicer:layer-infill-postprocess@2.0.0` (every importer, host
  `with:` selector, stage table, drift pins and the dragon-curve snapshot + rebuilt
  `dragon-curve.wasm`), SDK builder + test-support capture, host accumulator + builder +
  `convert_infill_output` + native leg, macro drain + `PriorInfillRegion` conversion,
  `merge_infill_ir`, both emptiness predicates.
- `infill-linker`: re-emits the bucket verbatim per region. `infill-gap-fill` does not
  exist in this tree (`modules/core-modules/infill-gap-fill/` absent), so D7's conditional
  edit is not made; the obligation stays with packet 63 (ticket 267).
- Holders: `rectilinear-infill` (line-based, `angle_rad`), `gyroid-infill` (geometric core),
  `monotonic-infill` (line-based, `solid_infill_direction + layer_angle`); manifests declare
  `detect_narrow_internal_solid_infill` (`bool`, default `true`, `denied_scopes=["tool"]`) and
  `seam_gap` (`float_or_percent`, base `nozzle_diameter`, default `10%`, `min = 0.0`, no `max`,
  `denied_scopes=["extruder","tool"]` identical to packet 14's already-landed row);
  `nozzle_diameter` already declared in all three.
- Docs: `02_ir_schemas.md` (InfillIR `1.3.0`), `03_wit_and_manifest.md`,
  `wit/README.md`, `11_operational_governance_and_acceptance_gate.md`, ADR-0028 amendment,
  `DEVIATION_LOG.md` `D-104f` half-close, `xtask/src/test.rs` quarantine comment,
  regenerated `15_config_keys_reference.md` and `07_implementation_status.md`.

### Acceptance criteria status

| AC | Verdict | Evidence |
|---|---|---|
| AC-1 | PASS | `cargo test -p slicer-core --test narrow_solid_split_tdd` (11 passed; 3 core-branch tests) |
| AC-2 | PASS | same file: `line_branch_*` tests (parallel keeps rib end normal, crossing lines make it narrow, 1.2 mm rib narrow for any direction, core branch keeps 1.2 mm normal) |
| AC-3 | PASS | same file: `conservation_*` tests over every AC-1/AC-2 case |
| AC-4 | PASS | `cargo test -p slicer-sdk --test concentric_internal_tdd` (7 passed) |
| AC-5 | PASS | same file (`params_*` + degenerate-sliver regression) |
| AC-6 | PASS | `cargo test -p gyroid-infill --test narrow_internal_solid_tdd` (6 passed) |
| AC-7 | PASS | same file (`domain_*` tests) |
| AC-8 | PASS | rectilinear (8), gyroid (6), monotonic (4) `narrow_internal_solid_tdd` suites. Notes: (a) monotonic order-locks its own sweep too, so the concentric/scan families are classified by the published bucket and their tag sets are asserted disjoint; (b) gyroid's existing wave pattern at solid density leaves ~10 % of a 1 mm grid unclaimed with the key OFF as well (35/361 samples), so gyroid asserts instead that the rib centreline is covered by locked paths and that the split loses no grid coverage the key-off run had — a strict per-class split is asserted for rectilinear and monotonic |
| AC-9 | PASS | `cargo test -p slicer-runtime --test e2e narrow_internal_solid` (1 passed) + `slice_end_to_end` canary (35 passed) |
| AC-10 | PASS | `cargo test -p slicer-wasm-host --test contract infill_narrow_internal_solid_channel` (3 passed) + `layer_executor::tests::merge_infill_ir_concatenates_the_narrow_internal_solid_bucket` |
| AC-11 | PASS (first half) | `cargo test -p infill-linker --test narrow_internal_solid_passthrough_tdd` (4 passed); gap-fill arm N/A (module absent) |
| AC-12 | PASS | `cargo test -p slicer-config --test narrow_internal_solid_registry_tdd` (5 passed). Deviation: the merged `seam_gap` entry denies `["extruder","tool"]` (union: packet 14's landed `concentric-infill` row denies `extruder`, this packet's three tables repeat that identical table rather than the D5 sketch's `["tool"]` alone) |
| AC-13 | PASS | `cargo test -p slicer-runtime --test contract -- wit_drift_detection` (24 passed) + every `rg` version check in AC-13 + `dragon_curve_wit_snapshot_tdd` (2 passed) |
| AC-N1 | PASS (with one fixture note) | rectilinear `identity_*` (plain square with `infill_direction = 0`), gyroid, monotonic. Note: for a **45°** scan of a plain square canonical `filter_vibrating_extrusions` removes the square's short corner-tip section runs, so those tips legitimately become narrow (measured 3.0 mm² on a 20 mm square); the identity fixture pins an axis-aligned scan so "nothing is narrow" actually holds |
| AC-N2 | PASS | rectilinear `fatal_*` tests: percent `seam_gap` and `Int(1)` `detect_narrow_internal_solid_infill` fatal + name the key; literal/absolute accepted |
| AC-N3 | PASS | rectilinear `object_bounds_missing_is_fatal`: fatal `ERR_OBJECT_BOUNDS_UNAVAILABLE` naming `object_bounds`, no path, no push; bounds-installed control succeeds |

### Gates run on this branch (final, follow-up commit)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` -> exit 0 (60 lockfiles synced, 27 root-workspace members skipped; final build after the follow-up edits built the 2 stale holders; `--check` exit 0 fresh).
- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check` -> exit 0 (`683 module keys, 185 host keys, 35 Orca deviation(s)`).
- `cargo xtask check-deviations --check` -> exit 0 (`doc 07 Open Deviation Map matches DEVIATION_LOG.md (114 open)`; doc 15 current).
- `cargo build --workspace` -> exit 0.
- `cargo check --workspace --all-targets` -> exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` -> exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` -> exit 0 (clean).
- `cargo xtask check-literals` -> exit 0 (`0 violation(s) in 0 file(s) (watchlist: 251 types)`).
- `cargo xtask check-test-quality` -> exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` -> exit 0 (`93 package(s) clean`).
- Packet-targeted tests (each `2>&1 | tee target/test-output.log`):
  - `cargo test -p slicer-core --test narrow_solid_split_tdd` -> 11 passed (AC-1/2/3).
  - `cargo test -p slicer-core --lib -- variable_width shortest_path narrow_solid` -> 12 passed.
  - `cargo test -p slicer-sdk --test concentric_internal_tdd` -> 7 passed (AC-4/5 + degenerate sliver).
  - `cargo test -p gyroid-infill --test narrow_internal_solid_tdd` -> 6 passed (AC-6/7/8).
  - `cargo test -p rectilinear-infill --test narrow_internal_solid_tdd` -> 8 passed (AC-8/N1/N2/N3).
  - `cargo test -p monotonic-infill --test narrow_internal_solid_tdd` -> 4 passed (AC-8).
  - `cargo test -p slicer-config --test narrow_internal_solid_registry_tdd` -> 5 passed (AC-12).
  - `cargo test -p slicer-wasm-host --test contract infill_narrow_internal_solid_channel` -> 3 passed (AC-10).
  - `cargo test -p infill-linker --test narrow_internal_solid_passthrough_tdd` -> 4 passed (AC-11 first half).
  - `cargo test -p slicer-schema --test dragon_curve_wit_snapshot_tdd` -> 2 passed.
  - `cargo test -p slicer-runtime --test contract -- wit_drift_detection` -> 24 passed (AC-13) plus all AC-13 `rg` version checks and all Docs-impact `rg -q` checks pass.
  - `cargo test -p slicer-runtime --lib -- merge_infill_ir_concatenates_the_narrow_internal_solid_bucket` -> 1 passed.
  - `cargo test -p slicer-runtime --test e2e narrow_internal_solid` -> 1 passed (AC-9).
  - `cargo test -p slicer-runtime --test e2e slice_end_to_end` -> 35 passed (CONFIG_BLOCK canary).
- Full crate suites: `infill-linker` all green (51 tests across 9 binaries); `rectilinear-infill` all green (61 across 9 binaries); `gyroid-infill` all green (48 across 4 binaries); `monotonic-infill` all green (11 across 3 binaries).
- Existing suites touched: `slicer-runtime --test contract` -> 328 passed, 5 pre-existing failures (below); `slicer-wasm-host --test contract` -> 251 passed, 5 pre-existing failures (below).

### Known red / unverified (honest gaps)

- **`slicer-runtime --test contract` (328 passed, 5 failed; all pre-existing / unrelated to packet 64):**
  - `integrated_parity_traditional_support_tdd::integrated_parity_traditional_support` (`wasm commit` — the wasm support guest emits no output; same root cause as the wasm-host support controls below).
  - `raft_object_bottom_tdd::object_bottom_predicates_are_raft_aware` (support contact detection, untouched by this packet).
  - `resolved_config_view_tdd::guest_config_literal_fallback_census_is_zero` (11 residual sites in arachne/classic/gyroid/rectilinear; the packet diff adds no `.unwrap_or` fallback site) and `guest_config_reads_are_declared` (2 `top_surface_density` residuals in arachne/classic; untouched files).
  - `wit_single_source_tdd::host_bindgen_paths_target_shared_root` (34 `path:` lines vs 17 `bindgen!` invocations; `crates/slicer-wasm-host/src/host.rs` has the same 56 `path:` lines at base `7436cc903` and the packet diff touches zero `path:` lines).
  - Packet-64-caused failures in this suite were fixed: 6 hand-built config maps gained the manifest-default required keys (`native_infill_claim_resolution_tdd`: `detect_narrow_internal_solid_infill`; `infill_postprocess_contract_tdd::linker_bundle`: `fill_multiline`; `integrated_parity_{rectilinear,monotonic,gyroid}_infill_tdd`: `detect_narrow_internal_solid_infill`, `seam_gap`), and `guest_fixture_freshness_tdd` passes after the final guest rebuild.
- **`slicer-wasm-host --test contract` (251 passed, 5 failed; all pre-existing / unrelated):**
  - `preparation_capability_pilot_tdd::preparation_pilot_poison_preserves_original_non_fatal_error` and `preparation_pilot_stage_surface` (`wasm-tools component new` subprocess failure on `__wbindgen_externref_xform__` — toolchain/wit-bindgen mismatch).
  - `shared_selection_dispatch_tdd::non_region_contexts_use_invocation_config`, `source_identity_repair_tdd::deduplicated_carrier_preserves_plan_provenance`, `source_identity_repair_tdd::held_roles_host_tool_and_carrier_authority` (wasm support guest renders no support paths/commit). The 11 packet-64 fixture failures in this suite were fixed in the main commit by adding the missing required keys (`fill_multiline`, `detect_narrow_internal_solid_infill`, `seam_gap`) to those hand-built config maps.
- **Holder baseline fixtures:** the pre-existing rectilinear-infill/gyroid-infill/monotonic-infill/zaa test baselines gained the two new manifest-default keys with `detect_narrow_internal_solid_infill = false` (and the lib `from_config_defaults` tests use the manifest default `true`), so those non-narrow tests keep their pre-packet assertions; narrow behaviour is covered by the dedicated `narrow_internal_solid_tdd.rs` suites.
- **Pre-existing `slicer-config` red:** `surface_filler_keys_registry_tdd::ac1_seam_gap_table_and_resolved_absolute_millimetres` expects `seam_gap` `denied_scopes == ["tool"]`, while packet 14's landed `concentric-infill.toml` (and this packet's three identical tables) declares `["extruder", "tool"]`; the ADR-0075 test `scope_eligibility_tdd::whole_print_denials_include_extruder_in_every_manifest_and_registry_entry` requires whole-print tool denials to also name `extruder`, so the manifests were not changed and `narrow_internal_solid_registry_tdd::ac12_seam_gap_contract` accepts the union (asserts `tool` denied and object/layer_range/modifier/paint_semantic statable). This mismatch predates packet 64 and is noted for a packet-14 follow-up.
- **`infill-gap-fill` obligation (D7):** `modules/core-modules/infill-gap-fill/` is absent on this branch, so D7's conditional edit and AC-11's conditional arm are not exercised; the obligation remains with packet 63 / ticket 267.
- **AC-N1 fixture note:** for a 45° scan of a plain square canonical `filter_vibrating_extrusions` removes the square's short corner-tip sections, so those tips legitimately become narrow (measured 3.0 mm² on a 20 mm square); the identity fixture pins an axis-aligned scan so "nothing is narrow" holds.
- **Rule 8 binary-vs-oracle discrepancy (needs a ticket; no numbered issue file allocated):** see case 2 below — installed OrcaSlicer 2.5.1 did not apply the oracle source's non-line `split_solid_surface` core branch to `hilbertcurve`/`archimedeanchords` solid infill, while the line-based branch (rectilinear/monotonic) and the `detect_narrow_internal_solid_infill` gate are active in the same binary.

### Rule 8 live differential

- **Port:** `pnp_cli.exe` debug build of this worktree, core modules from `modules/core-modules`, in-tree guests rebuilt from this branch (`cargo xtask build-guests --check` exit 0).
- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, version header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`; oracle source `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (`Fill/Fill.cpp::group_fills`, `split_solid_surface`, `Fill/FillConcentricInternal.cpp`, `PrintConfig.cpp` `internal_solid_infill_pattern` / `top_surface_pattern` enum). Presets from `target/orca-vendor/BBL`: `Bambu Lab X1 Carbon 0.4 nozzle.json`, `0.20mm Standard @BBL X1C.json`, `Bambu PLA Basic @BBL X1C.json`.
- **Pinned slice settings:** `layer_height 0.2`, `initial_layer_print_height 0.2`, `wall_loops 1`, `top_shell_layers 5`, `bottom_shell_layers 3`, `internal_solid_infill_line_width 0.45`, `infill_direction 45`; `s = 0.45 - 0.2·(1 - π/4) = 0.40708 mm`, `2s = 0.81416 mm`, `4s = 1.6283 mm`.
- **Model:** 20 × 20 × 3 mm block with one rib, 3 mm tall; rib mesh width = target fill width + wall inset. The port's outer wall line width is 0.45 mm and the measured fill-area inset is **0.56 mm per side** (e2e/AC-9 committed narrow bucket: mesh 1.72 mm → 0.60 mm fill), so port meshes are target + 1.12 mm. Orca's fill-area inset is **0.37708 mm per side** (`perimeter_spacing = 0.42 - 0.2·(1 - π/4)`, measured from the closed-loop footprint 0.966 mm on mesh 1.72 and 0.886 mm on mesh 1.554), so Orca meshes are target + 0.75416 mm where both engines are compared at the same fill width (cases 2, 3, 4, 6, 8); cases 1 and 5 share the port-sized mesh (Orca then sees target + 0.28 mm fill area, recorded per row).
- **Commands:** Orca `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<filament>" --logfile <dir>/orca.log --outputdir <dir> --gcode-comments=1 --layer-height=0.2 --initial-layer-print-height=0.2 --wall-loops=1 --top-shell-layers=5 --bottom-shell-layers=3 --internal-solid-infill-line-width=0.45 --detect-narrow-internal-solid-infill=<1|0> --internal-solid-infill-pattern=<pattern> [--solid-infill-direction=<d>] [--seam-gap=<mm>] [--nozzle-diameter=<d>] model.stl`. Port `pnp_cli.exe slice --model model.stl --config cfg.json --output port.gcode --module-dir modules/core-modules --no-default-module-paths --no-progress-events` with JSON `internal_solid_fill_holder` = `rectilinear-infill`/`monotonic-infill`/`gyroid-infill`.
- **Metric:** `;TYPE:Internal solid infill` (port) / `; FEATURE: Internal solid infill` (Orca) extruded XY moves in model mm (origin derived from the outer-wall bbox), in the rib window `x ≥ 21` (model); angle within 5° of the rib axis (0°) and of the ±45° diagonals; y-lanes crossing `x = 25` (offset from rib centreline y = 10) on the layer with the most rib internal-solid length; chain start/end gap for seam-clipped loops. Script and raw results: `target/scratch/orca-diff-64/{run64.py,results.json}` (scratch, ignored).
- **Review `.gcode` artifacts (final code):** `D:\slicerProject\review_artifacts\gcode\pkt64-narrow-solid-on.gcode` and `pkt64-narrow-solid-off.gcode` (from the AC-9 e2e fixture with defaults and with `detect_narrow_internal_solid_infill = false`).

| # | Case | OrcaSlicer 2.5.1 | Port | Verdict |
|---|---|---|---|---|
| 1 | Rib fill 0.60 (shared mesh 1.72; port fill 0.60, Orca fill 0.88), rectilinear key `1` | Closed seam-clipped loop around rib: 19.12 mm in window (19.70 mm full loop), 98 % axis / 2 % 90°, lanes at x=25: −0.231, +0.231 (2 lanes), loop gap 0.040 mm | Single centreline bead along rib: 9.06 mm, 100 % axis, lane at 0.0 (1 lane), open (not closed) so gap = bead length 9.06 mm | Same qualitative outcome (concentric along rib). Bead count differs: port Arachne thin-strip single pass over 0.60 fill; Orca 2-bead loop over its 0.88 fill |
| 1 | Rib fill 0.60, rectilinear key `0` | 22.18 mm, 39 % axis connectors + 61 % diagonal scan (−45°/135°), 1 lane at x=25 (+0.243) | 16.47 mm, 39 % axis connectors + 61 % diagonal scan (45°), 1 lane at x=25 (−0.227) | Match qualitatively (scan crosses rib diagonally; port 45° vs Orca 135° is ticket 250's rectilinear direction difference) |
| 1 | Rib fill 0.60, monotonic key `1` | Same loop as rectilinear (`1`): 19.12 mm, 98 % axis, 2 lanes ±0.231, gap 0.040 mm | Same single bead as rectilinear (`1`): 9.06 mm, 100 % axis, 1 lane at 0.0 | Match qualitatively (concentric along rib) |
| 1 | Rib fill 0.60, monotonic key `0` | 22.18 mm, 39 % axis / 61 % diagonal (−45°/135°), 1 lane (+0.243) | 11.38 mm, 66 % axis / 34 % diagonal (45°), 1 lane (−0.092) | Both scan (non-concentric); fill-order/connector split differs (recorded) |
| 1 | Rib fill 0.60, gyroid | `--internal-solid-infill-pattern=gyroid` **rejected by CLI**: `internal_solid_infill_pattern: invalid value gyroid` (oracle enum = `top_surface_pattern` list without gyroid). Non-line proxy `hilbertcurve` on shared mesh: key 1 and key 0 bodies identical, 13.32 mm, 100 % diagonal Hilbert segments, no axis-aligned lane (normal; Orca fill area 0.88 > 2s here — see case 2 binary discrepancy) | gyroid-infill key `1`: 8.18 mm, 100 % axis, 1 lane at 0.0 (narrow, fill 0.60 < 2s); key `0`: 19.05 mm, 45 % axis / 10 % diagonal / 45 % other (gyroid waves) | Port switches gyroid rib to concentric; Orca gyroid not selectable (spec/oracle enum disagreement recorded), hilbertcurve proxy stays normal |
| 2 | Rib fill 0.80 vs 0.83, gyroid core branch (own meshes: port 1.92 / 1.95, Orca 1.554 / 1.584) | gyroid rejected (as above). `hilbertcurve` proxy at 0.80: 9.92 mm, 0 % axis, 100 % diagonal Hilbert, key 1 vs key 0 rib identical (no split); at 0.83: 10.56 mm, 100 % diagonal Hilbert. Oracle source `split_solid_surface` non-line branch predicts 0.80 < 2s → narrow (concentric) and 0.83 > 2s → normal | gyroid-infill 0.80: 17.21 mm, 97 % axis, 2 lanes ±0.198, closed loop gap 0.040 mm (**narrow**); gyroid-infill 0.83: 20.56 mm, 28 % axis / 25 % diagonal / 45 % other, open wave chain 26.6 mm gap 1.52 mm (**normal**) | Port matches canonical core-branch boundary at 2s = 0.81416. **Binary-vs-oracle discrepancy:** installed Orca 2.5.1 did not apply the non-line core split to `hilbertcurve`/`archimedeanchords` at a 0.80 fill strip (identical output key 0/1; rectilinear key 0/1 does change on the same mesh), contradicting the oracle source; recorded for a ticket |
| 3 | Rib fill 1.2 (own meshes: port 2.32, Orca 1.954), rectilinear vs gyroid | rectilinear: 27.87 mm, 97 % axis, 3 lanes (−0.375, 0, +0.375), closed loop gap 0.040 mm (**narrow**); `hilbertcurve` proxy: 17.79 mm, 0 % axis, 100 % diagonal Hilbert (**normal** non-line pattern) | rectilinear-infill: 23.88 mm, 93 % axis, 3 lanes (−0.392, 0, +0.392), loop gap 0.040 mm (**narrow**); gyroid-infill: 23.34 mm, 14 % axis / 35 % diagonal / 7 % 90° (gyroid waves, **normal**) | Match: line-based holder turns 1.2 mm rib narrow; core-branch holder keeps it normal (1.2 > 2s) and fills with its wave pattern |
| 4 | Monotonic 1.70 / 2.50 mm, `solid_infill_direction` 0 vs 90 (own meshes) | 1.70 d0 layers: z0.4 normal 36.5 mm / 4 lanes; z0.6 narrow loop 10.7 mm / 1 lane; z2.4 normal 36.5 / 4; z2.6 narrow 10.7 / 1; z2.8 normal 36.5 / 4. 1.70 d90 swaps parity: z0.4 narrow 10.7; z0.6 normal 36.5 / 4; z2.4 narrow 10.7; z2.6 normal 36.5 / 4; z2.8 narrow 10.7. 2.50 d0: z0.4 normal 53.8 / 6 lanes, z0.6 narrow 11.1 / 1, z2.4 normal 53.8 / 6, z2.6 narrow 11.1, z2.8 normal 53.8 / 6. 2.50 d90 swaps: z0.4 narrow 11.1, z0.6 normal 53.8 / 6, z2.4 narrow 11.1, z2.6 normal 53.8 / 6, z2.8 narrow 11.1 | 1.70 d0: z0.4 normal 36.6 / 4 lanes; z0.6 narrow 16.8 / 2; z2.4 narrow 8.6 / 1; z2.6 narrow 16.8 / 2; z2.8 normal 36.6 / 4. 1.70 d90: z0.4 residual 0.8; z0.6 narrow 18.0 / 2; z2.6 narrow 18.0 / 2; z2.8 residual 0.8. 2.50 d0: z0.4 normal 53.5 / 6; z0.6 residual 0.8; z2.4 narrow 17.3 / 2; z2.6 residual 0.8; z2.8 normal 53.5 / 6. 2.50 d90: z0.4 residual 1.2; z0.6 normal 35.6 / 4; z2.4 narrow 15.3 / 2; z2.6 normal 35.6 / 4; z2.8 residual 1.2 | Both show the anti-vibration direction dependence: lines along the rib produce normal 4/6-lane scan (36.5/53.8 mm), lines across the rib are filtered to narrow concentric loops (~10.7–18 mm, 1–2 lanes), and 0↔90 flips layer parity in both. Differences: port alternates too but its d90 has 4-lane (not 6-lane) normal layers at 2.50 and residual end fragments on z0.4/2.8; port rib fill on some interior shell layers is absent with the key off too (pre-existing host shell-bucket behaviour, not touched by packet 64; metrics use per-layer rows) |
| 5 | Rib only (no square), shared mesh 1.72 (port fill 0.60, Orca fill 0.88) | Concentric closed loop along the bar at z0.4: 18.37 mm, 95 % axis, 2 lanes at ±0.231 | Single centreline bead along the bar at z0.4: 8.24 mm, 100 % axis, 1 lane at 0.0 | Match: whole fill is narrow/concentric along the rib axis on both (bead count 2 vs 1 as in case 1) |
| 6 | `seam_gap` default (10 % = 0.04 mm) vs 0.2 mm on closed-loop fixture (target fill 0.80; port mesh 1.92, Orca mesh 1.554) | Default: loop gap **0.0396 mm** (loop 19.70 mm); `--seam-gap=0.2`: gap **0.1994 mm** (loop 19.54 mm) | Default: loop gap **0.0400 mm** (loop 19.77 mm); `seam_gap: 0.2`: gap **0.2004 mm** (loop 19.61 mm) | Match: both clip the loop end by seam_gap within 1 unit (0.0001 mm) |
| 7 | Gap fill exclusion (`--gap-fill-target everywhere` on case 1) | Not run | Not run | N/A: `modules/core-modules/infill-gap-fill/` is absent on this branch (packet 63 not landed; obligation remains packet 63 / ticket 267) |
| 8 | 0.12 mm sliver, `nozzle_diameter` 0.4 vs 0.6 (rib-only; port mesh 1.24, Orca mesh 0.874) | No `; FEATURE: Internal solid infill` in the bar at either nozzle: only Outer wall (4 moves per layer); the single wall loop leaves no fill bead at 0.4 or 0.6 | nozzle 0.4: one Internal solid infill bead per solid layer along the bar, 8.72 mm, 100 % axis, 1 lane at 0.0; nozzle 0.6: **0** internal-solid moves in the bar (only Outer wall + Gap infill) | Port matches the canonical min_feature_size gate (`0.25·0.4 = 0.10 < 0.12` → bead; `0.25·0.6 = 0.15 > 0.12` → none). Orca 2.5.1 leaves the 0.12-fill sliver unfilled (walls only) at both nozzles — recorded |
| 9 | Loop start vertex / phase, closed-loop fixture with rib on the left of the block (target fill 0.80; port mesh 1.92, Orca mesh 1.554; object bbox centre C = (15, 10) model) | Loop 6 vertices, 19.23 mm, gap 0.0396 mm; start model (9.899, 9.811), offset from C (−5.101, −0.189) mm; start == vertex nearest C (idx 0); nearest bed-origin vertex idx 1 (0.588, 9.811) ≠ start; nearest loop-bbox-centre vertex idx 4 (9.670, 10.064) ≠ start. C world (128, 126) (Orca arranges model at (113, 116)) | Loop 6 vertices, 18.34 mm, gap 0.0400 mm; start model (9.585, 10.198), offset from C (−5.415, +0.198) mm; start == vertex nearest C (idx 0); nearest bed-origin vertex idx 3 (0.762, 9.802) ≠ start; nearest loop-bbox-centre vertex idx 1 (9.407, 9.968) ≠ start. C world (125, 125) (port places model at (110, 115)) | Match: both start at the vertex nearest the object's XY bbox centre (canonical `last_pos = (0,0)` in the centred object frame), never at the bed origin or the loop's own bbox centre. World placement differs between engines (Orca arranges to (113, 116), port (110, 115)), so offsets/indices are compared in the model frame. On the T-right 0.60 shared-mesh fixture the port's 0.60 strip is Arachne's open single centreline (2 vertices; `is_closed == false`, so canonical's closed-line rotation does not run), while Orca's closed loop starts at its C-nearest vertex (19.848, 10.231, idx 0) |
