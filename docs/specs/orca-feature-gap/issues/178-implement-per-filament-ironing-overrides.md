# 178 — Implement per-filament ironing overrides (direct)

Type: task
Status: open
Assignee: —
Blocked by: 171 (packet 54 supplies the per-tool `for-tool` view; packet `orca-feature-gaps_18_top-surface-ironing-keys` must land the global `ironing_inset`; 125 resolved 2026-11-27 as ADR-0075)
Map: ../map.md

## Question

Implement **directly** the three per-filament ironing overrides graduated by
[172 — Triage Tier D per-filament keys into packets](./172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):

`filament_ironing_flow`, `filament_ironing_inset`, `filament_ironing_spacing`

### Canonical grounding (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-derive the path at point of use)

`Layer::make_ironing` (`Fill/Fill.cpp`) selects the ironing extruder
(`Layer::choose_ironing_extruder`) and then, for each nil-able per-filament
override, uses the filament value if not nil and the global process value
otherwise:

- `filament_ironing_spacing` overrides `ironing_spacing`;
- `filament_ironing_inset` overrides `ironing_inset`;
- `filament_ironing_flow` overrides `ironing_flow` (percent magnitude; the
  ironing height is `layer_height * 0.01 * flow`);
- `filament_ironing_speed` is the same shape but is **not** in this ticket's
  key set (it was never in the Tier D inventory) — if the claim-time read finds
  it uncovered, file it separately rather than silently adding it.

### Tree state (re-derive at claim time)

- Zero occurrences of all three under `crates/` / `modules/`.
- `modules/core-modules/top-surface-ironing` declares the globals
  `ironing_enabled`, `ironing_speed`, `ironing_flow`, `ironing_spacing`,
  `ironing_pattern`. `from_config` reads `ironing_flow` / `ironing_spacing`
  **once** per module instance (not per region), so the real seam change is to
  resolve the tool at emission (`run_infill` sees the region/entity tool) and
  read `config.for-tool(tool)` there, falling back to the globals. The
  `ironing_speed` table's `denied_scopes = ["object", "layer_range",
  "modifier", "paint_semantic", "tool"]` ("the feedrate table is built once per
  whole print") is a separate question — only widen it if a per-filament speed
  is actually in scope; these three keys are flow/inset/spacing.
- The global `ironing_inset` is **not yet live**: the module has no
  `[config.schema.ironing_inset]`; packet
  `docs/spec_packets/orca-feature-gaps_18_top-surface-ironing-keys/` (draft) adds it. The
  per-filament override is second-order until 266 lands — sequence after it.
- `ironing_inset` appears only as an `ORCA_CONFIG_PADDING` row
  (`crates/slicer-gcode/src/serialize.rs`) today; that is rule-2 padding, not
  evidence.

### Implementation notes

- Read the active region's tool, then resolve the three values through the
  module's per-tool view (`config-view.for-tool`, packet 54), falling back to
  the module's global keys when the per-filament vector is absent. Keep the
  module's `ConfigView` filter honest: the keys must be declared on
  `top-surface-ironing` or fetched from the host with a declared filter.
- The feedrate table's `denied_scopes` must be re-derived, not just relaxed:
  the module builds one table per print, so per-tool ironing params need either
  a per-tool table (bounded by `tool_count`) or a per-region lookup at
  emission. Record the choice and its cost.
- Defaults (nil overrides) must be byte-identical to today. Non-default ACs:
  each override changes the emitted ironing path (spacing/inset geometry, flow
  height) at a non-default value on a two-tool print.
- If the seam change needs a new WIT method or an IR field, stop and re-file as
  a packet with the reason recorded. Packet 54's `for-tool` view is expected to
  suffice.

Resolved when the three overrides change ironing output on a multi-tool print,
or the claim-time re-size re-files the work.

## Answer
