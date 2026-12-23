# Implementation Plan: wipe-tower-purge-parity

Steps 1-4 are one landing unit for test-greenness: Step 1 adds tests that must fail against the
current row math, Step 2 fixes the math, and Steps 3-4 move every fixture that pinned the old
numbers. Each step still leaves `cargo check --workspace --all-targets` clean. Steps 5-7 are
independent of each other and of Steps 1-4.

Baseline provenance for every measurement taken here: record `git rev-parse HEAD`, the uncommitted
paths, `cargo` profile, features and `CARGO_TARGET_DIR` beside the numbers
(`docs/spec_packets/README.md` gotcha 9). The "before" purge measurement belongs to Step 7 but must
be captured **before** Step 2 edits the row math; take it first if Steps 1-4 are being landed in one
sitting.

Numbers used below are derived, not measured: `cross_section = line_width * layer_height *
tower_width`, `rows = (purge_volume / cross_section).trunc() + 1`, `depth = rows * line_width`,
`emitted = rows * cross_section`. Re-derive each before writing an assertion.

## Step 1: Failing-first tests for one purge volume per tool change

- Objective: pin the emitted row count, the emitted volume, canonical `int(...) + 1` rounding, the
  degenerate cross-section path and the flush-into floor against the live `run_finalization` seam
  before touching production code.
- Surface:
  - `modules/core-modules/wipe-tower/tests/finalization_live_tdd.rs` — add a
    `purge_volume_mm3(inserts: &[(u32, ExtrusionPath3D, RegionKey)], layer_height: f32) -> f32`
    helper that sums `len * ((a.width + b.width) / 2) * layer_height * b.flow_factor` per segment
    with `b.flow_factor > 0.0`, built from `FinalizationOutputBuilder::merge_ops` via the existing
    `wipe_tower_inserts_for_layer`; and the four tests `purge_depth_is_canonical_row_count_times_row_pitch`,
    `emitted_purge_volume_matches_effective_purge_volume`,
    `purge_row_count_matches_canonical_get_wipe_depth_rounding`, `zero_cross_section_emits_no_purge_geometry`.
    Each builds its tower through `WipeTower::from_config` and a `LayerCollectionView` whose single
    layer sits at `z = 0.2`, so the module's `DEFAULT_LAYER_HEIGHT` supplies the layer height; AC-3's
    rounding test is the one exception, needing two layers at `z = 0.5` and `z = 0.75` so the derived
    height is exactly 0.25, and needing `filament_minimal_purge_on_wipe_tower = [0.0]` among its config
    pairs, because `config_with` seeds no value for that key: `WipeTower::from_config` then falls back
    to `vec![DEFAULT_MINIMAL_PURGE]` (`15.0`) and `WipeTower::effective_purge_volume`'s
    `.max(self.minimal_purge_for(to_tool))` raises both `8.0` and `7.0` to it, which emits 31 rows for
    each and measures the floor instead of the rounding. The oracle is arithmetic on the fixture's own
    inputs, never a call to `generate_purge_paths`.
  - Same file — `flush_into_objects_floor_survives_the_row_count_fix`, reusing the absorbing-entity
    shape `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs::make_extrusion_entity` builds — a
    local copy, since the two files are separate test crates — or an inline `print_entity` from
    `slicer_sdk::test_prelude`, with enough extrusion to absorb more than `purge_volume_for(0, 1)`.
- Verify: `cargo test -p wipe-tower --test finalization_live_tdd 2>&1 | tee target/test-output.log`
  (records the RED evidence: 36 rows / 177.6 mm³ on the default fixture).
- Done when: the volume and row-count tests fail for the pre-fix extent, and of the two negative tests
  only `zero_cross_section_emits_no_purge_geometry` passes — a zero cross-section returns before any of
  the arithmetic being changed. `flush_into_objects_floor_survives_the_row_count_fix` is RED in this
  step, for the pre-fix over-fill rather than for a missing symbol: this fixture leaves
  `filament_minimal_purge_on_wipe_tower` absent on purpose (unlike AC-3's), so `DEFAULT_MINIMAL_PURGE`
  holds `effective_purge_volume` at `15.0`, and the pre-fix `generate_purge_paths` turns that into an
  8-row stack (38.4 mm³ at `config_with`'s 60 mm tower, 0.4 mm line and the 0.2 mm default layer) plus
  the 4.8 mm³ prime, 43.2 mm³ in total, which is above the `15.0 + 4.8 = 19.8` ceiling AC-N3 pins.
  It goes green in Step 2 at 4 rows × 4.8 = 19.2 mm³; record both numbers beside the Step 1 run,
  because 43.2 alone cannot distinguish the row-count fix from the prime deletion.

## Step 2: Fix the depth conversion and drop the second volume source

- Objective: make the emitted volume `rows * cross_section` once per tool change, and keep the
  validated footprint identical to the emitted one.
- Surface:
  - `modules/core-modules/wipe-tower/src/lib.rs` `WipeTower::generate_purge_paths`: keep
    `cross_section = self.line_width * layer_height * self.tower_width`; replace
    `purge_depth = purge_volume / cross_section` with `rows = (purge_volume / cross_section).trunc() + 1.0`
    and `let depth = rows * self.line_width;` then bound the row loop with `y < y_min + depth`. Delete
    the prime-entity block (`prime_length_full`, `prime_length`, `prime_path` and its push) and the
    inline comment lines that describe a three-part burst; the surviving pair order is travel then scan
    rows. The three-part-burst doc comment (enumerating "1. Travel-to-tower", "2. Rectilinear
    scan-line wall entities", "3. Prime entity") currently sits above `absorbed_flush_volume`, not on
    `generate_purge_paths` (which carries the enumeration as inline body comments) — re-verify the
    attachment when editing and rewrite the block where it sits. Its retract paragraph cites
    `crates/slicer-runtime/src/gcode_emit.rs`, which does not exist — the synthesis lives in
    `crates/slicer-gcode/src/emit.rs` (`emit_instance`, via `retract_length_for_tool`); repoint it
    while rewriting the block, and repoint the same stale citation in `emits_prime_tower_role_marker`'s
    doc comment ("verified separately in gcode_emit.rs unit tests") in the same pass.
  - `modules/core-modules/wipe-tower/src/lib.rs` `WipeTower::purge_depth_for`: return the same
    `((volume / cross_section).trunc() + 1.0) * self.line_width`, and state in its doc comment that
    it is the emitted depth in millimetres. Leave `WipeTower::max_purge_depth` untouched — it already
    delegates. Also update every stale "prime entity" comment across
    `modules/core-modules/wipe-tower/src/lib.rs` (including `WipeTower::purge_volume_for`'s
    line-wrapped doc block, `tests::config_with_flush_matrix`, `tests::scan_line_count`,
    `tests::config_with_grab_length`, and `tests::grab_length_reduces_emitted_purge_geometry`) so
    `rg -U 'prime\s+entity' modules/core-modules/wipe-tower/src/lib.rs` returns nothing after Step 3.
- New contract: none. `generate_purge_paths` and `purge_depth_for` stay private; no public signature
  changes.
- Fallout: the three-part-burst doc comment above `absorbed_flush_volume` enumerates
  "1. Travel-to-tower", "2. Rectilinear scan-line wall entities", "3. Prime entity"; the third item
  and the volume claims attached to it go,
  while `;TYPE:Prime tower` survives because every remaining pair keeps `ExtrusionRole::WipeTower`
  (`crates/slicer-gcode/src/emit.rs`).
- Verify: the Step 1 tests (`cargo test -p wipe-tower --test finalization_live_tdd 2>&1 | tee
  target/test-output.log`, now green); then `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee
  target/test-output.log` (overwrites the previous log — capture the Step 1 result first) to see
  exactly the two dominance fixtures Step 4 repairs.
- Done when: AC-1, AC-2, AC-3, AC-N2 and AC-N3 pass and no other `wipe-tower` test regresses for a
  reason other than the depth numbers Step 4 owns.

## Step 3: Move the in-file unit tests onto the corrected geometry

- Objective: the `#[cfg(test)] mod tests` block in `modules/core-modules/wipe-tower/src/lib.rs` and
  the count assertions in the `wipe_tower_tdd` integration crate encode the old depth and the prime
  segment in their expectations; realign both files.
- Surface:
  - `modules/core-modules/wipe-tower/src/lib.rs` `tests::scan_line_count`: the burst is now travel
    plus rows, so the subtraction drops from 2 to 1.
  - `modules/core-modules/wipe-tower/src/lib.rs` `tests::flush_multiplier_scales_emitted_purge_geometry`:
    replace the local `expected(volume)` closure (which walks `y` from `line_width / 2` against `volume / 4.8` as
    millimetres) with the row form `(volume / 4.8).trunc() + 1.0`; at this fixture's f32 cross-section
    of `4.8000002` that is 50 rows for 240 mm³ and 100 for 480, and emitted volumes of 240.00001 and
    480.00002. Re-derive both rather than trusting the decimals: a quotient that lands just below an
    integer truncates down.
  - `modules/core-modules/wipe-tower/src/lib.rs` `tests::grab_length_reduces_emitted_purge_geometry`:
    keep the row-count half (`default_config`'s 70 mm³ → 15 rows against `grab_length = 5.0`'s 58 mm³ → 13) and delete the
    `prime_length` closure and its assertions — with `prime_volume = 3.0` both volumes quantise to a
    single row, so that comparison no longer discriminates anything.
  - `modules/core-modules/wipe-tower/src/lib.rs` `tests::emits_prime_tower_role_marker`: keep the name
    (`;TYPE:Prime tower` is still the marker for the role) and correct the comment that counts
    "travel, ≥1 scan line, prime"; the default fixture now yields 16 pairs.
  - `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` `purge_volume_affects_paths`,
    `multiple_tool_changes_per_layer`, `tower_at_configured_position` and
    `single_tool_change_inserts_paths`: integration-crate tests, not `src/lib.rs` `tests::*` items
    despite sharing the module's vocabulary; confirm each is count-agnostic and adjust an assertion
    only where it names a number that moved.
- Fallout: `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` pins the burst shape in prose
  and in three count assertions, all of which move. Its `tower_entities_after_one_change` helper
  documents the return as "the number of tower entities: one travel, the scan rows, one prime" —
  the prime goes. The comment block above the flush-into tests states the old depth arithmetic, "The
  scan box is `volume / (0.4 * 0.2 * 20)` deep, i.e. `volume / 1.6` mm, with rows every 0.4 mm
  starting 0.2 mm in: 15 mm^3 gives 23 rows, 4 mm^3 gives 6, 54 mm^3 gives 84. Each total below adds
  the travel and the prime." Replace it with the row form — `cross_section = 0.4 * 0.2 * 20` and
  `rows = (volume / 1.6).trunc() + 1` over `depth = rows * 0.4` mm. The quotients are `9.375`, `2.5`
  and `33.75`, nowhere near an integer, so the f32 ulp in the cross-section cannot move them: 15 mm³
  gives 10 rows, 4 mm³ gives 3 and 54 mm³ gives 34, and each total below adds the travel only. The
  assertions then read `flush_into_leaves_the_minimal_purge_on_the_tower` 25 → 11 (the 15 mm³
  minimum → 10 rows + travel), `flush_into_subtracts_before_the_minimum_applies` 86 → 35 (54 mm³ →
  34 rows + travel) and `minimal_purge_is_read_for_the_incoming_tool` 8/8/25 → 4/4/11 (4 mm³ → 3 rows
  + travel, twice, then 15 mm³ → 10 rows + travel). That last test's `[0.0]` case keeps the value `2`
  but changes meaning: `rows = trunc(0 / 1.6) + 1` emits one floor row, so the count is now travel +
  one zero-budget scan row rather than travel + a zero-length prime, and the doc sentence "a zero
  minimum still visits the tower with a travel and a zero-length prime" must name those two entities
  instead. Re-derive every count before writing it; the `[0.0]` case is the one that proves the
  zero-volume floor row is real, which is the same identity AC-5's closed upper bound has to admit.
- Verify: `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log` and
  `cargo test -p wipe-tower --lib 2>&1 | tee target/test-output.log` (read the log between the two
  runs — each run overwrites it).
- Done when: the unit block is green with no assertion weakened to a range that would also accept the
  pre-fix depth.

## Step 4: Repoint the bed-containment fixtures at the corrected depth

- Objective: the two load-bearing `bed_bounds_tdd` fixtures pin measured depths from the old formula;
  restore their discriminating power at the corrected formula.
- Surface:
  - `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs` `deep_tower_overrunning_far_bed_edge_is_rejected`: `prime_volume` 200.0
    → 400.0 (79.365 rows → 80 rows → 33.6 mm), asserted message substring `212.6` → `206.5`, and the
    doc comment's arithmetic (39.68 mm → 33.6 mm, 212.65 → 206.572) rewritten. The test must stay
    load-bearing: at 200.0 the new depth is 16.8 mm and the tower fits, so the old fixture would
    pass vacuously.
  - `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs` `shallow_tower_near_far_bed_edge_is_accepted`: no code change; rewrite
    the doc comment from "45 / (0.42 * 0.2 * 60) = 8.93 mm deep, reaching y = 181.90" to 9 rows ×
    0.42 mm = 3.78 mm, reaching 176.752.
  - `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs` `tower_geometry_within_config_bed_only` and
    `single_filament_print_skips_bed_validation`: confirm unchanged (both are bound-check shaped, not
    depth-number shaped).
- Verify: `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`.
- Done when: AC-4 passes, and the rejection test fails again if `WipeTower::purge_depth_for`'s row
  term is removed (check by temporarily reverting only that expression, then restoring it).

## Step 5: One `printable_area` policy

- Objective: `WipeTower::from_config` parses once; `WipeTower::run_finalization` consumes
  `self.printable_area` and never re-parses.
- Surface:
  - `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs` — first add
    `unusable_printable_area_uses_the_declared_default_bed` (four-value `printable_area`, tower at
    (10, 10), expects `Ok`) and `unusable_printable_area_still_rejects_a_tower_off_the_default_bed`
    (`wipe_tower_x = 200.0`, `wipe_tower_y = 10.0`, `prime_tower_width = 60.0`; expects a fatal error
    naming `260`), and confirm the first fails today. `200.0` is deliberate: `run_finalization`
    returns on the FIRST corner outside the polygon and tests `(tower_x, tower_y)` first, so a
    `wipe_tower_x` past 250 would make the message echo the configured coordinate rather than prove
    containment. At `200.0` the left corner `(200.000, 10.000)` is inside the 250 × 250 default bed
    and only the right corner `(260.000, 10.000)` is outside, so `260` can only come from the tower's
    right edge against the real polygon.
  - `modules/core-modules/wipe-tower/src/lib.rs` `WipeTower::from_config`: replace the
    `raw.len() >= 6 && raw.len().is_multiple_of(2)` pre-guard plus `parse_printable_area(...)
    .unwrap_or_else(...)` with a single `match float_list_from_config(config, "printable_area") {
    Some(raw) => parse_printable_area(&raw).unwrap_or_else(|_| default_bed()), None => default_bed() }`,
    so `parse_printable_area` is the only judge of usability.
  - `modules/core-modules/wipe-tower/src/lib.rs` `WipeTower::run_finalization`: delete the
    `bed_polygon` re-parse and use `self.printable_area` directly; the `?` on the parse goes with it.
  - Same function, same edit: rename the `config: &ConfigView` parameter to `_config`. Deleting the
    re-parse removes the only read of `config` in this body (`float_list_from_config` was the sole
    use), and the closing gate is `cargo clippy --workspace --all-targets -- -D warnings`, where an
    unused binding is a hard error under `unused_variables`. A parameter name is not part of the
    trait signature, so `FinalizationModule::run_finalization`'s contract is untouched; the trait's
    own default body in `crates/slicer-sdk/src/traits.rs` already declares that parameter `_config`,
    so the rename brings this impl into line with the existing spelling rather than inventing one.
  - Both functions' doc comments: state that the bed polygon is parsed at construction and consumed
    once per print, citing the `printable_area` `denied_scopes` comment in
    `modules/core-modules/wipe-tower/wipe-tower.toml` (ADR-0069 states the per-key rule; the comment
    applies it to this key) rather than attributing the "once per whole print" wording to the ADR.
  - Same file, `WipeTower::run_finalization` corner-check inline comment: update the stale comment
    that says the box is `purge_volume / (line_width * layer_height * tower_width)` deep (which is
    the row count, not millimetres) to state the corrected `rows * line_width` depth.
- Fallout: `modules/core-modules/wipe-tower/tests/finalization_live_tdd.rs`'s `printable_area_250()` doc comment claims tests that
  omit the key "fall back to the constructor's default polygon" — still true, but the run-time
  fallback it describes is gone; correct the wording. `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs`'s `empty_config()` and
  `enabled_config()` omit `printable_area` entirely and must keep working (they exercise the absent
  branch).
- Verify: `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`, then
  `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log` (read the log
  between the two runs — each run overwrites it), then
  `cargo clippy --workspace --all-targets -- -D warnings` to prove the `_config` rename closed the
  `unused_variables` error rather than merely silencing a warning.
- Done when: AC-6 and AC-N1 pass, `cargo clippy --workspace --all-targets -- -D warnings` is clean,
  and `rg -n 'parse_printable_area' modules/core-modules/wipe-tower/src/lib.rs` lists exactly three
  lines — the `float_list_from_config` doc mention, the definition, and the one surviving call in
  `WipeTower::from_config` — with no call site anywhere else in the file.

## Step 6: Rebuild the `H-WIPE-TOWER` oracle on the corrected contract

- Objective: the property's independent model, its class taxonomy and its controls describe the
  pre-fix geometry (`purge_depth` as millimetres, a prime pair, a strict-`<` boundary class). Rewrite
  them, and add the emitted-volume clause §4.1 of `docs/specs/rust-audit-remediation-plan.md`
  requires.
- Surface:
  - `modules/core-modules/wipe-tower/src/property_tests.rs` module docs: replace the "# Independent
    expected model" block (`purge_depth = purge_volume / cross_section`, the three-part burst) with
    `row_count = purge_volume / cross_section`, `rows = trunc(row_count) + 1`,
    `depth = rows * line_width`, a travel pair then `rows` scan pairs, and cite
    `docs/testing/properties.md#h-wipe-tower` as the authoritative charter.
  - Same file `purge_depth_mm` / `purge_depth` / `tower_rect` / `point_in_rect` / `envelope_mm`: the
    rectangle's `y_max` becomes `tower_y + rows * line_width`; the envelope stays derived from
    `max_scan_lines * max_line_width_mm`.
  - Same file `RowModel` / `row_model`: `n_upper` becomes `trunc(row_count) + 2` (checked before the
    loop), the closed form becomes `rows` from `trunc(row_count) + 1`, and the strict-`<` boundary
    class is retired — with `depth = rows * line_width` the last row always sits `line_width / 2`
    below `y_max`, so no input can reach the mode, and ADR-0064's test is that no regression input
    exists to name. Redefine `RowEdge::Boundary` as the *integer quotient* class instead
    (`rows == row_count + 1`, one row more than `ceil` and `boundary_rows` renamed accordingly), or
    delete the mode and its counters outright. Prefer the redefinition: that class is exactly the
    population whose emitted volume lands on the volume clause's upper bound, so it is the labelled
    evidence that the bound is `<=` and not `<`. Either way record the retirement in the charter's
    Domain section rather than leaving a dead mode behind.
  - Same file `OracleModel` / `check_purge_paths`: delete the prime expectations
    (`prime_beyond_width`, `require_positive_prime`, the capped-length check) and add the volume
    clause — the summed `Σ segments len * mean(width) * layer_height * flow` must satisfy
    `purge_volume - tol <= emitted <= purge_volume + cross_section + tol` with `tol = 1e-3` mm³, and
    is skipped only when `cross_section <= 0` (the three zero-dimension scale modes emit no geometry;
    `ScaleMode::ZeroVolume` keeps a positive cross-section and must **not** be skipped). The clause is
    closed at both ends on purpose, because `rows = floor(purge_volume / cross_section) + 1` makes the
    upper bound *reachable*: an exact-integer quotient gives `rows * cross_section = purge_volume +
    cross_section` exactly (`8.0 / 0.5 = 16.0` → 17 rows → `8.5 = 8.0 + 0.5`), and `purge_volume = 0`
    gives `rows = 1`, `emitted = cross_section`, which is the same identity. A strict `<` therefore
    rejects correct output on two routine-tier witnesses — `ScaleMode::ZeroVolume` at any row edge,
    and `RowEdge::Zero` inside the positive scale mode (its `units = 0` yields `purge_volume = 0` with
    a positive cross-section, the same shape) — plus the exact-quotient ladder control below. Report
    the failure as a volume outside the window
    `[purge_volume - tol, purge_volume + cross_section + tol]`. Same function, same edit: its
    `observed_rows = pairs.len() - 2` offset exists only because two pairs of the pre-fix burst are not
    scan rows (the travel pair and the prime entity); with the prime gone the offset becomes
    `pairs.len() - 1`, or every observation reports one row fewer than was emitted — and the
    zero-volume witness reports the retired `0` even after the row math is corrected. The
    `pairs.len() < 2` guard and its "at least one travel pair and one prime pair" message go with the
    prime: the smallest surviving burst is the travel pair plus one floor row.
  - Same file `volume_mm3` / `ceiling_shape` / `ceiling_witness_reaches_bound`: the scan budget now
    bounds `trunc(row_count) + 1 <= max_scan_lines`, which is *looser* than the old
    `ceil(row_count / line_width) + 1`, so the budget formula and its comment both change; re-derive
    the ceiling witness instead of copying it.
  - Same file `wipe_tower_controls`: rebuild the deterministic witness (0.5 mm line, 0.25 mm layer,
    4 mm tower, 8 mm³ gives `cross_section` exactly 0.5, row_count exactly 16, 17 rows, depth 8.5 mm,
    emitted `17 * 0.5 = 8.5` mm³ — which is `purge_volume + cross_section` exactly, so the honest
    witness is accepted only under the closed upper bound; power-of-two inputs only, see the f32
    caveat in the packet's Design notes), update its 7-row deterministic ladder (`[(0.0,0,false),
    (0.125,0,true), (0.25,1,false), (0.375,1,true), (0.5,2,false), (4.25,17,false), (15.5,62,false)]`
    and its inline model comments + `boundary_rows` assertion) to the corrected `rows = trunc(q) + 1`
    counts (`1/1/1/1/2/9/32` at `cross_section = 0.5`) and integer-quotient boundary flags
    (`true/false/false/false/true/false/true`), and keep one control per surviving clause: a row
    outside the rectangle, an off-by-one row count, a volume outside the window, and an
    integer-quotient row count claimed without the extra row.
  - Same file `proptest_generate_purge_paths`: drop the deterministic strict-`<` boundary witness
    assertion and the counters that only it exercised (`boundary_rows` stays only if the integer-quotient
    redefinition keeps it meaningful). Retire `totals.rows_zero` outright — the `Counters` field, the
    `if observation.observed_rows == 0 { next.rows_zero += 1 }` arm, and the population check
    `assert!(totals.rows_zero > 0, "no positive-cross-section case produced zero scan rows")` — because
    `rows = trunc(purge_volume / cross_section) + 1` emits at least one row for every positive
    cross-section, so no case can ever populate it again and the surviving assertion fails the routine
    tier on its first run. `rows_one` absorbs the population rather than widening: `ScaleMode::ZeroVolume`
    and `RowEdge::Zero` inside the positive mode both land there at one floor row.
  - Same file `check_witness`: its `ScaleMode::ZeroVolume` arm asserts `observation.observed_rows == 0`
    with the message "the zero-volume mode gained rows" — the same retired invariant in assertion form.
    The corrected model gives that witness `rows = trunc(0.0 / cross_section) + 1 = 1` at any positive
    cross-section, so the assertion becomes `observation.observed_rows == 1` and the message says what
    the mode now claims (exactly one floor row). The adjacent `!observation.purge_positive` check
    stays: `purge_volume = 0` is still zero volume, and that is the whole point of the witness.
- Fallout: the retired zero-row invariant has a third live site, and it sits inside a control Step 6 is
  already rebuilding — `wipe_tower_controls` opens its prime control ("a negative/zero extrusion length
  claimed positive") with `assert_eq!(zero_observation.observed_rows, 0, "the zero-volume witness must
  have no scan rows")`. The `require_positive_prime` arm below it goes with the prime, and this opening
  assertion must go with it or read `1`; left at `0` it fails the control on a correct implementation.
  Those three assertions plus the `pairs.len() - 2` offset are the file's whole inventory of zero-row
  assumptions. The step is done on that axis when this matches nothing:
  `rg -n 'observed_rows, 0|rows_zero' modules/core-modules/wipe-tower/src/property_tests.rs`.
- Verify: `cargo xtask test --summary --properties --property H-WIPE-TOWER --tier routine` (the
  wrapper tees to `target/test-output.log`), then the same with `--tier extended`.
- Done when: AC-5 passes on both tiers with zero rejects, `accepted_cases` equal to `cases`, and each
  control's rejection fires (temporarily re-enable a reverted clause to confirm the volume clause
  catches the pre-fix depth).

## Step 7: Registry, charter, deviation row, and the before/after measurement

- Objective: land the registry and doc side of the amendment, record the measured purge delta, and
  refresh the guest artifact.
- Surface:
  - `test-properties.toml` `H-WIPE-TOWER`: `generator_version = 1` → `2`; leave `bounds`, both
    profiles and every other key alone.
  - `docs/testing/properties.md` § `H-WIPE-TOWER`: Contract, Domain, Strategy, Oracle, Tolerance and
    Acceptance per Step 6's model; note the retired strict-`<` boundary class and the new
    integer-quotient class; add the emitted-volume clause to Oracle/Tolerance and AC-5's mapping to
    Acceptance. The Contract must spell the depth as `depth = rows * line_width` and name it the
    **row pitch** — the packet's Docs impact check greps the section for the literal phrase
    `row pitch`, so the wording is load-bearing, not decorative. Re-measure the record's wall in the
    § "I/O, G-code and module-kernel pilots" table and update that row if it drifts outside the
    recorded 0.03 s / 0.09 s.
  - `docs/DEVIATION_LOG.md` `DEV-169` and `DEV-170`: in `DEV-169`, rewrite the routing clause to the
    single consumer (the selected volume sets the scan-line row count; there is no prime entity),
    and append a dated note beginning `Open — ` that records the dimensional error as fixed and
    clauses (a)-(d) as untouched. Do not close the row: its four clauses still stand. In `DEV-170`,
    replace the stale routing clause `"feeding both the purge box's scan-line depth and the prime
    entity's extruded length"` so it names only the scan-line row count (leave `DEV-170`'s
    semantics and open status untouched). The phrase `sets the scan-line row count` is the packet's
    Docs impact check target, and `! rg -q "prime entity's extruded length" docs/DEVIATION_LOG.md`
    must pass across the whole file, so keep both edits aligned.
  - `docs/testing/proptest-rollout-evidence.md`: its §2 "Post-closure flake repair" paragraph and its
    §10.1 disposition row for `wipe-tower/src/property_tests.rs` still assert, in the present tense,
    that `proptest_generate_purge_paths` "asserts the strict-`<` flag before the random run" and that
    `wipe_tower_controls` "keeps the strict-`<` row ladder". Step 6 retires both, so recast them as
    the state at `834b46bb` and append a dated note naming this packet
    (`rust-audit-remediation_04_wipe-tower-purge-parity`) and the retirement. Keep the archived run
    indexes and CI links untouched — the history is accurate, only the present-tense claim is not.
  - Measure, before Step 2's edit and after it, the purge volume of one tool change on
    `crates/slicer-runtime/tests/fixtures/benchy_4color.config.json` (`prime_volume = 45.0`,
    `prime_tower_width = 60.0`, `line_width = 0.4`): expected 10 rows × 4.8 = 48.0 mm³ after, against
    23 rows × 4.8 + 4.8 = 115.2 mm³ before. Sum the `E` words inside `;TYPE:Prime tower` blocks of
    the emitted G-code, and record `git rev-parse HEAD` plus the dirty paths for each side.
  - `cargo xtask build-guests` to rebuild `modules/core-modules/wipe-tower/wipe-tower.wasm`, then `cargo xtask build-guests --check`.
  - `cargo xtask check-deviations` to regenerate `docs/07_implementation_status.md`'s view and doc
    15's tables; do not hand-edit either.
- Fallout: `docs/testing/properties.md`'s `H-WIPE-TOWER` "Registry record" block restates
  `test-properties.toml` field by field and carries the literal `generator_version = 1` seven lines
  under the heading, so bumping the registry without the charter echo leaves the two disagreeing in
  the same commit; change it to `generator_version = 2` in the same edit and confirm with
  `rg -A 8 '^## H-WIPE-TOWER' docs/testing/properties.md | rg -q 'generator_version = 2'`. Separately,
  `crates/slicer-runtime/tests/executor/finalization_live_tdd.rs` reads
  `modules/core-modules/wipe-tower/wipe-tower.wasm`, so it is only meaningful after the rebuild;
  `crates/slicer-runtime/tests/contract/integrated_parity_wipe_tower_tdd.rs` compares native against
  the same guest and must stay green.
- Verify: `cargo xtask check-deviations --check`, `cargo xtask gen-config-docs --check`,
  `cargo xtask build-guests --check` (exit 0), `cargo xtask check-literals`, then
  `cargo test -p slicer-runtime --test executor -- finalization_live_tdd:: 2>&1 | tee target/test-output.log`
  and `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower 2>&1 | tee target/test-output.log`
  (read the log between the two runs — each run overwrites it).
- Done when: the registry and charter agree with the code the earlier steps landed, `DEV-169` carries
  the corrected routing clause and the dated note, `DEV-170` drops the stale `"prime entity's
  extruded length"` routing clause, both generated views are stale-free,
  `docs/testing/proptest-rollout-evidence.md` no longer asserts a live strict-`<` witness or row
  ladder, and the before/after measurement is recorded with its provenance.
