# 177 — Implement multi-filament compatibility validation (direct)

Type: task
Status: open
Assignee: —
Blocked by: 171 (packet 54 supplies the per-tool view; 125 resolved 2026-11-27 as ADR-0075)
Map: ../map.md

## Question

Implement **directly** the three per-filament keys that canonical reads in its
multi-filament compatibility validation, graduated by
[172 — Triage Tier D per-filament keys into packets](./172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):

`filament_type`, `nozzle_temperature_range_low`, `nozzle_temperature_range_high`

### Canonical grounding (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-derive the path at point of use)

- `Print::check_multi_filament_valid` builds per-object used-extruder lists of
  `filament_type`, `nozzle_temperature`,
  `nozzle_temperature_range_low`/`_high`, then calls
  `Print::check_multi_filaments_compatibility` (and
  `Print::get_compatible_filament_type` / `Print::is_filaments_compatible`).
  A mismatched temperature range is a hard `StringObjectException`
  (`InvalidTemperatureRange`); a type mismatch is fatal unless mix-printing is
  enabled, in which case it is a warning.
- `GCode::_do_export` publishes `has_tpu_in_first_layer` (any first-layer
  filament whose `filament_type == "TPU"`), which machine start G-code reads.
- `WipeTowerIntegration::append_tcr2` (`GCode.cpp`) has a `filament_type ==
  "PETG"` pre-extrusion branch, but it is gated on the develop-only
  `has_filament_switcher` key (no shipping profile sets it) — treat it as
  effectively dead unless that key is in scope elsewhere; record the read and
  do not wire it.
- `ToolOrdering`'s grouping reads are part of the absent grouping engine
  (ticket 147) — out of this ticket.

### Tree state (re-derive at claim time)

- `filament_type` and `nozzle_temperature_range_low`: zero occurrences under
  `crates/` / `modules/`.
- `nozzle_temperature_range_high`: **partially live** as the scalar
  flush-temperature fallback (`modules/core-modules/machine-gcode-emit`,
  `docs/config/host-keys.toml`, ticket 47). Its compatibility consumer is the
  missing half; the per-tool vector is packet 54's (`vector_scope = tool`).
- A pre-slice validation seam already exists in
  `run_slice_shared` (`crates/slicer-runtime/src/run.rs`):
  `validate_printable_height` (`crates/slicer-model-io/src/loader.rs`) and
  `validate_support_layer_heights` run before slicing and return
  `SliceRunError`. The compatibility check belongs beside them.
- There is no mix-printing key in the tree. Decide the port's behaviour:
  canonical's fatal-vs-warning split is meaningless without `enable_mix_printing`
  — a fail-closed fatal error with the canonical message is the likely PnP
  answer (rule 4; record it as a divergence).

### Implementation notes

- Declare `filament_type` (`string`, per tool), `nozzle_temperature_range_low`
  (`int`, per tool) and read `nozzle_temperature_range_high` per tool (already
  declared as a scalar; migrate to `vector_scope = tool` through packet 54).
  `nozzle_temperature` (the compared target) is ticket 173's — if this ticket
  lands first, read the existing scalar/module value and note the dependency.
- Primary AC: two tool configs with disjoint `[range_low, range_high]` windows
  make `run_slice_shared` fail before slicing with a message naming the
  offending tools. Secondary AC: `has_tpu_in_first_layer` flips at a non-default
  `filament_type` and appears in machine start G-code.
- Defaults must be byte-identical: a single-filament print and a
  compatible-filament pair must slice exactly as today.
- If the warning channel (`ProgressEventType::ValidationError`) is needed for a
  non-fatal arm, use it; do not invent a second error surface.
- If the validation needs a new IR/WIT field or a new module, stop and re-file
  as a packet with the reason recorded.

Resolved when the compatibility check fires on incompatible inputs and
`has_tpu_in_first_layer` is published, or the claim-time re-size re-files it.

## Answer
