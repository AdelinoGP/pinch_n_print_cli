# Implementation Plan: module-canonical-parity

The original ten steps contain four independent landing units, one per module. Steps
1-3 (traditional-support-planner), 4-5 (fuzzy-skin), 6-7 (gyroid-infill) and 8-9
(overhang-classifier-default) each stand alone: within a unit, the odd step writes the
failing-first test and the even step makes it green. Expanded Steps 11-16 are ordered
and mandatory: contract/census amendment, grid fold, gyroid nozzle, rectilinear nozzle,
canonical lightning host service with WIT regeneration and guest rebuild in the same
commit, then lightning module consumption last. Do not combine two modules in one
commit, mix grid and nozzle changes, or let one module's fixture diff appear in
another's step.

Finish Steps 3, 5, 7 and 9 with `cargo xtask build-guests` for the module that changed, then
`cargo xtask build-guests --check` (exit 0). Guests are not rebuilt by `cargo build` or
`cargo test`, so a module test binary can run the previous `.wasm` and still report green.

Baseline provenance for every re-measured record here: put `git rev-parse HEAD`, the
uncommitted paths, the cargo profile, the enabled features and `CARGO_TARGET_DIR` beside the
number (`docs/spec_packets/README.md` gotcha 9). The two records in this plan that need it
are `control_drops` (Step 3) and the derived control offset (Step 3).

Numbers quoted below are derived at authoring time from declared defaults, not measured.
Re-derive each against the fixture you actually run before writing an assertion into a
test. Where the historical Steps 1-10 conflict with expanded Steps 11-16, the expanded
contract wins: in particular, Step 12 replaces the old fixed grid/clamp derivation and
Step 11 supersedes the old implementer-led final-ledger instruction.

## Step 1: Failing-first tests for `offset_to_slice`'s base

- Objective: pin the behaviour MX-003 changes — the `agg` printed area must respond to
  `support_line_width` — against the live tree, where `support_line_width` is undeclared and
  the offset base is the object line width.
- Surface:
  - `modules/core-modules/traditional-support-planner/tests/agg_rasterizer_tdd.rs` — add two
    local helpers beside `plan_with`: `fn agg_config(support_line_width: f64) -> ConfigView`,
    which is `rasterizer_config("agg")`'s map plus
    `support_line_width => ConfigValue::Float(w)` unconditionally, and
    `fn plan_with_config(config: &ConfigView, analysis: &SupportAnalysisView) ->
    SupportGeometryOutput`, which is `plan_with`'s body with the config passed in rather
    than built. The parameter is deliberately not an `Option`: Step 2 makes
    `support_line_width` a required read and the manifest auto sentinel is
    `support_line_width = 0.0`, so a `None` arm would build a map `from_config` rejects
    rather than the auto case. Then add `support_line_width_reaches_the_agg_offset`: run
    `analysis_fixture_single_blocker` through `plan_with_config` three times —
    `agg_config(0.0)`, `agg_config(0.4)`, `agg_config(0.45)` — and assert
    `area(0.45) > area(0.0)` strictly, `area(0.0) == area(0.4)` exactly, both summed with
    the file's existing `area_by_layer` helper over every emitted entry and every `roles`
    region. Also assert the three derived offsets: with a local
    `fn expected_offset(width_mm: f32, layer_height_mm: f32) -> i64` computing
    `mm_to_units(width_mm - layer_height_mm * (1.0 - std::f32::consts::PI / 4.0)) / 2 + 1`,
    the values are `1786` (`0.0`, falling through to `line_width` 0.4), `1786` (`0.4`) and
    `2036` (`0.45`); the last two differ, and all sit strictly below
    `max_in_cell_offset(pixel_size)` at this profile. The historical WIP used 2082 from
    `GridParams::from_polygons(2.5, 0.4)`; expanded Step 12 supersedes that fixed control
    with independent per-run base-plus-flow/flow derivations. Without that guard a later
    `pixel_size` change could clamp both fixtures to one offset and make the area
    comparison vacuous.
  - Same file — add `sub_correction_support_line_width_still_emits_agg` (AC-N1's external
    half): `agg_config(0.02)` at `layer_height = 0.2` must construct the planner without
    panicking, and `plan_with_config` — which is the existing
    `run_support_geometry_with_analysis` call — must still emit a non-empty `agg` plan. This
    half cannot read `support_flow_spacing_mm` or the arm's local `offset_to_slice` — it is
    a separate crate from the module — so it guards the emission path only. AC-N1's `--lib`
    half, authored in Step 2, pins the resolved value and the `101` offset derivation.
- Fallout: none. `support_area_rasterizer` and `line_width` are already declared, so all
  three fixtures build today; `support_line_width` is silently ignored by `from_config`
  until Step 2, which is exactly why the area comparison fails.
- Verify: `cargo test -p traditional-support-planner --test agg_rasterizer_tdd -- support_line_width 2>&1 | tee target/test-output.log`
  — record the RED evidence: `area(0.45) == area(0.0)`. The three derived offsets are
  arithmetic on local literals, so they hold at HEAD too; they are the clamp guard, not an
  observation of the arm.
- Done when: `support_line_width_reaches_the_agg_offset` fails on the area comparison (not
  on a missing helper), and `sub_correction_support_line_width_still_emits_agg` passes — it
  is an emission guard that is green before and after Step 2, so AC-N1's RED comes from its
  `--lib` half in Step 2.

## Step 2: Resolve the support flow's spacing in `SupportPlanner::from_config`

- Objective: give the planner canonical `SupportGridParams`'s width input — the support
  extrusion flow's spacing — as one object-constant field.
- Surface:
  - `modules/core-modules/traditional-support-planner/traditional-support-planner.toml` —
    add three `[config.schema.*]` tables, copied verbatim (declaration and comments) from
    `modules/core-modules/tree-support-planner/tree-support-planner.toml`'s
    `support_line_width` / `nozzle_diameter` and from
    `modules/core-modules/traditional-support/traditional-support.toml`'s `layer_height`.
    Byte-identical declarations matter, in the opposite direction to the intuitive one:
    `ConfigBoundsIndex::from_modules` **intersects** bounds across modules — the largest
    declared `min` and the smallest declared `max` win — and `assemble_registry`
    emits a `RegistryWarning::BoundsIntersection` for every key with more than one bounded
    declarer. A looser copy cannot widen the shared bound; a copy that drifts silently
    tightens it for `tree-support-planner`, `tree-support` and `traditional-support`, which
    already declare `support_line_width` at `min 0.0` / `max 1000.0`, and an intersection
    that ends up empty rejects every value of the key. Copy verbatim so this is a fourth
    identical declarer.
  - `modules/core-modules/traditional-support-planner/Cargo.toml` — add
    `slicer-core = { path = "../../../crates/slicer-core" }` under `[dependencies]`,
    declared exactly as `modules/core-modules/gyroid-infill/Cargo.toml` declares it. This is
    not a new graph node (`slicer-sdk` already depends on `slicer-core` in its unconditional
    `[dependencies]` table, adding `host-algos` only on `cfg(not(target_arch = "wasm32"))`),
    so no guest gains a dependency or a feature; it only makes
    `slicer_core::flow::line_width_to_spacing` nameable. ADR-0050 §3's "guest modules
    deliberately do not depend on it" is a historical note about that ADR's authoring tree —
    twelve modules under `modules/core-modules/**` already declare `slicer-core` directly
    today, so this edge follows an established pattern rather than setting one.
  - `modules/core-modules/traditional-support-planner/src/lib.rs` `SupportPlanner` — add
    `support_flow_spacing_mm: f32` beside `line_width_mm`, with a doc comment naming
    canonical `SupportParameters::support_material_flow` and stating that it is the
    object-constant flow spacing, not a per-layer quantity.
  - `modules/core-modules/traditional-support-planner/src/lib.rs`
    `SupportPlanner::from_config` — after the existing `line_width` read, add
    `let nozzle_diameter = config.require_float("nozzle_diameter")?;`,
    `let layer_height_mm = config.require_float("layer_height")? as f32;`, then
    `let resolved_support_line_width = config.require_abs_value("support_line_width", nozzle_diameter)? as f32;`
    and apply the canonical fallback chain authored in `tree-support`'s `from_config`
    verbatim, all four arms (resolved `> 0.0` → resolved; else `Some(Float(w))` with
    `w > 0.0` → `w`; else `nozzle_diameter > 0.0` → `nozzle_diameter`; else the `_ => 0.4`
    literal, which a `nozzle_diameter = 0.0` config reaches once `line_width` is also absent
    or non-positive), then
    `let support_flow_spacing_mm = line_width_to_spacing(support_line_width_mm, layer_height_mm).unwrap_or(support_line_width_mm);`
    with a comment citing the `gyroid-infill` `unwrap_or` precedent and explaining that the
    fallback keeps the offset non-negative across the declared `min = 0.0` range. Dropping
    the `_ => 0.4` arm is not a simplification: `nozzle_diameter` is declared `min = 0.0`,
    so with `line_width` absent or non-positive the chain would yield `0.0`,
    `line_width_to_spacing` would return `Err` on it, and `offset_to_slice` would sit on the
    `OFFSET_TO_SLICE_EPSILON` floor instead of canonical's nozzle-default spacing.
  - `modules/core-modules/traditional-support-planner/src/lib.rs` — add the `#[cfg(test)] mod
    tests` and AC-2's `support_flow_spacing_matches_canonical_rounded_rectangle` plus AC-N1's
    `--lib` half `sub_correction_support_line_width_falls_back` here, not in Step 1: both
    read a field that does not exist yet, so their RED is a compile error and only becomes
    an assertion failure once the field lands. Author them in this order to get a real RED:
    add the field initialised to `line_width_mm`, run both tests and record both mismatches
    (`0.4` against `0.357_079_63`, and `2001` against `101` with
    `support_flow_spacing_mm` at `0.4` rather than `0.02`), then replace that initialiser
    with the `line_width_to_spacing` expression above and re-run. Build each view with
    `slicer_sdk::test_prelude::ConfigViewBuilder` (reachable from a `#[cfg(test)]`
    module through the `slicer-sdk` dev-dependency's `test` feature), using
    `.float_or_percent("support_line_width", 50.0, true)` for the percent case and
    `.float(...)` for the rest, and seed every key `from_config` requires. AC-2 grades
    against analytic f32 literals — `0.357_079_63` at `line_width = 0.4` with
    `support_line_width = 0.0` (the auto sentinel), `0.757_079_63` at
    `support_line_width = 0.8`, `0.157_079_63` at `support_line_width = "50%"` with
    `nozzle_diameter = 0.4`, each within `1e-6`. Write the literals, not a call to
    `line_width_to_spacing`: a test-local re-implementation of the production formula is a
    self-referential oracle (`docs/22_test_quality.md` §2.1). AC-N1's `--lib` half is the
    degenerate read: at `support_line_width = 0.02` with `layer_height = 0.2` it asserts
    `planner.support_flow_spacing_mm == 0.02` exactly and
    `mm_to_units(planner.support_flow_spacing_mm) / 2 + OFFSET_TO_SLICE_EPSILON == 101`,
    which is non-negative. `mod tests` is inside the crate, so it reaches the private field;
    the external `agg_rasterizer_tdd` binary cannot, which is why Step 1 carries only the
    emission half.
- New contract: the manifest keys are `support_line_width` (`float_or_percent`,
  `base_key = "nozzle_diameter"`, `default = 0.0`, `min = 0.0`, `max = 1000.0`),
  `nozzle_diameter` (`float`, `vector_scope = "extruder"`, `default = 0.4`, `min = 0.0`,
  plus the ADR-0069 `denied_scopes`), and `layer_height` (`float`, `default = 0.2`,
  `min = 0.01`, `max = 2.0`, `unit = "mm"`). No Rust signature becomes public.
- Fallout: two independent sets, both in this step.
  - **Struct literal.** `SupportPlanner` has exactly one struct-literal site outside
    `from_config` — `modules/core-modules/traditional-support-planner/src/property_tests.rs::planner`
    (`fn planner(line_width_mm: f32) -> SupportPlanner`). Add
    `support_flow_spacing_mm: line_width_to_spacing(line_width_mm, 0.2).unwrap_or(line_width_mm)`
    there rather than a constant, so the fixture stays internally consistent with its own
    `line_width_mm` even though the properties only drive `clip_to_territory`
    (`M-SUPPORT-TERRITORY`) and the `agg_raster` kernels. The other three `M-SUPPORT-*`
    records are unaffected: they never call `from_config`. Run with
    `--features property_testing` after the edit so this literal is actually compiled — a
    default `cargo test -p traditional-support-planner` never sees it (AGENTS.md
    §Feature-gated test files report green when they don't compile).
  - **Required config reads.** Every existing `ConfigView::from_map` fixture that builds a
    planner now fails `from_config` on the three new required reads. Thirteen sites, all
    mechanical `values.insert(...)` additions at manifest defaults (`layer_height`
    `Float(0.2)`, `nozzle_diameter` `Float(0.4)`, `support_line_width` `Float(0.0)`):
    `tests/agg_rasterizer_tdd.rs::seeded_defaults` and `::rasterizer_config`;
    `tests/traditional_family_tdd.rs::planner_config_with` plus the ten further inline
    `ConfigView::from_map(values)` sites in that file.
- Verify: `cargo test -p traditional-support-planner --lib 2>&1 | tee target/test-output.log`
  then `cargo test -p traditional-support-planner --test agg_rasterizer_tdd 2>&1 | tee target/test-output.log`
  then `cargo test -p traditional-support-planner --features property_testing --lib -- property_tests:: 2>&1 | tee target/test-output.log`
- Done when: `--lib` is green including AC-2's literal comparison and AC-N1's `--lib` half,
  the four `M-SUPPORT-*` properties pass with the updated struct literal, and
  `agg_rasterizer_tdd` compiles. Step 1's area assertions stay red through this step —
  nothing reads `support_flow_spacing_mm` yet — and go green in Step 3.

## Step 3: Feed `offset_to_slice` from the spacing, then re-derive the host control

- Objective: make the `agg` arm use the resolved spacing and bring the one host-side record
  that modelled the old offset onto the new one.
- Surface:
  - `modules/core-modules/traditional-support-planner/src/lib.rs`
    `SupportPlanner::plan_candidate`'s `RasterizerMode::Agg` arm — replace
    `mm_to_units(self.line_width_mm) / 2` with `mm_to_units(self.support_flow_spacing_mm) / 2`
    and leave `OFFSET_TO_SLICE_EPSILON`, the `.clamp(0, max_offset)` and the constant's doc
    comment untouched. Update the constant's comment only where it describes which width
    feeds the base. The historical WIP kept `SupportGrid::new` on base spacing and
    `self.line_width_mm`; expanded Step 12 expressly supersedes that limitation and
    applies the canonical base-plus-flow/flow derivation with fresh measurements.
  - `crates/slicer-runtime/tests/integration/support_agg_rasterizer_tdd.rs` — delete
    `const CONTROL_OFFSET_TO_SLICE_UNITS: i64 = 2001` and add
    `fn control_offset_to_slice_units(config: &HashMap<String, ConfigValue>) -> i64`,
    modelled on `macro_block_extent`: read `line_width` (default
    `PLANNER_DEFAULT_LINE_WIDTH_MM`), `layer_height` (default `0.2`) and
    `support_line_width` (absent or `0.0` → `line_width`) from the map, compute
    `width - layer_height * (1.0 - PI / 4.0)`, and return `slicer_ir::mm_to_units(spacing) / 2 + 1`.
    Replace the constant's use in `compare_control_vs_agg` with a call against the same
    config the run used.
  - Same file, `agg_printed_area_exceeds_global_offset_control` and
    `agg_column_continuity_measurement_beats_baseline` — re-measure and re-pin
    `control_drops` (and `agg_drops` in both tests plus the adjacent doc-comment measured
    record table if the agg arm's `offset_to_slice` move from `2001` to `1786` shifts
    `agg_drops`) against the derived offset (AC-4), replacing the `DEV-202` note with a
    provenance comment. Leave the three surrounding invariants (`legacy_drops > 0`,
    `compared_layers > 0`, `grid_contribution > offset_contribution`) unchanged; a
    `control_drops` or `agg_drops` pin that moves is the expected outcome of a smaller
    offset and must be recorded as an exact equality, not relaxed.
- New contract: none. `control_offset_to_slice_units` is a test-local helper.
- Fallout: three sites in `support_agg_rasterizer_tdd.rs` carry the old offset, and all
  three move in this step. Two are compiled code that fails loudly when the constant goes;
  the third is a doc comment, and nothing compiled catches a stale one:
  1. `const CONTROL_OFFSET_TO_SLICE_UNITS` and the doc comment above it, which derives
     `2001` from `mm_to_units(0.4) / 2 + OFFSET_TO_SLICE_EPSILON`: delete the constant and
     rewrite the comment to derive the new value from the resolved support flow spacing.
  2. `compare_control_vs_agg`'s read,
     `let offset_to_slice_mm = CONTROL_OFFSET_TO_SLICE_UNITS as f32 / 10_000.0;` — that
     becomes `control_offset_to_slice_units(&config) as f32 / 10_000.0`.
  3. `compare_control_vs_agg`'s own doc comment, whose ASCII diagram writes the offset out
     in millimetres: `offset(legacy_body(layer), 0.2001 mm, Miter)`. It becomes `0.1786 mm`
     (`1786` units) at the tracked profile, so the diagram matches the derived value
     instead of `0.2001`. This one is easy to miss and no test reads it; finish the step
     with
     `rg -n '0\.2001|2001' crates/slicer-runtime/tests/integration/support_agg_rasterizer_tdd.rs`
     returning nothing.
  4. **Downstream `agg_drops` pins:** because `SupportPlanner::plan_candidate`'s Agg arm
     also moves `offset_to_slice` from `2001` to `1786`, `report.agg_drops` /
     `cmp.agg_drops` (currently pinned to `6` in both
     `agg_column_continuity_measurement_beats_baseline` and
     `agg_printed_area_exceeds_global_offset_control`, plus the `agg drops=6 area=3411.29`
     doc-comment record) is downstream of the same operand. Re-measure and re-pin both
     `agg_drops` assertions and the doc-comment table in this step if they shift.
  If `control_drops` or `agg_drops` moves, re-measure and record them with provenance in
  `support_agg_rasterizer_tdd.rs` (the `assert_eq!` sites, the `P241-F-I1` `eprintln!`, and
  the measured-record doc comment) and do not copy the record to other files. Separately, confirm
  the aggregate path still constructs the planner after Step 2's three new required reads:
  `prepare_model_support` goes through
  `slicer_runtime::run::prepare_prepass_context`, so `slicer-config`'s
  `seed_registry_defaults` should supply them from the manifest and
  `crates/slicer-runtime/tests/fixtures/support-family/orca-matched-config.json` needs no
  edit. If it does fail with a missing-key error, the seed is not reaching this path —
  diagnose that rather than papering over it by adding `support_line_width` to the fixture.
- Verify: `cargo test -p slicer-runtime --test integration -- support_agg_rasterizer_tdd:: 2>&1 | tee target/test-output.log`
  then `cargo xtask build-guests && cargo xtask build-guests --check`
- Done when: all of `support_agg_rasterizer_tdd` is green with the derived offset, the
  rebuilt `traditional-support-planner.wasm` is fresh, and `control_drops` carries a dated
  provenance comment.

## Step 4: Failing-first tests for the inserted fuzzy-skin width

- Objective: pin the parallel-by-point contract and canonical's segment-end choice before
  changing the kernel.
- Surface:
  - `modules/core-modules/fuzzy-skin/tests/fuzzy_skin_tdd.rs` — add a local
    `fn outer_wall_with_widths(z: f32, widths: [f32; 5]) -> WallLoop` beside the existing
    `outer_wall`, setting `points[i].width = widths[i]` and
    `width_profile: WidthProfile { widths: widths.to_vec() }`, and add
    `inserted_sample_carries_segment_end_width_on_both_channels` (AC-5) with
    `widths = [0.4, 0.6, 0.4, 0.6, 0.4]` and `fuzzy_skin` set on index 0 only. Assert every
    index `k` has `path.points[k].width == width_profile.widths[k]`, and that at least one
    inserted index in segment 0 carries `0.6`.
  - Same file — add `unselected_span_stays_bit_exact_and_inserted_flow_still_interpolates`
    (AC-N2): the unselected segment's endpoints are bit-exact in point, flag and profile
    width; every inserted flag equals `flags[0]`; every inserted `flow_factor` equals
    `p0.flow_factor + (p1.flow_factor - p0.flow_factor) * t` within `1e-6` and sits strictly
    between the two endpoints when they differ — give the fixture differing endpoint
    `flow_factor` values so the last assertion is not vacuous.
- Fallout: none. No existing fuzzy test asserts an inserted width value, and
  `modules/core-modules/fuzzy-skin/src/property_tests.rs::parse_tail` already accepts an
  inserted profile width equal to **either** source endpoint, so `M-FUZZY-SPAN-PRESERVATION`
  stays green either way.
- Verify: `cargo test -p fuzzy-skin --test fuzzy_skin_tdd 2>&1 | tee target/test-output.log`
- Done when: `inserted_sample_carries_segment_end_width_on_both_channels` fails on the
  `0.6` expectation (the live code pushes `0.4` into the profile and a value in
  `(0.4, 0.6)` into the point) and the negative test passes — it guards what the fix must
  not break.

## Step 5: Take the segment end on both channels

- Objective: give an inserted sample canonical's `p1.w` on `Point3WithWidth::width` and on
  `WidthProfile::widths`, in both the sample loop and the single-sample back-fill.
- Surface:
  - `modules/core-modules/fuzzy-skin/src/lib.rs` `apply_fuzzy_skin` — in the `while dist <
    seg_len` body, replace `width: p0.width + (p1.width - p0.width) * t` with
    `width: p1.width` and `out_widths.push(seg_width)` with `out_widths.push(next_width)`.
    Repeat both edits in the `if !emitted_sample` back-fill block. Leave `flow_factor`'s
    interpolation, `base_z`'s interpolation, `out_flags.push(seg_flag.clone())` and the
    endpoint pushes exactly as they are. `seg_width` becomes unused once its only consumer
    (`out_widths.push(seg_width)`) goes — delete the `let seg_width = ...` binding outright.
    Leaving it produces an `unused_variables` warning that
    `cargo clippy --workspace --all-targets -- -D warnings` turns into a gate failure.
  - `modules/core-modules/fuzzy-skin/src/lib.rs` `apply_fuzzy_skin`'s doc comment — state
    that inserted widths come from the segment end (canonical
    `fuzzy_extrusion_line`'s `FuzzySkinMode::Displacement` arm emits `p1.w`), that the flag
    comes from the segment start, and that `flow_factor` interpolates because canonical has
    no per-junction flow factor at this seam.
  - `docs/02_ir_schemas.md` §"Classic-wall closure and fuzzy-skin span semantics (packet
    proptest-openrscad_12)" — replace the "flag/profile width come from the segment start"
    clause as described in `packet.spec.md` §Docs impact.
- New contract: none.
- Fallout: `docs/02_ir_schemas.md` is the only place that states the old rule. Check
  `rg -n 'segment start' docs/ modules/ crates/` after the edit and reconcile anything else
  that describes the old asymmetry; `docs/testing/properties.md`'s
  `M-FUZZY-SPAN-PRESERVATION` §Oracle ("a source endpoint") and §Contract ("Synthetic
  inserted overhang/flow metadata is not claimed preserved") both stay true unchanged.
- Verify: `cargo test -p fuzzy-skin 2>&1 | tee target/test-output.log` then
  `cargo test -p fuzzy-skin --features property_testing --lib -- property_tests:: 2>&1 | tee target/test-output.log`
  then `cargo xtask build-guests && cargo xtask build-guests --check`
- Done when: AC-5 and AC-N2 pass, all three `M-FUZZY-*` properties pass at the routine tier,
  the rebuilt `fuzzy-skin.wasm` is fresh, and no doc still says the profile width comes from
  the segment start.

## Step 6: Failing-first test for the round bridge thread's base

- Objective: pin canonical's round-thread diameter on a fixture where the resolved bridge
  width differs from the nozzle, which no current fixture does.
- Surface:
  - `modules/core-modules/gyroid-infill/tests/gyroid_infill_tdd.rs` — add
    `thick_bridge_thread_base_is_the_resolved_bridge_width` (AC-6) modelled on
    `thick_internal_bridge_uses_round_thread_flow` but with `bridge_line_width = 0.6`,
    `line_width = 0.4`, `internal_bridge_flow = 1.0`, `effective_layer_height = 0.2` and
    `thick_internal_bridges = true`. Assert
    `flow_factor == PI * 0.6 * 0.6 / (4.0 * 0.6 * 0.2)` within `1e-3` and that it differs
    from the pre-fix `PI * 0.4 * 0.4 / (4.0 * 0.6 * 0.2)`; assert the thick run emits fewer
    paths than the same fixture at `thick_internal_bridges = false` (holding
    `internal_bridge_flow = 1.0` so the comparison isolates spacing), whose spacing is
    `line_width_to_spacing(0.6, 0.2)`.
  - Same file — add `flat_and_unset_bridge_width_paths_are_unchanged` (AC-N3):
    `thick_internal_bridges = false` with `internal_bridge_flow = 0.7` yields exactly `0.7`;
    `thick_internal_bridges = true` with `internal_bridge_flow = 1.0` and
    `bridge_line_width = 0.0` yields `PI * 0.4 * 0.4 / (4.0 * 0.4 * 0.2)` within `1e-3`.
- Fallout: none. Every existing gyroid bridge fixture sets `bridge_line_width = 0.0`,
  which makes the buggy and canonical argument lists numerically identical, so nothing
  currently pins the defect. One trap the new fixtures must not fall into: the region under
  test carries `internal_bridge_areas`, so the arm being exercised is the **internal** one
  and reads `internal_bridge_flow` / `thick_internal_bridges`. `bridge_flow` /
  `thick_bridges` reach only the external arm, where `external_bridge` is empty on these
  fixtures — a fixture that sets `bridge_flow` and leaves `internal_bridge_flow` at its
  seed observes the seed, not the value under test.
- Verify: `cargo test -p gyroid-infill --test gyroid_infill_tdd 2>&1 | tee target/test-output.log`
- Done when: `thick_bridge_thread_base_is_the_resolved_bridge_width` fails at `1.04720`
  against the `2.35619` expectation, and the negative test passes.

## Step 7: Pass the thread base and the emitted bead

- Objective: make `gyroid-infill`'s `bridging_flow` call agree with canonical
  `LayerRegion::bridging_flow` and with `rectilinear-infill` / `wave-overhangs`.
- Surface:
  - `modules/core-modules/gyroid-infill/src/lib.rs` `GyroidInfill::run_infill` — change the
    `bridging_flow(...)` call to
    `bridging_flow(flow_ratio, thick_bridge, thread_base_width, bridge_width, layer_height)`.
    The third argument is the value the helper multiplies by `sqrt(bridge_flow_ratio)`
    (canonical's pre-ratio `thread_diameter`), the fourth the flat bead the factor is
    normalised against. Update the comment block above it to name
    `LayerRegion::bridging_flow`'s `has_bridge_width ? bridge_width : nozzle_diameter` and to
    say why the fourth argument is `bridge_width` rather than `thread_base_width`.
  - `modules/core-modules/gyroid-infill/src/lib.rs` — keep the
    `let (spacing_base_mm, thread_base_width) = if thick_bridge { … } else { … };` shape; the
    bindings already hold both correct values. Do not add a new local and do not touch the
    `canonical_bridging_flow` call that produces `spacing_base_mm`.
- New contract: none. `slicer_core::flow::bridging_flow`'s signature is unchanged — its
  third parameter is already documented as the round-thread base, so this is a call-site
  fix, not an API change.
- Fallout: none. `modules/core-modules/rectilinear-infill/src/lib.rs` and
  `modules/core-modules/wave-overhangs/src/lib.rs` already pass the canonical arguments and
  must not be edited; if either diverges from the new gyroid call, that is a separate
  finding, not a licence to retune them here.
- Verify: `cargo test -p gyroid-infill 2>&1 | tee target/test-output.log` then
  `cargo xtask build-guests && cargo xtask build-guests --check`
- Done when: AC-6 and AC-N3 pass, the rest of `gyroid_infill_tdd` and
  `slicer_module_binding_tdd` stay green, and the rebuilt `gyroid-infill.wasm` is fresh.

## Step 8: Failing-first tests for the curvature sign

- Objective: pin the sign at the private kernel and its effect on the emitted factors,
  before deleting the `abs`.
- Surface:
  - `modules/core-modules/overhang-classifier-default/src/lib.rs` — add a `#[cfg(test)] mod
    tests` at the end of the file with `discrete_curvature_keeps_its_sign` (AC-7) and
    `concave_corner_earns_swelling_only_height` (AC-N4). AC-7's three cases are
    `prev (0.0, 0.0)`, `curr (1.0, 0.0)`, `next (1.0, 1.0)` → `+PI/2` within `1e-5`;
    `next (1.0, -1.0)` → `-PI/2` within `1e-5`; `next (2.0, 0.0)` → exactly `0.0`.
    AC-N4 must go through `discrete_curvature`, not a hand-written curvature literal: take
    the same two mirror corners as AC-7 (convex `next (1.0, 1.0)`, concave
    `next (1.0, -1.0)`) and feed each corner's `discrete_curvature` into
    `estimate_curled_up_height` with `distance = 0.4`, `layer_height = 0.2`,
    `flow_width = 0.4` and `prev_line_curled_height = 0.0` — `distance` is inside
    `(0.2 * flow_width, 1.1 * flow_width)` and the `distance.abs() < 3.0 * flow_width`
    branch contributes `0.0`, so the height is swelling plus the convex bonus only. Assert
    the concave curvature is `< 0.0`, that `h(concave) == h(0.0)`, and that
    `h(convex) > h(concave)`. A `curvature == -0.5` literal does not work as the RED: the
    `curvature > 0.01` gate already rejects it at HEAD, so the old formulation passed before
    the fix and pinned nothing.
  - `modules/core-modules/overhang-classifier-default/tests/basic_tdd.rs` — add
    `concave_winding_earns_no_convex_curl_bonus` (AC-8), reusing
    `wall_square_with_quartile`, `LayerCollectionFixtureBuilder` and
    `point_speed_profiles` from `curled_edge_triggers_slowdown_on_next_layer`. Add a local
    helper that emits a square's four vertices in either winding order, run the classifier
    twice on the same three-layer geometry, and assert the counter-clockwise run's minimum
    layer-2 factor is strictly smaller than the clockwise run's, with every factor finite in
    `(0.0, 1.0]`.
- Fallout: none. No existing test in the module references curvature —
  `rg -n 'curvature|discrete_curvature' modules/core-modules/overhang-classifier-default/tests/`
  returns nothing today — and `H-OVERHANG-SPEED`'s production symbol is
  `overhang_classifier_default::calculate_speed`, which this packet does not touch.
  `H-OVERHANG-SPEED`'s test body, `property_overhang_speed`, is gated
  `required-features = ["property_testing"]`, so it is not in
  `cargo test -p overhang-classifier-default`'s output; the properties lane in
  `packet.spec.md` §Verification is what runs it.
- Verify: `cargo test -p overhang-classifier-default 2>&1 | tee target/test-output.log`
- Done when: AC-7 fails on the `-PI/2` case (the live kernel returns `+PI/2`) and AC-8 fails
  with two equal windings, while AC-N4 fails on both the `< 0.0` concave-curvature clause
  and the `h(concave) == h(0.0)` clause — at HEAD the concave corner reports `+PI/2` too, so
  the two corners hand `estimate_curled_up_height` the same `1.570_796` and the concave
  height comes back equal to the convex one instead of to the swelling-only baseline.

## Step 9: Delete the `abs`

- Objective: restore the sign canonical's gate reads, without touching the rest of the
  estimator.
- Surface:
  - `modules/core-modules/overhang-classifier-default/src/lib.rs` `discrete_curvature` —
    return `angle / ((len1 + len2) / 2.0)` (delete `.abs()`). Keep the `len1 < 1e-6 ||
    len2 < 1e-6 → 0.0` guard and the `atan2(cross, dot)` expression unchanged.
  - Same function's doc comment — state that the sign is significant
    (`estimate_curled_up_height`'s `curvature > 0.01` gate is canonical's convex-turn test,
    not a magnitude test) and that the arc-length normaliser is this port's, per ADR-0032.
  - `modules/core-modules/overhang-classifier-default/src/lib.rs`
    `estimate_curled_up_height` — no change. Do not touch its constants, its band, or the
    `(radius / 100.0).sqrt()` term; ADR-0032 keeps the whole estimator outside this packet.
- New contract: none.
- Fallout: none in code. Do **not** amend ADR-0032: its "not a byte-identical port"
  consequence stays true, and its "functionally equivalent for … the convex-turn bonus
  term" clause is the one this step restores.
- Verify: `cargo test -p overhang-classifier-default 2>&1 | tee target/test-output.log` then
  `cargo xtask build-guests && cargo xtask build-guests --check`
- Done when: AC-7, AC-8 and AC-N4 pass, the rest of `basic_tdd` and
  `slicer_module_binding_tdd` stay green, and the rebuilt
  `overhang-classifier-default.wasm` is fresh.

## Step 10: Docs, gates and closure

- Objective: land the generated and normative doc changes, run every gate, and record the
  acceptance evidence.
- Surface:
  - `docs/02_ir_schemas.md` and `docs/15_config_keys_reference.md` — the edits named in
    `packet.spec.md` §Docs impact. Doc 15 is regenerated, never hand-edited.
  - Historical WIP scope: no `docs/DEVIATION_LOG.md` row and no
    `test-properties.toml` change. Expanded Step 12 supersedes the grid portion:
    `DEV-166` receives measurements only, its divergence/accepted-opt-in text stays
    unchanged, and no new DEV row is filed.
- Fallout: `cargo xtask gen-config-docs` rewrites doc 15's per-module tables; review the diff
  for rows other than the three new `traditional-support-planner` keys and explain any.
  `cargo xtask check-deviations` rewrites doc 07's Open Deviation Map; with no new row it
  should be unchanged.
- Verify, in order:
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test -p traditional-support-planner -p fuzzy-skin -p gyroid-infill -p overhang-classifier-default 2>&1 | tee target/test-output.log`
  - `cargo xtask build-guests --check` (exit 0)
  - `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality`
  - `cargo xtask check-deviations --check`
  - `cargo xtask test --summary --properties --property M-SUPPORT-GRID --property M-FUZZY-SPAN-PRESERVATION --property M-FUZZY-DISPLACEMENT --property M-GYROID-PHASE --property H-OVERHANG-SPEED --tier extended`
  - `cargo xtask test --summary --workspace` — closure only, after every command above is
    green (AGENTS.md §Test Discipline). The expanded task's no-subagents instruction
    overrides the historical dispatch sentence: the implementation sub-agent runs this
    directly and records the actual exit evidence.
- Done when: every command above is green and `packet.spec.md` closes with a
  `## Deviations` section if any step diverged. This historical WIP instruction is
  superseded by expanded Step 11: the implementation sub-agent must not add a final
  `docs/specs/rust-audit-remediation-plan.md` §6 Ledger row. The parent pins that row
  after independent review, using all eight census ids (`MX-003`, `MX-006`, `MX-008`,
  `MX-011`, `MX-022`, `MX-023`, `MX-024`, `MX-025`).

## Step 11: Amend the expanded contract and census atomically

- Objective: record the approved eight-finding contract before any new code edit.
- Surface: `packet.spec.md`, this plan, `docs/specs/rust-audit-remediation-census.json`,
  and `docs/specs/rust-audit-remediation-plan.md` only. Re-derive live totals and maximum
  MX id at edit time. At the prepared base the values are 128 -> 132 findings, 21 -> 25
  M1, and MX-021 -> MX-025. Use MX-022 gyroid, MX-023 rectilinear, MX-024 canonical
  lightning host service, and MX-025 grid fold; MX-024 names literal removal, the
  canonical host service, mixed-print enablement, and output-changing parity fixes.
- Update packet title/Goal/count text, plan §2 and Queue #5 goal/findings, AC-F1..F3 and
  AC-9..AC-23, the exact production allowlist, and the object-scope assumption. Keep the
  bridging FWD ASSIGNED to packet 17, not CLOSED. Do not add issue270/packet66 ownership,
  a final ledger row, or any production edit in this commit.
- Verify: parse the census JSON and independently count 132 rows, 25 M1 rows, eight
  packet-5 rows, and unique ids; inspect `git diff --check` and the four-file diff. Commit
  this document/census amendment alone.

## Step 12: Fold canonical support-flow inputs into `SupportGrid` (MX-025)

- Objective: satisfy AC-F1/F2 with failing-first evidence and fresh measurements.
- Surface:
  - `modules/core-modules/traditional-support-planner/src/agg_raster.rs` and `lib.rs`:
    add the crate-private base-plus-flow/flow derivation and use it in
    `SupportPlanner::plan_candidate`; update all three `SupportGrid::new` call sites in
    production, external tests, and property tests.
  - `tests/agg_rasterizer_tdd.rs`: replace the single fixed AC-1 grid/clamp with separate
    per-run auto and 0.45 derivations. Run the new assertion against the old production
    path first and record RED; never substitute new fixed constants. Preserve analytic
    offsets 1786/2036 only if runtime derivation confirms them.
  - `crates/slicer-runtime/tests/integration/support_agg_rasterizer_tdd.rs`: resolve
    support line width, layer height, nozzle fallback, and flow spacing in
    `MacroBlockExtent` / `macro_block_extent`; make `assert_consistent` validate the new
    derivation. Re-measure and provenance-pin every affected extent, continuity, area,
    control/agg drop, and propagated-carry record with HEAD, uncommitted paths, profile,
    features, and `CARGO_TARGET_DIR`. No relaxed bounds or reused WIP numbers.
  - `docs/DEVIATION_LOG.md`: update DEV-166 measurements only. Do not alter its
    divergence or accepted-opt-in text and add no DEV row.
- Verify: targeted planner and host integration suites tee'd to
  `target/test-output.log`, then the full traditional-support-planner suite. Commit grid
  changes alone; do not include any nozzle edit.

## Step 13: Read declared and per-region nozzle in gyroid (MX-022)

- Objective: satisfy AC-9..AC-11 after the existing MX-008 Step 7 work.
- Surface: `gyroid-infill.toml`, `src/lib.rs`, `tests/gyroid_infill_tdd.rs`, and only
  mechanically required fixture seeds in directly affected runtime tests.
- Add the complete wave-overhangs nozzle block with `group = "Infill"` and
  `min = 0.1` / `max = 2.0`. Read the declared nozzle once in `from_config`, use it for
  the width context and both `require_abs_value` bases, and remove the literal. Per
  region use exactly `region.config().and_then(|c| c.get_float("nozzle_diameter"))`
  with the from-config value as fallback; never SDK `resolve_float` or `for_extruder`.
- Capture failing-first evidence before the production fix: 0.6 produces a delta, 0.4
  controls are byte-identical, two extruders `[0.4, 0.6]` discriminate, and an
  Int-spelled nozzle reads through `get_float`. Seed required nozzle defaults in existing
  bound-view fixtures rather than adding a production fallback. Record the expected
  three additional `ModuleDefaultForHostKey` warnings across the three new declarations.
- Verify: full gyroid suite tee'd to `target/test-output.log`; inspect the log. Commit
  gyroid changes alone.

## Step 14: Read declared and per-region nozzle in rectilinear (MX-023)

- Objective: satisfy AC-9 and AC-12/AC-13 independently of gyroid.
- Surface: `rectilinear-infill.toml`, `src/lib.rs`, its existing test binaries, and only
  mechanically required fixture seeds in directly affected runtime tests.
- Apply the same manifest/read contract as Step 13, but with rectilinear's own fixtures
  and failing-first evidence: 0.6 delta, byte-identical 0.4 controls, two-extruder
  `[0.4, 0.6]` discrimination, and Int-spelled accessor regression. Do not edit gyroid,
  traditional-support-planner's declaration, slicer-ir, or flow.rs.
- Verify: full rectilinear suite tee'd to `target/test-output.log`. Commit rectilinear
  changes alone.

## Step 15: Add the canonical lightning-width host service (MX-024 host leg)

- Objective: satisfy AC-9 and AC-14..AC-17/AC-22/AC-23 host evidence before lightning
  module consumption. This commit includes the WIT change, regenerated bindgen, and
  full guest rebuild.
- Surface (production allowlist is exhaustive): `common.wit`; the layer-preparation
  world import; regenerated slicer-schema bindgen; `slicer-sdk/src/host.rs`;
  `slicer-wasm-host/src/host.rs`; `slicer-runtime/src/run.rs`; one slicer-config
  raw-read/W helper; and `lightning-infill.toml`. Tests and xtask-generated docs are
  evidence/generated outputs, not licences to edit prohibited production files.
  …and, solely to satisfy crates/slicer-schema/tests/dragon_curve_wit_snapshot_tdd.rs, the dragon-curve vendored snapshot refresh modules/community-modules/dragon-curve/wit/deps/common/common.wit (byte-identical copy of canonical common.wit; the recipe's copies of the other four vendored deps produce no diff) and the rebuilt tracked artifact modules/community-modules/dragon-curve/dragon-curve.wasm produced by cd modules/community-modules/dragon-curve && make with the pinned toolchain (wit-bindgen-cli 0.60.0, moon 0.1.20260807 / moonc v0.10.7, wasm-tools 1.250.0 — all verified present). The 'other WIT' prohibition applies to canonical WIT under crates/slicer-schema/wit/ other than common.wit and the layer-preparation world import; the dragon-curve vendored copy is a generated snapshot whose refresh the snapshot test itself prescribes, not an independent WIT edit. No edit to crates/slicer-schema/tests/dragon_curve_wit_snapshot_tdd.rs is permitted.
- Implement raw global-then-object reads with registry defaults and maximum nozzle over
  all configured extruders, including unused. Implement canonical sparse -> line ->
  1.125*max fallback, explicit-literal independence, and typed invalid/missing errors.
  Record the object-scope assumption from packet.spec.md; do not invent a per-region
  fallback.
- Inject `canonical_lightning_width:<object-id>` floats into default and every resolved
  config. Declare lightning's wildcard and nozzle block. Carry the existing extensions
  through config views; retain the map in WASM `HostExecutionContext`; answer
  `canonical-lightning-width(object-id) -> option<f64>`. Add the SDK native call-local
  scope/wrapper so later lightning workers use the same contract without dispatch edits.
- Do not edit slicer-ir, flow.rs, selection/dispatch/execution-plan,
  preparation_input.rs, other WIT, private_plan.rs, kernel/plan.rs, or
  kernel/generator.rs. Do not change lightning planning/kernel/emission yet.
- Verify: slicer-config/SDK/WASM-host/runtime host-service tests, then
  `cargo xtask build-guests` and `cargo xtask build-guests --check` with exit 0 in this
  same commit. Run `cargo xtask gen-config-docs` and `--check`; never hand-edit doc 15.

## Step 16: Consume one canonical `W` throughout lightning (MX-024 module leg, last)

- Objective: satisfy AC-18..AC-23 and land the final code commit.
- Surface: only lightning's `planning_input.rs`, `kernel/mod.rs`, `preparation.rs`,
  `lib.rs`, and their tests/fixtures beyond the Step-15 allowlist.
- Drop `PlannerScalars` line-width/nozzle reading and agreement; preserve density,
  layer-height, and direction agreements. Resolve each object's required host `W` in
  planner input and carry it to the kernel. Make `generate_lightning_trees` return
  `Result<Arc<KernelPlan>, ModuleError>` and mechanically update all ten call sites and
  all eight `build_planner_inputs` sites.
- Remove lightning's from-config 0.4 nozzle literal and kernel
  `DEFAULT_NOZZLE_DIAMETER_MM`; use the declared nozzle for existing require-abs bases.
  Kernel geometry and spacing consume the same required `W`; invalid spacing is fatal,
  not zero. `run_infill` requires that same host `W` for emitted points. Honour positive
  `sparse_infill_line_width`; preserve should_emit gating and non-holding-region lazy
  behaviour. Native scopes are call-local and worker-safe; WASM uses the Step-15 host
  map. Missing/invalid/absent sources are typed fatal errors.
- Evidence: 0.4 auto/explicit byte-identical controls except approved parity fixes;
  0.6 auto 0.675 / 150% 0.9 / literal 0.5; mixed `[0.4, 0.6]` uses 0.6 on both; unused
  0.8 gives auto 0.9 / 150% 1.2; literals are base-independent; mixed valid prints are
  accepted; missing/invalid/absent sources fail typed. Cite Generator.cpp,
  Flow.cpp::{auto_extrusion_width,new_from_config_width}, and ADR-0029. No DEV row when
  residual nozzle/width divergence is zero; unrelated differences go only to Open
  Questions.
- Verify: full lightning suite and native/WASM preparation/emission evidence tee'd to
  `target/test-output.log`, then `cargo xtask build-guests` and `--check` exit 0. This is
  the last code commit. Run every expanded gate in packet.spec.md §Verification,
  including registry-backed properties and `cargo xtask test --summary --workspace`
  last. Do not push, merge, pin the ledger, or spawn subagents; return HEAD, commits,
  gate evidence, conflicts, and unresolved issues to the parent.
