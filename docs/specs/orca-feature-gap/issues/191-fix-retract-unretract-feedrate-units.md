# 191 — Retract/unretract feedrates are emitted 60× too slow (mm/s written as `F` mm/min)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

`TravelRetract.speed` is documented and declared in **mm/s**
(`crates/slicer-ir/src/slice_ir.rs`, and
`modules/core-modules/path-optimization-default/path-optimization-default.toml`
`retraction_speed` display "Retraction Speed (mm/s)", default `30.0`). The
serializer writes it verbatim as the `F` word
(`crates/slicer-gcode/src/serialize.rs`, `GCodeCommand::Retract` and
`Unretract`, `RetractMode::Gcode`), producing `G1 E-0.8 F30`. G-code `F` is
**mm/min**, so that command runs at 0.5 mm/s, 60× slower than the configured
30 mm/s. Canonical OrcaSlicer emits `G1 E-0.8 F1800` for the same 30 mm/s
(observed in `docs/specs/perf-vs-orca/evidence/orca-rig-repair/appendix-benchy-classic-off-orca-2.5.0-beta.txt`,
and canonical parses the `F` as mm/min then divides by 60 in
`CoolingBuffer.cpp::parse_layer_gcode`).

`TravelMove.f` has the same shape: its doc says mm/s
(`crates/slicer-ir/src/slice_ir.rs`, `TravelMove`), and the emitter uses it
verbatim as `F` (`crates/slicer-gcode/src/emit.rs`, the travel `Move`
construction), while a `None` override goes through
`resolve_feedrate`/`feedrate_from_base_mm_per_s`, which multiplies by 60.

This affects real print time, layer-time estimation and the canonical
slowdown differential (packet
`orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` uses the
IR speeds in mm/s and records this as a separate defect).

## Required outcome

1. Emit retract/unretract `F` as `speed × 60` (rounded consistently with the
   extrusion path, e.g. `push_fixed_trimmed` of the mm/min value), for
   `RetractMode::Gcode` only. Firmware `G10`/`G11` is unchanged.
2. Decide and document `TravelMove.f`'s unit: either the IR field is mm/s and
   the emitter multiplies by 60, or the field is renamed/documented as mm/min.
   Do not leave the doc and the serializer disagreeing.
3. Regression tests: a 0.8 mm retract at 30 mm/s emits `F1800`; unretract the
   same; a firmware retract emits `G10` and no `F`; a `TravelMove.f = 100`
   override emits the correct `F` for its declared unit.
4. Check existing fixtures/e2e expectations that pin `G1 E-… F30`-style
   retract lines and re-record them to canonical-correct output. Never weaken
   an assertion to keep the old bytes.

## Notes

- Found 2026-11-30 while authoring packet 56 (wayfinder ticket 180). Not fixed
  there: the packet's layer-time model uses canonical mm/s arithmetic and
  records the emission defect as a divergence.
- Check `docs/15_config_keys_reference.md` / `docs/config` if the unit
  decision changes a declared key description.
- `docs/22_test_quality.md` applies.

## Answer

_(unresolved)_
