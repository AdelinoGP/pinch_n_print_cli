---
packet: orca-feature-gaps_55_steep-overhang-wall-reversal
status: implemented
---

# Steep-overhang wall reversal (`overhang_reverse` family)

## Goal

Both perimeter holders reverse exactly the wall loops canonical marks steep:
`overhang_reverse`, `overhang_reverse_threshold`, `overhang_reverse_internal_only`
and `detect_overhang_wall` drive `detect_steep_overhang` /
`traverse_loops` / `traverse_extrusions` / `reorient_perimeters` semantics on
odd layers above the raft, per island.

## Why

The gap inventory counts these four keys as live because both manifests declare
them, but only part of the family is live. `arachne-perimeters` wires the
`detect_overhang_wall == false` arm only (`g7_reverse`); its
`overhang_reverse_internal_only` read is discarded, and ticket 185 removed
`overhang_reverse_threshold` because the read drove nothing. On
`classic-perimeters`, the three bools are declared and unread, and the
threshold is absent from both manifests. The asset's `live=yes` row is
therefore false for the actual canonical behaviour.

Ticket 185 returned the threshold to the queue as unimplemented under Rule 1
and filed this ticket. The behaviour is not config plumbing: canonical's
steep-overhang decision is a per-island, per-class lower-footprint test in
**two** generators, with a per-path width base, a class-wide reversal rule, an
internal-only exception, a raft/layer-parity gate, and a live differential.
That is why it is a packet.

## Scope

- In: a shared `slicer-core` steep-overhang primitive (per-width threshold
  test with canonical's bbox polygon selection, arachne's second arm, the
  supported-portion test, per-island class flags, and class-wide wall-loop
  reversal).
- In: `arachne-perimeters` — restore `overhang_reverse_threshold`, carry the
  raw contour/hole class out of `build_walls`, and apply the reversal after
  every `build_walls` call set of a layer (single pass and all three
  `emit_only_one_wall_top_second_pass` exits), including the raft gate the
  current `g7_reverse` lacks.
- In: `classic-perimeters` — read all four keys and apply the same primitive
  per `emit_walls` call, per island.
- In: manifest defaults/bounds, the manifest-default reconcile tables, the
  module/runtime tests, and `docs/15` prose.
- Out: any change to `annotate_overhangs` or the `SurfaceClassificationIR`
  population contract. `prev_layer_boundaries` stays sparse (Design notes,
  "Sparse previous-layer boundary").
- Out: canonical's fuzzy-skin forced reversal (`has_fuzzy_skin` /
  `has_fuzzy_hole`). The perimeter stage cannot see the fuzzy-skin holder's
  activation; the seam is filed as
  [187](../../specs/orca-feature-gap/issues/187-implement-canonical-fuzzy-skin-overhang-reversal.md).
- Out: `classic-perimeters`' non-default `wall_direction` base winding. It is
  a pre-existing module gap, filed as
  [188](../../specs/orca-feature-gap/issues/188-bring-classic-perimeters-wall-direction-parity.md);
  packet 55 assumes canonical's default `CounterClockwise`, which equals the
  `ExPolygon` invariant Clipper2 already produces.
- Out: classic's geometric overhang split (`erOverhangPerimeter`, overhang
  flow) and arachne's supported/unsupported path split, filed as
  [189](../../specs/orca-feature-gap/issues/189-implement-canonical-overhang-wall-geometric-split.md).
  The packet uses the equivalent whole-loop form (Design notes).
- Out: arachne's **winding** term `region_line_count == 2` counts lines per
  region, while canonical's `pg_extrusions.size() == 2` counts per island. It
  is a pre-existing winding gap, not a steep-class input, filed as
  [190](../../specs/orca-feature-gap/issues/190-scope-arachne-two-line-winding-rule-per-island.md).

## Depends on

None.

## Design notes

### Canonical formula and the exact test

Canonical `detect_steep_overhang` (`PerimeterGenerator.cpp`), per call:

- `threshold = config->overhang_reverse_threshold.get_abs_value(extrusion_width)`.
- `threshold < EPSILON` (`EPSILON = 1e-4`, `libslic3r.h`) marks the class
  steep unconditionally ("value 0 reverses every even layer").
- Otherwise select lower-slice polygons with
  `clip_clipper_polygons_with_subject_bbox(*lower_slices, bbox, true)`, offset
  them by `threshold - 0.5 * extrusion_width` (default `offset` join: miter,
  limit 3), and `diff_pl` the extrusion against the result. Any surviving
  piece marks the class steep.

**Width base, per holder.**

- Classic `traverse_loops` calls it once per loop with the loop's role flow
  width (external, smaller external, or perimeter flow) and the loop polygon.
  The bbox is the loop's bbox grown by `SCALED_EPSILON` (one port unit).
- Arachne `traverse_extrusions` splits each line into constant-width paths
  (`thick_polyline_to_multi_path`), groups the supported paths by exact
  `path.width`, and calls it once per group with **that group's width** and
  the group's `get_extents` bbox (no growth). The role flow width is never the
  base on arachne.

Because `diff_pl` is segment-local, "some group has a surviving piece" equals
"some segment exits the offset computed for its own width". The primitive
therefore assigns each segment its canonical path width, groups segments by
exact width, and runs the test per group with the group's bbox.

**Segment width (arachne).** Canonical `thick_polyline_to_multi_path`
(`VariableWidth.cpp`) builds the widths in three steps:

1. Split every line whose endpoint widths differ by more than `0.05` mm into
   `ceil(delta / 0.05)` equal sub-lines, with linearly interpolated endpoint
   widths.
2. Give each sub-line the width `max(a_width, b_width)`, converted from
   spacing.
3. Append a line to the running path while its width is within
   `SCALED_EPSILON` of the path's width. The path keeps its **first** line's
   width.

The primitive reproduces all three steps on the emitted `width_profile.widths`
values. The port already does the spacing-to-width conversion at that seam in
`build_walls`; the conversion adds a constant, so it commutes with `max` and
with the differences. Sub-lines lie on the original segment, so the split
changes only the width a piece of the segment is tested with.

**Segment width (classic).** Every segment takes the role width:
`outer_wall_line_width` at `perimeter_index == 0` (classic passes
`region_outer_wall_line_width` there) and `inner_wall_line_width` otherwise.

**Bbox polygon selection.** `get_entire_polygons = true` keeps each contour
and each hole **whole** when its bbox-clipped form is non-empty, and drops it
otherwise. Port the keep/drop decision of canonical
`clip_clipper_polygon_with_subject_bbox` (`ClipperUtils.cpp`) verbatim; do not
pad the bbox and do not clip the kept rings. Rebuild each kept contour as an
`ExPolygon` with its kept holes; a dropped hole is filled, exactly as in
canonical's `Polygons` offset. A hole cannot be kept while its contour is
dropped (the contour surrounds the bbox, so its clipped form is non-empty).

**Lower footprint.** Canonical `lower_slices` are the lower layer's unioned
islands. `SliceRegionView::prev_layer_boundary()` is the object's previous
layer as a concatenation of region polygons, not unioned, so touching regions
would leave a channel along their shared edge under a negative offset. Union
it once per region-layer with `slicer_core::polygon_ops::union_ex` before any
test.

**Polyline test.** Express `diff_pl(segments, offset_set)` as `clip_polylines`
against the complement of the offset set inside the group bbox padded by
1 mm, following `floating_edges_of_gated_area`
(`crates/slicer-core/src/algos/prepass_slice.rs`). `clip_polylines` pre-inflates
its clip universe by one unit, which makes the complement one unit smaller;
grow the offset by one extra unit so the net result is canonical's delta, and
document that in the helper. Offset with
`slicer_core::polygon_ops::offset_with_miter_limit(..., OffsetJoinType::Miter,
ORCA_DEFAULT_MITER_LIMIT as f32, 0.0)`.

### Arachne's second arm and the whole-loop equivalence

Canonical arachne runs the threshold arm on the **supported** parts
(`ctIntersection` with `lower_slices_polygons()`, the lower slices grown by
`0.5 * nozzle_diameter`). It then marks the class steep if any
`erOverhangPerimeter` part (`ctDifference`) exists. The two arms together are
equivalent to running the threshold arm on the whole wall plus
"any segment exits the lower footprint grown by `0.5 * nozzle_diameter`":

- if the wall has an unsupported part, the second arm fires anyway;
- if it has none, the supported parts are the whole wall, with the same
  widths and the same per-group bboxes.

Classic has no second arm, so its whole-loop threshold test is canonical
classic exactly. Do **not** split walls into paths.

### Class-wide, per-island flags

`detect_steep_overhang` sets `steep_overhang_contour` / `steep_overhang_hole`,
and `reorient_perimeters` reverses **every** loop of a steep class. Canonical
scopes both flags to one `Surface`, which is one island: both generators
declare the flags inside the per-surface loop. A port `SliceRegionView` and
one classic `emit_walls` call can hold several islands, so the flags are
**per island**, never per region or per call.

- Island of a wall: the island of the region's `polygons()` (arachne) or of
  the `emit_walls` input `polygons` (classic) whose contour contains the
  wall's first path point and none of whose holes do, using
  `slicer_ir::point_in_contour_winding` with `eps_mm = 0.001`.
- Short-circuit a class once it is set for that island.

**Steep class of a wall.**

- Arachne: canonical's `pg_extrusion.is_contour` is `ExtrusionLine::is_contour()`,
  `false` for every open line. The port's equivalent is `build_walls`' local
  `is_contour_line = line.is_closed && input_clockwise`, computed **before**
  winding normalization. `build_walls` returns it alongside each `WallLoop`.
  Do **not** use the winding term `is_contour_line || region_line_count == 2`;
  that is canonical's `pg_extrusions.size() == 2` rule from the winding code
  only.
- **Open arachne lines take part in detection.** Their class is `false`, so
  an open line that is steep marks the island's **hole** class, as in
  canonical. Open lines are never reversed: `reorient_perimeters` touches only
  loops.
- Classic: the `is_contour` argument of `build_ring_wall`. Thin-wall and
  gap-fill output is not a `traverse_loops` loop and takes no part.

**The arachne flags cover every wall of the layer's island.** Canonical merges
the second-pass inner perimeters of `only_one_wall_top` into `perimeters`
before ordering, so a single `traverse_extrusions` sees them all. The port's
paths are exclusive per region: either the single-pass `build_walls` in
`run_perimeters`, or `emit_only_one_wall_top_second_pass`. That helper has
three push exits: top walls only, `fb_walls`, and `top_walls` +
`second_walls`. At each exit, compute the flags and apply the reversal over
**all** walls that exit pushes, before `commit_wall_sequence` and
`push_wall_loop`. Push order is unchanged.

### Gates

- Eligible layer: `overhang_reverse && layer_index % 2 == 1 && layer_index > support_raft_layers`.
  The raft gate is canonical's `layer_id > object_config->raft_layers` and
  also applies to the no-detect arm; the current `g7_reverse` omits it.
- `detect_overhang_wall == false`: mark both classes steep for every island
  that has a wall (canonical's no-detect arm).
- `detect_overhang_wall == true`: run the per-island, per-class test.
- `overhang_reverse == false`: no flags and no reversal. Canonical sets the
  flags to true when `overhang_reverse` is off but only calls
  `reorient_perimeters` when it is on. The port gates directly and must keep
  the default path byte-identical.

### Sparse previous-layer boundary (no host change)

`annotate_overhangs` computes the overhang area as `difference_ex(current, previous)`,
with no growth and no area filter. It publishes `prev_layer_boundaries` only
for layers with a non-empty area. The module can't tell "key absent" from
"lower layer genuinely empty", because both read as an empty
`prev_layer_boundary()`. The region's `overhang_areas()` tells them apart:

- **`region.overhang_areas()` empty**: the region lies inside the previous
  footprint. Every wall centerline lies at least half its width inside that
  footprint, so the offset test can't fire for any `threshold >= 0`, the
  arachne second arm can't fire, and every outer loop has a supported
  portion. The threshold arm applies only through `threshold < EPSILON`. The
  no-detect arm is unaffected.
- **`region.overhang_areas()` non-empty**: the host populated the boundary
  for this layer, and it is authoritative. Run the tests against the unioned
  boundary; an empty boundary means every wall exits (canonical `diff_pl`
  against an empty set).

Keeping the boundary sparse leaves ticket 142's Shape B contract,
`overhang_distance_mm = None` on non-overhang layers, wave-overhangs'
`supported_fill`, and the whole-print preparation payload unchanged.

### `overhang_reverse_internal_only`

Canonical skips a loop iff any of its paths is `erExternalPerimeter`. The port
proxy:

- No-detect arm: an outer loop (`perimeter_index == 0`) is one
  `erExternalPerimeter` path, so it is skipped. Inner loops reverse.
- Detect arm: skip an outer loop **iff it has a supported portion**. Either
  `region.overhang_areas()` is empty, or a segment lies inside the unioned
  lower footprint grown by `0.5 * nozzle_diameter`. Both holders use that set:
  classic's `lower_polygons_series->back()` and arachne's
  `lower_slices_polygons()` are each `offset(lower_slices, 0.5 * nozzle)`. A
  fully unsupported outer loop has only `erOverhangPerimeter` paths and
  reverses even with the flag on. This nuance is canonical and gets a test.

### Manifest defaults and bounds

Both manifests declare `overhang_reverse_threshold` as
`type = "float_or_percent"`, `default = "50%"`, `min = 0.0`, `max = 20.0`,
`unit = "mm"`. Canonical is `coFloatOrPercent`, `min = 0`,
`max_literal = 20`, `ratio_over = "line_width"`, default
`ConfigOptionFloatOrPercent(50, true)`. The manifest `max` is the literal
bound. Ticket 184's `check_extension_percent_magnitude` exempts percent
magnitudes from `max`, so `50%` and `100%` are accepted while a literal `25`
is rejected. `overhang_reverse` and `overhang_reverse_internal_only` stay `false`;
`detect_overhang_wall` stays `true`. Remove the "Not yet consumed by
run_perimeters" sentence from the classic descriptions.

### Classic base winding

Classic rings come from Clipper2 offsets (`ExPolygon` invariant: contour CCW,
holes CW), which equals canonical's default `wall_direction =
CounterClockwise`; the reversal flips selected classes on top. Non-default
`wall_direction` on classic is ticket 188 and is not asserted here.

### `extra_perimeters_on_overhangs` split (PnP extension)

Canonical has one loop set per island. This port's
`extra_perimeters_on_overhangs` calls `emit_walls` twice, for the top portion
and the non-top portion, and each call takes its own per-island decision. The
split belongs to a PnP extension canonical does not have. The differential
cases keep the key at its default `false`, so canonical comparison is
unaffected. Do not add a region-level pre-pass to unify the two portions.

### ADR conformance

ADR-0011 (`docs/adr/0011-perimeter-module-owns-wall-sequencing.md`) records
`overhang_reverse` as geometry-coupled and geometry-time, alongside
`wall_sequence`. The reversal is therefore computed inside each perimeter
module, not in the host emitter or a new claim. No ADR amendment is needed.

### Representation

No new config key beyond the restored threshold. No IR/WIT field, schema
version, module, claim, or host change. The shared primitive lives in
`slicer-core`'s ungated `perimeter_utils` / `polygon_ops` and compiles in
guests (no `host-algos` feature).

## Acceptance criteria

- **AC-1** Both `arachne-perimeters.toml` and `classic-perimeters.toml`
  declare `overhang_reverse_threshold` with `type = "float_or_percent"`,
  `default = "50%"`, `min = 0.0`, `max = 20.0`, `unit = "mm"`. The
  `CLASSIC_FALLBACKS` / arachne reconcile tables list it as `Str("50%")`, and
  classic's three bools change from `Unread` to their `Bool` defaults.
  `cargo test -p slicer-runtime --test integration -- classic_manifest_defaults_are_the_code_fallbacks arachne_manifest_defaults_are_the_code_fallbacks`
  and `cargo xtask gen-config-docs --check`
- **AC-2** With `wall_generator=arachne`, `overhang_reverse=true`,
  `detect_overhang_wall=true`, `overhang_reverse_threshold=50%`, on an odd
  layer whose region has an overhang and whose outer wall leaves the unioned
  previous footprint, the outer `WallLoop` point order is reversed versus
  `overhang_reverse=false`. On an even layer it is not.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- fifty_percent_reverses_steep_loops_on_odd_layers`
- **AC-3** The same case on `classic-perimeters` flips the signed area of the
  outer wall. `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_fifty_percent`
- **AC-4** `overhang_reverse_threshold=0` reverses both contour and hole loops
  on an odd layer even when the region has no overhang area and an empty
  previous boundary. With `support_raft_layers=1`, layer 1 is not reversed.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- zero_threshold_reverses_every_class_and_respects_raft`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_zero_threshold`
- **AC-5** A literal threshold above `0.5 * outer_wall_line_width` (`1.0` mm
  at `0.45` mm width, offset `0.775` mm) leaves un-reversed an outer wall whose
  centerline lies `0.5` mm beyond the previous edge, and reverses one at
  `1.0` mm. On arachne the `0.5` mm case still reverses through the second arm
  (`0.5 > 0.5 * 0.4`). Its un-reversed control uses a `0.1` mm centerline
  excursion, which fires neither arm.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- literal_threshold_above_half_width`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_literal_threshold`
- **AC-6** The threshold base is the per-segment width. The test calls the
  primitive directly with the second arm off, so the threshold arm is
  isolated. Inputs: `overhang_reverse_threshold=150%`, so the offset is
  `1.5w - 0.5w = w`. The wall's supported segments are `0.45` mm wide, and
  one run of segments is `0.30` mm wide with its centerline `0.40` mm beyond
  the previous edge.
  - `is_steep_wall` returns `true`, because the bead offset `0.30` is less
    than `0.40`.
  - With every width replaced by `0.45` (a role-width base) it returns
    `false`, because `0.45` is greater than `0.40`.

  `cargo test -p slicer-core --test steep_overhang_tdd -- per_segment_width_is_the_threshold_base`
- **AC-7** `overhang_reverse_internal_only=true`:
  - a partially supported steep outer loop is **not** reversed;
  - a steep inner loop is;
  - a fully unsupported outer loop **is** reversed;
  - an outer loop on a region with no overhang area is not reversed at
    `threshold=0`.

  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- internal_only_supported_portion`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_internal_only`
- **AC-8** `detect_overhang_wall=false` with `overhang_reverse=true` reverses
  both classes on odd layers, does not reverse on even or raft layers, and
  with `overhang_reverse_internal_only=true` skips outer loops.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- no_detect_arm`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_no_detect`
- **AC-9** Arachne's second arm: a loop whose centerline lies `0.5` mm beyond
  the previous edge reverses under literal `1.0` mm at `0.45` mm width, where
  the threshold test alone would not. Classic does not reverse it; the holder
  difference is canonical and is recorded.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- overhang_second_arm`
- **AC-10** Flags are per island. One region holds two islands: a steep
  cantilever and a vertical block. Only the cantilever's loops reverse, on
  both holders.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- flags_are_per_island`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_per_island`
- **AC-11** An open arachne line that leaves the previous footprint marks its
  island's **hole** class. A closed hole loop on that island reverses, and
  the open line keeps its point order.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- open_line_marks_the_hole_class`
- **AC-12** With `only_one_wall_top` active, a steep top wall and the
  second-pass inner walls of the same island share one flag set. A steep
  inner wall from the second pass reverses the top contour wall when both are
  contours.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- one_wall_top_shares_island_flags`
- **AC-13** The lower footprint is unioned. Two touching regions of the
  previous layer support a loop that crosses their shared edge. At
  `overhang_reverse_threshold=10%` the loop is not steep; without the union it
  would be.
  `cargo test -p slicer-core --test steep_overhang_tdd -- lower_footprint_is_unioned`
- **AC-14** Bbox selection matches canonical `get_entire_polygons`:
  - a lower island whose bbox-clipped form is empty is dropped even if a
    positive offset would reach the loop;
  - a kept island is not clipped.

  `cargo test -p slicer-core --test steep_overhang_tdd -- bbox_selection_keeps_whole_rings_and_drops_the_rest`
- **AC-15** A literal `25` for `overhang_reverse_threshold` is rejected by
  resolution, while `50%`, `100%` and `0` are accepted.
  `cargo test -p slicer-config --test resolver_validation_tdd -- overhang_reverse_threshold`
- **AC-N1** With `overhang_reverse=false` (the default), varying
  `overhang_reverse_threshold`, `detect_overhang_wall` and
  `overhang_reverse_internal_only` does not change emitted wall point order on
  either holder.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- feature_off_is_inert`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_feature_off`
- **AC-N2** An even layer and a raft layer never reverse, for every arm.
  A region with no overhang area never reverses at `threshold > 0`.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- even_raft_and_supported_layers_never_reverse`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_even_raft_and_supported`
- **AC-N3** `annotate_overhangs` is untouched. Its sparse-boundary tests stay
  green unmodified.
  `cargo test -p slicer-core --features host-algos --test overhang_annotation_no_overhang_case`
  and `git diff --exit-code master -- crates/slicer-core/src/algos/overhang_annotation.rs`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo test -p slicer-core --test steep_overhang_tdd`
- `cargo test -p slicer-core --features host-algos --test overhang_annotation_no_overhang_case`
- `cargo test -p arachne-perimeters --test overhang_reverse_tdd`
- `cargo test -p arachne-perimeters`
- `cargo test -p classic-perimeters`
- `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse`
- `cargo test -p slicer-runtime --test integration -- classic_manifest_defaults_are_the_code_fallbacks arachne_manifest_defaults_are_the_code_fallbacks`
- `cargo test -p slicer-runtime --test arachne_parity_gaps`
- `cargo test -p slicer-config --test resolver_validation_tdd -- overhang_reverse_threshold`
- `cargo xtask build-guests --check` (exit 0; rebuild with `cargo xtask build-guests` if a guest is stale)
- Rule 8 closure differential: run the installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` on synthetic models, on both holders.
  - Cases: thresholds `0`, `10%`, `50%`, `150%`, and a literal above `0.5 * width`; `internal_only` on and off; `detect_overhang_wall` on and off; `overhang_reverse=0`; and a two-island model.
  - Record the command, the preset tree (version-gated `target/orca-vendor` via `prepare_orca_vendor.ps1`), the version line, and a per-case port-vs-Orca table in the `/swarm` closure record.
  - No recorded goldens.

## Docs impact

- `docs/15_config_keys_reference.md` § "Overhangs (packet 149)": replace the
  "Gap, not yet closed" sentence with the live decision points (per island,
  per class, per-segment width on arachne, role width on classic). Update the
  `detect_overhang_wall` paragraph that says the perimeter modules add no code,
  and add the threshold row.
  `rg -q 'Overhangs \(packet 149\)' docs/15_config_keys_reference.md`
- `docs/15_config_keys_reference.md` § "Wall count, winding, and
  simplification tolerances (packet 151)" (the Arachne G7 table and prose):
  update `overhang_reverse_threshold` to `"50%"`, literal max `20`, percent
  magnitudes exempt, and the two-holder behaviour.
  `rg -q 'Wall count, winding, and simplification tolerances' docs/15_config_keys_reference.md`
- `docs/02_ir_schemas.md`: no change. The `SurfaceClassificationIR`
  population contract is unchanged.
- Both manifests' key descriptions: name the reversal/threshold decision
  points; remove the "Not yet consumed by run_perimeters" sentence.
- Regenerate the generated tables with `cargo xtask gen-config-docs` after the
  manifest edits.
- Any OrcaSlicer citation in a passage you rewrite drops its line number and
  cites the file + function (repo citation rule).

## Closure evidence

### Rule 8 live differential

- **Oracle:** installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`; version line from the emitted G-code header: `; generated by OrcaSlicer 2.5.1 on 2026-12-28 at 22:04:50`.
- **Preset tree:** version-gated `target/orca-vendor` (`BBL.json` version `02.08.00.16`), machine `BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`, process `BBL/process/0.20mm Standard @BBL X1C.json`, filament `BBL/filament/Bambu PLA Basic @BBL X1C.json`.
- **Orca command:** `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<filament>" --arrange 0 --wall-generator=<classic|arachne> --overhang-reverse=<0|1> --detect-overhang-wall=<0|1> --overhang-reverse-internal-only=<0|1> --overhang-reverse-threshold=<0|10%|50%|150%|1.0> <matching geometry/speed overrides> --outputdir <dir> <model>`.
- **Port command:** `target\debug\pnp_cli.exe slice --model <model> --config <cfg.json> --module-dir modules\core-modules --no-default-module-paths --no-progress-events --output <out.gcode>`.
- **Models:** `vertical_cube` (10x10x5 mm), `stepped_cantilever` (column to z=3.85 + 16x6 arm; odd layer 19 at z=4.0 is 100% overhang), `frustum_45` (45-degree wedge, 10x10 bottom to 22x22 top, height 6), `shallow_cantilever_0p5` (0.5 mm outer-wall centerline excursion), `two_islands` (vertical block + cantilever). Generator `make_models.py`, runner `run55.py`, raw results `results.json`, full table `results-table.md` under `D:\slicerProject\rule8\pkt55\`.
- **Reading:** G-code wall chains per layer and island (largest-abs-area loop = outer loop, remaining loops = inner) signed-area direction; port vs Orca direction signs compared for every paired layer/island. Cells below are `<layers compared>L/<direction mismatches>mm`; `0mm` means zero mismatches across every paired layer/island. All 90 cases (9 cases x 5 models x 2 holders) exit 0 on both binaries.

| Holder | Model | threshold_0 | threshold_10pct | threshold_50pct | threshold_150pct | threshold_literal_1p0 | internal_only_off | internal_only_on | no_detect | reverse_off |
|---|---|---|---|---|---|---|---|---|---|---|
| classic | vertical_cube | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm |
| classic | stepped_cantilever | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm |
| classic | frustum_45 | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm |
| classic | shallow_cantilever_0p5 | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm |
| classic | two_islands | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm |
| arachne | vertical_cube | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm | 25L/0mm |
| arachne | stepped_cantilever | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm |
| arachne | frustum_45 | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm |
| arachne | shallow_cantilever_0p5 | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm |
| arachne | two_islands | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm | 30L/0mm |

Notable reversals vs the `reverse_off` reference (PnP and Orca flip-layer counts identical in every row, shown as PnP/Orca):

- `threshold_0` and `no_detect` reverse every odd layer: 12/12 layers on the 25-layer cube, 15/15 on each 30-layer single-island model (two-island: 30/30 = 15 odd layers x 2 islands).
- `frustum_45`: `threshold_10pct` reverses 15/15 odd layers on both holders; `threshold_50pct`, `threshold_150pct`, `threshold_literal_1p0`, and `internal_only_*` reverse 0/0 (the 45-degree wall centerline lies only 0.025 mm inside the previous edge; 10% offset -0.18 mm is still outside, 50% offset 0 is inside).
- `stepped_cantilever`: `threshold_10pct`/`50pct`/`150pct`/`literal_1p0` and `internal_only_off` reverse layer 19 (1/1 both holders). `internal_only_on` keeps the partially supported outer loop and reverses only the inner loop at layer 19 (1/1 inner-sign flip on both holders and port/Orca agree).
- `shallow_cantilever_0p5`: under `threshold_literal_1p0`, classic does not reverse (0/0; offset 0.775 mm > 0.5 mm excursion), while arachne reverses layer 19 (1/1) through its half-nozzle second arm (0.5 mm > 0.5 * 0.4 mm = 0.2 mm). This canonical holder difference matches Orca on both holders and is recorded, not a mismatch.
- `reverse_off` and every even/raft layer match the `overhang_reverse=0` reference (no reversal).

### Visual Debugger v2 self-QA

- **G-code artifacts** in `D:\slicerProject\review_artifacts\gcode\`:
  - `pkt55-overhang-off.gcode` / `pkt55-overhang-on.gcode` (stepped cantilever, classic, threshold `50%`), plus Orca 2.5.1 reference `pkt55-orca-overhang-on.gcode`.
  - `pkt55-wedge-off.gcode` / `pkt55-wedge-on.gcode` (45-degree frustum wedge, classic, threshold `10%`, 15 odd-layer reversals), plus Orca 2.5.1 reference `pkt55-orca-wedge-on.gcode`.
  - Orca references are the raw Orca G-code with layer/feature marker comments normalized from `; CHANGE_LAYER` / `; Z_HEIGHT:` / `; FEATURE:` to the `;LAYER_CHANGE` / `;Z:` / `;TYPE:` spellings the standalone G-code reader consumes; geometry and moves are untouched.
- **Compare command:** `pnp_cli visual-debug compare --pnp D:\slicerProject\review_artifacts\gcode\pkt55-wedge-on.gcode --ref D:\slicerProject\review_artifacts\gcode\pkt55-orca-wedge-on.gcode --out D:\slicerProject\review_artifacts\visual_debug_v2_pkt55 --views shaded_beads,isometric_3d`. Result: 60 layer/view pairs, **0 warning flags**; `compare_summary.md` shows matched wall rings (examples: layer 10 shaded beads IoU 89.46% / isometric 99.08%; layer 11 89.50% / 99.12%; layer 17 99.74% / 99.28%; layer 29 99.08% / 99.57%).
- **Speed render:** `pnp_cli visual-debug render --input ...pkt55-wedge-on.gcode --out ...\visual_debug_v2_pkt55\speed_pnp --view shaded_beads --color-by speed` (and the Orca reference in `speed_orca`) rendered uniform ~60 mm/s wall speeds; the BBL preset has zero overhang speed bands, so no speed divergence.
- **Review outcome:** inspected the generated PNGs (`layer_10_*`, `layer_11_*`, `isometric_3d`, speed renders) and `compare_summary.md`; the wedge comparison shows matching wall geometry with zero warnings. The stepped-cantilever artifacts additionally show Orca's `Overhang wall` role split (out-of-scope ticket 189 geometric overhang split) and a pre-existing top-surface fill-boundary width difference, neither introduced by this packet. No packet-55 geometry or parity defect was found.

## Open questions

None.
