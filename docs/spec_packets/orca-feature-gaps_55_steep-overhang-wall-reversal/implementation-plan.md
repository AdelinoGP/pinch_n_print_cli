# Implementation Plan: orca-feature-gaps_55_steep-overhang-wall-reversal

Steps are ordered so the tree compiles after each one. The shared primitive
lands first, then the two holders, then the parity test and docs. The Rule 8
differential is the closure step, not a CI test. No host, IR, or
`annotate_overhangs` change is in scope (spec "Sparse previous-layer
boundary").

## Step 1: Shared steep-overhang primitive

- Objective: put the canonical per-width threshold test, canonical's bbox
  polygon selection, arachne's second arm, the supported-portion test, the
  per-island class flags, and the class-wide reversal in one place both
  holders call. The two generators then can't drift on the formula, the
  island scope, or the parallel-array reversal.
- Surface: `crates/slicer-core/src/perimeter_utils.rs` (ungated module):
  - `SteepOverhangParams`: the per-invocation inputs both modules resolve from
    config. Fields:
    - `eligible: bool` (`overhang_reverse && odd && > raft`)
    - `detect_overhang_wall: bool`
    - `internal_only: bool`
    - `threshold_value: f64`, `threshold_is_percent: bool`
    - `nozzle_diameter_mm: f64`
    - `second_arm: bool` (arachne `true`, classic `false`)
    - `bbox_growth_units: i64` (classic `1` = `SCALED_EPSILON`, arachne `0`)
  - `LowerFootprint`: built once per region-layer from
    `prev_layer_boundary()` and `!overhang_areas().is_empty()`. It holds:
    - `has_overhang`
    - `unioned` (`polygon_ops::union_ex`)
    - `grown_half_nozzle` (`offset_with_miter_limit(unioned, 0.5 * nozzle, Miter, ORCA_DEFAULT_MITER_LIMIT as f32, 0.0)`)
  - `SteepWall<'a>`: a view over one emitted wall. Fields:
    - `points: &[Point3WithWidth]`
    - `widths: &[f32]` (per vertex)
    - `is_closed`
    - `is_contour` (the steep class)
    - `is_outer`
    - `island: usize`
  - `select_lower_rings(lower, bbox) -> Vec<ExPolygon>`: a verbatim port of
    canonical `clip_clipper_polygon_with_subject_bbox`'s keep/drop decision
    with `get_entire_polygons = true`, applied per contour and per hole. Each
    kept contour is rebuilt with its kept holes; kept rings are never
    clipped.
  - `segments_exit(points, lower, offset_mm, bbox) -> bool` and
    `segments_touch(points, set) -> bool`:
    - `segments_exit` clips the segments against the complement of the
      offset set inside the bbox padded by 1 mm, via `clip_polylines`.
    - The offset is grown by one extra unit to cancel `clip_polylines`' one-unit
      clip-universe inflation (documented in the helper; precedent:
      `floating_edges_of_gated_area`).
  - `is_steep_wall(wall, lower, params) -> bool`, canonical
    `detect_steep_overhang`:
    - Assign the segment widths with `canonical_segment_widths(points,
      widths)`, which ports `thick_polyline_to_multi_path`'s width
      assignment:
      - split any ramp wider than `0.05` mm into `ceil(delta / 0.05)`
        sub-segments;
      - give each sub-segment `max(a, b)`;
      - merge runs whose widths are within `1e-4` mm, keeping the first
        width.

      Classic passes uniform role widths, so the function is the identity
      there.
    - Group the segments by exact width and compute each group's bbox, grown
      by `bbox_growth_units`.
    - Per group, `t = threshold_value` (scaled by the group width when it is
      a percent). If `t < 1e-4`, return `true`.
    - Else if `!lower.has_overhang`, the group can't fire.
    - Else if `lower.unioned` is empty, return `true`.
    - Else, if `segments_exit(group, select_lower_rings(unioned, bbox), t - 0.5 * w)` is true, return `true`.
    - After the groups, if `second_arm && lower.has_overhang` and some
      segment exits `grown_half_nozzle`, return `true`.
  - `has_supported_portion(wall, lower) -> bool`: `!lower.has_overhang ||
    segments_touch(wall, grown_half_nozzle)`.
  - `SteepOverhangFlags { contour, hole }` with `mark(is_contour)` and
    `is_steep(is_contour)`.
  - `reorient_steep_walls(walls: &mut [&mut WallLoop], views: &[SteepWall], lower, params)`:
    - Return immediately unless `params.eligible`.
    - Compute per-island flags: both classes set on every island that has a
      wall when `!detect_overhang_wall`; otherwise run `is_steep_wall` per
      wall, short-circuiting a class once it is set for that island. Open
      walls take part with `is_contour = false`.
    - Then reverse every **closed** wall whose island/class is steep, unless
      `internal_only && is_outer && (!detect_overhang_wall ||
      has_supported_portion)`.
  - `reverse_wall_loop(&mut WallLoop)`: reverse `path.points`,
    `width_profile.widths` and `feature_flags` in lockstep. The closed N+1
    representation keeps its closing repeat under a full reversal.
  - `island_of(point, islands) -> Option<usize>`: the island whose contour
    contains the point and none of whose holes do
    (`slicer_ir::point_in_contour_winding`, `eps_mm = 0.001`). A wall with no
    island is skipped for both detection and reversal; record it with
    `log_warn` at the caller.
- Tests: `crates/slicer-core/tests/steep_overhang_tdd.rs`, a new
  auto-discovered binary with no `[[test]]` entry and no `host-algos`.
  Expected values are hand-derived from the canonical formula in the test
  comments, not captured from the implementation. Cases:
  - `threshold_zero_is_steep_without_a_boundary`
  - `fifty_percent_is_steep_only_when_the_wall_leaves_the_footprint`
  - `literal_threshold_above_half_width_requires_a_deeper_overhang`
  - `per_segment_width_is_the_threshold_base` (AC-6)
  - `canonical_segment_widths_split_ramps_and_take_the_max`
  - `no_overhang_area_is_never_steep_above_epsilon`
  - `empty_boundary_with_overhang_is_steep`
  - `second_arm_fires_beyond_half_nozzle`
  - `lower_footprint_is_unioned` (AC-13)
  - `bbox_selection_keeps_whole_rings_and_drops_the_rest` (AC-14)
  - `hole_edges_count_as_boundary`
  - `flags_are_per_island_and_class_wide`
  - `open_wall_marks_the_hole_class_and_is_not_reversed`
  - `internal_only_skips_supported_outer_and_reverses_unsupported_outer`
  - `reverse_wall_loop_preserves_parallel_arrays_and_the_close_repeat`
- Fallout: any test literal of `WallLoop`, `SteepOverhangParams` or
  `SteepWall` must satisfy `cargo xtask check-literals` with a `..` rest or an
  `// exhaustive:` waiver (docs/21).
- Verify: `cargo test -p slicer-core --test steep_overhang_tdd`
- Done when: all cases pass and `cargo xtask build-guests --check` shows the
  helper builds in guests (no `host-algos`).

## Step 2: Arachne holder

- Objective: make `overhang_reverse`, the restored threshold,
  `overhang_reverse_internal_only` and `detect_overhang_wall` drive the
  canonical per-island reversal in `arachne-perimeters`. Detection covers
  every wall of the island, including open lines and all
  `only_one_wall_top` passes.
- Surface:
  - `modules/core-modules/arachne-perimeters/arachne-perimeters.toml`:
    - Add `[config.schema.overhang_reverse_threshold]` (`float_or_percent`,
      `default = "50%"`, `min = 0.0`, `max = 20.0`, `unit = "mm"`).
    - Update the `detect_overhang_wall` / `overhang_reverse` /
      `overhang_reverse_internal_only` descriptions to name the live decision
      point.
    - Delete the lib.rs comment "Do not re-add `overhang_reverse_threshold`
      here".
  - `modules/core-modules/arachne-perimeters/src/lib.rs`:
    - `run_perimeters`:
      - Replace `let _overhang_reverse_internal_only` with a real read, and
        read the threshold as a `float_or_percent` value and flag. It is not
        resolved to mm here; the base is per segment.
      - Build `SteepOverhangParams` with `second_arm = true` and
        `bbox_growth_units = 0`, using
        `eligible = overhang_reverse && layer_index % 2 == 1 && layer_index > raft_layers`
        (`raft_layers` is already read).
      - Build one `LowerFootprint` per region.
      - Delete `g7_reverse` and drop it from the `build_walls` and
        `emit_only_one_wall_top_second_pass` signatures.
    - `build_walls`:
      - Return `(Vec<WallLoop>, Vec<bool>)`, where the second vector is the
        raw `is_contour_line` (`line.is_closed && input_clockwise`, captured
        before winding normalization) for each pushed wall.
      - The winding target becomes
        `contour_should_be_ccw == (is_contour_line || region_line_count == 2)`,
        so the `!= g7_reverse` term goes. Keep the two-line term in winding
        only.
    - Single-pass path:
      - Between `build_walls` and `commit_wall_sequence`, build `SteepWall`
        views with `widths = width_profile.widths`,
        `is_outer = perimeter_index == 0`, and the island from
        `island_of(first point, region.polygons())`.
      - Then call `reorient_steep_walls` over all of the region's walls.
    - `emit_only_one_wall_top_second_pass`: at each of its three push exits
      (top walls only, `fb_walls`, and `top_walls` + `second_walls`), call
      `reorient_steep_walls` once over **every** wall that exit pushes, before
      `commit_wall_sequence` / `push_wall_loop`. Pass `LowerFootprint` and
      `SteepOverhangParams` in place of `g7_reverse`. Push order is unchanged.
  - `modules/core-modules/arachne-perimeters/tests/overhang_reverse_tdd.rs`:
    a new auto-discovered binary with the arachne cases from AC-2, 4, 5, 7, 8,
    9, 10, 11, 12, N1 and N2.
  - Every arachne `ConfigViewBuilder` fixture that drives `run_perimeters`
    gains `overhang_reverse_threshold` at the manifest default
    (`.float_or_percent("overhang_reverse_threshold", 50.0, true)`) unless the
    case overrides it. The fail-closed read names any missed fixture.
  - `crates/slicer-runtime/tests/integration/manifest_default_reconcile_tdd.rs`:
    add the arachne threshold row (`Str("50%")`); the three bool rows stay.
- Fallout: these files must hold the new key:
  - `crates/slicer-runtime/tests/arachne_parity.rs`, `arachne_parity_gaps.rs`,
    `arachne_parity_round2.rs` and `arachne_wall_sequence_e2e_tdd.rs`
  - the executor/integration arachne tests
  - the module test baselines

  `check-literals` applies to any new test `WallLoop` literal. The existing
  no-detect parity test now also requires `layer_index > support_raft_layers`.
- Verify:
  - `cargo test -p arachne-perimeters --test overhang_reverse_tdd`
  - `cargo test -p arachne-perimeters`
  - `cargo test -p slicer-runtime --test integration -- arachne_manifest_defaults_are_the_code_fallbacks`
  - `cargo test -p slicer-runtime --test arachne_parity_gaps`
- Done when: the new arachne tests pass, `rg -n 'g7_reverse'
  modules/core-modules/arachne-perimeters/src` returns nothing, and the
  existing arachne suite is green with the new required key.

## Step 3: Classic holder

- Objective: make the same four keys drive canonical reversal in
  `classic-perimeters`, per island, including the internal-only
  supported-portion rule and the raft/layer gate.
- Surface:
  - `modules/core-modules/classic-perimeters/classic-perimeters.toml`: add
    `overhang_reverse_threshold` with the same type/default/min/max/unit and
    update the four key descriptions, removing "Not yet consumed by
    run_perimeters in this packet".
  - `modules/core-modules/classic-perimeters/src/lib.rs`:
    - `run_perimeters`:
      - Read `overhang_reverse`, `detect_overhang_wall`,
        `overhang_reverse_internal_only` and the threshold value and flag.
      - Build `SteepOverhangParams` with `second_arm = false` and
        `bbox_growth_units = 1`, computing `eligible` with the already-read
        `raft_layers`.
      - Build one `LowerFootprint` per region and pass both into `emit_walls`.
    - `emit_walls`:
      - Record `is_contour` for each wall pushed by `build_ring_wall`, in a
        parallel `Vec<bool>`.
      - Before the `precise_outer_wall` split / `wall_sequence_reorder`, build
        `SteepWall` views:
        - `widths`: filled with `outer_wall_line_width` at
          `perimeter_index == 0`, otherwise `inner_wall_line_width`. These are
          the role widths `emit_walls` already receives (classic's
          `region_outer_wall_line_width` at the call site).
        - `is_outer`: `perimeter_index == 0`.
        - island: `island_of(first point, polygons)` over this call's input
          islands.
      - Call `reorient_steep_walls`. Thin-wall and gap-fill output is emitted
        separately and takes no part.
  - `crates/slicer-runtime/tests/integration/classic_overhang_reverse_tdd.rs`
    (new): the classic cases from AC-3, 4, 5, 7, 8, 10, N1 and N2, using
    `crate::common::classic_perimeters_baseline()` and a signed-area helper.
  - `crates/slicer-runtime/tests/integration/main.rs`: add
    `mod classic_overhang_reverse_tdd;`. The binary aggregates by `mod` list;
    an unregistered file never compiles.
  - `crates/slicer-runtime/tests/common/mod.rs`: add the four keys to
    `classic_perimeters_baseline()` at their manifest defaults.
  - `crates/slicer-runtime/tests/integration/manifest_default_reconcile_tdd.rs`:
    in `CLASSIC_FALLBACKS`, replace the `Unread` rows for
    `detect_overhang_wall`, `overhang_reverse` and
    `overhang_reverse_internal_only` with `Bool(true)`, `Bool(false)` and
    `Bool(false)`, and add `overhang_reverse_threshold` as `Str("50%")`.
- Fallout: every classic module/runtime `ConfigViewBuilder` fixture that
  drives `run_perimeters` gains the four keys. The fail-closed reads name any
  missed fixture in the classic module tests (`classic_perimeters_tdd.rs`,
  `boundary_paint_tdd.rs`, `classic_perimeters_concave_tdd.rs`,
  `wall_closure_tdd.rs`, `slicer_module_binding_tdd.rs`) and in the runtime
  classic tests.
- Verify:
  - `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse`
  - `cargo test -p slicer-runtime --test integration -- classic_manifest_defaults_are_the_code_fallbacks`
  - `cargo test -p classic-perimeters`
- Done when: the classic reversal tests pass and the classic suite is green
  with the new required reads.

## Step 4: Parity test, resolver bounds, docs and generated tables

- Objective: pin the runtime path and the bounds, and bring the docs in line
  with the now-live family.
- Surface:
  - `crates/slicer-runtime/tests/arachne_parity_gaps.rs`:
    - Extend `arachne_parity_pipeline_overhang_reverse_flips_odd_layer_walls`
      (or add a sibling) so it covers the `detect_overhang_wall == true`
      threshold arm and the raft gate as well as the no-detect arm.
    - Delete the "**Not covered here:**" paragraph that names ticket 186.
  - `crates/slicer-config/tests/resolver_validation_tdd.rs`: add the
    `overhang_reverse_threshold` bounds case. A literal `25` is rejected;
    `50%`, `100%` and `0` are accepted (ticket 184's percent-magnitude
    exemption).
  - `docs/15_config_keys_reference.md` § "Overhangs (packet 149)" and
    § "Wall count, winding, and simplification tolerances (packet 151)":
    - add the live decision points (per island, per class, per-segment width
      on arachne, role width on classic);
    - set the threshold to `"50%"`, literal max `20`, percent magnitudes
      exempt;
    - describe the two-holder behaviour;
    - remove "Gap, not yet closed".
  - Run `cargo xtask gen-config-docs` to refresh the generated tables from the
    two manifests.
- Verify:
  - `cargo xtask gen-config-docs --check`
  - `cargo test -p slicer-runtime --test arachne_parity_gaps`
  - `cargo test -p slicer-config --test resolver_validation_tdd -- overhang_reverse_threshold`
  - `cargo test -p slicer-core --features host-algos --test overhang_annotation_no_overhang_case` (AC-N3: unchanged and green)
- Done when: the docs checks pass and the parity test asserts both the detect
  arm and the raft gate.

## Step 5: Closure differential

- Objective: prove canonical equivalence against the installed binary.
- Surface: no production code unless the differential finds a divergence.
  Fix any divergence in the step that owns it, or record it as a
  `## Deviations` entry with a filed ticket (Rule 9).
- Differential:
  - Rig:
    - the installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`;
    - presets from the version-gated `target/orca-vendor` tree, regenerated
      with `prepare_orca_vendor.ps1 -RepoRoot <abs path>` if needed;
    - BBL X1C 0.4 + `0.20mm Standard @BBL X1C` + Generic PLA;
    - `--slice 0`.
  - Models:
    - a vertical cube (no overhang);
    - a stepped cantilever with a 100% overhang underside;
    - a frustum (moderate overhang);
    - a single-object model with two islands, one cantilever and one
      vertical block.

    Reuse `resources/bridge.obj` / `resources/20mm_cube.obj` where the shape
    fits, or add a synthetic OBJ under the packet's run directory. Do not
    commit a recorded Orca output.
  - Cases, per holder (`--wall_generator classic` and `--wall_generator arachne`):
    - `overhang_reverse=1`, `detect_overhang_wall=1`, with
      `overhang_reverse_threshold` at `0`, `10%`, `50%`, `150%`, and a literal
      above `0.5 * outer_wall_line_width`;
    - `overhang_reverse_internal_only=0` and `1`;
    - `detect_overhang_wall=0`;
    - `overhang_reverse=0`.

    Read the emitted wall direction per layer and island (signed outer/inner
    wall area or point order) and compare port vs Orca.
  - Record the command, version line, preset names and the per-case table in
    the `/swarm` closure record. The canonical holder difference (arachne's
    second arm) is expected and must be labelled, not treated as a mismatch.
- Verify:
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality --report`
  - `cargo xtask build-guests --check` (exit 0)
  - the narrow test commands from Steps 1–4
- Done when: every case equals the installed binary except the labelled
  holder difference, and all gates are green.
