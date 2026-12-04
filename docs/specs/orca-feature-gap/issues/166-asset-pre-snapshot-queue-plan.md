# Asset — Pre-snapshot source omissions queue plan (ticket 166)

Prepared for [ticket 166](./166-queue-pre-snapshot-source-omissions.md) from [123-asset-gap-source-key-set-completeness.md](./123-asset-gap-source-key-set-completeness.md) (Table A: all 39 pre-snapshot FFF keys absent from `docs/ORCA_CONFIG_REFERENCE.md`).

- **Canonical oracle revision:** `OrcaSlicerDocumented` HEAD `3e1daccd7c567a0a3d2b5721841d30845f21307e` (`src/libslic3r/`), verified via workspace probe `target/tmp/oracle-extracts/166_oracle_probe.md` and `target/scratch/123-all-triage.json`.
- **In-tree verification:** checked against `crates/`, `modules/`, `docs/spec_packets/`, `docs/config/host-keys.toml`, `04-asset-tier-assignment.md`, `05-asset-packet-list.md`, and current Phase 2 / open tickets (`14`, `142`, `147`, `161`, `167`, `171`, `173`, `177`, `181`, `209`–`225`).
- **Scope discipline:** covers `#166`'s **21 confirmed pre-snapshot keys** (**16 clear gaps + 5 carried keys**). Keeps `#167`'s **6 input-shaping keys** separate (resolved 2026-12-03 by HITL ruling: Implement & fold into `#215` `_19→_27`; combined queue math shown separately for coordinator reconciliation) and does **not** absorb `#165`'s 95 post-snapshot additions.
- **Coordination:** shared ledger edits (`map.md`, `04`, `05`, existing tickets) and ticket/packet number allocation (`<NEW-T1>`–`<NEW-T3>`, `P<next>`) are staged here as ready-to-apply blocks for the coordinator.

---

## 1. Executive Disposition Summary

### 16 Clear Gaps (by cluster)

| Cluster | Keys | Count | Tier | Verified Owner | `vector_scope` | Disposition (Current Post-`#160` Target) |
|---|---|---:|---|---|---|---|
| Infill / Elephant foot | `elefant_foot_layers_density` | 1 | B | infill modules (`rectilinear-infill`, `gyroid-infill`) | `none` (`Object`) | **New direct ticket `<NEW-T2>`** blocked on `#217` (and sequenced after `#221` item `14(a)`); alternate: `#221` item `14(b)` |
| Brim (geometry) | `combine_brims` | 1 | B | `skirt-brim` | `none` (global) | **Fold into `#210`** (P05 / packets `06+07`) |
| Brim (flow — owner corrected) | `brim_flow_ratio` | 1 | B | **`crates/slicer-gcode`** (NOT `skirt-brim`) | `none` (`Object`) | **Fold into `#215`** (`_33+_34` / P54–P55 — **already named in `#215`**) |
| Wipe tower | `filament_prime_volume`, `filament_cooling_before_tower`, `tool_change_on_wipe_tower` | 3 | B | `wipe-tower` (+ `machine-gcode-emit` placeholder seam for `filament_cooling_before_tower`; `crates/slicer-gcode` toolchange wrap for `tool_change_on_wipe_tower`) | `tool`, `tool`, `none` | **Fold all 3 into `#209`** (prime-tower stack `02/03/04/20/05(b)`, already blocked on `#171` + `#173`) |
| Travel accel / jerk | `initial_layer_travel_acceleration`, `initial_layer_travel_jerk` | 2 | B | `crates/slicer-gcode` | `extruder`, `extruder` | **Fold into `#215`** (`_35` / P56 and `_38` / P59; closes `DEV-184(d)` first-layer travel non-borrow; already blocked on `#171`) |
| Additional-fan placeholders | `additional_fan_full_speed_layer`, `close_additional_fan_first_x_layers`, `first_x_layer_fan_speed` | 3 | A | `machine-gcode-emit` (placeholder seam ONLY) | `tool` (all 3) | **New direct ticket `<NEW-T1>`** blocked on `#171` (passes Rules 1 & 3 under `#47`/`#43`/`#44` placeholder precedent; alternate fold: `#173`) |
| Dynamic filament map | `enable_filament_dynamic_map` | 1 | B | multi-nozzle grouping engine (`config-resolution` / `tool-ordering`) | `none` (global) | **Fold into `#147`** (P83, blocked on `#171`) |
| Z Anti-Aliasing (ZAA) | `zaa_enabled`, `zaa_min_z`, `zaa_minimize_perimeter_height`, `zaa_dont_alternate_fill_direction` | 4 | C | new `z-anti-aliasing` module (+ slice Z-offset & infill alternation seams) | `none` (`Object`/region) | **New Tier-C packet ticket `<NEW-T3>`** (new packet `P<next>` in `05`) |

**Totals for 16 clear gaps:** **8 keys fold into existing active tickets** (`#210` +1, `#215` +3, `#209` +3, `#147` +1), **4 keys go to 2 new direct-implementation tickets** (`<NEW-T1>` +3, `<NEW-T2>` +1), and **4 keys form 1 new Tier-C packet ticket** (`<NEW-T3>` / `P<next>`).

### 5 Carried Keys

| Keys | Count | Tier | Verified Owner | Current Tree Status | Disposition |
|---|---:|---|---|---|---|
| `fuzzy_skin_ripples_per_layer`, `fuzzy_skin_ripple_offset`, `fuzzy_skin_layers_between_ripple_offset` | 3 | C *(new `ripple-fuzzy-skin` holder module; see §5 note on A vs C)* | `ripple-fuzzy-skin` (`claim:fuzzy-skin-generator`) | Drafted in `orca-feature-gaps_10_fuzzy-skin-noise-modules` (`259b`), not yet implemented | Add to **`#211`** (active Phase 2 re-authoring ticket for `_09`/`_10`), historical note on `#14`, add to `04` and `05` P07 (`7 → 10`) |
| `part_cooling_fan_min_pwm` | 1 | B | `part-cooling` | **ALREADY LIVE & Rule-8 verified** (ticket `#161`, reopened & fixed 2026-11-28) | Record as **live / covered (ticket 161)** in `04` and `05` P01 (`19 → 20`); add **FanMover forwarding note on `#181`** (`GCode/FanMover.cpp`) |
| `has_filament_switcher` | 1 | B | multi-nozzle grouping (`tool-ordering`) | Absent (`0` in-tree hits) | Add to **`#142`** (P63: `1 → 2`, blocked on `#171`), cross-link on `#177` (PETG branch), add to `04` and `05` P63 |

---

## 2. Surprises, Corrections & Cross-Ticket Hazards

1. **`brim_flow_ratio` was misattributed to `Brim.cpp` / `skirt-brim` in `123-asset` Table A — and is ALREADY named in `#215`.**
   - Oracle probe confirms **zero** hits in `src/libslic3r/Brim.cpp`. Its only pipeline read is `GCode.cpp::_extrude` (`_mm3_per_mm *= m_config.brim_flow_ratio;`) plus `PrintObject.cpp` invalidation.
   - Owner is **`crates/slicer-gcode`**, not `skirt-brim` (ticket-27 hazard avoided). Phase 2 ticket **`#215`** (`_34` merged into `_33`) already explicitly instructs: *"Cover the whole canonical `GCode::_extrude` ratio block, including `brim_flow_ratio`, per-filament `filament_flow_ratio` and `WipeTower::set_first_layer_flow_ratio`."*
2. **`part_cooling_fan_min_pwm` (carried key) is ALREADY LIVE — AND has a second canonical consumer in `FanMover.cpp` that `#181` must honour.**
   - Ticket `#161` implemented `part_cooling_fan_min_pwm` (`modules/core-modules/part-cooling/part-cooling.toml` and `percent_to_fan_s` in `modules/core-modules/part-cooling/src/lib.rs`) and verified it by live Rule-8 differential against installed OrcaSlicer 2.5.1 on 2026-11-28 (floors 10/30/80%). No new implementation work is owed for `CoolingBuffer`.
   - **Hazard caught for `#181`:** `src/libslic3r/GCode/FanMover.cpp` (`set_fan` helper) ALSO reads `m_writer.config.part_cooling_fan_min_pwm` and passes it to `GCodeWriter::set_fan`. `#181` must forward `part_cooling_fan_min_pwm` through its FanMover pass so moved/kickstarted fan commands do not bypass the PWM floor.
3. **Additional-fan trio (`additional_fan_full_speed_layer`, `close_additional_fan_first_x_layers`, `first_x_layer_fan_speed`) is strictly placeholder-only in canonical.**
   - Exhaustive `libslic3r/` probe confirms **only** `GCode.cpp::update_placeholder_parser_with_variant_params` reads them (zero hits in `CoolingBuffer.cpp`, zero in `FanMover.cpp`, zero in GUI).
   - Under established map precedent — tickets `#47` (P40 `filament_flush_*`), `#43` (`long_retractions_when_cut`), and `#44` (`retraction_distances_when_cut` / `_ec`) — `placeholder_parser().set(...)` in `GCode.cpp` IS a live slicing-pipeline decision point (passes Rule 3) and passes Rule 1 when tested via `[key]` / `[key[i]]` substitution in custom G-code templates in `machine-gcode-emit`. Implementers MUST NOT invent a fan schedule in `part-cooling`.
4. **`elefant_foot_layers_density` belongs to infill modules (`Layer::Infill`), not `com.core.slice-compensation` (`PrePass::SliceTransform`), yet depends on `#217`'s `elefant_foot_compensation_layers`.**
   - Canonical reads it in `Fill/Fill.cpp` (`Layer::make_fills` solid-infill path), not `ElephantFootCompensation.cpp` or `PrintObjectSlice.cpp`. Putting it inside `#221` (which is currently unblocked) would create a split-blocker hazard because `elefant_foot_compensation_layers` is not declared until `#217` (blocked on `#225`) lands. Filing it as a dedicated direct-implementation ticket `<NEW-T2>` blocked on `#217` (and sequenced after `#221` item `14(a)`) keeps `#221` unblocked and respects module ownership.
5. **Pre-existing ledger discrepancies surfaced during mechanical audit of `04` and `05`:**
   - `04-asset-tier-assignment.md`'s header (`A=121, B=273, C=15, X=12, in scope=409`) had drifted from its actual 422 rows (`A=117, ~~A~~=1, B=279, C=13, X=12`; 410 non-X rows). Reconciling ticket 12's dead `brim_ears` (`A → X`, still unflipped in row 403 of `04`) and ticket 98's two already-live `mmu_segmented_region_*` keys (`410 − 1 − 2 = 407`) reproduces `map.md`'s exact pre-`#166` baseline **407** (`A=114, B=279, C=14, D=0, X=13`) with zero residual error (full breakdown in §9).
   - Ticket `#166`'s question prose wrote *"The 36 also contain 5 already-live keys, 3 recorded divergences, and 2 dead-in-canonical keys"* — a minor typo against `123-asset` Table A, which actually holds **39** rows (`16 + 5 + 6 + 5 live + 3 divergences + 4 dead = 39`, adding `preset_name` and `preset_names` to the 2 dead keys `enable_long_retraction_when_cut` and `ironing_expansion`). All 39 are accounted for below.
   - **Advisory note for `#173` (no `#166` re-open):** `activate_air_filtration_during_print` and `activate_air_filtration_on_completion` remain recorded divergences from draft packet `01` (`DIV-A`), so `#166` does not re-open them; however, because `#160` dissolved draft packet `01` and moved its exhaust/air-filtration residual into `#173` (which IS per-filament under ADR-0075), `#173`'s author should consciously confirm whether to keep `DIV-A` or check those two `coBools` per-filament gates when re-authoring `GCode::_do_export`'s exhaust block.

---

## 3. Complete Per-Key Oracle & Tree Verification (All 21 `#166` Keys)

Oracle citations use `src/libslic3r/` paths + function names (per repo citation style; Oracle HEAD `3e1daccd7c`).

| # | Key | Class | Canonical Type & Default | Added | Verified `libslic3r/` Pipeline Read Sites | In-Tree Status | Rules 1/3/4/8 | Tier | Verified Owner | `vector_scope` | Target Ticket / Packet |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | `elefant_foot_layers_density` | Clear gap | `coPercent`, `100%` (min `50`, max `100`) | 2026-04-26 | `Fill/Fill.cpp` (`Layer::make_fills` solid-infill density in EFC layer band); `PrintObject.cpp::invalidate_state_by_config_options` | Absent (`0` code hits; named non-borrow in `_49`) | PASS — scales solid-fill spacing on bottom EFC layers | B | infill modules (`rectilinear-infill`, `gyroid-infill`) | `none` (`Object`) | **`<NEW-T2>`** (direct, blocked on `#217`, after `#221` 14(a)) |
| 2 | `combine_brims` | Clear gap | `coBool`, `false` | 2026-04-07 | `Brim.cpp::make_brim`; `Print.cpp::_make_brim` (`combine_group_brims`) | Absent (`0` hits; `skirt-brim` loops objects independently) | PASS — unions multi-object brim loops | B | `skirt-brim` | `none` (global) | **Fold `#210`** (P05 / `06+07`) |
| 3 | `brim_flow_ratio` | Clear gap | `coFloat`, `1.0` | 2026-04-24 | `GCode.cpp::_extrude` (`_mm3_per_mm *= m_config.brim_flow_ratio`); `PrintObject.cpp::invalidate_state_by_config_options` (ZERO hits in `Brim.cpp`) | Absent (`0` code hits; already named in `#215`) | PASS — scales brim extrusion flow at emission | B | **`crates/slicer-gcode`** | `none` (`Object`) | **Fold `#215`** (`_33+_34` / P54–P55) |
| 4 | `filament_prime_volume` | Clear gap | `coFloats`, `45.0` | 2025-09-16 | `GCode/WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`; `Print.cpp::_make_wipe_tower` (per-filament override of global `prime_volume`) | Absent (`0` hits) | PASS — drives per-filament purge volume on tower | B | `wipe-tower` | `tool` | **Fold `#209`** (`_20` / P03, blocked on `#171`) |
| 5 | `filament_cooling_before_tower` | Clear gap | `coFloats`, `10.0` | 2026-05-10 | `GCode/WipeTower.cpp::set_extruder` & toolchange `should_heating` guard; `GCode.cpp::update_placeholder_parser_with_variant_params` & toolchange `dyn_config` | Absent (`0` hits) | PASS — dual read: pre-tower heating guard + placeholder | B | `wipe-tower` + `machine-gcode-emit` | `tool` | **Fold `#209`** (`_03` / P02, blocked on `#171` + `#173`) |
| 6 | `tool_change_on_wipe_tower` | Clear gap | `coBool`, `false` | 2026-05-17 | `GCode.cpp` (`WipeTowerIntegration::tool_change` travel-to-tower-before-Tx); `Print.cpp::invalidate_state_by_config_options` | Absent (`0` hits) | PASS — forces tower travel before `Tx` | B | `crates/slicer-gcode` / `wipe-tower` | `none` (global) | **Fold `#209`** (`_20` / P43 toolchange integration) |
| 7 | `initial_layer_travel_acceleration` | Clear gap | `coFloatsOrPercentsNullable`, `100%` (base: `travel_acceleration`) | 2026-04-22 | `GCode.cpp::travel_to` (`get_abs_value_at` via `get_nozzle_config_index`); `Print.cpp` variant resolution & invalidation | Absent (`0` hits) | PASS — overrides layer-0 travel `M204` | B | `crates/slicer-gcode` | `extruder` | **Fold `#215`** (`_35` / P56, blocked on `#171`) |
| 8 | `initial_layer_travel_jerk` | Clear gap | `coFloatsOrPercentsNullable`, `100%` (base: `travel_jerk`) | 2026-04-22 | `GCode.cpp::travel_to` (`get_abs_value_at` via `get_nozzle_config_index`); `Print.cpp::invalidate_state_by_config_options` | Absent (`0` code hits; `_38` `DEV-184(d)` named non-borrow) | PASS — overrides layer-0 travel jerk | B | `crates/slicer-gcode` | `extruder` | **Fold `#215`** (`_38` / P59, blocked on `#171`) |
| 9 | `additional_fan_full_speed_layer` | Clear gap | `coInts`, `0` | 2026-05-10 | `GCode.cpp::update_placeholder_parser_with_variant_params` ONLY | Absent (`0` hits) | PASS under `#47`/`#43`/`#44` placeholder precedent (do NOT invent fan schedule) | A | `machine-gcode-emit` | `tool` | **`<NEW-T1>`** (direct, blocked on `#171`; alt `#173`) |
| 10 | `close_additional_fan_first_x_layers` | Clear gap | `coInts`, `1` | 2026-05-10 | `GCode.cpp::update_placeholder_parser_with_variant_params` ONLY | Absent (`0` hits) | PASS (same placeholder precedent) | A | `machine-gcode-emit` | `tool` | **`<NEW-T1>`** (direct, blocked on `#171`; alt `#173`) |
| 11 | `first_x_layer_fan_speed` | Clear gap | `coFloats`, `0.0` | 2026-05-10 | `GCode.cpp::update_placeholder_parser_with_variant_params` ONLY | Absent (`0` hits) | PASS (same placeholder precedent) | A | `machine-gcode-emit` | `tool` | **`<NEW-T1>`** (direct, blocked on `#171`; alt `#173`) |
| 12 | `enable_filament_dynamic_map` | Clear gap | `coBool`, `false` (dynamic project flag) | 2026-05-16 | `Print.cpp::is_dynamic_group_reorder` (gates dynamic layer-by-layer regrouping in `fmmAutoForFlush`); `Format/bbs_3mf.cpp` | Absent (`0` hits) | PASS — gates dynamic multi-nozzle regrouping | B | multi-nozzle grouping (`config-resolution` / `tool-ordering`) | `none` (global) | **Fold `#147`** (P83, blocked on `#171`) |
| 13 | `zaa_enabled` | Clear gap | `coBool`, `false` | 2026-02-09 | `PrintObjectSlice.cpp::compute_slice_z`; `ContourZ.cpp::contour_extrusion_path`; `Fill/Fill.cpp::make_fills` & `make_ironing`; `PrintObject.cpp` | Absent (`0` hits) | PASS — master enable for Z Anti-Aliasing | C | new `z-anti-aliasing` module (+ slice Z & infill seams) | `none` (`Object`/region) | **`<NEW-T3>`** (new Tier-C packet `P<next>`) |
| 14 | `zaa_min_z` | Clear gap | `coFloat`, `0.05` mm | 2026-02-09 | `PrintObjectSlice.cpp::compute_slice_z` (`z_offset`); `ContourZ.cpp::contour_extrusion_path` | Absent (`0` hits) | PASS — ZAA minimum Z quantization/offset | C | new `z-anti-aliasing` module (+ slice Z seam) | `none` (`Object`/region) | **`<NEW-T3>`** (new Tier-C packet `P<next>`) |
| 15 | `zaa_minimize_perimeter_height` | Clear gap | `coFloat`, `35.0` deg | 2026-02-09 | `ContourZ.cpp::contour_extrusion_path` (`minimize_perimeter_height_angle`) | Absent (`0` hits) | PASS — slope-angle threshold for ZAA perimeter height | C | new `z-anti-aliasing` module | `none` (`Object`/region) | **`<NEW-T3>`** (new Tier-C packet `P<next>`) |
| 16 | `zaa_dont_alternate_fill_direction` | Clear gap | `coBool`, `false` | 2026-02-09 | `Fill/Fill.cpp::make_fills` & `make_ironing` (`dont_alternate_fill_direction`) | Absent (`0` hits) | PASS — disables alternating fill angle under ZAA | C | infill / ironing holders (bundled with ZAA) | `none` (`Object`/region) | **`<NEW-T3>`** (new Tier-C packet `P<next>`) |
| 17 | `fuzzy_skin_ripples_per_layer` | Carried | `coInt`, `15` | 2026-05-06 | `Feature/FuzzySkin/FuzzySkin.cpp::group_region_by_fuzzify` → `fuzzy_polyline_ripple` / `fuzzy_extrusion_line_ripple` | Drafted in `_10` (`259b`), not yet implemented | PASS — sets sine periods per loop in `ripple-fuzzy-skin` | C | `ripple-fuzzy-skin` (`claim:fuzzy-skin-generator`) | `none` (`Object`/region) | **Carry `#211`** (+ historical `#14`, P07 `7→10`) |
| 18 | `fuzzy_skin_ripple_offset` | Carried | `coPercent`, `50%` | 2026-05-06 | `Feature/FuzzySkin/FuzzySkin.cpp::group_region_by_fuzzify` → `ripple_phase_shift_rad` | Drafted in `_10` (`259b`), not yet implemented | PASS — sets ripple phase shift | C | `ripple-fuzzy-skin` (`claim:fuzzy-skin-generator`) | `none` (`Object`/region) | **Carry `#211`** (+ historical `#14`, P07 `7→10`) |
| 19 | `fuzzy_skin_layers_between_ripple_offset` | Carried | `coInt`, `1` | 2026-05-06 | `Feature/FuzzySkin/FuzzySkin.cpp::group_region_by_fuzzify` → layer cadence of ripple phase shift | Drafted in `_10` (`259b`), not yet implemented | PASS — sets layer cadence of phase shift | C | `ripple-fuzzy-skin` (`claim:fuzzy-skin-generator`) | `none` (`Object`/region) | **Carry `#211`** (+ historical `#14`, P07 `7→10`) |
| 20 | `part_cooling_fan_min_pwm` | Carried | `coInt`, `0` (`0..100`) | 2026-05-19 | `GCodeWriter.cpp::set_fan`; `GCode/CoolingBuffer.cpp::apply_layer_cooldown`; `GCode/FanMover.cpp` | **LIVE** in `modules/core-modules/part-cooling/` (`part-cooling.toml` + `percent_to_fan_s` in `src/lib.rs`, Rule-8 verified by `#161`) | PASS — already live; FanMover forwarding noted on `#181` | B | `part-cooling` | `none` (global) | **Covered (`#161`)** + P01 (`19→20`) + `#181` note |
| 21 | `has_filament_switcher` | Carried | `coBool`, `false` | 2026-05-16 | `GCode/ToolOrdering.cpp::build_filament_group_context`; `FilamentGroup.cpp`; `GCode.cpp::append_tcr2` (PETG branch); `GCodeProcessor.hpp`; `Format/bbs_3mf.cpp` | Absent (`0` hits) | PASS — AMS capacity override + PETG pre-extrusion gate | B | multi-nozzle grouping (`tool-ordering`) | `none` (global) | **Carry `#142`** (P63 `1→2`, blocked on `#171`; cross-ref `#177`) |

---

## 4. Verification of the Other 18 Table A Keys (Kept Out of `#166`)

All 39 keys of `123-asset` Table A reconcile: `16 clear gaps + 5 carried + 6 input-shaping + 5 live + 3 divergences + 4 dead = 39`.

| Category | Count | Keys | Verified Status (Do Not Re-Open in `#166`) |
|---|---:|---|---|
| Input shaping (`#167`) | 6 | `input_shaping_emit`, `input_shaping_type`, `input_shaping_freq_x`, `input_shaping_freq_y`, `input_shaping_damp_x`, `input_shaping_damp_y` | **Resolved 2026-12-03 by `#167`** (HITL ruling: Implement & fold into `#215` `_19→_27`). Accounted separately in §9 combined total. |
| Already live (reference false negatives) | 5 | `filament_change_extrusion_role_gcode`, `filament_extruder_id`, `process_change_extrusion_role_gcode`, `wall_maximum_deviation`, `wall_maximum_resolution` | Verified live in-tree (`machine-gcode-emit` and `arachne-perimeters`, 4–10 in-tree hits each). Zero queue work. |
| Recorded divergences | 3 | `activate_air_filtration_during_print`, `activate_air_filtration_on_completion`, `wipe_tower_type` | Deliberately unqueued (`01` DIV-A; `DEV-201` single-tower union). Advisory note only for `#173` on the first two (§2 item 5). |
| Dead / preset plumbing (Rule 3 fails) | 4 | `enable_long_retraction_when_cut`, `ironing_expansion`, `preset_name`, `preset_names` | Zero live slicing-pipeline decision points (`enable_long_retraction_when_cut` is legacy migration; `ironing_expansion` is GUI-only; `preset_name`/`preset_names` are preset plumbing). |

---

## 5. Ready-to-Apply Edits for `04-asset-tier-assignment.md`

### 5.1 Pre-existing stale row cleanup (recommended alongside `#166`)

Under `### Others / Brim`, flip `brim_ears` from `A` to `X` so `04`'s literal rows match ticket 12's ruling and `map.md`'s 407 arithmetic:

| `brim_ears` | X | out of scope — dead in canonical (ticket 12; ears feature reached via `brim_type == btBrimEars`, `brim_ears_max_angle` and `brim_ears_detection_length` remain live) |

### 5.2 New rows to insert (21 keys, alphabetical within each Orca UI section)

**Under `### Cooling / Notes` (+4 keys):**
| `additional_fan_full_speed_layer` | A | machine-gcode-emit (placeholder-only in canonical `GCode::update_placeholder_parser_with_variant_params`; do not invent a fan schedule) — queued by ticket 166 as direct ticket `<NEW-T1>`, blocked on 171; `vector_scope = tool` |
| `close_additional_fan_first_x_layers` | A | machine-gcode-emit (placeholder-only in canonical `GCode::update_placeholder_parser_with_variant_params`; do not invent a fan schedule) — queued by ticket 166 as direct ticket `<NEW-T1>`, blocked on 171; `vector_scope = tool` |
| `first_x_layer_fan_speed` | A | machine-gcode-emit (placeholder-only in canonical `GCode::update_placeholder_parser_with_variant_params`; do not invent a fan schedule) — queued by ticket 166 as direct ticket `<NEW-T1>`, blocked on 171; `vector_scope = tool` |
| `part_cooling_fan_min_pwm` | B | part-cooling — **live** (ticket 161, Rule-8 verified against OrcaSlicer 2.5.1: percent-domain floor before `trunc(255.5 * p / 100)` in `percent_to_fan_s`); carried by ticket 166 into P01; FanMover forwarding (`FanMover.cpp`) noted on ticket 181 |

**Under `### Extruder / Nozzle / Extruder geometry / mapping` (+1 key):**
| `has_filament_switcher` | B | tool-ordering (`ToolOrdering::build_filament_group_context`, `FilamentGroup.cpp`; also `GCode::append_tcr2` PETG branch cross-linked to ticket 177) — carried by ticket 166 into ticket 142 (P63), blocked on 171 |

**Under `### Filament / Notes` (+2 keys):**
| `filament_cooling_before_tower` | B | wipe-tower (`WipeTower::set_extruder` / pre-tower `should_heating` guard) + `machine-gcode-emit` (`GCode::update_placeholder_parser_with_variant_params` + toolchange `dyn_config`) — queued by ticket 166, **folded into ticket 209** (`_03` / P02), blocked on 171 + 173; `vector_scope = tool` |
| `filament_prime_volume` | B | wipe-tower (`WipeTowerEstimate::estimate_wipe_tower_footprint`, `Print::_make_wipe_tower` per-filament override of `prime_volume`) — queued by ticket 166, **folded into ticket 209** (`_20` / P03), blocked on 171; `vector_scope = tool` |

**Under `### Multimaterial / Filament for Features` (+1 key):**
| `enable_filament_dynamic_map` | B | multi-nozzle grouping engine (`Print::is_dynamic_group_reorder`, dynamic layer-by-layer regrouping in `fmmAutoForFlush`) — queued by ticket 166, **folded into ticket 147** (P83), blocked on 171 |

**Under `### Multimaterial / Prime tower` (+1 key):**
| `tool_change_on_wipe_tower` | B | crates/slicer-gcode / wipe-tower (`WipeTowerIntegration::tool_change`, travel to wipe tower before `Tx` on multi-toolhead setups) — queued by ticket 166, **folded into ticket 209** (`_20` / P43) |

**Under `### Others / Brim` (+2 keys):**
| `brim_flow_ratio` | B | **crates/slicer-gcode** (`GCode::_extrude` `_mm3_per_mm` scaling — zero hits in `Brim.cpp`; owner corrected from `skirt-brim`) — queued by ticket 166, **folded into ticket 215** (`_33+_34` / P54–P55, already named in 215) |
| `combine_brims` | B | skirt-brim (`Brim::make_brim`, `Print::_make_brim` multi-object brim union) — queued by ticket 166, **folded into ticket 210** (P05 / `06+07`) |

**Under `### Others / Fuzzy Skin` (+3 keys):**
| `fuzzy_skin_layers_between_ripple_offset` | C | ripple-fuzzy-skin (`claim:fuzzy-skin-generator`, ADR-0076 holder module; canonical `FuzzySkin.cpp::group_region_by_fuzzify`) — carried by ticket 166 into ticket 211 (`_10`, historical ticket 14 / P07) |
| `fuzzy_skin_ripple_offset` | C | ripple-fuzzy-skin (`claim:fuzzy-skin-generator`, ADR-0076 holder module; canonical `FuzzySkin.cpp::group_region_by_fuzzify`) — carried by ticket 166 into ticket 211 (`_10`, historical ticket 14 / P07) |
| `fuzzy_skin_ripples_per_layer` | C | ripple-fuzzy-skin (`claim:fuzzy-skin-generator`, ADR-0076 holder module; canonical `FuzzySkin.cpp::group_region_by_fuzzify`) — carried by ticket 166 into ticket 211 (`_10`, historical ticket 14 / P07) |
*(Note: Tier C is strictly rubric-faithful, matching ticket 22's `support_ironing_pattern` precedent; if keeping legacy P07 Tier A rows, mark these three `A` — total target unchanged at 428 / 434.)*

**Under `### Quality / Precision` (+5 keys):**
| `elefant_foot_layers_density` | B | infill modules (`rectilinear-infill`, `gyroid-infill`; canonical `Fill/Fill.cpp` solid-infill density across `elefant_foot_compensation_layers`) — queued by ticket 166 as direct ticket `<NEW-T2>`, blocked on 217 (sequenced after 221 item 14(a)) |
| `zaa_dont_alternate_fill_direction` | C | new z-anti-aliasing feature (`Fill/Fill.cpp::make_fills` & `make_ironing`, gated on `zaa_enabled`) — queued by ticket 166 as packet ticket `<NEW-T3>` (`P<next>`) |
| `zaa_enabled` | C | new z-anti-aliasing module (`PrintObjectSlice.cpp::compute_slice_z`, `ContourZ.cpp::contour_extrusion_path`, `Fill/Fill.cpp`, `PrintObject.cpp`) — queued by ticket 166 as packet ticket `<NEW-T3>` (`P<next>`) |
| `zaa_min_z` | C | new z-anti-aliasing module (`PrintObjectSlice.cpp::compute_slice_z`, `ContourZ.cpp::contour_extrusion_path`) — queued by ticket 166 as packet ticket `<NEW-T3>` (`P<next>`) |
| `zaa_minimize_perimeter_height` | C | new z-anti-aliasing module (`ContourZ.cpp::contour_extrusion_path`) — queued by ticket 166 as packet ticket `<NEW-T3>` (`P<next>`) |

**Under `### Speed / Acceleration` (+1 key):**
| `initial_layer_travel_acceleration` | B | crates/slicer-gcode (`GCode::travel_to`, per-nozzle `coFloatsOrPercentsNullable` default `100%` over `travel_acceleration`) — queued by ticket 166, **folded into ticket 215** (`_35` / P56), blocked on 171; `vector_scope = extruder` |

**Under `### Speed / Jerk (XY)` (+1 key):**
| `initial_layer_travel_jerk` | B | crates/slicer-gcode (`GCode::travel_to`, per-nozzle `coFloatsOrPercentsNullable` default `100%` over `travel_jerk`; closes `_38` `DEV-184(d)` first-layer travel non-borrow) — queued by ticket 166, **folded into ticket 215** (`_38` / P59), blocked on 171; `vector_scope = extruder` |

---

## 6. Ready-to-Apply Edits for `05-asset-packet-list.md`

### 6.1 Amendments to existing packet entries
- **P01 (`19 → 20`, 17 A + 3 B):** append `part_cooling_fan_min_pwm` (live & Rule-8 verified via `#161`; FanMover forwarding noted on `#181`).
- **P02 (`13 → 14`, 13 A + 1 B):** append `filament_cooling_before_tower` (Tier B, `vector_scope = tool`, folded into `#209` `_03`, blocked on `#171` + `#173`).
- **P03 (`13 → 14`, 13 A + 1 B):** append `filament_prime_volume` (Tier B, `vector_scope = tool`, folded into `#209` `_20`, blocked on `#171`).
- **P05 (`6 → 6 active`, 5 A + 1 B):** remove dead `brim_ears` (ticket 12) and append `combine_brims` (Tier B, folded into `#210` `06+07`).
- **P07 (`7 → 10`, 7 A + 3 C):** append `fuzzy_skin_layers_between_ripple_offset`, `fuzzy_skin_ripple_offset`, `fuzzy_skin_ripples_per_layer` (carried into `#211` `_10`, ADR-0076 holder `ripple-fuzzy-skin`).
- **P43 (`+1`):** append `tool_change_on_wipe_tower` (Tier B, scalar-global, folded into `#209` `_20`).
- **P54 (`8 → 9`, Tier B):** append `brim_flow_ratio` (owner corrected `skirt-brim → crates/slicer-gcode`; folded into `#215` `_33+_34`).
- **P56 (`11 → 12`, Tier B — at B ceiling):** append `initial_layer_travel_acceleration` (`vector_scope = extruder`, folded into `#215` `_35`, blocked on `#171`).
- **P59 (`8 → 9`, Tier B):** append `initial_layer_travel_jerk` (`vector_scope = extruder`, folded into `#215` `_38`, blocked on `#171`; closes first-layer half of `DEV-184(d)`).
- **P63 (`1 → 2`, Tier B):** append `has_filament_switcher` (carried into `#142`, blocked on `#171`).
- **P83 (`2 → 3`, Tier B):** append `enable_filament_dynamic_map` (folded into `#147`, blocked on `#171`).

### 6.2 New direct-implementation graduates (under `Direct-implementation graduates`)
- `<NEW-T1>`: 3 Tier A placeholder-only keys in `machine-gcode-emit` (`additional_fan_full_speed_layer`, `close_additional_fan_first_x_layers`, `first_x_layer_fan_speed`; `vector_scope = tool`, blocked on `171`).
- `<NEW-T2>`: 1 Tier B solid-infill density key in `rectilinear-infill` + `gyroid-infill` (`elefant_foot_layers_density`; blocked on `217`, sequenced after `221` item `14(a)`).

### 6.3 New Tier-C packet entry (under `## Tier C — 7 packets`)
- **`### P<next> — Quality / Precision — z-anti-aliasing (new module, 4 keys, Tier C; ticket <NEW-T3>)`**: `zaa_dont_alternate_fill_direction`, `zaa_enabled`, `zaa_min_z`, `zaa_minimize_perimeter_height`. Canonical `PrintObjectSlice.cpp::compute_slice_z`, `ContourZ.cpp::contour_extrusion_path`, `Fill/Fill.cpp::make_fills` & `make_ironing`, `PrintObject.cpp`.

---

## 7. Ready-to-Apply Patch Blocks for Existing Tickets

- **`#209`**: Fold `filament_prime_volume` (`_20`, `coFloats` `45.0`, `vector_scope = tool`, `WipeTowerEstimate::estimate_wipe_tower_footprint` & `Print::_make_wipe_tower`), `filament_cooling_before_tower` (`_03`, `coFloats` `10.0`, `vector_scope = tool`, `WipeTower::set_extruder` / `should_heating` + `GCode::update_placeholder_parser_with_variant_params` / `dyn_config`), and `tool_change_on_wipe_tower` (`_20`, `coBool` `false`, `WipeTowerIntegration::tool_change`).
- **`#210`**: Fold `combine_brims` (`_06+_07`, `coBool` `false`, `Brim::make_brim` & `Print::_make_brim` `combine_group_brims`); note `brim_flow_ratio` lives in `#215`.
- **`#211`**: Amend `_10` to explicitly carry `fuzzy_skin_ripples_per_layer` (`coInt` `15`), `fuzzy_skin_ripple_offset` (`coPercent` `50%`), `fuzzy_skin_layers_between_ripple_offset` (`coInt` `1`) on ADR-0076 holder `ripple-fuzzy-skin` (`FuzzySkin.cpp::group_region_by_fuzzify`).
- **`#14`**: Historical 1-line ledger note pointing the 3 ripple keys to `#211` / P07 (`7 → 10`).
- **`#215`**: Fold `initial_layer_travel_acceleration` (`_35`, `base_key = travel_acceleration`, `vector_scope = extruder`, `GCode::travel_to`) and `initial_layer_travel_jerk` (`_38`, `base_key = travel_jerk`, `vector_scope = extruder`, `GCode::travel_to` — closes first-layer travel half of `DEV-184(d)`); confirm `brim_flow_ratio` (`_33+_34`, `coFloat` `1.0`, `GCode::_extrude`) is now formally counted in P54.
- **`#142`**: Key list `1 → 2` (`extruder_ams_count`, `has_filament_switcher`); add `ToolOrdering::build_filament_group_context`, `FilamentGroup.cpp`, `GCode::append_tcr2` (cross-link `#177`), `GCodeProcessor.hpp`, `bbs_3mf.cpp`.
- **`#177`**: 1-line ledger cross-ref noting `has_filament_switcher` is now queued on `#142` (P63).
- **`#147`**: Key list `2 → 3` (`filament_map`, `filament_map_mode`, `enable_filament_dynamic_map`); add `Print::is_dynamic_group_reorder` + `bbs_3mf.cpp`.
- **`#161`**: Optional 1-line ledger note confirming `part_cooling_fan_min_pwm` is recorded live/covered in `04`/`05` P01.
- **`#181`**: Add to FanMover scope (item 4): forward `part_cooling_fan_min_pwm` to `set_fan` (`GCode/FanMover.cpp`) so moved/kickstarted fan commands honour the PWM floor.
- **`#173`**: Advisory note: `<NEW-T1>` handles the 3 additional-fan placeholders (reusing any vector-indexed `[key[i]]` seam `#173` builds, or folding at claim time); confirm whether `DIV-A` stays or revisits `activate_air_filtration_during_print` / `_on_completion` when porting dissolved packet `01`.

---

## 8. Ready-to-File New Ticket Specifications

### `<NEW-T1>` — Implement additional-fan G-code template placeholders (direct)
- **Type:** task | **Status:** open | **Blocked by:** `171` (packet 54 `vector_scope = tool` + `config-view.for-tool`)
- **Keys (3, Tier A, owner `machine-gcode-emit`, `vector_scope = tool`):** `additional_fan_full_speed_layer` (`coInts`, `0`), `close_additional_fan_first_x_layers` (`coInts`, `1`), `first_x_layer_fan_speed` (`coFloats`, `0`).
- **Canonical read site:** ONLY `GCode.cpp::update_placeholder_parser_with_variant_params` (X2D Support `#13388`; zero `CoolingBuffer`/`FanMover`/GUI hits). **Do NOT invent a fan schedule in `part-cooling`.**
- **Acceptance:** canonical bounds (re-verify in `PrintConfig.cpp::init_fff_params`), `vector_scope = "tool"`, custom G-code templates referencing `[key]` / `[key[i]]` render non-default per-tool values, default output byte-identical, Rule 8 differential against `orca-slicer.exe` verifies both substitution equality and zero unreferenced `M106` change.

### `<NEW-T2>` — Implement `elefant_foot_layers_density` solid-infill density adjustment (direct)
- **Type:** task | **Status:** open | **Blocked by:** `217` (`com.core.slice-compensation` owns `elefant_foot_compensation` / `elefant_foot_compensation_layers`; sequence after `221` item `14(a)`)
- **Key (1, Tier B, owner infill modules `rectilinear-infill` + `gyroid-infill`, `ConfigScope::Object`):** `elefant_foot_layers_density` (`coPercent`, `100%`, `[50, 100]`).
- **Canonical read sites:** `Fill/Fill.cpp` (`Layer::make_fills`: `f->print_object_config->elefant_foot_layers_density.get_abs_value(1.0)`) and `PrintObject.cpp::invalidate_state_by_config_options`. Verify exact guard (layer-band, EFC > 0, raft, `bottom_surface_density` interaction) verbatim in `Fill/Fill.cpp` at claim time.
- **Acceptance:** declared `[50, 100]` default `100%` on solid-fill holders, default byte-identical, non-default `< 100%` widens bottom solid-infill spacing only inside `elefant_foot_compensation_layers`, out-of-range rejected, Rule 8 differential against `orca-slicer.exe`.

### `<NEW-T3>` — Author packet `P<next>` — Quality / Precision — Z Anti-Aliasing (ZAA)
- **Type:** task | **Status:** open | **Blocked by:** `—` (soft reference: `225` if evaluating ADR-0077's `PrePass::SlicePostProcess` `path_z_updates`)
- **Packet standard:** two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
- **Keys (4, Tier C, `ConfigScope::Object`/region, `vector_scope = none`):** `zaa_enabled` (`coBool`, `false`), `zaa_min_z` (`coFloat`, `0.05` mm), `zaa_minimize_perimeter_height` (`coFloat`, `35.0` deg), `zaa_dont_alternate_fill_direction` (`coBool`, `false`).
- **Canonical read sites (`OrcaSlicerDocumented/src/libslic3r/`):** `PrintObjectSlice.cpp::compute_slice_z`, `ContourZ.cpp::contour_extrusion_path`, `Fill/Fill.cpp::make_fills` & `make_ironing`, `PrintObject.cpp`, `PrintConfig.cpp::init_fff_params`.
- **Authoring obligations:** ground exact PnP seam for non-planar Z-contouring (`PostPass::LayerFinalization` / toolpath-Z + `slicer:mesh-queries` vs `PrePass::SlicePostProcess` `path_z_updates`; author gating ADR if new WIT/IR surface is added), zero declaration-only keys (Rule 1), byte-identical default `zaa_enabled = false`, Rule 8 live differential on sloped-surface synthetic models crossing `zaa_minimize_perimeter_height`, Rule 9 tickets for any deferred arms, re-derive next free packet number from disk.

---

## 9. Re-Derived Scoped Queue Target Reconciliation (`04` & `05`)

| Stage | Tier A | Tier B | Tier C | Tier D | Out of Scope (X) | In-Scope Target |
|---|---:|---:|---:|---:|---:|---:|
| `04` stale header (lines 102–107) | 121 | 273 | 15 | 0 | 12 | 409 |
| Literal rows on disk in `04` (422 rows) | 117 | 279 | 13 (+1 struck `~~A~~→C`) | 0 | 12 | 410 |
| Reconcile `brim_ears` (`A→X`, ticket 12), `mmu_segmented_region_*` (−2, ticket 98), `support_ironing_pattern` (`~~A~~→C`, ticket 22) | −3 | 0 | +1 | 0 | +1 | −3 |
| **Reconciled Pre-`#166` Baseline** | **114** | **279** | **14** | **0** | **13** | **407** |
| `#166` Delta: 16 clear gaps | +3 | +9 | +4 | 0 | 0 | +16 |
| `#166` Delta: 5 carried keys | 0 | +2 | +3 | 0 | 0 | +5 |
| **Updated Target after `#166` alone** | **117** | **290** | **21** | **0** | **13** | **428** |
| *Alt split if P07 ripple keys stay `A`* | *120* | *290* | *18* | *0* | *13* | ***428*** |
| Plus `#167` (resolved 2026-12-03: 6 `input_shaping_*` → `#215`) | 0 | +6 | 0 | 0 | 0 | +6 |
| **Combined Pre-Snapshot Target (`#166` + `#167`, excl. `#165`)** | **117** | **296** | **21** | **0** | **13** | **434** |

- **`05` structural delta (`#166`):** `92 → 93` packets (+1 Tier-C ZAA packet `P<next>`), `6 → 8` direct graduates (`<NEW-T1>`, `<NEW-T2>`). All amended packets remain within ceilings (`A ≤ 25`, `B ≤ 12`, `C ≤ 4`).
