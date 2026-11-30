---
packet: orca-feature-gaps_55_steep-overhang-wall-reversal
status: draft
---

# Steep-overhang wall reversal (`overhang_reverse` family)

## Goal

Both perimeter holders reverse exactly the wall loops canonical marks steep:
`overhang_reverse`, `overhang_reverse_threshold`, `overhang_reverse_internal_only`
and `detect_overhang_wall` drive `detect_steep_overhang` /
`traverse_loops` / `traverse_extrusions` / `reorient_perimeters` semantics on
odd layers above the raft.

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
steep-overhang decision is a per-loop lower-footprint test in **two**
generators, with a per-role percent base, a class-wide reversal rule, an
internal-only exception, a raft/layer-parity gate, and a live differential.
That is why it is a packet.

## Scope

- In: a shared `slicer-core` steep-overhang primitive (threshold formula,
  lower-footprint polyline test, supported-portion test, wall-loop reversal).
- In: `annotate_overhangs` populating `prev_layer_boundaries` for **every**
  layer with a predecessor while `overhang_areas` stays sparse, so thresholds
  below 50% can see the lower footprint on a layer with no overhang area.
- In: `arachne-perimeters` — restore `overhang_reverse_threshold`, implement
  the threshold arm, the 100% overhang second arm, `overhang_reverse_internal_only`,
  and the raft/layer gate.
- In: `classic-perimeters` — read all four keys, implement the threshold arm
  and `reorient_perimeters`-style reversal, including the internal-only
  exception and the raft/layer gate.
- In: manifest defaults/bounds, the manifest-default reconcile tables, the
  module/runtime tests, `docs/15` prose, and the `SurfaceClassificationIR`
  consumer note.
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
  flow). The reversal test uses the whole loop, as canonical classic does; the
  split is a separate unported consumer of `detect_overhang_wall`, filed as
  [189](../../specs/orca-feature-gap/issues/189-implement-canonical-overhang-wall-geometric-split.md).
- Out: arachne's supported/unsupported path split. The packet uses the
  equivalent whole-loop threshold test plus canonical's second arm (Design
  notes); the split itself is carried by the same
  [189](../../specs/orca-feature-gap/issues/189-implement-canonical-overhang-wall-geometric-split.md).

## Depends on

None.

## Design notes

### Canonical formula and the exact test

Canonical `detect_steep_overhang` (`PerimeterGenerator.cpp`):

- `threshold = config->overhang_reverse_threshold.get_abs_value(extrusion_width)`
  where `extrusion_width` is the **loop's role flow width** (external flow,
  smaller external flow, or inner flow), never the nozzle diameter.
- `threshold < EPSILON` (`EPSILON` in `libslic3r.h`) marks the loop steep
  unconditionally. This is the "value 0 reverses every even layer" arm.
- Otherwise clip the lower layer's slices to the loop bounding box, offset the
  clipped set by `threshold - 0.5 * extrusion_width`, and difference the loop
  polyline against it. Any surviving segment means steep.

The shared primitive is:

```text
is_steep(loop, lower, width, threshold) =
    threshold < 1e-4
    or lower is empty
    or polyline_exits_offset(loop, lower, threshold - 0.5 * width)
```

`lower` is `SliceRegionView::prev_layer_boundary()` in **units**
(`ExPolygon`); `loop` is the wall centerline in **mm**; widths and thresholds
are mm. `polyline_exits_offset` must express canonical's
`diff_pl(loop, offset(lower, delta))` as an open-path intersection with the
complement, following the precedent in
`crates/slicer-core/src/algos/prepass_slice.rs`'s
`floating_edges_of_gated_area` (`clip_polylines` pre-inflates its clip universe
by one unit, so the offset must be grown by one extra unit to net canonical's
delta; document that in the helper). Clip the lower boundary to the loop bbox
padded by `abs(delta) + 1.0 mm` before offsetting, mirroring canonical's
`clip_clipper_polygons_with_subject_bbox`; the pad keeps the offset region near
the loop complete.

### Whole-loop test vs arachne's supported-parts test

Canonical arachne differences the **supported** parts (`ctIntersection` with
the grown lower slices) for the threshold arm, then adds a second arm: if any
`erOverhangPerimeter` part exists after the `ctDifference`, the loop's class is
steep regardless of the threshold. The port has no `erOverhangPerimeter` role
and no path split, but the two arms are equivalent over the whole loop:

- if the loop has any unsupported part, the second arm fires;
- if it has none, the supported parts are the whole loop.

So the port tests the whole loop with the threshold formula and adds
`polyline_exits_offset(loop, lower, 0.5 * nozzle_diameter)` as the arachne
second arm. Classic has no second arm, so its whole-loop threshold test is
canonical classic exactly. Do **not** split the loop into paths; the whole-loop
form is the representation the port has, and the equivalence is what makes it
canonical rather than an approximation.

### Class-wide flags, not per-loop flips

`detect_steep_overhang` sets `steep_overhang_contour` / `steep_overhang_hole`
once, and `reorient_perimeters` reverses **every** loop of that class, not only
the loop that triggered the test. Short-circuit each class after it is set.
`Classic`'s `build_ring_wall` already knows `is_contour`; arachne's class is
`line.is_closed && input_clockwise` (`ExtrusionLine::is_contour`).

Do **not** reuse arachne's winding term
`is_contour_line || region_line_count == 2` for the steep class. That term is
canonical's `pg_extrusions.size() == 2` rule in the **winding normalization**
(`traverse_extrusions`), while `detect_steep_overhang` receives
`pg_extrusion.is_contour` directly. Keep the two-line term in the winding
formula and use the raw contour test for steepness.

### Gates

- `overhang_reverse && layer_index % 2 == 1 && layer_index > support_raft_layers`.
  The raft gate is canonical's `layer_id > object_config->raft_layers` and must
  also apply to the existing no-detect arm; the current `g7_reverse` omits it.
- `detect_overhang_wall == false`: mark both classes steep (canonical's
  no-detect arm).
- `detect_overhang_wall == true`: run the per-class test.
- `overhang_reverse == false`: no flags. Canonical initializes the flags true
  when `overhang_reverse` is off but only calls `reorient_perimeters` when it
  is on; the port gates directly and must keep the default path byte-identical.

### `overhang_reverse_internal_only`

Canonical skips a loop iff any path in it is `erExternalPerimeter`. The port
proxy:

- no-detect arm: outer loops (`perimeter_index == 0` / `inset_idx == 0`) carry
  a single `erExternalPerimeter` path, so skip them; inner loops reverse.
- detect arm: skip an outer loop **iff it has a supported portion**
  (`polyline_intersects_offset(loop, lower, 0.5 * nozzle_diameter)`). A fully
  unsupported outer loop has only `erOverhangPerimeter` paths in canonical and
  therefore reverses even with the flag on. This nuance is canonical and gets
  a test; a blanket outer/inner skip is not equivalent.

### Dense previous-layer boundary (host change)

`annotate_overhangs` (`crates/slicer-core/src/algos/overhang_annotation.rs`)
currently publishes `prev_layer_boundaries` only on layers with a non-empty
`overhang_areas` entry. That was ticket 142's Shape B decision ("no measured
benefit"). There is a consumer now: when `0 < threshold < 0.5 * width`, the
offset `threshold - 0.5 * width` is **negative**, so a loop whose centerline is
inside the previous footprint can still lie outside the shrunk footprint and
must reverse. Without the previous footprint on a no-overhang layer the port
would silently skip that test.

Populate `prev_layer_boundaries` for every layer index with a predecessor
(including an explicitly empty current layer; layer 0 stays absent) and keep
`overhang_areas` sparse. The field type and schema version do not change
(`SurfaceClassificationIR` stays 2.0.0); only the population contract does.

This flips `Point3WithWidth::overhang_distance_mm` from `None` to
`Some(negative)` on non-overhang layers, because packet 193's carrier contract
is "boundary present => `Some(distance)`". Consumers gate on
`overhang_quartile.is_some()`, so emitted G-code is unchanged. Update the
tests that assert sparse boundaries (`overhang_annotation_no_overhang_case.rs`,
the `property_prepass_common/overhang.rs` model) and the module doc's
"Empty-layer semantics"; do not change the carrier's `Some` contract or the
`overhang_distance_mm` consumer.

Performance: `PerimeterSpatialContext::new` now indexes the previous boundary on
every layer instead of only overhang layers. Measure the slice wall time at
closure and record it; if the perimeter stage regresses, the fix is a cached
per-object boundary index, not returning to sparse boundaries.

### Manifest defaults and bounds

Both manifests declare `overhang_reverse_threshold` as
`type = "float_or_percent"`, `default = "50%"`, `min = 0.0`, `max = 20.0`,
`unit = "mm"`. Canonical is `coFloatOrPercent`, `min = 0`,
`max_literal = 20`, `ratio_over = "line_width"`, default
`ConfigOptionFloatOrPercent(50, true)`. The manifest `max` is the literal
bound; ticket 184's `check_extension_percent_magnitude` keeps percent
magnitudes exempt, so `50%` and `100%` are accepted while a literal `25`
rejects. `overhang_reverse` and `overhang_reverse_internal_only` stay `false`;
`detect_overhang_wall` stays `true`. Update the manifest descriptions that
still say "Not yet consumed by run_perimeters".

### Classic base winding

Classic rings come from Clipper2 offsets (`ExPolygon` invariant: contour CCW,
holes CW), which equals canonical's default `wall_direction =
CounterClockwise`; the reversal flips selected classes on top. Non-default
`wall_direction` on classic is ticket 188 and is not asserted here.

### `extra_perimeters_on_overhangs` split (PnP extension)

Canonical has one loop set per region. This port's
`extra_perimeters_on_overhangs` calls `emit_walls` twice (the top portion and
the base portion). The classic implementation evaluates the steep flags on the
rings of each call, so each portion takes its own reversal decision. That
behaviour belongs to a PnP extension canonical does not have; the differential
cases keep the key at its default `false`, so canonical comparison is
unaffected. Do not add a region-level pre-pass just to unify the two portions.

### ADR conformance

ADR-0011's grilling records `overhang_reverse` as geometry-coupled and
geometry-time, alongside `wall_sequence`; the reversal is therefore computed
inside each perimeter module, not in the host emitter or a new claim. No ADR
amendment is needed.

### Performance and representation

No new config key beyond the restored threshold, no new IR/WIT field, no new
module, no new claim. The shared primitive is pure `slicer-core` geometry and
compiles in guests (no `host-algos` feature).

## Acceptance criteria

- **AC-1** Both `arachne-perimeters.toml` and `classic-perimeters.toml`
  declare `overhang_reverse_threshold` with `type = "float_or_percent"`,
  `default = "50%"`, `min = 0.0`, `max = 20.0`, `unit = "mm"`; the
  manifest-default reconcile sets are exhaustive for both modules including
  the new rows, and the generated tables agree with the manifests.
  `cargo test -p slicer-runtime --test integration -- manifest_defaults_are_the_code_fallbacks`
  and `cargo xtask gen-config-docs --check`
- **AC-2** With `wall_generator=arachne`, `overhang_reverse=true`,
  `detect_overhang_wall=true`, `overhang_reverse_threshold=50%`, on an odd
  layer whose outer-wall centerline leaves the previous footprint, the outer
  `WallLoop` path is reversed versus `overhang_reverse=false`; on an even layer
  it is not. `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- fifty_percent_reverses_steep_loops_on_odd_layers`
- **AC-3** The same case on `classic-perimeters` produces the same signed
  outer-wall area flip. `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_fifty_percent`
- **AC-4** `overhang_reverse_threshold=0` reverses both contour and hole loops
  on an odd layer even with no overhang area and no previous boundary; with
  `support_raft_layers=1`, layer 1 is not reversed.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- zero_threshold_reverses_every_class_and_respects_raft`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_zero_threshold`
- **AC-5** A literal threshold above `0.5 * outer_wall_line_width` (for
  example `1.0` mm at `0.45` mm width) leaves a `0.3` mm overhang un-reversed
  and reverses a `1.2` mm overhang.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- literal_threshold_above_half_width`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_literal_threshold`
- **AC-6** A small non-zero percent threshold (`10%`) reverses a loop on a
  layer with **no** overhang area when the loop centerline is within
  `0.5 * width - 0.1 * width` of the previous boundary; this is the dense
  `prev_layer_boundaries` test.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- small_threshold_uses_the_previous_boundary_without_overhang`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_small_threshold`
- **AC-7** `overhang_reverse_internal_only=true`: a partially supported steep
  outer loop is **not** reversed, a steep inner loop is, and a fully
  unsupported outer loop **is** reversed.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- internal_only_supported_portion`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_internal_only`
- **AC-8** `detect_overhang_wall=false` with `overhang_reverse=true` reverses
  both classes on odd layers, does not reverse on even/raft layers, and with
  `overhang_reverse_internal_only=true` skips outer loops.
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- no_detect_arm`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_no_detect`
- **AC-9** Arachne's second arm: a loop with a 100% overhang portion reverses
  under a literal threshold above `0.5 * width` where the classic threshold
  test alone would not; classic does not reverse it (the recorded holder
  difference is canonical).
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- overhang_second_arm`
- **AC-10** With `overhang_reverse=false` (the default), varying
  `overhang_reverse_threshold` and `detect_overhang_wall` does not change the
  emitted wall point order (feature-off invariance, both holders).
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- feature_off_is_inert`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_feature_off`
- **AC-11** `annotate_overhangs` returns `prev_layer_boundaries` for every
  layer index with a predecessor while `overhang_areas` remains sparse, and
  the packet-193 carrier contract (`boundary present => Some(overhang_distance_mm)`)
  is unchanged. `cargo test -p slicer-core --test overhang_annotation_no_overhang_case`,
  `cargo test -p slicer-core --test overhang_annotation_ramp_tdd`, and
  `cargo test -p slicer-core --test overhang_distance_carrier_tdd`
- **AC-12** A literal `25` for `overhang_reverse_threshold` is rejected by
  resolution, while `50%`, `100%` and `0` are accepted.
  `cargo test -p slicer-config --test resolver_validation_tdd -- overhang_reverse_threshold`
- **AC-N1** A threshold above the measured overhang depth leaves a partially
  supported loop un-reversed (negative control for AC-2/AC-3).
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- threshold_above_overhang_depth_is_inert`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_threshold_above_depth`
- **AC-N2** An even layer and a raft layer never reverse, for every arm
  (negative control for AC-4/AC-8).
  `cargo test -p arachne-perimeters --test overhang_reverse_tdd -- even_and_raft_layers_never_reverse`
  and `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse_even_and_raft`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo test -p slicer-core --test steep_overhang_tdd`
- `cargo test -p slicer-core --test overhang_annotation_no_overhang_case`
- `cargo test -p slicer-core --test overhang_annotation_ramp_tdd`
- `cargo test -p slicer-core --test overhang_distance_carrier_tdd`
- `cargo test -p slicer-runtime --test property_prepass_controls --features property_testing`
- `cargo test -p arachne-perimeters --test overhang_reverse_tdd`
- `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse`
- `cargo test -p slicer-runtime --test arachne_parity_gaps`
- `cargo test -p slicer-runtime --test integration -- manifest_defaults_are_the_code_fallbacks`
- `cargo test -p slicer-config --test resolver_validation_tdd -- overhang_reverse_threshold`
- `cargo xtask build-guests --check` (exit 0; rebuild with `cargo xtask build-guests` if manifest changes made a guest stale)
- Rule 8 closure differential: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` on synthetic models, both holders, cases at `0`, `10%`, `50%`, a literal above `0.5 * width`, `internal_only` on/off, `detect_overhang_wall` on/off, and `overhang_reverse=0`. Record the command, preset tree (version-gated `target/orca-vendor` via `prepare_orca_vendor.ps1`), version line, and a per-case port-vs-Orca table in the `/swarm` closure record. No recorded goldens.

## Docs impact

- `docs/02_ir_schemas.md` § "IR 2 — SurfaceClassificationIR": state that
  `prev_layer_boundaries` is populated for every layer with a predecessor while
  `overhang_areas` stays sparse, and that no schema version changes.
  `rg -q 'IR 2 — SurfaceClassificationIR' docs/02_ir_schemas.md`
- `docs/15_config_keys_reference.md` § "Overhangs (packet 149)": replace the
  "Gap, not yet closed" sentence with the live decision points, update the
  `detect_overhang_wall` paragraph that says the perimeter modules add no code,
  and add the threshold row. `rg -q 'Overhangs \(packet 149\)' docs/15_config_keys_reference.md`
- `docs/15_config_keys_reference.md` § "Wall count, winding, and
  simplification tolerances (packet 151)" (the Arachne G7 table and prose):
  update `overhang_reverse_threshold` to `"50%"`, literal max `20`, percent
  magnitudes exempt, and the two-holder behaviour.
  `rg -q 'Wall count, winding, and simplification tolerances' docs/15_config_keys_reference.md`
- `crates/slicer-core/src/algos/overhang_annotation.rs` module doc
  "Empty-layer semantics": the boundary is dense, the area map is sparse.
- Both manifests' key descriptions: name the reversal/threshold decision
  points; remove the "Not yet consumed by run_perimeters" sentence.
- Regenerate the generated tables with `cargo xtask gen-config-docs` after the
  manifest edits.
- Any OrcaSlicer citation in a passage you rewrite drops its line number and
  cites the file + function (repo citation rule).

## Open questions

None.
