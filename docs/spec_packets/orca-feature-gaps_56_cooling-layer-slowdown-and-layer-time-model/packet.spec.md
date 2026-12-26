---
packet: orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model
status: implemented
---

# Cooling layer slowdown and the canonical layer-time model

## Goal

`com.core.part-cooling` computes each layer's time with canonical `CoolingBuffer::parse_layer_gcode` arithmetic, slows short layers with canonical `calculate_layer_slowdown` through composed per-point speed factors, and drives the existing fan curve from the post-slowdown layer time.

## Why

Canonical `GCode/CoolingBuffer.cpp::process_layer` parses the layer into timed lines, calls `calculate_layer_slowdown`, and passes the **post-slowdown** total (`elapsed_time_total0`) to `apply_layer_cooldown`. The port does none of this. `estimate_layer_time` (`modules/core-modules/part-cooling/src/lib.rs`) sums extrusion length ÷ role speed and ignores travel, retracts and z-hops. It also has no slowdown, so `slow_down_for_layer_cooling` and `slow_down_min_speed` are declared but never read: they are the map's ticketed Rule 1 exception, owned by ticket 180. Ticket 161 fixed the fan curve and reopened this gap. Ticket 180 asks for it as a packet because it needs a new view seam (the finalization view does not carry travel, retract or speed-profile data) and more than one session.

This packet makes two corrections to ticket 180's Required scope:

- **`slow_down_layers` is out of scope.** Its only canonical read is in the `m_config.slow_down_layers > 1` layer-blend arms of `GCode::_extrude` (`GCode.cpp`). `CoolingBuffer` never reads it. Draft packet `orca-feature-gaps_37_slow-down-layers-initial-layer-speed` already owns it.
- **No acceleration term.** Ticket 180 asked for "whatever acceleration treatment canonical's estimator applies". There is none: `parse_layer_gcode` computes `line.time = line.length / line.feedrate` with the modal `F` in mm/s, and nothing else enters the time. This packet ports exactly that.

Overlap with draft packet `orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys` (legacy 253). Its AC-10 (slowdown via `EntityMutation::SetSpeedFactor`) and AC-11 (`dont_slow_down_outer_wall`) are superseded in substance here. `SetSpeedFactor` cannot work as AC-10 intends: it is a no-op on entities that already carry a per-point profile (ADR-0052). Packet 01 is a pre-2026-11 draft queued for Phase 2 re-alignment (tickets 158/160) and must not be activated as written. Phase 2 splits it across this packet, sibling ticket 181 / packet 57 (fan-decision family and FanMover) and the machine-gcode-emit slice. This packet does not edit packet 01.

## Scope

- In:
  - Canonical per-move layer-time model inside `part-cooling`.
  - The slowdown solver and the composed `SetPointSpeedFactors` mutations.
  - The fan curve fed by the stretched layer time.
  - An additive finalization-view extension exposing travel moves, retracts, per-point speed profiles and layer annotations, with its WIT, SDK, host and macro marshalling.
  - New key `dont_slow_down_outer_wall`, and the canonical `max = 1000` on `slow_down_layer_time`.
  - The part-cooling manifest write path for speed profiles.
  - Re-recording the default-behaviour tests this change makes stale.
- Out:
  - `slow_down_layers` (packet 37).
  - The fan-decision family: per-role fan overrides, `additional_cooling_fan_speed`, overhang-wall fan, FanMover (ticket 181 / packet 57).
  - Per-filament vector semantics for the four keys (ADR-0075, ticket 171).
  - Fixing the retract `F` emission units ([191](../../specs/orca-feature-gap/issues/191-fix-retract-unretract-feedrate-units.md), see the plan's Rule 9 follow-ups).
  - Any acceleration or jerk model, because canonical has none.

## Depends on

None. Sibling ticket 181 / packet 57 is blocked by this packet and consumes its layer-time model. Ticket 171 (ADR-0075) later replaces the scalar-global reads with per-tool vectors.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

| Key | Canonical consumer | Behaviour | Canonical type / default / bounds | Disposition |
|---|---|---|---|---|
| `slow_down_for_layer_cooling` | `CoolingBuffer.cpp::parse_layer_gcode` → `PerExtruderAdjustments::cooling_slow_down_enabled`, read by `calculate_layer_slowdown` | When false, the extruder's time goes into `elapsed_time_total0` and no line is slowed | `coBools`, `true` | Becomes live (removes the ticket-180 Rule 1 exception) |
| `slow_down_min_speed` | `parse_layer_gcode` (`time_max`), `extruder_range_slow_down_non_proportional` | Sets the slowdown feedrate floor. `0` → `time_max = FLT_MAX` and the proportional arm | `coFloats`, `10` mm/s, `min = 0` | Becomes live |
| `slow_down_layer_time` | `calculate_layer_slowdown` (target × `1.001f`); `apply_layer_cooldown` (fan band) | Slowdown target, plus the fan ceiling threshold the fan already reads | `coFloats`, `5` s, `min = 0`, `max = 1000` | Gains the slowdown role and the `max = 1000` bound |
| `dont_slow_down_outer_wall` | `parse_layer_gcode` (`adjust_external`) | `;_EXTERNAL_PERIMETER` lines never get `TYPE_ADJUSTABLE`; their time counts but cannot stretch | `coBools`, `false` | New, live |

**Seam.** `part-cooling` at `PostPass::LayerFinalization` owns the model, the solver and the mutations (Authoring Rule 4: a decision inside the module that already owns cooling, not a host special case).

- `LayerCollectionView` (`crates/slicer-sdk/src/traits.rs`) gains `travel_moves()`, `retracts()`, `speed_profiles()` and `annotations()`.
- `LayerCollectionViewData::from_ir_shared` (`crates/slicer-wasm-host/src/host.rs`) stops dropping those `LayerCollectionIR` fields.
- WIT `slicer:finalization-layer-finalization` gets an additive minor bump from `@1.1.0`, adding local view records and four `layer-collection-view` accessors (plan Step 1).
- **Rejected alternative:** a host-precomputed "non-adjustable time" scalar on the view. It moves a canonical decision (which moves count, the pre-first-extrusion rule, wipe and outer-wall exclusion) into the host. It also loses per-move attribution and cannot be tested through the module's own view.

**Module order (settled).** `pnp_cli dag stage PostPass::LayerFinalization` shows an `ir_write_read: LayerCollectionIR` edge from `com.core.overhang-classifier-default` to `com.core.part-cooling`. The classifier's `SetPointSpeedFactors` profiles therefore exist when part-cooling runs, and part-cooling must compose with them.

The manifest adds `writes` entry `LayerCollectionIR.speed_profiles`. Write conflicts and edges use exact path strings (`shared_paths` and `build_global_dag` in `crates/slicer-scheduler`), and no module reads that string, so:

- no edge forms from part-cooling back to the classifier (no cycle);
- the classifier's bare `LayerCollectionIR` write does not conflict;
- the scheduler records a `DeadWrite` warning, as it already does for `LayerCollectionIR.annotations`.

Skirt-brim has no ordering edge relative to part-cooling and currently sorts after it; wipe-tower explicitly requires part-cooling. Their entities are therefore absent from this timing pass. That is a recorded divergence, listed below.

**Time model** (port of `parse_layer_gcode`). It walks the layer in emission order, mirroring `DefaultGCodeEmitter::emit_gcode` (`crates/slicer-gcode/src/emit.rs`), and tracks the toolhead position. The model starts each layer at `(0, 0, 0)`; the first entity's entry move is zeroed by the pre-first-extrusion rule, so the start point cannot affect the result.

- **Feedrates.** Segment `i-1 → i` of an entity runs at `base(role) × factor[i]`, where `factor[i]` is the per-point profile value if a profile exists, otherwise `path.speed_factor`. This is the emitter rule from ADR-0052: a profile replaces the scalar. The factor is clamped to `0.05..5.0`, as in `feedrate_from_base_mm_per_s`. `base` is the existing guest table (`base_speed_for_role`).
- **Segment time.** `length = √(dx²+dy²+dz²)`, `time = length / feedrate`, in mm and mm/s.
- **Entity entry move.** The move from the tracked position to point 0 has no `E` and runs at `base(role) × factor[0]`. It is non-adjustable: canonical travels sit outside `_EXTRUDE_SET_SPEED` blocks.
- **Moves after each entity**, in emitter order:
  - retract, `|length| / speed`, with `TravelRetract.speed` in mm/s;
  - z-hop up, `hop_height / travel_speed`;
  - travel, a 2D Euclidean distance at `TravelMove.f` (mm/s) or `travel_speed`;
  - z-hop down.
  
  All of these are non-adjustable. `RetractMode::Firmware` costs 0, because canonical parses only `G0`/`G1`/`G2`/`G3`, never `G10`/`G11`.
- **Dwell.** `G4` comes from `LayerAnnotationKind::Raw` lines, parsed as canonical does: `S<seconds>` counts. A P-only line costs 0, because in canonical `pos_S = npos` passes the `pos_S > 0` test and `atof(c_str() + npos + 1)` reads the start of the line. Unretracts count like retracts.
- **Pre-first-extrusion rule.** Every move before the layer's first extruding segment has `time = time_max = 0` (canonical `layer_had_extrusion`).
- **Adjustable units.** Extruding segments of every role except `ExtrusionRole::Custom("Travel"|"travel"|"Wipe")` are adjustable. With `dont_slow_down_outer_wall` set, `ExtrusionRole::OuterWall` segments are non-adjustable. A segment is adjustable only while `time < time_max`, where `time_max = (min == 0) ? ∞ : max(time, length / min)`.
- **Unit splitting.** The unit of slowdown is one segment. Canonical's unit is an `_EXTRUDE_SET_SPEED` block, which is one run of constant `F`; `GCode::_extrude` starts a new block at each speed change of a variable-speed path. Every operation of the solver is additive over same-feedrate pieces (`slow_down_to_feedrate`, `slow_down_proportional` with `time_max ∝ length`, and the sums in `new_feedrate_to_reach_time_stretch`), so splitting a block into segments gives identical results.
- **No acceleration or jerk term.** Canonical has none, and this packet must not add one.

**Slowdown** (port of `calculate_layer_slowdown`, `extruder_range_slow_down_non_proportional`, `new_feedrate_to_reach_time_stretch` with a 20-iteration cap, `PerExtruderAdjustments::{slow_down_to_feedrate, slow_down_proportional, slowdown_to_minimum_feedrate, sort_lines_by_decreasing_feedrate, time_stretch_when_slowing_down_to_feedrate}`, and `EPSILON = 1e-4`).

- **Target and trigger.** `target = slow_down_layer_time × 1.001`. Slowdown runs only when `total ≤ target`; canonical's skip test is the strict `total > target`.
- **Arm choice.** If `max_time > target`, the non-proportional solver runs. Otherwise every adjustable unit goes to `time_max`.
- **Zero minimum speed.** `slow_down_min_speed == 0` takes the proportional arm `rate = (t_adj + stretch) / t_adj`.
- **One group.** The config is scalar-global, so canonical's per-extruder grouping (sorted by `slow_down_layer_time`, then by `slow_down_min_speed`) collapses to one group over all of the layer's units. Ticket 171 restores the multi-group form.
- **Return value.** The solver returns the stretched total (`elapsed_time_total0`). When slowdown is disabled, it returns the unstretched total.

**Mutation carrier.** For each entity with at least one slowed segment, the module emits one `EntityMutation::SetPointSpeedFactors` with the full-length vector:

- each slowed segment `i` gets `new[i] = f_new / base(role)`, where `f_new` is the solver's absolute mm/s and `base` is the same role base speed the emitter uses; this is the unambiguous form of `old × f_new / f_old` and does not depend on whether the stored factor was clamped;
- every other index, including `factor[0]` (the entry move), keeps `current[i]`.

`SetSpeedFactor` is not used: a per-point profile replaces the scalar, so `SetSpeedFactor` would be a no-op on classifier-profiled entities. Entities that are not slowed get no mutation.

**Fan.** `base_fan_percent` and `cooling_decision_for_event` take the stretched total. The pass order is: time lines → slowdown → recompute the total from the factors as written (after the clamp) → run the existing fan curve.

**Default behaviour changes.** `slow_down_for_layer_cooling` defaults to `true`, so default G-code changes for every layer under 5 s. Travel now counts toward the fan's layer time. Tests that isolate the fan curve set `slow_down_for_layer_cooling = false` explicitly. Baselines are re-recorded to canonical-correct values, and canonical behaviour is never weakened to keep a self-captured baseline.

**Recorded divergences.** Each item has its rationale and the follow-up ticket that carries it. Plan § Rule 9 follow-ups gives the ticket numbers to file.

1. **Factor clamp.** `feedrate_from_base_mm_per_s` clamps factors to `0.05..5.0`, so slowdown is capped at ×20 below base. A `slow_down_min_speed` below `0.05 × base` cannot be reached through factors. The model recomputes time from the clamped factors, so the fan still sees the emitted time. Canonical also writes slowed `F` as `int(floor(60·f + 0.5))`, while the port emitter rounds to 3 decimals. Carrier: [192](../../specs/orca-feature-gap/issues/192-relax-cooling-slowdown-factor-clamp-and-f-rounding.md).
2. **Flush accumulation.** Canonical `process_layer` buffers support-only layers and flushes them together with the next object layer, so it slows them as one unit. The port finalizes per `LayerCollectionIR`, so each layer is timed alone. Carrier: [193](../../specs/orca-feature-gap/issues/193-accumulate-cooling-support-layer-flush.md).
3. **Pre-emission layer state.** The model runs before three things change the layer: `reconcile_finalization_travel` adds travels (`crates/slicer-runtime/src/postpass.rs`, after finalization), the emitter applies polyline simplification (`simplify_and_prune_indices`), and skirt-brim and wipe-tower add entities later in the stage. Skirt-brim has no ordering edge relative to part-cooling and currently sorts after it; wipe-tower explicitly requires part-cooling. None of those are counted, although canonical counts all of them. Carrier: [194](../../specs/orca-feature-gap/issues/194-count-skirt-brim-wipe-tower-and-reconciled-travel-in-layer-time.md).
4. **Scalar config instead of canonical per-filament `coBools`/`coFloats`.** Carrier: ticket 171 (ADR-0075).
5. **Segment units instead of G-code-line blocks.** These are equivalent for any constant-feedrate run, so nothing is deferred. Zero-base-speed roles (Phase-C automatic volumetric speed) contribute no time and are not adjustable, because the guest cannot read the per-tool `filament_max_volumetric_speed`. Carrier: ticket 171 (`config-view.for-tool`).
6. **Overhang-perimeter role mapping.** Canonical `is_external_perimeter` (`ExtrusionEntity.hpp`) is `role == erExternalPerimeter` only, so `dont_slow_down_outer_wall` does not exclude `erOverhangPerimeter`. This port has no overhang-perimeter role; classifier-profiled overhang walls are `OuterWall`, so the `OuterWall` exclusion also excludes them. Carrier: [195](../../specs/orca-feature-gap/issues/195-dont-slow-down-outer-wall-overhang-perimeter-mapping.md).

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number.

- `src/libslic3r/GCode/CoolingBuffer.cpp` `process_layer`, `parse_layer_gcode`, `calculate_layer_slowdown`, `extruder_range_slow_down_non_proportional`, `new_feedrate_to_reach_time_stretch`, and the `PerExtruderAdjustments` / `CoolingLine::adjustable` members are borrowed exactly. `apply_layer_cooldown`'s `F` rewrite is not borrowed (divergence 1).
- `src/libslic3r/GCode.cpp` `GCode::_extrude` (where `;_EXTRUDE_SET_SPEED` / `;_EXTERNAL_PERIMETER` are placed, and the per-speed-change set-speed lines) and the `;_WIPE` marker on wipe moves. The `slow_down_layers` arms are not borrowed (packet 37).
- `src/libslic3r/PrintConfig.cpp`: declarations of the four keys.

## Acceptance criteria

Unless a criterion says otherwise, tests live in `modules/core-modules/part-cooling/tests/layer_slowdown_parity_tdd.rs`. Run them with `cargo test -p part-cooling --test layer_slowdown_parity_tdd -- <name>`. Expected values are hand-derived from the cited canonical formula, and each test comment names the oracle function.

- **AC-1** Proportional arm (`slow_down_min_speed = 0`).
  - Setup: one 100 mm `InnerWall` entity at 50 mm/s (2 s), target 5 s.
  - Expected: rate = `(2 + 3.005) / 2`, every segment factor scaled by `2 / 5.005`, and stretched total 5.005 s. `-- proportional_arm_min_speed_zero`
- **AC-2** Non-proportional solver.
  - Setup: unit A is 100 mm at 100 mm/s and unit B is 50 mm at 50 mm/s (total 2 s, stretch 3.005). `slow_down_min_speed = 10`.
  - Expected: A first steps down to 50 mm/s. Then `new_feedrate_to_reach_time_stretch` returns `150 / 5.005` mm/s for both units. A's slowed indices become `(150/5.005)/100` and B's `(150/5.005)/50`; unslowed indices keep their current value. `-- non_proportional_solver_two_feedrates`
- **AC-3** `slow_down_min_speed = 20` with a target that cannot be reached.
  - Expected: `slowdown_to_minimum_feedrate` sets every adjustable segment to exactly 20 mm/s. A unit already at 8 mm/s keeps its factor, because `time == time_max` makes it non-adjustable. `-- min_speed_floor_and_slow_units_untouched`
- **AC-4** `slow_down_layer_time = 8` at the `× 1.001` boundary.
  - A layer timed at exactly 8.000 s is slowed, because 8.000 ≤ 8.008.
  - A layer timed at 8.010 s gets no mutation. `-- target_boundary_times_1_001`
- **AC-5** `dont_slow_down_outer_wall = true`.
  - Expected: `OuterWall` factors come out unchanged and the `InnerWall` entity absorbs the whole stretch. Control: the same layer with `false` slows both. `-- outer_wall_exclusion_and_control`
- **AC-6** `slow_down_for_layer_cooling = false`.
  - Expected: a 2 s layer on layer index ≥ 1 (or with `close_fan_the_first_x_layers = 0`) gets no `SetPointSpeedFactors`, and the fan sees 2 s (S255 with `fan_max_speed = 100%`). `-- slowdown_disabled_no_mutation`
- **AC-7** Pre-first-extrusion rule.
  - Fixture A: one entity at z = 0 whose point 0 is at the origin versus the same entity translated by 100 mm along X, with no travel or retract records. The entry move is 0 mm versus 100 mm; every extruding segment length is unchanged. Expected: both layers have the same layer time and the same solver output, because the first entry move is zeroed.
  - Fixture B: two entities at z = 0 with no travel or retract records between them, and the second entity's point 0 not equal to the first entity's last point. Translate the second entity by 100 mm along the vector from the first entity's last point to the second entity's point 0, so its entry move grows by exactly 100 mm and its extruding segments are unchanged. Expected: the new total is the old total plus `100 / (base(role) × factor[0])` s; hand-derive the solver's exact new feedrates from that total and assert them. `-- pre_first_extrusion_time_is_zero`
- **AC-8** Non-adjustable time counts.
  - Each of these adds its hand-derived time and none of them is slowed:
    - a retract and unretract of 0.8 mm at 30 mm/s: 2 × 0.8/30 s;
    - a z-hop of 0.4 mm at `travel_speed = 120`: 2 × 0.4/120 s;
    - a 120 mm travel: 1 s;
    - a `Custom("Wipe")` entity: length / `wipe_speed`.
  - `RetractMode::Firmware` adds 0. `-- travel_retract_zhop_wipe_counted`
- **AC-9** Travel changes the decision.
  - A 2 s extrusion layer plus 4 s of travel is not slowed. Negative control: the same layer without the travel is slowed. `-- travel_heavy_layer_not_slowed`
- **AC-10** Dwell from raw annotations.
  - A `Raw("G4 S2")` annotation adds 2 s. `Raw("G4 P2000")` adds 0, matching canonical's `npos` arm. `-- g4_dwell_s_counts_p_only_zero`
- **AC-11** Composition with an existing per-point profile.
  - Setup: an `OuterWall` entity carries a classifier-style profile `[1, 1, 0.5, 0.5]`.
  - Expected: index 0 is unchanged; every slowed index becomes `f_new / base(role)`, and every unslowed index keeps its current value. With the fixture's two feedrates, hand-derive from the solver trace which indices are slowed (the faster segment enters a lower band before the slower ones, and `slow_down_to_feedrate` only touches units above its limit). The stored profile is replaced, not multiplied.
  - A scalar-only entity with factor 0.8 keeps 0.8 at index 0 and gets `f_new / base` at each slowed index, written through `SetPointSpeedFactors`, never `SetSpeedFactor`. `-- composes_with_existing_profile_and_scalar`
- **AC-12** Fan consumes the stretched time.
  - Setup: a 2 s layer on layer index ≥ 1 (or with `close_fan_the_first_x_layers = 0`), `slow_down_layer_time = 5`, `fan_cooling_layer_time = 60`, fan 20–100 %, stretched to 5.005 s.
  - Expected: the fan lands in the interpolation band, `floor(t·20 + (1−t)·100)` with `t = 0.005/55`, giving 99 % and `M106 S252` (not S255). `-- fan_uses_post_slowdown_time`
- **AC-13** Manifest schema.
  - `dont_slow_down_outer_wall` is declared `type = "bool"`, `default = false`, `group = "Cooling"`.
  - `slow_down_layer_time` gains `max = 1000.0`.
  - `slow_down_min_speed` keeps `min = 0.0` with no max.
  - `slow_down_for_layer_cooling` stays bool `true`.
  - The `writes` list contains `LayerCollectionIR.speed_profiles`.
  - `cargo test -p part-cooling --test cooling_config_schema_tdd`
- **AC-14** View marshalling. `LayerCollectionViewData::from_ir` and the four new WIT accessors return the source IR's travel moves (anchor, x, y, z, f), retracts (anchor, length, speed, is-unretract, mode), speed profiles (entity id, factors) and annotations, with values equal to the IR fixture. `LayerCollectionView::new(ir)` matches on the native path. `cargo test -p slicer-wasm-host --test contract -- finalization_view_motion_data` and `cargo test -p slicer-sdk --test finalization_module_tdd -- view_exposes_motion_data`
- **AC-15** WIT package. The package minor version is bumped from 1.1.0, and `crates/slicer-schema/src/lib.rs`'s `wit_package` and its pinned assertions agree with the `.wit` header. The two `@1.1.0#run` pins in `modules/core-modules/part-cooling/tests/slicer_module_binding_tdd.rs` are updated. `cargo test -p slicer-schema` and `cargo test -p part-cooling --test slicer_module_binding_tdd`
- **AC-16** Guest end-to-end through the real `part-cooling.wasm`. On a short-layer fixture, the real guest writes a per-point speed profile with factors below 1 for the adjustable entity when slowdown is on, and writes no profile for it when `slow_down_for_layer_cooling = false`; the native and wasm runs agree. `compare_finalization_layer` must gain a `speed_profiles` comparison so the assertion sees the mutation; that comparison also runs for the overhang-classifier parity callers, so any pre-existing native/wasm profile difference it surfaces must be investigated, not waived. `cargo test -p slicer-runtime --test contract -- integrated_parity_part_cooling`
- **AC-N1** No mutation when the target is already met. A layer timed at 6 s with target 5 produces zero `SetPointSpeedFactors` in `FinalizationOutputBuilder`, and the fan sees 6 s. `-- no_mutation_when_target_met`
- **AC-N2** Type rejection. `PartCooling::from_config` returns `Err` when `dont_slow_down_outer_wall` is `ConfigValue::String("yes")`, and when `slow_down_min_speed` is a string. `-- rejects_wrong_key_types`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` (AGENTS.md §Test Discipline).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask build-guests --check` (exit 0 required; after the WIT step run `cargo xtask build-guests --force`)
- `cargo test -p part-cooling` (all three existing test binaries plus `layer_slowdown_parity_tdd`)
- `cargo test -p part-cooling --test slicer_module_binding_tdd`
- `cargo test -p slicer-wasm-host --test contract -- finalization_view_motion_data`
- `cargo test -p slicer-sdk --test finalization_module_tdd`
- `cargo test -p slicer-runtime --test contract -- integrated_parity_part_cooling`
- `cargo test -p slicer-runtime --test contract -- wit_drift`
- The Rule 8 live differential table (plan Step 6) is pasted into the closure record.

## Docs impact

- `docs/03_wit_and_manifest.md` § `finalization-layer-finalization/finalization-layer-finalization.wit`: the new view records and accessors, the tree-line package version, and the `(package … 1.0.0 → 1.1.0 added …)` history paragraph appended with the 1.1.0 → 1.2.0 change. Check: `rg -q 'travel-moves: func' docs/03_wit_and_manifest.md` and `rg -q '1\\.2\\.0' docs/03_wit_and_manifest.md`.
- `crates/slicer-schema/wit/README.md`: the finalization tree line still advertises `@1.0.0`; update it to the new package version with the others. Check: `rg -q 'finalization-layer-finalization@1\\.2\\.0' crates/slicer-schema/wit/README.md`.
- `docs/02_ir_schemas.md` § IR 10 — LayerCollectionIR: a note that `travel_moves`, `retracts`, `speed_profiles` and `annotations` are now exposed read-only to finalization guests. No IR schema change. Check: `rg -q 'finalization guests' docs/02_ir_schemas.md`
- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs`. Check: `rg -q 'dont_slow_down_outer_wall' docs/15_config_keys_reference.md`

## Open questions

- None blocking. The `is_external_perimeter` question raised at authoring is resolved: canonical `ExtrusionEntity.hpp` is `role == erExternalPerimeter` only, so overhang perimeters are not excluded. The port's `OuterWall`-only mapping is recorded as divergence 6, carried by [195](../../specs/orca-feature-gap/issues/195-dont-slow-down-outer-wall-overhang-perimeter-mapping.md).
- [FWD] The Rule 9 follow-ups are filed as [191](../../specs/orca-feature-gap/issues/191-fix-retract-unretract-feedrate-units.md), [192](../../specs/orca-feature-gap/issues/192-relax-cooling-slowdown-factor-clamp-and-f-rounding.md), [193](../../specs/orca-feature-gap/issues/193-accumulate-cooling-support-layer-flush.md), [194](../../specs/orca-feature-gap/issues/194-count-skirt-brim-wipe-tower-and-reconciled-travel-in-layer-time.md) and [195](../../specs/orca-feature-gap/issues/195-dont-slow-down-outer-wall-overhang-perimeter-mapping.md); the closure record must cite their statuses.

## Deviations

1. **WIT package minor version is 1.3.0, not 1.2.0 (plan Step 1 / AC-15).**
   The packet's plan assumed the finalization package was still at `@1.1.0`.
   Master commit `d644331d` had already made an additive `1.1.0 → 1.2.0` bump
   (`variant-chain` on the local `region-key`), so this packet's additive view
   seam bumps `1.2.0 → 1.3.0`. The WIT header, `crates/slicer-schema/src/lib.rs`
   `wit_package` + pinned lookups, `modules/core-modules/part-cooling/tests/slicer_module_binding_tdd.rs`,
   `docs/03_wit_and_manifest.md`, `crates/slicer-schema/wit/README.md` and
   `docs/02_ir_schemas.md` all name `1.3.0`; the docs-impact checks therefore
   match `1.3.0` instead of the plan's `1.2.0`.
2. **AC-N2 type rejection cannot reject `String("yes")` or a numeric string.**
   `ConfigView::require_bool` / `require_float` deliberately accept canonical
   CLI wire spellings (`cli_bool_spelling` maps `"yes"`/`"on"`/`"1"` to `true`;
   `get_float` parses numeric strings, ticket 131). Forcing rejection would
   diverge from every other module's `require_*` read. `rejects_wrong_key_types`
   therefore pins genuine type mismatches: `String("maybe")` and `Int(1)` for
   `dont_slow_down_outer_wall`, and `String("fast")` for `slow_down_min_speed`;
   `accepts_canonical_wire_spellings_for_new_keys` pins `String("yes")` and
   `String("10")` being accepted as canonical spellings.
3. **Rule 8 case 7 (travel-heavy pair, 60 mm gap) is a cross-slicer content
   difference, not a cooling-model divergence.** OrcaSlicer's layer 6 parses to
   4.131 s (< target 5.005 s) and is slowed to 4.982 s / F3411 / S252.
   The port's layer 6 parses to 8.267 s (> target) and is correctly not slowed
   (F3600/F6000 unchanged, S242). Cause: the port emitter emits inter-object
   entry moves at the next entity's role base speed (F3600/F6000, 60/100 mm/s),
   which the packet's time model mirrors (`Entity entry move … base(role) ×
   factor[0]`), giving 5.112 s of entry/travel time on that layer; OrcaSlicer
   emits the same inter-object travel at `travel_speed = 120 mm/s` (F7200),
   0.752 s. Each slowdown decision matches the canonical `CoolingBuffer`
   arithmetic over that engine's own emitted G-code; no cooling-solver defect
   was found.

## Closure record

### Implementation summary

- `LayerCollectionIR` motion data is exposed read-only to finalization guests:
  WIT package `slicer:finalization-layer-finalization@1.3.0` adds local
  `travel-move-view`, `retract-mode-view`, `travel-retract-view`,
  `entity-speed-profile-view` records and the four `layer-collection-view`
  accessors; host (`LayerCollectionViewData`, `HostLayerCollectionView`), SDK
  (`LayerCollectionView::{travel_moves,retracts,speed_profiles,annotations,speed_profile_for,with_motion_data}`)
  and the guest macro marshal them (`from_ir_shared` clones; native `new(ir)`
  fills them; WASM glue reads the accessors eagerly).
- `com.core.part-cooling` now ports canonical `parse_layer_gcode` (entry move,
  entity segments with profile/scalar factor clamping, retract/unretract,
  z-hop up/down, 2D travel at `TravelMove.f` or `travel_speed`, raw `G4 S`
  dwells, pre-first-extrusion zeroing, `dont_slow_down_outer_wall`,
  `slow_down_min_speed` `time_max`) into `time_layer`; ports
  `calculate_layer_slowdown` / `extruder_range_slow_down_non_proportional` /
  `new_feedrate_to_reach_time_stretch` / the four `PerExtruderAdjustments`
  helpers with `EPSILON = 1e-4`, target `slow_down_layer_time × 1.001`, strict
  `total > target` skip and a single scalar-global group; emits one
  `EntityMutation::SetPointSpeedFactors` per slowed entity with
  `new[i] = feedrate_new / base(role)` and keeps all other indices; recomputes
  the fan layer time from the written factors re-clamped to `0.05..5.0`;
  feeds both `run_finalization` and `cooling_decision_for_event`. The old
  extrusion-only `estimate_layer_time` is deleted.
- Manifest: `[ir-access].writes = ["LayerCollectionIR.annotations",
  "LayerCollectionIR.speed_profiles"]`; new `dont_slow_down_outer_wall`
  (`bool`, default `false`, Cooling); `slow_down_layer_time` gains
  `max = 1000.0`; `slow_down_min_speed` keeps `min = 0.0` and no max.
- DAG (`pnp_cli dag stage PostPass::LayerFinalization --module-dir modules/core-modules`):
  modules order `overhang-classifier-default → part-cooling → skirt-brim →
  wipe-tower`; serial edges include `overhang-classifier-default → part-cooling`
  (`ir_write_read: LayerCollectionIR`) and `part-cooling → wipe-tower`
  (`explicit_requires`), with no edge back to the classifier and no cycle or
  write conflict for `LayerCollectionIR.speed_profiles`.
- Docs updated: `docs/03_wit_and_manifest.md` (tree line, 1.2.0 → 1.3.0 history,
  records/accessors), `crates/slicer-schema/wit/README.md`,
  `docs/02_ir_schemas.md` (§ IR 10 read-only finalization guest note + package
  version), `docs/15_config_keys_reference.md` regenerated by
  `cargo xtask gen-config-docs`.

### Verification results (closing tree)

- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (0 violations).
- `cargo xtask check-fmt` — exit 0 (71 packages clean).
- `cargo xtask check-test-quality --report` and enforced
  `cargo xtask check-test-quality` — exit 0 (0 findings).
- `cargo xtask gen-config-docs` + `--check` — clean; `docs/15_config_keys_reference.md`
  diff adds `dont_slow_down_outer_wall` and `[0.0, 1000.0]` on `slow_down_layer_time`.
- `cargo xtask build-guests --force` then `cargo xtask build-guests` (1 guest) and
  `cargo xtask build-guests --check` — exit 0.
- `cargo test -p part-cooling` — 15 (`layer_slowdown_parity_tdd`) + 16
  (`part_cooling_tdd`) + 1 (`slicer_module_binding_tdd`) passed, 0 failed;
  `cooling_config_schema_tdd` 6 passed.
- `cargo test -p slicer-wasm-host --test contract -- finalization_view_motion_data`
  — 2 passed.
- `cargo test -p slicer-sdk --test finalization_module_tdd` — 8 passed.
- `cargo test -p slicer-runtime --test contract -- integrated_parity_part_cooling`
  — 2 passed (`integrated_parity_part_cooling`,
  `integrated_parity_part_cooling_layer_slowdown`).
- `cargo test -p slicer-runtime --test contract -- wit_drift` — 24 passed.
- Finalization parity callers with the new `speed_profiles` comparator:
  `integrated_parity_overhang_classifier` (1), `integrated_parity_skirt_brim` (1),
  `integrated_parity_wipe_tower` (1), `parity_invariants_selftest` (35) — all passed.
- `cargo test -p slicer-schema` — all passed (including package-version pins).
- Rule 9 follow-up statuses re-derived at closure: tickets **191, 192, 193,
  194, 195 are all `Status: open`** on disk. Live differential case 8 observed
  both engines emitting retract/unretract `F1800` (master commit `00309d78`
  `fix(gcode): convert retract speed from mm/s to mm/min` is an ancestor); the
  ticket's remaining `TravelMove.f` unit item is not exercised by this packet.

### Rule 8 live differential

- Binary: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code header
  `; generated by OrcaSlicer 2.5.1 on 2026-12-26`.
- Port: `target/debug/pnp_cli.exe` (`pnp_cli 0.1.0`).
- Presets: version-gated `target/orca-vendor` (`BBL.json` `02.08.00.16` ==
  installed `resources/profiles/BBL.opc` `2.8.0.16`): `Bambu Lab X1 Carbon 0.4
  nozzle.json`, `0.20mm Standard @BBL X1C.json`, `Bambu PLA Basic @BBL X1C.json`.
- Models (synthetic ASCII STL, `target/scratch/orca-diff-56/models/`):
  `cube_10x10x5.stl` (10×10×5 mm cube), `cylinder_r3_h20.stl` (r = 3 mm,
  height 20 mm), `cube_pair_gap60.stl` (two 10×10×5 mm cubes, 60 mm edge gap).
- Commands:
  - Orca: `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>"
    --load-filaments "<filament>" --arrange=0 --logfile <dir>\cli.log
    --outputdir <dir> <overrides> <model>`
  - Port: `target/debug/pnp_cli.exe slice --model <model> --module-dir
    modules/core-modules --config <cfg.json> --output <out.gcode>
    --no-progress-events`
- Matched common overrides (both engines): `layer_height=0.2`,
  `initial_layer_print_height=0.2`, `wall_generator=classic`, `wall_loops=2`,
  `sparse_infill_density=20%`, `top_shell_layers=3`, `bottom_shell_layers=3`,
  `outer_wall_speed=60`, `inner_wall_speed=60`, `top_surface_speed=100`,
  `sparse_infill_speed=100`, `internal_solid_infill_speed=100`,
  `bridge_speed=25`, `gap_infill_speed=30`, `travel_speed=120`,
  `skirt_speed=50`, `wipe_speed=96`, `enable_arc_fitting=0`, `skirt_loops=0`,
  `brim_width=0`, `retraction_length=0`, `retraction_speed=30`, `z_hop=0`,
  `retract_when_changing_layer=0`, `wipe=0`, `fan_max_speed=100%`,
  `fan_min_speed=20%`, `close_fan_the_first_x_layers=1`,
  `enable_overhang_bridge_fan=0`, `reduce_fan_stop_start_freq=0`,
  `full_fan_speed_layer=0`, `part_cooling_fan_min_pwm=0`,
  `fan_cooling_layer_time=60`, `slow_down_layer_time=5`,
  `slow_down_min_speed=10`, `slow_down_for_layer_cooling=1`,
  `dont_slow_down_outer_wall=0`; the port config also sets
  `bottom_surface_speed=100` (Orca rejects `--bottom-surface-speed` as an
  invalid option and its preset has no such key).
- Per-layer times below are parsed from the emitted G-code using canonical
  move-length ÷ feedrate (with pre-first-extrusion zeroing). Orca prints XY at
  0.1 mm and `F` as integer mm/min, so its parsed times carry ~0.5 % quantization
  (e.g. 4.980 s against port 5.005 s at target 5.005 s); port prints higher
  precision. `F` is mm/min; `S` is the effective non-P `M106 S` value (M107 = 0).

| Case | Model (layer) | OrcaSlicer 2.5.1 | Port | Verdict |
|---|---|---|---|---|
| 1 non-prop (`sdlt=5`, `min=10`) | cube10 (L6) | 1.819→4.980 s; slowed F `1525` (21 moves); S252 | 1.883→5.005 s; slowed F `1391.374` (16 moves); S252 | Match: both reach target, fan S252; F differs only by each engine's move lengths |
| 1 non-prop | cylinder (L10) | 0.713→4.690 s; F `600` (10 mm/s floor); S255 | 0.608→3.635 s; F `600`; S255 | Match: min-speed floor reached, both S255 |
| 2 proportional (`min=0`) | cube10 (L6) | 1.819→4.982 s; F `2122`/`1273` (ratio 0.354 uniform across base 6000/3600); S252 | 1.883→5.005 s; F `2013.866`/`1208.32` (ratio 0.336 uniform across 6000/3600); S252 | Match: proportional arm scales every feedrate by one factor per engine; target and S252 agree |
| 2 proportional | cylinder (L10) | 0.713→4.999 s; F `493`/`822` (ratio 0.137); S252 | 0.608→5.005 s; F `416.385`/`693.976` (ratio 0.116); S252 | Match: proportional scaling, target and S252 agree |
| 3 floor 40 (`min=40`) | cube10 (L6) | 1.819→3.197 s; all F `2400` (40 mm/s); S255 | 1.883→3.030 s; all F `2400`; S255 | Match: floor reached exactly, target unreachable, S255 |
| 3 floor 40 | cylinder (L10) | 0.713→1.197 s; all F `2400`; S255 | 0.608→0.934 s; all F `2400`; S255 | Match |
| 4 `dont_slow_down_outer_wall=1` | cube10 (L6) | 1.819→4.982 s; F `1213`×17 + outer-wall `3600`×4 unchanged; S252 | 1.883→5.005 s; F `1045.316`×12 + outer-wall `3600`×4 unchanged; S252 | Match: 4 outer-wall moves unchanged F3600 both; other moves absorb stretch; S252 |
| 4 `dont_slow_down_outer_wall=1` | cylinder (L10) | 0.713→3.236 s; F `600`×50 + outer-wall `3600`×32 unchanged; S255 | 0.608→2.185 s; F `600`×33 + outer-wall `3600`×32 unchanged; S255 | Match on rule: 32 outer-wall moves unchanged F3600; non-outer moves reach floor 600; S255 |
| 5 `slow_down_for_layer_cooling=0` | cube10 (L6) | 1.819→1.819 s; F `6000`×13/`3600`×8 unchanged; S255 | 1.883→1.883 s; F `3600`×8/`6000`×8 unchanged; S255 | Match: no mutation, no slowdown, S255 |
| 5 cooling off | cylinder (L10) | 0.713→0.713 s; unchanged; S255 | 0.608→0.608 s; unchanged; S255 | Match |
| 6 boundary (`sdlt=1.883`, target 1.8849) | cube10 (L6) | base 1.819→1.876 s; faster-band infill `6000→5403`×13 slowed, walls `3600`×8 unchanged; S252 | base 1.883→1.885 s; infill `6000→5961.649`×8 slowed, walls `3600`×8 unchanged; S252 | Match: strict boundary triggers; non-proportional solver only touches feedrates above the new limit (infill), fan S252 both |
| 7 travel-heavy pair | pair_gap60 (L6) | base 4.131→4.982 s; all F `3411` (42 moves); S252 | base 8.267→8.267 s; F `3600`/`6000` unchanged; S242 | Cross-slicer content difference (Deviation 3): Orca travel 0.752 s at F7200 vs port entry moves 5.112 s at F3600/F6000; each decision matches its own canonical layer time |
| 8 retracts (`0.8 mm @ 30 mm/s`, `z_hop=0.4`) | cube10 (L6) | base 1.879→4.933 s; slowed F `1559`×21 + `1800`×1 unretract; retract/unretract F `1800`; S252 | base 1.936→5.005 s; slowed F `1407.345`×16 + `1800`×1; retract/unretract F `1800`; S252 | Match: retract/unretract `F1800` both; slowdown and S252 agree (no mismatch observed; 191 retract emission is already canonical via `00309d78`) |
| 9 wipe (`wipe=1`, `wipe_distance=2`) | cube10 (L6) | base 1.872→4.929 s; slowed F `1558`×21 + `1800`×1; 2 wipe moves (negative-E wipe at role-based wipe speed F3600); S252 | base 1.936→5.005 s; slowed F `1407.345`×16 + `1800`×1; 0 wipe moves; S252 | Documented absence: port has no wipe entities (0 wipe moves vs Orca 2); extrusion slowdown and fan S252 agree |
| 10 fan from stretched time (`fan_cooling_layer_time=60`) | cube10 (L6) | 1.819→4.980 s; F `1525`×21; S255→S252 | 1.883→5.005 s; F `1391.374`×16; S255→S252 | Match: both fan curves move from unstretched S255 to stretched-time S252 |
| 10 fan from stretched time | cylinder (L10) | 0.713→4.690 s; F `600`; S255 | 0.608→3.635 s; F `600`; S255 | Match: floor-capped layer stays below slow-down threshold so fan stays S255 on both |

Note for case 4 cylinder port: the slowed non-outer moves are `F600` on 33
moves; the outer-wall 32 moves stay `F3600`. All other mismatches are explained
by each engine's own move count/length (different perimeter/infill geometry) or
by the recorded deviations above; no further mismatch was found.
