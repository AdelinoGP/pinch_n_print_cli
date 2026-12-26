# 219 — Re-author first-layer and slow-down speeds (packet 37, absorbs 208)

Type: task
Status: resolved
Assignee: —
Blocked by: 159 (resolved 2026-12-02) — **unblocked; on the frontier (pushed 2026-12-07)**
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P11).

Re-author `orca-feature-gaps_37` and grow its scope to absorb
[208](./208-wire-first-layer-speeds-into-emitter.md):

- `initial_layer_speed`, `initial_layer_infill_speed` and
  `initial_layer_travel_speed` are declared in `FeedrateConfig` but nobody
  reads them.
- Port the canonical first-layer selection and the `slow_down_layers` ramp
  onto the ADR-0072 seam (`role_base_speed_mm_per_s` /
  `resolve_extrusion_feedrate`).
- Use `global_layer_index` for the raft-prefix offset.
- Coordinate the per-move speed site with packet 56's cooling slowdown.

Drift: [158 asset](./158-asset-packet-drift-triage.md), row 37 and X1.

## Answer

**Re-authored 2026-12-25** into the modern two-file SOTA layout at
[`docs/spec_packets/orca-feature-gaps_37_slow-down-layers-initial-layer-speed/`](../../../spec_packets/orca-feature-gaps_37_slow-down-layers-initial-layer-speed/packet.spec.md)
(`packet.spec.md` + `implementation-plan.md`; legacy `requirements.md`,
`design.md`, and `task-map.md` removed). Ticket
[208](./208-wire-first-layer-speeds-into-emitter.md) is absorbed into the
packet: `initial_layer_speed`, `initial_layer_infill_speed`, and
`initial_layer_travel_speed` are wired alongside new `HOST_RUNTIME_KEYS` key
`slow_down_layers`.

Key corrections applied over legacy packet 37:

- **`HOST_RUNTIME_KEYS` carrier (no typed `ResolvedConfig` field, drift S8):**
  `slow_down_layers` is declared in `HOST_RUNTIME_KEYS` with
  `ResolvedConfig::slow_down_layers(&self) -> u32` and `min: Some(0.0)`
  (validated via `assemble_registry` → `resolve_scope_stack` →
  `validate_extension` / `check_extension_scalar`, drift S3), preserving the
  frozen `RegionMapIR` Postcard layout. `omit_from_config_block` stays `false`
  (real canonical key emitted naturally; zero `ORCA_CONFIG_PADDING` twins).
- **`initial_layer_travel_speed` is live in canonical `GCodeWriter.cpp`:**
  legacy packet 37 wrongly treated it as non-participating. Wired across
  `emit_instance` z-hop/travel fallbacks and per-layer
  `GCodeEmitter::travel_feedrate_for_layer_mm_per_min` called by
  `execute_postpass_with_owned_capture` (`crates/slicer-runtime/src/postpass.rs`)
  so `reconcile_finalization_travel` does not mask layer-0 travels.
- **Raft-prefix offset is live via `support_raft_layers`:** legacy packet 37
  wrongly claimed no raft layers exist. Wired using
  `LayerCollectionIR.global_layer_index: u32` and `support_raft_layers`
  (noting `SupportPlanEntry.global_layer_index: i32` separately).
- **ADR-0072 seam & exact canonical rules (drift S14):** extrusion selection
  and `f64` `lerp` sit inside `DefaultGCodeEmitter::resolve_extrusion_feedrate`
  *after* volumetric AUTO resolution and *before* `feedrate_from_base_mm_per_s`
  (so ADR-0052's factor clamp never distorts the blend ratio). Exact
  `is_perimeter` (`OuterWall | InnerWall | ThinWall`), `BottomSolidInfill`
  layer-0 speed, `Brim` layer-0 speed, and post-branch `Skirt` override match
  `OrcaSlicerDocumented/src/libslic3r/GCode.cpp::GCode::_extrude`.
- **Existing-test blast radius documented:** 12 test files under
  `crates/slicer-gcode/tests/` build `global_layer_index: 0` fixtures (notably
  `gcode_feedrate_emission_tdd.rs` and `volumetric_auto_speed_tdd.rs`) and are
  explicitly budgeted for fixture updates rather than weakening production.
- **Compliance:** removed collided `DEV-183` reservation (drift S5), added
  Rule 8 live differential plan (drift S2), replaced `| tail -5` commands with
  `Tee-Object` + `rg 'test result: ok\. [1-9]'` (drift S6), and aligned all
  ACs with `docs/22_test_quality.md`.

Status remains ready for `/swarm` implementation; Rule 9 follow-up ticket
drafts (per-extruder `vector_scope = "extruder"` after packet 54,
`part-cooling` / packet 56 coordination, `travel_speed_z` Z-hop selection, and
post-blend `filament_max_volumetric_speed` cap) were returned to the coordinator
for sequential ID assignment.
