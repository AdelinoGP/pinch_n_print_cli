# Implementation Plan: orca-feature-gaps_55_steep-overhang-wall-reversal

Steps are ordered so the tree compiles after each one. The shared primitive
lands first, then the host boundary contract, then the two holders, then the
tests/docs. The Rule 8 differential is the closure step, not a CI test.

## Step 1: Shared steep-overhang primitive

- Objective: put the canonical threshold formula, the lower-footprint polyline
  test and the wall-loop reversal in one place both holders call, so the two
  generators cannot drift on the formula or on the parallel-array reversal.
- Surface:
  - `crates/slicer-core/src/perimeter_utils.rs`:
    - `SteepOverhangFlags` (`contour`, `hole`) with `mark(is_contour)`,
      `is_steep(is_contour)`, `all()`.
    - `SteepOverhangParams` (`enabled`, `detect_overhang_wall`, `internal_only`,
      `outer_threshold_mm`, `inner_threshold_mm`, `nozzle_diameter_mm`) — the
      per-invocation inputs both modules resolve from config.
    - `polyline_exits_offset(loop_mm, lower_units, offset_mm) -> bool` and
      `polyline_intersects_offset(...) -> bool`. Convert the mm loop to units,
      clip `lower_units` to the loop bbox padded by `abs(offset_mm) + 1.0`,
      offset with `offset_with_miter_limit(..., OffsetJoinType::Miter,
      ORCA_DEFAULT_MITER_LIMIT, 0.0)`, then use `clip_polylines` against the
      complement (exits) or the grown set (intersects). Document the one-unit
      `clip_polylines` pre-inflation compensation.
    - `is_steep_overhang(loop_mm, lower_units, extrusion_width_mm, threshold_mm) -> bool`
      implementing canonical `detect_steep_overhang`: `threshold < 1e-4` ->
      true; empty lower boundary -> true (canonical `diff_pl` against an empty
      grown set); otherwise `polyline_exits_offset(loop, lower,
      threshold - 0.5 * extrusion_width)`.
    - `reverse_wall_loop(&mut WallLoop)`: reverse `path.points`,
      `width_profile.widths` and `feature_flags` in lockstep. The closed-loop
      N+1 representation keeps its repeated first/last point under a full
      reversal; assert that in the test.
  - `crates/slicer-core/tests/steep_overhang_tdd.rs` (new binary): cases
    `threshold_zero_is_steep_without_a_boundary`,
    `fifty_percent_is_steep_only_when_the_loop_leaves_the_footprint`,
    `literal_threshold_above_half_width_requires_a_deeper_overhang`,
    `negative_offset_flags_a_loop_inside_but_near_the_boundary`,
    `hole_edges_count_as_boundary`,
    `polyline_exits_offset_handles_a_loop_on_the_object_edge`,
    `reverse_wall_loop_preserves_parallel_arrays_and_the_close_repeat`.
    Expected values are hand-derived from the canonical formula in the test
    comments, not captured from the implementation.
- Fallout: the `reverse_wall_loop` test builds a `WallLoop`; any test
  literal of `WallLoop` or `SteepOverhangParams` must satisfy
  `cargo xtask check-literals` with a `..` rest or an `// exhaustive:` waiver
  (docs/21).
- Verify: `cargo test -p slicer-core --test steep_overhang_tdd`
- Done when: all seven cases pass and the helper compiles in a
  `slicer-core` guest build (no `host-algos` feature).

## Step 2: Dense previous-layer boundary in overhang annotation

- Objective: make the previous footprint available on every layer so a
  sub-50% threshold can run canonical's negative-offset test on a layer with
  no overhang area, while keeping the unsupported-area map sparse.
- Surface:
  - `crates/slicer-core/src/algos/overhang_annotation.rs`:
    `annotate_overhangs` changes its parallel `filter_map` to a `map` that
    always returns `(layer_index, area, previous)`; insert
    `prev_layer_boundaries[layer_index] = previous` for every index `>= 1`
    and insert `overhang_areas[layer_index]` only when `area` is non-empty.
    Update the module doc's "Empty-layer semantics" section: the boundary is
    dense, the area map is sparse, and the `overhang_distance_mm` carrier keeps
    its "boundary present => Some" contract.
  - `crates/slicer-core/tests/overhang_annotation_no_overhang_case.rs`:
    rename/extend the straight-cube case to assert `overhang_areas` is empty
    **and** `prev_layer_boundaries` has keys 1..layers with the previous
    footprints; single-layer and empty-list cases keep zero boundary keys.
  - `crates/slicer-core/tests/property_prepass_common/overhang.rs`:
    `verify_annotation` keeps the layer-1 predecessor check;
    `no_overhang_modes` splits the assertions — identical footprints and empty
    current still carry layer 1's boundary, an empty predecessor carries an
    empty boundary, and a single layer carries none.
  - `crates/slicer-core/tests/overhang_annotation_ramp_tdd.rs`: re-check the
    layer 0/1/2 key assertions against the dense contract (layer 0 stays
    absent).
- Fallout: no schema/type change; `SurfaceClassificationIR` stays 2.0.0.
  `docs/02_ir_schemas.md` is updated in Step 5. `PerimeterSpatialContext` now
  indexes a non-empty boundary on non-overhang layers; the measurement is in
  Step 6.
- Verify:
  - `cargo test -p slicer-core --test overhang_annotation_no_overhang_case`
  - `cargo test -p slicer-core --test overhang_annotation_ramp_tdd`
  - `cargo test -p slicer-runtime --test property_prepass_controls --features property_testing`
- Done when: the annotation tests pass with sparse areas and dense boundaries.

## Step 3: Arachne holder

- Objective: make `overhang_reverse`, the restored threshold,
  `overhang_reverse_internal_only` and `detect_overhang_wall` drive the
  canonical per-class reversal in `arachne-perimeters`.
- Surface:
  - `modules/core-modules/arachne-perimeters/arachne-perimeters.toml`: add
    `[config.schema.overhang_reverse_threshold]` (`float_or_percent`,
    `default = "50%"`, `min = 0.0`, `max = 20.0`, `unit = "mm"`) and update the
    `detect_overhang_wall` / `overhang_reverse` / `overhang_reverse_internal_only`
    descriptions to name the live decision point.
  - `modules/core-modules/arachne-perimeters/src/lib.rs`:
    - `arachne_params_from_config`: extract a
      `resolve_wall_role_widths(config, first_layer) -> Result<(outer_mm, inner_mm)>`
      helper and reuse it for `preferred_bead_width_outer_raw` and
      `optimal_width`, so `run_perimeters` can resolve the threshold bases
      without duplicating the reads.
    - `run_perimeters`: read the three bools plus `support_raft_layers`; build
      `SteepOverhangParams` at the manifest defaults
      (`overhang_reverse_threshold=50%` resolved per role width, nozzle
      diameter, internal-only, detect flag). Compute the reversal eligibility
      (`overhang_reverse && layer_index % 2 == 1 && layer_index > raft_layers`)
      and, per region, `SteepOverhangFlags`: both true when the detect gate is
      off; otherwise scan the region's nonempty closed `lines` in a pre-pass,
      using `is_steep_overhang` with the role width and `polyline_exits_offset`
      with `0.5 * nozzle_diameter` for the arachne second arm. Short-circuit
      each class once set. Pass the flags and params to both `build_walls`
      calls (first pass and the `only_one_wall_top` second pass).
    - `build_walls`: remove the region-wide `g7_reverse`; compute the raw
      steep class as `line.is_closed && input_clockwise` (no two-line term),
      select `SteepOverhangFlags::is_steep`, and apply the internal-only
      exception: skip an outer line (`inset_idx == 0`) with a supported portion
      when `detect_overhang_wall` is on; skip any outer line in the no-detect
      arm; reverse the closed path with `reverse_wall_loop`. Keep the existing
      `is_contour_line || region_line_count == 2` term in the **winding**
      target only.
  - `modules/core-modules/arachne-perimeters/tests/overhang_reverse_tdd.rs`
    (new binary): the AC-2/4/5/6/7/8/9/10 cases from the spec.
  - Every arachne `ConfigViewBuilder` fixture that drives `run_perimeters`
    gains `overhang_reverse_threshold` at the manifest default (`50%`, via
    `float_or_percent`) unless the case overrides it. The fail-closed
    `require_abs_value` read names any missed fixture.
  - `crates/slicer-runtime/tests/integration/manifest_default_reconcile_tdd.rs`:
    add the arachne threshold row (`Str("50%")`); the three bool rows stay.
- Fallout: `crates/slicer-runtime/tests/arachne_parity.rs`,
  `arachne_parity_gaps.rs`, `arachne_parity_round2.rs`,
  `arachne_wall_sequence_e2e_tdd.rs`, the executor/integration arachne tests,
  and the module test baselines must hold the new key. `check-literals` applies
  to any new test `WallLoop` literal.
- Verify:
  - `cargo test -p arachne-perimeters --test overhang_reverse_tdd`
  - `cargo test -p slicer-runtime --test integration -- manifest_defaults_are_the_code_fallbacks`
  - `cargo test -p slicer-runtime --test arachne_parity_gaps`
- Done when: the new arachne tests pass and the existing arachne suite is
  green with the new required key.

## Step 4: Classic holder

- Objective: make the same four keys drive canonical reversal in
  `classic-perimeters`, including the internal-only supported-portion rule and
  the raft/layer gate.
- Surface:
  - `modules/core-modules/classic-perimeters/classic-perimeters.toml`: add
    `overhang_reverse_threshold` with the same type/default/min/max/unit and
    update the four key descriptions.
  - `modules/core-modules/classic-perimeters/src/lib.rs`:
    - `run_perimeters`: read `overhang_reverse`, `detect_overhang_wall`,
      `overhang_reverse_internal_only` and the restored threshold; resolve
      `threshold_outer` / `threshold_inner` against `region_outer_wall_line_width`
      and `inner_wall_line_width`; build `SteepOverhangParams`; compute the
      reversal eligibility with `support_raft_layers`; pass the params and
      `region.prev_layer_boundary()` into `emit_walls`.
    - `emit_walls`: after `all_wall_polygons` is built, compute
      `SteepOverhangFlags` once per call — both true when the detect gate is
      off, otherwise scan the rings per perimeter depth with
      `is_steep_overhang` (outer/inner width) and short-circuit each class.
      Before `wall_sequence_reorder` / the `precise_outer_wall` split, reverse
      each emitted `WallLoop` whose `is_contour` class is steep, applying the
      internal-only rule (`perimeter_index == 0` plus the detect-arm
      supported-portion test). Thin-wall loops are emitted separately and are
      not part of `reorient_perimeters` in canonical classic.
  - `crates/slicer-runtime/tests/integration/classic_overhang_reverse_tdd.rs`
    (new): the AC-3/4/5/6/7/8/10 classic cases, using
    `crate::common::classic_perimeters_baseline()` and a signed-area helper.
  - `crates/slicer-runtime/tests/integration/main.rs`: add
    `mod classic_overhang_reverse_tdd;` (README gotcha 4).
  - `crates/slicer-runtime/tests/common/mod.rs`: add the four keys to
    `classic_perimeters_baseline()` at their manifest defaults.
  - `crates/slicer-runtime/tests/integration/manifest_default_reconcile_tdd.rs`:
    replace the classic `Unread` rows for `detect_overhang_wall`,
    `overhang_reverse`, `overhang_reverse_internal_only` with their `Bool`
    defaults and add `overhang_reverse_threshold` as `Str("50%")`.
  - Every classic module/runtime `ConfigViewBuilder` fixture that drives
    `run_perimeters` gains the four keys at their manifest defaults.
- Fallout: the classic module test baselines (`classic_perimeters_tdd.rs`,
  `boundary_paint_tdd.rs`, `classic_perimeters_concave_tdd.rs`,
  `wall_closure_tdd.rs`) and the runtime classic contract/integration tests
  will name any missed key through the fail-closed reads.
- Verify:
  - `cargo test -p slicer-runtime --test integration -- classic_overhang_reverse`
  - `cargo test -p slicer-runtime --test integration -- manifest_defaults_are_the_code_fallbacks`
  - `cargo test -p classic-perimeters`
- Done when: the classic reversal tests pass and the classic suite is green
  with the new required reads.

## Step 5: Parity test, docs and generated tables

- Objective: pin the runtime path and bring the docs in line with the now-live
  family.
- Surface:
  - `crates/slicer-runtime/tests/arachne_parity_gaps.rs`: extend the
    `LIVE: overhang_reverse` test (or add a sibling) so it covers the
    `detect_overhang_wall == true` threshold arm as well as the no-detect arm;
    delete the "Not covered here" paragraph that names ticket 186.
  - `crates/slicer-config/tests/resolver_validation_tdd.rs`: add the
    `overhang_reverse_threshold` bounds case — literal `25` rejects, `50%`,
    `100%` and `0` accept (ticket 184's percent-magnitude exemption).
  - `docs/02_ir_schemas.md` § "IR 2 — SurfaceClassificationIR": dense boundary,
    sparse areas, no schema bump.
  - `docs/15_config_keys_reference.md` § "Overhangs (packet 149)" and
    § "Wall count, winding, and simplification tolerances (packet 151)": live
    decision points, threshold `"50%"` / literal max `20` / percent
    exemptions, two-holder behaviour; remove "Gap, not yet closed".
  - `cargo xtask gen-config-docs` to refresh the generated tables from the two
    manifests.
- Verify:
  - `cargo xtask gen-config-docs --check`
  - `cargo test -p slicer-runtime --test arachne_parity_gaps`
- Done when: docs checks pass and the parity test asserts the detect arm.

## Step 6: Closure differential and measurement

- Objective: prove canonical equivalence against the installed binary and
  record the costs the dense boundary introduces.
- Surface: no production code unless the differential finds a divergence; any
  divergence is fixed in the owning step or recorded as a `## Deviations`
  entry with a filed ticket (Rule 9).
- Differential:
  - Rig: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`; presets from
    the version-gated `target/orca-vendor` tree (regenerate with
    `prepare_orca_vendor.ps1 -RepoRoot <abs path>` if needed); BBL X1C 0.4 +
    `0.20mm Standard @BBL X1C` + Generic PLA; `--slice 0`.
  - Models: a vertical cube (no overhang), a stepped cantilever with a 100%
    overhang underside, and a frustum (moderate overhang). Reuse
    `resources/bridge.obj` / `resources/20mm_cube.obj` where the shape fits, or
    add a synthetic OBJ under the packet's run directory; do not commit a
    recorded Orca output.
  - Cases per holder (`--wall_generator classic` and `--wall_generator arachne`):
    `overhang_reverse=1`, `detect_overhang_wall=1`,
    `overhang_reverse_threshold` at `0`, `10%`, `50%`, and a literal above
    `0.5 * outer_wall_line_width`; `overhang_reverse_internal_only=0` and `1`;
    `detect_overhang_wall=0`; `overhang_reverse=0`. Read the emitted wall
    direction per layer (signed outer/inner wall area or point order) and
    compare port vs Orca.
  - Record the command, version line, preset names and the per-case table in
    the `/swarm` closure record. The canonical holder difference (arachne's
    100% overhang second arm) is expected and must be labelled, not treated as
    a mismatch.
- Measurement: time `pnp_cli slice` on the 20 mm cube (and a multi-layer
  model) before/after Step 2; record the wall-clock delta and the perimeter
  stage cost in the closure record. If the perimeter stage regresses
  materially, file a follow-up for a cached per-object boundary index instead
  of reverting to sparse boundaries.
- Verify:
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality --report`
  - `cargo xtask build-guests --check` (exit 0)
  - the narrow test commands from Steps 1–5
- Done when: every case equals the installed binary except the recorded holder
  difference, the measurement is recorded, and all gates are green.
