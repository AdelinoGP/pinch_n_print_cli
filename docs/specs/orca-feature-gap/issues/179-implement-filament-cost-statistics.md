# 179 — Implement filament cost statistics (direct)

Type: task
Status: open
Assignee: —
Blocked by: 171 (packet 54 supplies the per-tool list read; 125 resolved 2026-11-27 as ADR-0075)
Map: ../map.md

## Question

Implement **directly** the one per-filament statistics key graduated by
[172 — Triage Tier D per-filament keys into packets](./172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):

`filament_cost`

### Canonical grounding (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-derive the path at point of use)

- `Extruder::filament_cost` returns `m_config->filament_cost.get_at(m_id)`.
- `GCode::_do_export` sums per-filament cost for the footer statistics:
  `filament_cost = filament_weight * extruder.filament_cost() * 0.001`; it also
  charges the wipe-tower share
  (`(extruded_volume - extruder.extruded_volume()) * density * 0.001 * cost *
  0.001`).
- `GCodeProcessor` records `filament_costs` and emits the cost tags from the
  same per-tool values.

### Tree state (re-derive at claim time)

- `filament_cost` is already declared as a `string-list` host key
  (`crates/slicer-ir/src/resolved_config.rs`, `HOST_RUNTIME_KEYS`) for
  CONFIG_BLOCK emission, but **no consumer** reads it.
- The statistics block exists: `filament_stats_comment_block`
  (`crates/slicer-gcode/src/m73.rs`) emits `filament used [mm]`,
  `[cm3]`, `[g]` (per tool) and the estimated time. There is no cost line.
- `DEV-175` clause (d) records the omission deliberately (packet
  `orca-feature-gaps_29_printer-timing-emitter`, authored under ticket 56, adds the
  **printer**-hour cost only; it does not add the filament-cost total). This
  ticket adds the filament half — the two are independent lines in the same
  block, so this one does **not** wait on 283. (Note: that draft packet's
  local `DEV-175` identifier is not the `docs/DEVIATION_LOG.md` `DEV-175`
  row — do not file a duplicate deviation.)
- Packet 54's design note classifies `filament_cost` as
  `VectorScope::None` (whole-list, not a per-tool scalar). Honest read: the key
  is a genuine per-filament vector in canonical, but the port's existing
  declaration is `string-list` and the stats consumer indexes it by tool, so
  keeping it whole-list is valid — **do not migrate it to a tool scalar inside
  this ticket** unless the claim-time read finds a per-tool override need.
  Record the choice.

### Implementation notes

- Add the canonical footer lines at the statistics seam. Decide whether the
  port emits both `; filament cost = ...` (per tool) and
  `; total filament cost = ...` by reading `GCode::_do_export`'s exact output
  and the port's footer conventions; do not invent a label (DEV-175 (b)'s
  precedent — the printer-cost label was flagged as PnP-invented).
- Inputs: per-tool grams from the existing `PrintEstimate`
  (`estimate.extruded_volume_mm3` + `filament_density`) and per-tool cost from
  the `filament_cost` list. A missing/short list must fail closed or omit the
  line (choose and record; canonical's `filament_cost > 0` guard omits
  zero-cost lines).
- Defaults (unauthored `filament_cost`) must be byte-identical to today — the
  line is omitted, exactly as now.
- Non-default AC: a two-tool print with distinct costs and densities emits the
  expected per-tool and total cost lines; a zero-cost tool is omitted per
  canonical.
- If the work needs a new IR/WIT field or a new module, stop and re-file as a
  packet with the reason recorded.

Resolved when the cost line is emitted at non-default values with tests, or the
claim-time re-size re-files it.

## Answer
