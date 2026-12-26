# 215 — Re-author machine envelope, motion and flow ratios (packets 19→27, 35, 38, 33+34)

Type: task
Status: resolved
Assignee: —
Blocked by: 159, 171 (packet 54: `coFloats` accelerations/jerks, `filament_flow_ratio`) — 159, 167, and 171 resolved (packet 54 awaits `/swarm` implementation)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P7).

- **Fold `_19` into `_27`**: one canonical `GCode::print_machine_envelope`
  port on `MachineLimitPair`. The envelope reads `.normal` and the estimator
  uses `select()` (ruling 117). M413 power-loss recovery may stay a small
  step.
- **Input shaping folded in ([167](./167-rule-on-input-shaping-divergence.md),
  resolved 2026-12-03):** retire `DIV-267-4` and fold all six scalar-global
  `input_shaping_*` keys (`input_shaping_emit`, `input_shaping_type`,
  `input_shaping_freq_x/y`, `input_shaping_damp_x/y`) + canonical
  `GCodeWriter::set_input_shaping` (`GCodeWriter.cpp`) into the `_19→_27`
  `GCode::print_machine_envelope` (`GCode.cpp`) port. Observe canonical's exact
  outer envelope gate (`emit_machine_limits_to_gcode && (MarlinLegacy | Marlin2 | RRF)`)
  plus inner `input_shaping_emit && flavor != MarlinLegacy` gate, with
  Rule-6/Rule-8 ACs (Marlin2 X+Y, RRF single-line + shaper type, `Disable`,
  Marlin legacy skip, and byte-identical default `input_shaping_emit = false`).
- **`_35` and `_38`.** Accelerations and jerk. Use registry `base_key` +
  `expand_automatic_values` for the percent keys, and `denied_scopes`. Give
  junction deviation a single owner. Re-baseline goldens with provenance
  for the default output change. File a Rule 9 ticket for the travel-jerk
  non-borrows.
- **Merge `_34` into `_33`.** Cover the whole canonical `GCode::_extrude`
  ratio block, including `brim_flow_ratio`, per-filament
  `filament_flow_ratio` and `WipeTower::set_first_layer_flow_ratio`. Feed
  the ratio into ADR-0072's `flow_factor` in `resolve_extrusion_feedrate`.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 19, 27, 33–35 and 38.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** IMEX gantry layout (`a72bf524`) affects per-extruder motion limits; `overhang-band-width-mm()` (t142) feeds the overhang flow ratio.

- **Folded from [166](./166-queue-pre-snapshot-source-omissions.md) (2026-12-04):** add `initial_layer_travel_acceleration` (`_35`, `base_key = travel_acceleration`, `vector_scope = extruder`, `GCode::travel_to`) and `initial_layer_travel_jerk` (`_38`, `base_key = travel_jerk`, `vector_scope = extruder`, `GCode::travel_to` — closes first-layer travel half of `DEV-184(d)`). `brim_flow_ratio` (`_33+_34`, `GCode::_extrude`) is now formally counted in `04`/`05` P54.

## Answer

**Re-authored 2026-12-26** into the modern two-file SOTA layout (`packet.spec.md` + `implementation-plan.md`; legacy `requirements.md`, `design.md`, and `task-map.md` removed from all six directories only). Verified against live HEAD and `OrcaSlicerDocumented` (`3e1daccd7c567a0a3d2b5721841d30845f21307e`).

### Packets dispositioned

- **`orca-feature-gaps_19_printer-machine-power-recovery-emitter` → `status: superseded`** (`superseded_by: orca-feature-gaps_27_machine-motion-limits-emitter`). `disable_m73` and `silent_mode` are already live (`ResolvedConfig`, `EstimatorLimits::from_config`); `emit_machine_limits_to_gcode`, `enable_power_loss_recovery` (`M413`), and all six `input_shaping_*` keys (ticket `167`, retiring `DIV-267-4`) fold into `_27`.
- **`orca-feature-gaps_27_machine-motion-limits-emitter` → `status: draft` (re-authored, 15 new + 1 existing `HOST_RUNTIME_KEYS` = 16 keys driven).** Ports canonical `GCode::print_machine_envelope` (`GCode.cpp`) with `.normal` reads (estimator keeps `.select(silent)`), exact RRF `M566` (×60, mm/min) and no-`R` `M204 P T`, legacy-Marlin `M204` travel fallback, single-owner `GcodeFlavor::set_junction_deviation` (`M205 J{:.3}`, clamped to `max_jd`, Marlin2 only), `GCodeWriter::set_input_shaping` (`M593` under exact outer/inner gates, `Disable` axis-omitted), `GCodeWriter::enable_power_loss_recovery` (`M413`), IMEX active-head `MAX_LIMIT` awareness (`a72bf524`), and corrected minimum-rate floor semantics in `EstimatorLimits` (raises slow moves up to `min_rate`, fixing legacy AC-4's inverted ceiling claim). Notes `machine_max_acceleration_retracting` already exists in `HOST_RUNTIME_KEYS`.
- **`orca-feature-gaps_34_walls-flow-compensation-emitter` → `status: superseded`** (`superseded_by: orca-feature-gaps_33_walls-flow-ratios-emitter`). All seven active keys folded into `_33`; `reduce_crossing_wall` returned to queue (Rule 9 deferral draft).
- **`orca-feature-gaps_33_walls-flow-ratios-emitter` → `status: draft` (re-authored, 17 `HOST_RUNTIME_KEYS` incl. `brim_flow_ratio` + `VectorScope::Tool` `filament_flow_ratio`).** Ports the complete `GCode::_extrude` (`GCode.cpp`) flow-ratio block + `SmallAreaInfillFlowCompensator` (canonical Fritsch-Carlson **PCHIP**, not linear interpolation) + `WipeTower::set_first_layer_flow_ratio` layer-0 parity. Deletes **9** shadowing `ORCA_CONFIG_PADDING` rows from `crates/slicer-gcode/src/serialize.rs` (drift S4). Feeds `effective_flow_factor` into **both** volumetric `E` and ADR-0072's `resolve_extrusion_feedrate` `flow_factor`. Flags `overhang_annotations_consumed` (`crates/slicer-sdk/src/config_predicates.rs`) update so `overhang_flow_ratio` stays live via `overhang_band_width_mm` / `overhang_quartile` (t142).
- **`orca-feature-gaps_35_speed-acceleration-emitter` → `status: draft` (re-authored, 12 `HOST_RUNTIME_KEYS` incl. `initial_layer_travel_acceleration` from ticket `166`).** Adds `HostKeyMeta::base_key` (`crates/slicer-ir/src/resolved_config.rs`) + forwarding in `declaration_from_host_parts` (`crates/slicer-config/src/lib.rs`) so registry `base_key` + `expand_automatic_values` works natively for all 4 `float_or_percent` keys (`bridge_acceleration`, `sparse_infill_acceleration`, `internal_solid_infill_acceleration`, `initial_layer_travel_acceleration`). Uses `VectorScope::Extruder` + `EXTRUDER_CAPABLE_SCOPES` (ADR-0075), adds Klipper `ACCEL_TO_DECEL` integer division and shared `GcodeFlavor::set_accel_and_jerk`, clamps to `machine_max_acceleration_*.normal`, and requires golden re-baselining with provenance (`HEAD`, diff, profile, features, `CARGO_TARGET_DIR`) for the intended `default_acceleration = 500` output change.
- **`orca-feature-gaps_38_speed-jerk-xy-emitter` → `status: draft` (re-authored, 9 `HOST_RUNTIME_KEYS` incl. `initial_layer_travel_jerk` from ticket `166`).** Fixes canonical 7-role `ExtrusionEntity.hpp::is_infill` matching (legacy matched `SparseInfill` only), fixes `GcodeFlavor::set_jerk_xy` `{:.0}` truncation + `< 0.01` threshold + clamping, reuses packet 27's single-owner `set_junction_deviation` and packet 35's `HostKeyMeta::base_key` + `set_accel_and_jerk`, shares `m_last_jerk` across print/travel, and uses `VectorScope::Extruder` + `EXTRUDER_CAPABLE_SCOPES`. Closes the first-layer travel half of legacy `DEV-184(d)` via `initial_layer_travel_jerk`; remaining travel-jerk non-borrows have Rule 9 deferral ticket drafts.

### Compliance & verification notes

- All 6 packets comply with Authoring Rules 1–6, 8, 9 and `docs/22_test_quality.md`: zero declaration-only keys, zero `RegionMapIR` layout changes (`HOST_RUNTIME_KEYS` only, `omit_from_config_block: false`), zero collided `DEV-###` IDs (re-derive at closure), Rule 8 live differential plans against `C:\Program Files\OrcaSlicer\orca-slicer.exe`, and `Tee-Object` + `rg 'test result: ok\. [1-9]'` verification commands.
- Rule 9 deferral ticket drafts (short-travel accel/jerk overrides, Calib PA-line accel/jerk, `is_infill_first`, `max_travel_detour_distance`, `reduce_crossing_wall`, Bambu `M1003`, Klipper input-shaping calibration callers, `scarf_joint_flow_ratio`, `WipeTower` accel/spacing sync) were returned to the coordinator for sequential issue numbering.
- No Rust code, `map.md`, or git state was modified in this session.
