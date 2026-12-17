---
packet: rust-audit-remediation_04_wipe-tower-purge-parity
status: implemented
---

# Wipe-tower purge parity: one volume per tool change, one bed-polygon policy

## Goal

`WipeTower::generate_purge_paths` lays down `effective_purge_volume` millimetres-cubed of
wipe-tower extrusion exactly once per tool change, and `printable_area` has one parse-and-fallback
policy shared by construction and execution.

## Why

`WipeTower::generate_purge_paths` (`modules/core-modules/wipe-tower/src/lib.rs`) computes
`cross_section = line_width * layer_height * tower_width` and then `purge_depth = purge_volume /
cross_section`. That quotient is a **row count** — `cross_section` is millimetres-cubed per
full-width scan row, so the quotient is dimensionless — but the next line uses it as a millimetre
extent (`y_max = tower_y + purge_depth`). The scan loop then steps `y` by `line_width`, dividing by
the row pitch a second time, so the emitted volume is `purge_volume / line_width` instead of
`purge_volume`. At the module's default fixture (70 mm³, 60 mm wide, 0.4 mm line, 0.2 mm layer) that
is 36 rows instead of 15 and 172.8 mm³ of scan-line extrusion. A separate "prime" entity adds
`min(purge_volume / (line_width * layer_height), tower_width)` millimetres of a second full-budget
segment, 4.8 mm³ at those defaults. Total: 177.6 mm³ for a 70 mm³ request, 2.54× the configured
purge, and the largest single G-code delta in the remediation program.

The second defect is smaller but just as misleading: `WipeTower::from_config` parses `printable_area`
through a `raw.len() >= 6` pre-guard and falls back to a hard-coded 250 × 250 mm rectangle on
anything unusable, while `WipeTower::run_finalization` re-parses the same key through
`parse_printable_area` and propagates the error. Both read the same `ConfigView` — the host passes
`(*module.config_view).clone()` to the run request — so a print whose printer profile carries a
short or empty `printable_area` constructs successfully and then aborts mid-slice. The two sites
must agree, and there is no reason for two readers of one printer-scope key the manifest already
records as consumed once per whole print. That record is the `denied_scopes` comment on
`printable_area` in `modules/core-modules/wipe-tower/wipe-tower.toml` ("ADR-0069: printer geometry is
consumed once per whole print"); ADR-0069 itself
(`docs/adr/0069-scope-eligibility-is-a-per-key-deny-list.md`) states the per-key deny-list rule and
does not name this key, so cite the comment, not the ADR, as the place the policy is applied.

Both findings are `M2` self-validated census rows, so every claim above was re-read against the live
module source at authoring time.

## Scope

- In: the row-count to millimetre conversion in `WipeTower::generate_purge_paths`, and the same
  conversion in its locked partner `WipeTower::purge_depth_for` so the validated footprint and the
  emitted footprint cannot drift.
- In: removal of the second volume source in the same function, so one tool change emits one
  configured purge volume.
- In: one `printable_area` parse policy — `WipeTower::from_config` decides, `WipeTower::run_finalization`
  consumes the decision.
- In: the `H-WIPE-TOWER` property oracle, controls, and charter amendment that pin the volume
  identity, plus `generator_version` in `test-properties.toml`.
- In: the bed-containment fixtures whose measured depths change with the corrected row math.
- In: `DEV-169`'s routing clause and dated status note, plus `DEV-170`'s routing clause (removing the stale `"prime entity's extruded length"` phrase while leaving `DEV-170`'s semantics untouched).
- Out: retiring the legacy `WipeTower::process()` path (`MR-011`, packet 19); this packet corrects
  both callers so the legacy path cannot mask the fix.
- Out: canonical's rounded-corner `volume_to_length` cross-section and the `extra_flow` /
  `extra_spacing` keys it feeds, the `tower_width - 3 * line_width` depth-reservation width, and the
  gap between `WipeTower::purge_depth_for`'s emitted depth and canonical's reserved depth.
  Emitter-wide, pre-existing, and recorded as a locked assumption below.
- Out: `flush_volumes_matrix`, `flush_multiplier`, `grab_length` and
  `filament_minimal_purge_on_wipe_tower` semantics (`DEV-169` clauses (a)-(d), `DEV-170`) and the
  belt-purge prism path.
- Out: `docs/specs/orca-feature-gap/**` prose and `crates/pnp-cli`'s own
  `parse_printable_area` / `read_bed_shape` reader, which is a bed-placement input, not this
  module's policy.

## Depends on

- `rust-audit-remediation_01_ci-gate-fail-closed` (`implemented` — status re-derived at planning time
  from its `packet.spec.md` front matter and the remediation-plan ledger row 1, commit `a55a981`): no
  Rust code symbol is consumed. That packet has landed, so the gates it hardens fail closed:
  `build-guests --check`, `--sync-locks`, `dist`, `editions`, `check-literals`,
  `check-test-quality`, `gen-config-docs --check`, `sync-agents --check` and `test --summary-from`.
  This packet's verification leans on `build-guests --check` and `gen-config-docs --check` (the
  plan's Step 7 adds `check-literals`), and a stale-guest gate or an AST gate that silently passes an
  unparseable file would let the guest rebuild go unverified. `check-deviations --check` is **not**
  in that list — packet 01 does not edit `xtask/src/check_deviations.rs`; this packet re-runs it
  because Step 7 regenerates the deviation view, not because the gate was hardened.

## Design notes

### The row math is canonical's; the cross-section is the port's

Canonical plans purge depth with a row count derived from a *length*: `WipeTower2::toolchange_Wipe`
(`WipeTower2.cpp`) converts the toolchange's wipe volume to a length with
`WipeTower::volume_to_length` (`WipeTower.hpp`), traverses rows of tower width until that length is
exhausted, and reserves depth with `get_wipe_depth` (`WipeTower2.cpp`):

```
rows  = int(length_to_extrude / width) + 1
depth = rows * perimeter_width * extra_spacing
```

Structurally that is exactly this module's shape — one full-width row per `row_pitch` of depth — and
`WipeTower::generate_purge_paths` already computes the correct per-row volume as `cross_section`.
What is missing is the `* row_pitch` step. The fix is therefore:

```
row_count = purge_volume / cross_section          (dimensionless, unchanged expression)
rows      = row_count.trunc() + 1                 (canonical's int(...) + 1)
depth_mm  = rows * line_width                     (row pitch; extra_flow = extra_spacing = 1 here)
```

The scan loop `y = y_min + line_width / 2; while y < y_min + depth_mm { emit; y += line_width }` then
emits exactly `rows` rows for every positive `rows` — the last row sits `line_width / 2` below
`y_min + depth_mm`, so the strict `<` never drops it — and the emitted volume is
`rows * cross_section`: at least `purge_volume` and at most `purge_volume + cross_section`. Both ends
are **closed**: the upper bound is *reached*, not merely approached. An exact-integer quotient gives
`rows = row_count + 1`, hence `rows * cross_section = purge_volume + cross_section` exactly, and
`purge_volume = 0` gives `rows = 1` and the same identity. The over-fill is therefore "less than or
equal to one row", never "less than one row" — a strict `<` upper bound is wrong and AC-5 states the
window with a float tolerance for exactly that reason.

Canonical's `int(...) + 1` rounding is deliberate and is kept: an exact-integer quotient yields one
row more than `ceil`. Beware that "exact" is an f32 property, not a decimal one — at the default
fixture `0.4 * 0.2 * 60` evaluates to `4.8000002`, so `72.0 / 4.8000002` is `14.999999` and truncates
to 14, not 15. The rounding is pinned with power-of-two inputs instead (AC-3), never with a decimal
volume that looks like a whole number of rows.

**Locked assumption — rectangular cross-section.** The row count must be computed with the port's
own `line_width * layer_height` cross-section, *not* canonical's `volume_to_length` term
`layer_height * (line_width - layer_height * (1 - PI/4))`. The port's emitter converts length to E as
`distance * point.width * height_delta * flow_factor / filament_area`
(`crates/slicer-gcode/src/emit.rs`, `emit_instance`), and `entity_extrusion_volume_mm3` in this
module uses the same rectangle, so the rectangular form is what "the configured volume" means
everywhere in this tree. Importing canonical's rounded term into the row count while the emitter
keeps the rectangle would over-extrude by `line_width / (line_width - layer_height * (1 - PI/4))`,
about 12% at 0.4/0.2 — trading one parity defect for another. Canonical's `-3 * line_width`
reservation width is likewise out: it sizes a *reservation*, not the emitted rows, and adopting it
here would over-purge by `tower_width / (tower_width - 3 * line_width)`.

### One volume source per tool change

The three-part burst (zero-flow travel, `rows` scan rows, prime) becomes two parts: the travel pair
and the scan rows. The prime segment's positive-`E` contribution was a second full-budget extrusion
of the same volume, and canonical has no equivalent — `WipeTower2::toolchange_Wipe` extrudes the wipe
volume over its row traversal and nothing else; `toolchange_Load` primes from the filament-load
distance, not the purge volume. The entity is deleted rather than kept as a zero-flow tail because
the port's prime segment runs along `+x` at `tower_y` and maps to no canonical move. The
`;TYPE:Prime tower` marker survives: every surviving pair carries `ExtrusionRole::WipeTower`, which
`crates/slicer-gcode/src/emit.rs` maps to that marker.

`WipeTower::purge_depth_for` must change in the same step: it calls the same expression and feeds
`WipeTower::max_purge_depth`, which `WipeTower::run_finalization` validates against the bed polygon.
Leaving it behind would validate a footprint 15× deeper than the one emitted.

### One `printable_area` policy

`WipeTower::from_config` becomes the only reader: `float_list_from_config` supplies the raw pairs and
`parse_printable_area` is the only judge. A present-but-unusable list (empty, odd length, fewer than
three vertices) and an absent key both fall back to the module's 250 × 250 mm default;
`WipeTower::run_finalization` validates the tower corners against `self.printable_area` and drops its
re-parse. The `raw.len() >= 6 && raw.len().is_multiple_of(2)` pre-guard in `from_config` goes with
it — it is a second, weaker copy of `parse_printable_area`'s own three checks.

Rejected alternative: making construction fail closed. `from_config` runs for every scheduled module
whether or not the tower is enabled, and `printable_area` is exactly the key
`crates/slicer-ir/src/belt.rs::bed_max_xy` documents as collapsed to a single point by the GUI's
identity pass on belt project files, so a strict constructor would newly fail prints that never
build a tower. The chosen policy never introduces a new failure; the one behaviour it changes is
recorded in AC-6 and pinned by AC-N1, which proves the fallback really is the 250 × 250 default
rather than a widened box.

### Units

This seam works in millimetres end to end: config values are `ConfigValue::Float` millimetres and
emitted points are `Point3WithWidth` millimetres. It never converts to IR units, so
`docs/08_coordinate_system.md`'s 100 nm rule (`Point2::from_mm` / `mm_to_units()`) does not apply
here, and the defect being fixed is a dimension error *within* millimetres (mm³ read as mm), not a
unit-scale error.

### Concurrent work on the same file

Four queued orca-gap packets target `modules/core-modules/wipe-tower/src/lib.rs`, all `draft`:
`orca-feature-gaps_04_wipe-tower-geometry-keys` (wall primitives),
`orca-feature-gaps_05_wipe-tower-bed-exclude-area` (rewrites the tower-rectangle corner check this
packet's Step 5 touches), `orca-feature-gaps_20_prime-tower-body-parity` (builds global depth
planning over the same row math), and `orca-feature-gaps_40_flush-into-purge-reuse-wipe-tower`
(`flush_into_*` semantics). `docs/specs/rust-audit-remediation-plan.md` §5's merge-collision hotspot
list does not mention this module, so do not read its absence as isolation. This packet takes
precedence because the under-purge is a live output defect; whichever orca-gap packet lands second
rebases onto the corrected `generate_purge_paths` / `run_finalization` shapes rather than the
pre-fix ones. Keep `WipeTower`'s public surface unchanged so those packets' key reads keep compiling.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

`OrcaSlicerDocumented/` is not present in this checkout. The canonical functions below were read
directly in the fork's working tree at `D:\slicerProject\Orca(pnp_gui)\src\libslic3r\GCode\`
(`WipeTower2.cpp`, `WipeTower.hpp`); cite them by function name, never line number.

- `WipeTower2.cpp` `WipeTower2::toolchange_Wipe`: converts the toolchange's wipe volume to a length
  with `volume_to_length`, then traverses full-width rows (`dy = extra_flow * perimeter_width` on the
  first layer, `extra_spacing_wipe * perimeter_width` after) until the traversed length exhausts that
  budget, and terminates at the cleaning box's `lu.y`. The volume is laid down once. Borrowed: one
  row per row pitch, one budget per tool change, full tower width per row.
- `WipeTower2.cpp` `get_wipe_depth`: `(int(length_to_extrude / width) + 1) * perimeter_width *
  extra_spacing`. Borrowed: the `int(...) + 1` rounding, which emits one row more than `ceil` on an
  exact quotient.
- `WipeTower2.cpp` `plan_toolchange`: reserves that depth per toolchange on top of a ramming depth
  derived from `ramming_speed`. Not borrowed: this module has no ramming depth and reserves nothing.
- `WipeTower2.cpp` `extract_wipe_volumes`: `wipe_volumes[from][to] = max(value * flush_multiplier,
  filament_minimal_purge_on_wipe_tower[j])`. Already the shape of `WipeTower::purge_volume_for` plus
  `WipeTower::effective_purge_volume`; its four recorded divergences stay open under `DEV-169`.
- `WipeTower.hpp` `WipeTower::volume_to_length`: `volume / (layer_height * (line_width - layer_height *
  (1 - PI/4)))`. Deliberately **not** borrowed — see the locked rectangular-cross-section assumption
  in Design notes.
- `WipeTower2.cpp` `toolchange_Unload` / `toolchange_Load`: the retract and filament-swap moves that
  bracket the wipe. Not borrowed: this module emits no retract — the emitter synthesizes the pre-`T<n>`
  retract in `crates/slicer-gcode/src/emit.rs` (`emit_instance`, via `retract_length_for_tool`) — and
  no load move.

## Acceptance criteria

- **AC-1** `WipeTower::run_finalization` with `prime_volume = 70.0`, `prime_tower_width = 60.0`,
  `line_width = 0.4`, `wipe_tower_x = 10.0`, `wipe_tower_y = 10.0` and one layer with one tool change
  emits one zero-flow travel pair plus exactly 15 `ExtrusionRole::WipeTower` scan rows at
  `y = 10.2 + k * 0.4` for `k = 0..=14`, each spanning `x` from 10.0 to 70.0, with no segment whose
  `flow_factor` is positive outside those rows. `cargo test -p wipe-tower --test finalization_live_tdd -- purge_depth_is_canonical_row_count_times_row_pitch 2>&1 | tee target/test-output.log`
- **AC-2** The same fixture emits a total purge volume, summed independently in the test as
  `Σ segments len * mean(width) * layer_height * flow_factor`, equal to `72.0` mm³ within `1e-3`
  (15 rows of 4.8 mm³, f32 rounding): at or above `WipeTower::effective_purge_volume(0, 1, 0.0)`
  (70.0) and strictly below that plus `4.8` (`line_width * layer_height * tower_width`), and therefore
  below `2 * 70.0`. `cargo test -p wipe-tower --test finalization_live_tdd -- emitted_purge_volume_matches_effective_purge_volume 2>&1 | tee target/test-output.log`
- **AC-3** An exact-integer volume quotient takes canonical's `int(...) + 1` rounding, pinned with a
  power-of-two cross-section so "exact" is an f32 fact: two layers at `z = 0.5` and `z = 0.75` with the
  tool change on the second (layer height exactly 0.25), `line_width = 0.5`, `prime_tower_width = 4.0`
  makes `cross_section` exactly `0.5`, so `prime_volume = 8.0` (quotient exactly 16.0) emits 17 scan
  rows while `prime_volume = 7.0` (quotient 14.0) emits 15 — each one row more than its own `ceil`,
  which is the rounding a `ceil`-only implementation gets wrong. The fixture also sets
  `filament_minimal_purge_on_wipe_tower = [0.0]`, and without it the criterion measures the floor
  rather than the rounding: `config_with` in `finalization_live_tdd.rs` seeds no value for that key, so
  `WipeTower::from_config` falls back to `vec![DEFAULT_MINIMAL_PURGE]`, and
  `WipeTower::effective_purge_volume`'s `.max(self.minimal_purge_for(to_tool))` raises both `8.0` and
  `7.0` to `15.0`, which emits 31 rows for each under the corrected math. `cargo test -p wipe-tower --test finalization_live_tdd -- purge_row_count_matches_canonical_get_wipe_depth_rounding 2>&1 | tee target/test-output.log`
- **AC-4** The bed footprint validates the emitted depth, not the row count: `bed_bounds_tdd`'s
  `deep_tower_overrunning_far_bed_edge_is_rejected` fixture at `prime_volume = 400.0`,
  `line_width = 0.42`, `prime_tower_width = 60.0` on the 220 × 200 mm `bed_220x200()` polygon at
  `wipe_tower_y = 172.972` returns a fatal `ModuleError` whose message contains `206.5` (80 rows ×
  0.42 mm = 33.6 mm deep), and `shallow_tower_near_far_bed_edge_is_accepted` still succeeds at
  `prime_volume = 45.0` (9 rows × 0.42 mm = 3.78 mm deep, far corner 176.752). `cargo test -p wipe-tower --test bed_bounds_tdd -- deep_tower_overrunning_far_bed_edge_is_rejected 2>&1 | tee target/test-output.log`
- **AC-5** `H-WIPE-TOWER` passes 64 routine and 256 extended cases with `generator_version = 2`, and
  its emitted-volume clause is a **closed** window, not a half-open one: for `cross_section > 0` the
  summed `Σ segments len * mean(width) * layer_height * flow_factor` satisfies
  `purge_volume - tol <= emitted <= purge_volume + cross_section + tol` with `tol = 1e-3` mm³ — the
  volume that `rows = floor(purge_volume / cross_section) + 1` rows carry. The upper end is
  *reached* exactly, so a strict `<` on it rejects correct output: an exact-integer quotient lands on
  it (AC-3's `8.0 / 0.5 = 16.0` → 17 rows → `emitted = 8.5 = 8.0 + 0.5`), and so does every
  zero-volume witness — `ScaleMode::ZeroVolume` at any row edge, and `RowEdge::Zero` inside the
  positive scale mode, which sets `units = 0` — because `purge_volume = 0` with `cross_section > 0`
  gives `rows = 1` and emits `cross_section`, again `0 + cross_section` exactly. The lower end is
  approached but never reached, since `floor(q) + 1` rows always exceed `q` rows; it carries `tol`
  only because the oracle sums up to `max_scan_lines` f32 products. The clause is skipped only when
  `cross_section <= 0` (`ScaleMode::ZeroLineWidth` / `ZeroTowerWidth` / `ZeroLayerHeight`), where
  nothing is emitted at all; `ScaleMode::ZeroVolume` must **not** be skipped. The oracle still
  rejects a model that predicts the pre-fix extent: on a witness whose model rows are derived as
  `purge_volume / cross_section` millimetres rather than rows, the emitted-volume clause reports the
  volume as outside `[purge_volume - tol, purge_volume + cross_section + tol]`.
  `cargo xtask test --summary --properties --property H-WIPE-TOWER --tier routine` (the wrapper tees
  to `target/test-output.log`; a plain `cargo test` is not acceptance for a property record)
- **AC-6** `printable_area` has one policy: a `ConfigView` whose `printable_area` is
  `[0.0, 0.0, 100.0, 0.0]` (four values, below the three-vertex minimum) constructs a `WipeTower` and
  `WipeTower::run_finalization` returns `Ok` for a tower at `(10, 10)` inside the module's declared
  250 × 250 mm default bed — the case that fails today because `run_finalization` re-parses and
  returns the "need at least 6" fatal error. `cargo test -p wipe-tower --test bed_bounds_tdd -- unusable_printable_area_uses_the_declared_default_bed 2>&1 | tee target/test-output.log`
- **AC-N1** The fallback bed is the declared default and not a padded box: the same four-value
  `printable_area` with `wipe_tower_x = 200.0`, `wipe_tower_y = 10.0` and `prime_tower_width = 60.0`
  returns a fatal `ModuleError` whose message contains `260`, so containment is still enforced against
  a real polygon after the unification. The x is chosen so the corner iteration discriminates: the
  first corner `(200.000, 10.000)` is inside the 250 × 250 default bed and only the second,
  `(260.000, 10.000)`, is outside, so `260` can only be the tower's right edge measured against the
  polygon — not the configured `tower_x` echoed back. `cargo test -p wipe-tower --test bed_bounds_tdd -- unusable_printable_area_still_rejects_a_tower_off_the_default_bed 2>&1 | tee target/test-output.log`
- **AC-N2** A degenerate cross-section still emits nothing and does not error: `line_width = 0.0`
  (so `cross_section == 0.0`) with one tool change returns `Ok` and inserts zero `WipeTower`
  entities. `cargo test -p wipe-tower --test finalization_live_tdd -- zero_cross_section_emits_no_purge_geometry 2>&1 | tee target/test-output.log`
- **AC-N3** The `filament_minimal_purge_on_wipe_tower` floor still governs the emitted volume after
  the row-count change: with `flush_into_objects = true` and an object extrusion absorbing more than
  `WipeTower::purge_volume_for(0, 1)`, the emitted purge volume is at or above `15.0` and strictly
  below `15.0 + 4.8`, so the tower is neither emptied by flush-into nor over-filled. `cargo test -p wipe-tower --test finalization_live_tdd -- flush_into_objects_floor_survives_the_row_count_fix 2>&1 | tee target/test-output.log`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p wipe-tower 2>&1 | tee target/test-output.log` (all four binaries: `wipe_tower_tdd`,
  `bed_bounds_tdd`, `finalization_live_tdd`, `slicer_module_binding_tdd`)
- `cargo xtask build-guests` then `cargo xtask build-guests --check` (exit 0), then
  `cargo test -p slicer-runtime --test executor -- finalization_live_tdd::live_finalization_dispatch_merges_wipe_tower_entity_pushes 2>&1 | tee target/test-output.log`
  and `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower 2>&1 | tee target/test-output.log`
  (read the log between the two runs — each run overwrites it)
- `cargo xtask test --summary --properties --property H-WIPE-TOWER --tier extended` (the wrapper tees
  to `target/test-output.log` itself; no second tee on `cargo xtask test` lines)
- `cargo xtask check-deviations` then `cargo xtask check-deviations --check`

## Docs impact

- `docs/DEVIATION_LOG.md` `DEV-169` and `DEV-170` — replace the stale routing clause ("into the
  scan-line depth and the prime entity's extruded length" / "both the purge box's scan-line depth
  and the prime entity's extruded length") in both rows with the single-consumer form (keeping
  `DEV-170`'s semantics untouched), and append a dated status note on `DEV-169` recording this
  packet. The replacement clause must contain the literal phrase `sets the scan-line row count` and
  must say there is no prime entity, so the checks below are falsifiable:
  `rg -q 'sets the scan-line row count' docs/DEVIATION_LOG.md && ! rg -q "prime entity's extruded length" docs/DEVIATION_LOG.md`
- `docs/07_implementation_status.md` — regenerated by `cargo xtask check-deviations`; never hand-edited
  (its Open Deviation Map is a generated view of the log). `cargo xtask check-deviations --check`
- `docs/testing/properties.md` § `H-WIPE-TOWER` — amend Contract (travel + `rows` scan rows, no prime
  pair; `rows = int(purge_volume / cross_section) + 1`, `depth = rows * line_width`; replace the
  sentence that gives a zero purge volume "the zero-length travel and prime pair and no scan rows"
  with the travel pair plus the single floor row `rows = 1` emits), Domain (row-count class replaces
  the strict-`<` boundary mode, which the corrected math makes unreachable), Strategy, Oracle (add the
  emitted-volume clause as a closed window, `purge_volume - tol <= emitted <=
  purge_volume + cross_section + tol`, naming the reachable upper end), Tolerance, and Acceptance; the
  section's own `Registry record` block restates `test-properties.toml` field by field, so its
  `generator_version = 1` → `2` echo lands in the same edit. Re-measure the `Properties (Windows)` wall
  row for this record if it drifts. Scope the checks to this record's section, since the file is large
  and bare phrases recur across 90+ charters:
  `rg -A 90 '^## H-WIPE-TOWER' docs/testing/properties.md | rg -q 'row pitch'` (both halves are
  absent today: that section's Contract bounds the scan loop by `y < y_max` without ever naming a
  row pitch, and the phrase `row pitch` does not occur anywhere in the file) and
  `rg -A 8 '^## H-WIPE-TOWER' docs/testing/properties.md | rg -q 'generator_version = 2'` (the block's
  `generator_version` sits 7 lines under the heading)
- `test-properties.toml` — `H-WIPE-TOWER`'s `generator_version` becomes `2` (generator semantics
  changed); every other key of that record is unchanged. Anchor the check to the record, because four
  other records already carry `generator_version = 2`:
  `rg -A 12 'id = "H-WIPE-TOWER"' test-properties.toml | rg -q 'generator_version = 2'`
- `docs/testing/proptest-rollout-evidence.md` — the §2 "Post-closure flake repair" paragraph and the
  §10.1 disposition cell for `wipe-tower/src/property_tests.rs` describe the repair in the present
  tense ("asserts the strict-`<` flag before the random run", "`wipe_tower_controls` keeps the
  strict-`<` row ladder"). Both sentences become false once Step 6 retires the strict-`<` boundary
  class, so recast them as what was true at `834b46bb` and append a dated note naming this packet and
  the retirement; do not delete the historical record or the archived run indexes.
  `rg -q 'rust-audit-remediation_04' docs/testing/proptest-rollout-evidence.md`
- Not edited: `docs/specs/proptest-openrscad-adoption.md`'s `wipe-tower` charter one-liner (purge
  paths within the declared region, positive flow and length, independent bed containment) stays true
  as stated, because it names no row count and no boundary class.

## Open questions

- `[FWD]` `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` still describes
  `flush_volumes_matrix` as driving "the purge-box depth and prime length in
  `WipeTower::generate_purge_paths`". That file belongs to the orca-gap workstream, not this program.
  Correct the sentence here if that workstream is idle; otherwise record the pointer on `DEV-169` and
  leave the file to its owner.
- `[FWD]` The rectangular-versus-rounded cross-section convention (Design notes) is emitter-wide and
  predates this packet. Decide whether to file it as its own `docs/DEVIATION_LOG.md` row during this
  packet or to leave it for a by-object-emission follow-up; either way the tower must not import
  canonical's `volume_to_length` term.

## Deviations

- **D-1 (planning preflight; packet docs only, no scope change):** `implementation-plan.md` Step 2
  located the three-part-burst doc comment and its retract paragraph on `WipeTower::generate_purge_paths`.
  Re-checked against the live tree: that doc comment sits at
  `modules/core-modules/wipe-tower/src/lib.rs:421-443` attached to `absorbed_flush_volume` (its `fn` at
  :444); `generate_purge_paths` (:487) carries no doc comment and enumerates the three parts as inline
  body comments. The plan wording was corrected to name the actual location. The substance is unchanged
  and was re-verified: the retract paragraph's citation of the nonexistent
  `crates/slicer-runtime/src/gcode_emit.rs` is real (:428-433) and is repointed to
  `crates/slicer-gcode/src/emit.rs` (`emit_instance`, via `retract_length_for_tool`) in the same pass,
  together with a second stale bare `gcode_emit.rs` mention in `emits_prime_tower_role_marker`'s doc
  comment (:1015) that the plan did not previously name.
- **D-2 (planning preflight; ledger fact re-derived, no scope change):** the `Depends on` section froze
  packet 01's status as `draft`. Re-derived at planning time:
  `rust-audit-remediation_01_ci-gate-fail-closed` is `implemented` (remediation-plan ledger row 1,
  commit `a55a98138b21681c35441ae7726d8201e6b84e7a`), so the dependency is satisfied and this packet is
  not blocked. The label was updated in place.
- **Preflight re-validation record (no fix needed):** both M2 self-validated census rows were re-read
  against the live module source before locking acceptance criteria — `MR-001` (`generate_purge_paths`'s
  `purge_depth = purge_volume / cross_section` used as a millimetre extent, then divided by `line_width`
  a second time, plus the full-budget prime entity) and `MR-010` (`from_config`'s `raw.len() >= 6`
  pre-guard fallback versus `run_finalization`'s propagating re-parse of the same key) — both CONFIRMED
  exactly as described. Every cited symbol, file, test binary (`wipe_tower_tdd`, `bed_bounds_tdd`,
  `finalization_live_tdd`, `slicer_module_binding_tdd`; the `slicer-runtime` `executor` and `contract`
  buckets, with `finalization_live_tdd` and `integrated_parity_wipe_tower_tdd` registered in their
  `main.rs`) and prerequisite resolves; every AC is drivable by its named test binary or property lane;
  negative cases exist for both enforcement changes (AC-N1 off-default-bed rejection, AC-4's
  load-bearing rejection fixture with a prove-it-fails-again done-when, AC-N2 zero cross-section). All
  derived numbers in the ACs and plan (row counts, depths, error-message substrings, flush-into count
  moves, the property ladder, the benchy before/after volumes) were re-derived arithmetically and match.
  The orca-gap 54/60 history checks gate packets 14 and 18, not this packet; for the record both are
  present in history (`git log --all --grep='packet 54'` -> `b3e95d8d`; `--grep='packet 60'` ->
  `0a5641b0`).
- **D-3 (landing remediation; pre-existing ledger defect, no packet scope change):** the first
  landing attempt stopped at Step 7 because `cargo xtask check-deviations --check` exited 2 on
  duplicate `DEV-209`. History showed wayfinder-179 claimed that ID first; the later organic-tree
  row was renumbered to `DEV-211` in cleanup commit `47420cd8`, with its packet reference and
  generated doc 07 updated by `cargo xtask check-deviations`. The seven packet checkpoints were
  replayed onto that clean base; original tip `50841c67` is preserved at tag
  `rust-audit-p04-pre-landing-20261217`. `cargo xtask check-deviations --check` now exits 0. Packet
  16's draft `DEV-211` placeholder is not yet filed; its implementation plan explicitly re-derives the
  ID at filing and renumbers the placeholder if another packet claimed it first. No acceptance
  criterion, test, or generated file was weakened or hand-edited.
