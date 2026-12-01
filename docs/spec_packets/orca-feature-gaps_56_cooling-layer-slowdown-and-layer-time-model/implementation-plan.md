# Implementation Plan: cooling-layer-slowdown-and-layer-time-model

Ordering: Step 1 (view seam) must land before Steps 2–4, which consume the new accessors. Steps 2 and 3 are pure guest logic over `LayerCollectionView` and are developed test-first in `layer_slowdown_parity_tdd.rs`: write the hand-derived test red, then implement. Step 4 is the only step that changes default output.

**Canonical functions to read before coding (Authoring Rule 8).**

- Oracle: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`. Read it with shell `sed`/`grep`; the `read` tool refuses sibling worktrees.
- `src/libslic3r/GCode/CoolingBuffer.cpp`:
  - `process_layer`, `parse_layer_gcode`, `calculate_layer_slowdown`, `extruder_range_slow_down_non_proportional`, `new_feedrate_to_reach_time_stretch`;
  - `CoolingLine::adjustable` (both overloads);
  - `PerExtruderAdjustments` (all members);
  - `apply_layer_cooldown`, for the `layer_time` parameter and the `F` rewrite only.
- `src/libslic3r/GCode.cpp` `GCode::_extrude` (cooling markers) and `src/libslic3r/ExtrusionEntity.hpp` `is_external_perimeter`.
- `src/libslic3r/PrintConfig.cpp`: the four key declarations.
- Cite by file and function only, never by line number.

## Rule 9 follow-ups

These deferrals are filed. Re-derive each status at closure; do not quote a number that is not on disk.

1. [191 — Retract `F` emission units](../../specs/orca-feature-gap/issues/191-fix-retract-unretract-feedrate-units.md). `retraction_speed` is declared in mm/s (`path-optimization-default.toml`, default 30). `DefaultGCodeSerializer` writes `TravelRetract.speed` verbatim as `F` (`G1 E-… F30`, meaning mm/min), whereas canonical writes `retraction_speed × 60`. The `TravelMove.f` doc likewise says mm/s while the emitter writes it verbatim. This packet's time model uses mm/s (canonical arithmetic) and does not change emission.
2. [192 — Slowdown factor clamp and `F` rounding](../../specs/orca-feature-gap/issues/192-relax-cooling-slowdown-factor-clamp-and-f-rounding.md) (spec divergence 1). Choose between an absolute-feedrate mutation carrier and a relaxed clamp for cooling slowdown, and adopt canonical `int(floor(60·f + 0.5))` for slowed lines.
3. [193 — Support-layer flush accumulation](../../specs/orca-feature-gap/issues/193-accumulate-cooling-support-layer-flush.md) (spec divergence 2). Canonical `process_layer` slows the buffered support layers together with the next object layer.
4. [194 — Finalization order and pre-emission state](../../specs/orca-feature-gap/issues/194-count-skirt-brim-wipe-tower-and-reconciled-travel-in-layer-time.md) (spec divergence 3). Skirt-brim has no ordering edge and currently sorts after part-cooling; wipe-tower requires part-cooling. `reconcile_finalization_travel` runs after finalization. Emitter simplification shortens polylines.
5. [195 — `dont_slow_down_outer_wall` overhang-perimeter mapping](../../specs/orca-feature-gap/issues/195-dont-slow-down-outer-wall-overhang-perimeter-mapping.md) (spec divergence 6). Canonical `is_external_perimeter` is `erExternalPerimeter` only; the port's `OuterWall` exclusion also excludes classifier-profiled overhang walls.

Owned by existing tickets: per-filament vectors and the zero-base-speed automatic volumetric roles → ticket 171 (ADR-0075); `slow_down_layers` → packet `orca-feature-gaps_37_slow-down-layers-initial-layer-speed`; packet 01's superseded AC-10/AC-11 → Phase 2 tickets 158/160.

## Step 1: Expose travel, retract, speed-profile and annotation data on the finalization view

- **Objective:** give finalization guests read-only access to the `LayerCollectionIR` fields the time model needs. Today `LayerCollectionViewData::from_ir_shared` drops them.
- **Surface:**
  - `crates/slicer-schema/wit/deps/finalization-layer-finalization/finalization-layer-finalization.wit`:
    - bump the package header minor version (1.1.0 → 1.2.0);
    - add the records and accessors under New contract.
    - Keep the records local to the package; the file's header comment explains why the finalization world avoids cross-package `with:` aliases.
  - `crates/slicer-schema/src/lib.rs`: the finalization entry's `wit_package` string, and the in-file assertions that pin `slicer:finalization-layer-finalization@1.1.0` and `…/layer-finalization@1.1.0#run`.
  - `crates/slicer-wasm-host/src/host.rs`:
    - `LayerCollectionViewData` gains `travel_moves: Vec<slicer_ir::TravelMove>`, `retracts: Vec<slicer_ir::TravelRetract>`, `speed_profiles: Vec<slicer_ir::EntitySpeedProfile>` and `annotations: Vec<slicer_ir::LayerAnnotation>`, cloned from the IR in `from_ir_shared`.
    - The `fm::HostLayerCollectionView` impl gains `travel_moves`, `retracts`, `speed_profiles` and `annotations`. Each pushes `"LayerCollectionIR"` onto `runtime_reads`, like the existing accessors.
    - Map `RetractMode` to the local enum.
  - `crates/slicer-sdk/src/traits.rs` `LayerCollectionView`:
    - add the same four fields with accessors `travel_moves()`, `retracts()`, `speed_profiles()` and `annotations()`, plus `speed_profile_for(entity_id: u64) -> Option<&[f32]>`;
    - `new(ir)` fills them from the IR;
    - add a builder `with_motion_data(self, travel_moves, retracts, speed_profiles, annotations) -> Self`, so the `new_lazy` signature and its call sites stay unchanged;
    - update the hand-written `Debug` and `Clone` impls.
  - `crates/slicer-macros/src/lib.rs` finalization shim (the `LayerCollectionView::new_lazy` construction): read the four WIT accessors eagerly, convert them to IR types, and chain `.with_motion_data(...)`.
  - The native path `crates/slicer-wasm-host/src/marshal/native.rs` (`.map(LayerCollectionView::new)`) needs no change because `new(ir)` covers it. Confirm this with the AC-14 SDK test.
- **New contract:**

  ```wit
  record travel-move-view { entity-id: u64, x: option<f32>, y: option<f32>, z: option<f32>, f: option<f32> }
  enum retract-mode-view { gcode, firmware }
  record travel-retract-view { after-entity-index: u32, length: f32, speed: f32, is-unretract: bool, mode: retract-mode-view }
  record entity-speed-profile-view { entity-id: u64, factors: list<f32> }
  // added to resource layer-collection-view:
  travel-moves:   func() -> list<travel-move-view>;
  retracts:       func() -> list<travel-retract-view>;
  speed-profiles: func() -> list<entity-speed-profile-view>;
  annotations:    func() -> list<annotation-view>;   // reuses the existing record
  ```

- **Fallout:**
  - `LayerCollectionViewData` already has 6 named fields (above the `check-literals` watch threshold); the four new fields keep it there. Any test literal needs `..` or an `// exhaustive:` waiver; production `from_ir_shared` stays exhaustive.
  - Contract tests: `modules/core-modules/part-cooling/tests/slicer_module_binding_tdd.rs` pins `slicer:finalization-layer-finalization/layer-finalization@1.1.0#run` twice and must be updated to 1.2.0. `crates/slicer-schema/src/lib.rs` pins the package string and the `…@1.1.0#run` assertion; update those. `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` pins package names and WIT paths, not the version literal; confirm it still passes without a version edit.
  - `docs/03_wit_and_manifest.md` names the package version on its WIT tree line and in the history paragraph; both edits land in Step 5. `crates/slicer-schema/wit/README.md` carries a stale finalization `@1.0.0` line; update it in Step 5.
  - Every guest built against the finalization world must be rebuilt: `cargo xtask build-guests --force`.
- **Tests:**
  - New `crates/slicer-wasm-host/tests/contract/finalization_view_motion_data_tdd.rs`, registered with a `mod` line in `crates/slicer-wasm-host/tests/contract/main.rs`. It builds an IR with two travels, a Gcode and a Firmware retract, one profile and one raw annotation, and asserts field-for-field equality through `LayerCollectionViewData::from_ir` and the accessor impls.
  - Add `view_exposes_motion_data` to `crates/slicer-sdk/tests/finalization_module_tdd.rs` for `LayerCollectionView::new` and `with_motion_data`.
- **Verify:**
  - `cargo test -p slicer-wasm-host --test contract -- finalization_view_motion_data 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-sdk --test finalization_module_tdd -- view_exposes_motion_data`
  - `cargo test -p slicer-schema`
  - `cargo test -p part-cooling --test slicer_module_binding_tdd`
  - `cargo test -p slicer-runtime --test contract -- wit_drift`
  - `cargo xtask build-guests --force`, then `cargo xtask build-guests --check` (exit 0)
- **Done when:** AC-14 and AC-15 pass, `cargo check --workspace --all-targets` is green, and every guest is fresh.

## Step 2: Canonical line-time model in part-cooling

- **Objective:** add a port of `parse_layer_gcode` that produces timed units. The fan keeps using the old extrusion-only `estimate_layer_time`; Step 4 switches it.
- **Surface:** `modules/core-modules/part-cooling/src/lib.rs`.
  - Add a `#[doc(hidden)] pub struct LayerTimeSegment { pub entity_index: usize, pub point_index: usize, pub length: f32, pub original_feedrate: f32, pub feedrate: f32, pub time: f32, pub time_max: f32, pub adjustable: bool, pub slowed: bool }`. `point_index` is the segment's end point; `usize::MAX` marks non-entity moves. `original_feedrate` is the pre-solver mm/s (the solver overwrites `feedrate`). It is a public DTO so the test can assert on module output without reimplementing the model; keep the solver's internal helpers private.
  - Add `fn time_layer(&self, view: &LayerCollectionView) -> Vec<LayerTimeSegment>`, implementing the spec's time-model bullets in emitter order:
    - entity entry move, then entity segments;
    - after each entity: non-unretract retracts, z-hop up, travels, z-hop down, unretracts;
    - `G4` from `Raw` annotations anchored at the entity index.
  - Mirror `DefaultGCodeEmitter::emit_gcode`'s ordering for the after-entity moves; read it in `crates/slicer-gcode/src/emit.rs` before coding.
  - Effective factor: `view.speed_profile_for(id).and_then(|p| p.get(i))`, falling back to `path.speed_factor`, then `clamp(0.05, 5.0)`.
  - Pre-first-extrusion: zero `time` and `time_max` for every unit before the first extruding segment.
  - `time_max` and `adjustable` follow `CoolingLine::adjustable`: `TYPE_ADJUSTABLE` and `time < time_max`.
  - Add `slow_down_for_layer_cooling: bool`, `dont_slow_down_outer_wall: bool` and `slow_down_min_speed: f32`, read with `require_bool` / `require_bool` / `require_float`. Step 2 consumes the last two (adjustability and `time_max`); Step 3 consumes the flag (skip the solver when false) and the other two.
  - The manifest key lands in this step so that `from_config` stays fail-closed; see Step 5 for its other manifest edits.
  - Leave `estimate_layer_time` untouched in this step; the fan still uses the old extrusion-only sum. Step 4 deletes it.
- **Config fallout (must land in this step):** the three fail-closed reads make every existing fixture incomplete. Add `slow_down_for_layer_cooling` (seed `false` here so the fan-isolating tests keep their current layer time; Step 4 flips it to canonical `true`), `slow_down_min_speed = 10.0` and `dont_slow_down_outer_wall = false` to `modules/core-modules/part-cooling/tests/part_cooling_tdd.rs::seeded_config` and to the `ConfigView` map in `crates/slicer-runtime/tests/contract/integrated_parity_part_cooling_tdd.rs`.
- **Tests** in the new `modules/core-modules/part-cooling/tests/layer_slowdown_parity_tdd.rs` (an auto-discovered integration test; it carries the porting header comment citing `CoolingBuffer.cpp`). Expose `time_layer` results through a `#[doc(hidden)] pub fn layer_time_breakdown` on `PartCooling` so tests assert on module output rather than on a reimplementation.
  - AC-7 `pre_first_extrusion_time_is_zero`.
  - AC-8 `travel_retract_zhop_wipe_counted`.
  - AC-10 `g4_dwell_s_counts_p_only_zero`.
  - AC-N2 `rejects_wrong_key_types`.
  - Each AC asserts hand-derived seconds, and each includes a negative control (for example, the same fixture without the travel or retract).
- **Verify:** `cargo test -p part-cooling --test layer_slowdown_parity_tdd 2>&1 | tee target/test-output.log`; `cargo test -p part-cooling --test part_cooling_tdd`; `cargo test -p slicer-runtime --test contract -- integrated_parity_part_cooling`
- **Done when:** the four new tests pass, and `part_cooling_tdd.rs` plus the integrated-parity config are green with only the three added config keys — the fan still uses the old extrusion-only sum.

## Step 3: Slowdown solver and composed mutations

- **Objective:** port the slowdown algorithm over `LayerTimeSegment`, and emit `SetPointSpeedFactors` for slowed entities.
- **Surface:** `modules/core-modules/part-cooling/src/lib.rs`.
  - Add `fn calculate_layer_slowdown(&self, units: &mut [LayerTimeSegment]) -> f32`, returning the stretched total. It ports the canonical functions named in the spec's Slowdown note as private helpers with the same names:
    - `sort_lines_by_decreasing_feedrate`, which sorts an index vector without reordering `units`;
    - `time_stretch_when_slowing_down_to_feedrate`, `slow_down_to_feedrate`, `slow_down_proportional`, `slowdown_to_minimum_feedrate`;
    - `new_feedrate_to_reach_time_stretch` (accumulate in `f64`, as canonical's `nomin`/`denom` do; `max_iter = 20`);
    - `extruder_range_slow_down_non_proportional`, collapsed to a single group.
  - Use `f32` everywhere else, as canonical does, with `EPSILON = 1e-4`, `target = slow_down_layer_time * 1.001_f32` and the strict `total > target` skip.
  - Add `fn slowdown_mutations(&self, view, units) -> Vec<(u64, Vec<f32>)>`. It builds the full-length factor vector from the current values (profile or scalar, unclamped as stored). Each slowed index gets `feedrate_new / base_speed_for_role(role)`, where `feedrate_new` is the solver's absolute mm/s for that unit; this is the unambiguous form and does not depend on a clamped `feedrate_old`. Index 0 and unslowed indices keep their current value, and only entities with at least one slowed index are returned. Keep the pre-solver `feedrate` on each unit as `original_feedrate` if the tests need to hand-derive the band trace; the solver may overwrite `feedrate`.
  - In `run_finalization`, for each layer, call `output.modify_entity(layer_index, entity_id, EntityMutation::SetPointSpeedFactors(v))`. Before calling it, verify that `FinalizationOutputBuilder::apply_to` (native) and the host drain of `FinalizationBuilderPush::ModifyEntity` both upsert one profile row per entity. A second upsert would replace the classifier's row, which is the intended result because the vector already composes it.
- **Tests** in `layer_slowdown_parity_tdd.rs`: AC-1, AC-2, AC-3, AC-4, AC-5, AC-6, AC-9, AC-11 and AC-N1. Each test:
  - runs `run_finalization` with a `FinalizationOutputBuilder`;
  - applies it with `apply_to` to a cloned `Vec<LayerCollectionIR>`;
  - asserts the resulting `speed_profiles` rows against hand-derived values, using a relative tolerance of `1e-5`.
  - AC-2 states its arithmetic in the comment: step to 50 mm/s, then `150 / 5.005`.
- **Verify:** `cargo test -p part-cooling --test layer_slowdown_parity_tdd 2>&1 | tee target/test-output.log`
- **Done when:** all slowdown ACs pass. `rg 'calculate_layer_slowdown\s*\(' modules/core-modules/part-cooling/src` shows a call from `run_finalization`, not only from tests (README gotcha 2).

## Step 4: Fan on stretched time, and default-behaviour fallout

- **Objective:** feed the fan curve the post-slowdown total, and bring every stale test to canonical-correct expectations.
- **Surface:** `modules/core-modules/part-cooling/src/lib.rs`:
  - in `run_finalization` and `cooling_decision_for_event`, replace `estimate_layer_time(view)` with: time the layer, run slowdown, then recompute `Σ time` using factors re-clamped to `0.05..5.0` (divergence 1);
  - pass that result to `base_fan_percent` and `overhang_percent`;
  - delete `estimate_layer_time`.
- **Fallout sweep:**
  - `modules/core-modules/part-cooling/tests/part_cooling_tdd.rs`: Step 2 seeded `slow_down_for_layer_cooling = false`; Step 4 flips it to canonical `true` and keeps `slow_down_min_speed = 10.0` / `dont_slow_down_outer_wall = false`. **Every** test whose layer time is below 5 s (including the short `layer_view` entity tests and the `layer_view_long` fan-band tests) must either set `slow_down_for_layer_cooling = false` where it isolates a fan band, or re-derive its expected `S` from the stretched time. The assertions themselves stay unchanged only in the opt-out case; a re-derived value names its formula in a comment. Any test that wants the slowdown on supplies the keys explicitly.
  - `crates/slicer-runtime/tests/contract/integrated_parity_part_cooling_tdd.rs`: the three keys are already present from Step 2; keep the existing parity test at `slow_down_for_layer_cooling = false` or re-derive any fan value that moves because travel now counts or because the layer is slowed. The new AC-16 test passes the flag explicitly for its two runs.
  - Search further with `rg -n 'M106 S|slow_down_|"travel_speed"' crates/slicer-runtime/tests crates/slicer-gcode/tests modules/core-modules/*/tests`. Every `ConfigView` built for `part-cooling` must carry the three new reads; add them to the fixture builder rather than to each test. For each failing e2e or fixture assertion, decide whether the new value is canonical (re-record it, citing the formula) or a regression (fix the code).
  - Never weaken an assertion to recover a self-captured baseline (AGENTS.md §Test Discipline).
- **Tests:**
  - AC-12 `fan_uses_post_slowdown_time` (S252, not S255).
  - AC-16: extend `crates/slicer-runtime/tests/common/parity_invariants.rs::compare_finalization_layer` to compare `LayerCollectionIR.speed_profiles` (entity id + factors, exact), then add `integrated_parity_part_cooling_layer_slowdown` to `integrated_parity_part_cooling_tdd.rs`. It runs the real guest on a short-layer fixture twice: slowdown on must write a profile with at least one factor < 1 for the adjustable entity, slowdown off must write no profile; both native and wasm runs must agree. The test does not emit G-code; the emitter's `profile → resolve_extrusion_feedrate` path already converts the factor to `F`, and AC-12 proves the fan side. The new comparison also runs for the overhang-classifier parity callers; a pre-existing native/wasm profile difference it surfaces must be investigated and fixed or filed, not waived.
  - Before attributing any guest failure, run `cargo xtask build-guests --force`.
- **Verify:**
  - `cargo test -p part-cooling 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract -- integrated_parity_part_cooling`
- **Done when:** AC-12 and AC-16 pass, `part_cooling_tdd.rs` is green with the explicit opt-outs and re-derived values named in comments, and every re-recorded value names its formula.

## Step 5: Manifest, docs, config reference

- **Surface:**
  - `modules/core-modules/part-cooling/part-cooling.toml`:
    - add `[config.schema.dont_slow_down_outer_wall]` (`type = "bool"`, `default = false`, `display = "Don't Slow Down Outer Walls"`, `group = "Cooling"`) if Step 2 has not already added it;
    - add `max = 1000.0` to `slow_down_layer_time`;
    - leave `slow_down_min_speed` (min 0) and `slow_down_for_layer_cooling` (bool true) as they are;
    - set `[ir-access] writes = ["LayerCollectionIR.annotations", "LayerCollectionIR.speed_profiles"]`;
    - declare no other new key.
  - Scheduler consequence: `pnp_cli dag stage PostPass::LayerFinalization --module-dir modules/core-modules` must still show `overhang-classifier-default → part-cooling` with no edge back. The only new diagnostic allowed is a `DeadWrite` warning for `LayerCollectionIR.speed_profiles`, matching the existing one for `.annotations`. If validation raises a `WriteConflict` or a cycle, stop and report; do not widen the write to bare `LayerCollectionIR`, which would form a cycle with the classifier. Note that `modify_entity` is not gated by the runtime write audit (`check_finalization_annotation_write` covers `push_annotation` only), so this `writes` entry is for the static DAG and documentation, not a runtime permission.
  - Ordering wording: the DAG has no edge between skirt-brim and part-cooling; skirt-brim currently sorts after part-cooling, and wipe-tower explicitly requires part-cooling. Record the measured order, not an assumed edge.
  - `modules/core-modules/part-cooling/tests/cooling_config_schema_tdd.rs`: extend `bool_keys_declared_with_defaults` and `float_keys_declared_with_defaults` (AC-13), and add an assertion on the `writes` list.
  - Docs, per the spec's Docs impact: `docs/03_wit_and_manifest.md` (tree line, history paragraph), `crates/slicer-schema/wit/README.md` (finalization tree line), `docs/02_ir_schemas.md` § IR 10, and `cargo xtask gen-config-docs` for `docs/15_config_keys_reference.md`.
- **Verify:**
  - `cargo test -p part-cooling --test cooling_config_schema_tdd`
  - `cargo xtask gen-config-docs`, then confirm with `git diff docs/15_config_keys_reference.md`
  - The five Docs-impact `rg -q` checks across the four doc items (docs/03 tree line + history, WIT README, docs/02 IR 10, docs/15).
- **Done when:** AC-13 passes, the DAG output is as described, and the docs greps succeed.

## Step 6: Closure differential and full gates

- **Rule 8 live differential.**
  - Binary: the installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, with `--slice 0` and presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Orca accepts the overrides as dynamic flags (`--slow-down-layer-time 5`, `--dont-slow-down-outer-wall=1`, booleans as `=`).
  - Port: `pnp_cli slice --model <model> --module-dir modules/core-modules --config <overrides.json>`. The port has no dynamic `--key` flags on `slice`; write a JSON object with the snake_case keys (`{"slow_down_layer_time": 5, "slow_down_min_speed": 10, "dont_slow_down_outer_wall": true}`) and pass it with `--config`. Keep the same values as the Orca case.
  - Models: synthetic short-layer models, namely a 10 mm × 10 mm × 5 mm cube, a 20 mm cylinder with r = 3, and a cube pair separated by 60 mm (travel-heavy).
  - Cases, each at a non-default value (the JSON uses the snake_case key; the Orca flag is shown in parentheses):
    1. `slow_down_layer_time = 5`, `slow_down_min_speed = 10` (`--slow-down-layer-time 5 --slow-down-min-speed 10`, non-proportional);
    2. `slow_down_min_speed = 0` (`--slow-down-min-speed 0`, proportional);
    3. `slow_down_min_speed = 40` (`--slow-down-min-speed 40`, floor reached);
    4. `dont_slow_down_outer_wall = true` (`--dont-slow-down-outer-wall=1`);
    5. `slow_down_for_layer_cooling = false` (`--slow-down-for-layer-cooling=0`);
    6. a layer timed at the target (`×1.001` boundary), using `slow_down_layer_time` tuned to the measured layer time;
    7. the travel-heavy pair;
    8. retracts enabled (expect a difference until [191](../../specs/orca-feature-gap/issues/191-fix-retract-unretract-feedrate-units.md) lands, and record it);
    9. wipe enabled in Orca (the port has no wipe entities, so this is a documented absence);
    10. fan change from the stretched time (`--fan-cooling-layer-time 60`).
  - Compare per-layer `F` on slowed extrusion lines and the per-layer `M106 S`.
  - Paste a per-case port-vs-Orca table, with the command, versions and models, into the packet's closure record. Every mismatch is either explained by a recorded divergence (1–6) or fixed.
  - No Orca output is committed.
- **Gates:**
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-fmt`
  - `cargo xtask check-test-quality --report`, fixing or waiving findings in touched tests
  - `cargo xtask build-guests --check` (exit 0)
  - every Verify command above
- **Done when:** every gate is green, the differential table is in the closure record, and the five Rule 9 follow-up tickets are filed and named in the closure record.
