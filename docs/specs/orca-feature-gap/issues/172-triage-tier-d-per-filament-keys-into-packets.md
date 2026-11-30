# 172 — Triage Tier D per-filament keys into packets against ADR-0075

Type: task
Status: resolved
Assignee: wayfinder session (ses_de06605edffeGK8ifQVs9E4K7i) — claimed & resolved 2026-11-27
Blocked by: 171 (needs the two-tier Extruder/Tool packet from [ADR-0075](../../../adr/0075-two-tier-extruder-and-tool-config-model.md) authored/settled before sizing Tier D packets)
Map: ../map.md

## Question

Now that [125 — Rule on the port's per-tool (filament / extruder) config model](./125-rule-per-tool-config-model.md)
settled on the two-tier `Extruder(u32)` + `Tool(u32)` model with registry-driven
`vector_scope` Orca array explosion ([ADR-0075](../../../adr/0075-two-tier-extruder-and-tool-config-model.md)),
triage every deferred **Tier D** key in [04-asset-tier-assignment.md](./04-asset-tier-assignment.md)
(re-derive the exact row list from disk at claim time — do not freeze counts here)
so every surviving key moves out of Tier D into either:

1. **Out of scope** (dead-in-canonical per Authoring Rule 3, verified against the
   designated oracle checkout `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`,
   or preset-management/non-slicing);
2. **Direct-implementation ticket** (under the map's "Packets are for complex
   implementation only" rule — key wires directly to an existing decision point
   using `ConfigScope::Tool(u32)` + `vector_scope = "tool"`); or
3. **Grouped feature packet ticket** (e.g., filament temperatures / plate temps
   alongside [138](./138-author-packet-p38-bed-temperature-selection-refiled.md)
   and [139](./139-author-packet-p42-ooze-prevention-refiled.md), filament flow /
   shrinkage compensation, SEMM filament loading/unloading/ramming alongside
   [119](./119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md), filament
   ironing overrides, etc.), sized by real canonical decision points and this
   tree's module seams.

### Deliverables

- Update the Tier D rows in [04-asset-tier-assignment.md](./04-asset-tier-assignment.md)
  (and [05-asset-packet-list.md](./05-asset-packet-list.md) where packets are
  added or merged) with each key's verified tier, owner, `vector_scope` (`tool`
  vs `extruder` vs `none`), and disposition.
- File the resulting follow-on tickets (wired onto [171](./171-author-packet-two-tier-extruder-and-tool-config-model.md)
  or the relevant feature packet), applying Authoring Rules 1–6.
- Declare no config keys in this ticket.

## Answer

**Triage complete 2026-11-27 — Tier D emptied; no config key declared; no
production code changed.** The exact row list was re-derived from disk at claim
time (47 keys: 12 plate-temperature vectors in §Filament / Bed temperature, 30
in §Filament / Notes, 5 in §Filament / Temperature (Nozzle)); all 47 were
re-verified against the designated oracle
`D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (HEAD `3e1daccd7c`)
and the tree. ADR-0075's split was applied: every surviving key is a logical
**tool** value (`vector_scope = tool`) except `filament_cost`, which the port
declares as a whole list (`vector_scope = none`; the consumer indexes it by
tool — packet 54's classification).

### Dispositions (47/47)

| Destination | Keys | Tier | Shape |
|---|---|---|---|
| **[138](./138-author-packet-p38-bed-temperature-selection-refiled.md)** (P38+P78) | 12 plate temps: `cool_plate_temp`, `cool_plate_temp_initial_layer`, `eng_plate_temp`, `eng_plate_temp_initial_layer`, `hot_plate_temp`, `hot_plate_temp_initial_layer`, `supertack_plate_temp`, `supertack_plate_temp_initial_layer`, `textured_cool_plate_temp`, `textured_cool_plate_temp_initial_layer`, `textured_plate_temp`, `textured_plate_temp_initial_layer` | B | fold into the existing packet ticket; the vectors are what `bed_temperature_formula`/`curr_bed_type` select over (`get_bed_temp_key` / `get_bed_temp_1st_layer_key`, `GCode::_do_export` / `process_layer` / `get_highest_bed_temperature`, `Print::validate`) |
| **[139](./139-author-packet-p42-ooze-prevention-refiled.md)** (P42) | `idle_temperature` | B | fold; `OozePrevention::_get_temp`'s absolute standby branch, delta when 0 |
| **[119](./119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md)** (P21) | 16 wipe-tower/SEMM values: `filament_change_length`, `filament_cooling_final_speed`, `filament_cooling_initial_speed`, `filament_cooling_moves`, `filament_loading_speed`, `filament_loading_speed_start`, `filament_minimal_purge_on_wipe_tower`, `filament_multitool_ramming`, `filament_multitool_ramming_flow`, `filament_multitool_ramming_volume`, `filament_ramming_parameters`, `filament_stamping_distance`, `filament_stamping_loading_speed`, `filament_toolchange_delay`, `filament_unloading_speed`, `filament_unloading_speed_start` | B | fold; ticket 28's Tier D fusion family — `WipeTower2::set_extruder` → `toolchange_Unload` / `toolchange_Change` / `toolchange_Load` / `tool_change` |
| **[173](./173-author-packet-per-filament-nozzle-chamber-temperature.md)** (new P92) | `chamber_temperature`, `nozzle_temperature`, `temperature_vitrification` | B | grouped packet; thermal emission + placeholders (`GCode::process_layer`, `GCode::set_extruder`, `OozePrevention::_get_temp`, `GCode::_do_export`, `GCodeWriter::set_chamber_temperature`) |
| **[174](./174-implement-filament-flow-adaptive-volumetric-speed.md)** | `filament_flow_ratio`, `filament_adaptive_volumetric_speed`, `volumetric_speed_coefficients` | B | direct; `GCode::_extrude` / `GCode::calc_max_volumetric_speed`, `Extruder::filament_flow_ratio` |
| **[175](./175-implement-filament-shrinkage-compensation.md)** | `filament_shrink`, `filament_shrinkage_compensation_z` | B | direct; `Print::shrinkage_compensation` / `has_same_shrinkage_compensations`, applied as a pre-slice object scale (`print_objects_from_model_object`, `PrintObject::update_slicing_parameters`) |
| **[176](./176-implement-filament-soluble-support-classification.md)** | `filament_soluble`, `filament_is_support` | B | direct; `WipeTower2::first_toolchange_to_nonsoluble_nonsupport`, `GCode::process_layer` purge skip, `SupportParameters` soluble interface |
| **[177](./177-implement-multi-filament-compatibility-validation.md)** | `filament_type`, `nozzle_temperature_range_low`, `nozzle_temperature_range_high` | B | direct; `Print::check_multi_filament_valid` → `check_multi_filaments_compatibility`, plus `GCode::_do_export`'s `has_tpu_in_first_layer` |
| **[178](./178-implement-per-filament-ironing-overrides.md)** | `filament_ironing_flow`, `filament_ironing_inset`, `filament_ironing_spacing` | B | direct; `Layer::make_ironing`'s nil-able overrides of the global ironing keys |
| **[179](./179-implement-filament-cost-statistics.md)** | `filament_cost` | A | direct; `GCode::_do_export` / `Extruder::filament_cost` statistics against the existing `filament_stats_comment_block` |
| **covered — no follow-on** | `filament_max_volumetric_speed` | A | already live: `HOST_RUNTIME_KEYS` + `DefaultGCodeEmitter` automatic role speed, per-tool via `tool_config:<idx>:`; packet 54 adds the Orca vector ingest |

Counts: 29 folded into existing packets, 3 into new P92, 14 to direct tickets,
1 already live. Tier effect: D 47 → 0; A 119 → 121; B 228 → 273 (in-scope total
unchanged at 409).

### Findings that changed the rows

- **No key met the out-of-scope test.** Every one of the 47 has a live
  slicing-pipeline read site in `libslic3r/` (rule 3) — the wipe-tower family is
  gated on SEMM/`enable_filament_ramming` and the Type1/Type2 split, not dead;
  `temperature_vitrification` and `chamber_temperature` reach the exporter's
  placeholders/commands; `filament_cost` reaches the exporter statistics; and
  `filament_type` plus the temperature ranges reach
  `Print::check_multi_filament_valid`. None is preset-management or GUI-only.
  Option 1 was therefore not used.
- **`filament_max_volumetric_speed` was already live** — the 04 Tier D row was
  stale. It is the one graduated key that needs no behaviour work; only the
  Orca-array ingest and `vector_scope = tool` ride packet 54.
- **`nozzle_temperature_range_high` is partially live** — ticket 47 landed it as
  the scalar flush-temperature fallback in `machine-gcode-emit`; the remaining
  canonical consumer is the compatibility check (177). It stays B.
- **`filament_change_length` is Type1/estimate-side** — its only live reads are
  `WipeTower::set_toolchange` and `WipeTowerEstimate`'s footprint; the Type2
  path the port models does not read it. Folded into 119 with an explicit
  rule-3 re-derive, not declared now.
- **`filament_ironing_inset` is second-order** — the *global* `ironing_inset`
  is not live in `top-surface-ironing` yet (draft packet
  `docs/spec_packets/orca-feature-gaps_18_top-surface-ironing-keys/` adds it); the per-filament
  override cannot be honest before that. 178 is sequenced after 266.
- **`filament_shrink` is a degenerate per-filament key** — canonical applies one
  whole-print XY/Z scale only when every used filament agrees, and identity
  otherwise. 175 records that and lets the implementer choose fatal vs identity
  for disagreement (rule 4 divergence).
- **`filament_type`'s PETG branch is effectively dead** — `GCode.cpp`'s
  `is_petg_pre_extrusion` is gated on the develop-only `has_filament_switcher`
  key (no shipping profile sets it). 177 records the read and wires only the
  compatibility check and the `has_tpu_in_first_layer` placeholder.
- **`filament_cost` stays whole-list** — packet 54 classifies it
  `VectorScope::None`; the stats consumer indexes the list by tool, so no
  migration to a tool scalar is needed for the behaviour. 179 records that the
  migration is optional and not part of its scope.
- **Grouping choices.** `filament_type` is *not* grouped with
  `filament_soluble`/`filament_is_support` (176) even though all three are
  "material classification": `filament_type`'s live consumers are the
  compatibility validator and the `has_tpu_in_first_layer` placeholder (177),
  while the other two drive purge/tower selection (176). Likewise flow (174,
  emitter) and shrink (175, pre-slice transform) are split because their owners
  differ — the 05 grouping rule groups by owner and decision point, not by UI
  section alone.

### Artifacts updated

- [04-asset-tier-assignment.md](./04-asset-tier-assignment.md): 47 per-key rows
  re-tiered with owner, canonical read site, `vector_scope`, and disposition;
  the Tier D rubric now records the emptying; tier counts and the owner-map row
  updated.
- [05-asset-packet-list.md](./05-asset-packet-list.md): P21 5 → 21 keys, P38
  2 → 15, P42 4 → 5, new P92 (3); the deferred section now records the emptied
  fog and the direct-ticket graduates; header counts 91 → 92 packets, 360 → 392
  packet keys.
- [119](./119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md),
  [138](./138-author-packet-p38-bed-temperature-selection-refiled.md),
  [139](./139-author-packet-p42-ooze-prevention-refiled.md): key lists and
  sequencing notes updated.
- [05-packet-granularity.md](./05-packet-granularity.md): a dated amendment —
  its ticket-05 count snapshot (47 Tier D keys deferred) is historical; the
  current queue is 05-asset-packet-list.md.
- New tickets [173](./173-author-packet-per-filament-nozzle-chamber-temperature.md),
  [174](./174-implement-filament-flow-adaptive-volumetric-speed.md),
  [175](./175-implement-filament-shrinkage-compensation.md),
  [176](./176-implement-filament-soluble-support-classification.md),
  [177](./177-implement-multi-filament-compatibility-validation.md),
  [178](./178-implement-per-filament-ironing-overrides.md),
  [179](./179-implement-filament-cost-statistics.md) — all blocked on 171
  (packet 54), 176 additionally on 122's packet landing, 178 on 266.

**No config keys were declared by this ticket** (map Authoring rule 1), and no
production code changed. Every follow-on ticket carries its own Authoring
rules 1–6 obligations and a claim-time re-size clause.

