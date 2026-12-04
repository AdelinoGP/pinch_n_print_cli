# 235 — Author ADR & packet P97 — 3-tier multi-nozzle / hotend-changer engine (Cluster 1e, 20 keys)

Type: task
Status: open
Assignee: —
Blocked by: 171 (ADR-0075 two-tier Extruder+Tool foundation), 147 (multi-nozzle filament grouping), 139 (ooze prevention / preheat backtrace), 209 (prime-tower stack)
Packet standard: gating ADR + two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Filed by [165](./165-audit-post-snapshot-upstream-additions.md) per HITL ruling (2026-12-04, Cluster 1e: **accept all 20 live keys** of OrcaSlicer's H2C/A2L multi-nozzle slicing engine; see [165 asset](./165-asset-post-snapshot-upstream-additions.md)).

Author the gating **3-tier `Extruder → Nozzle → Tool` ADR** (extending [ADR-0075](../../../adr/0075-two-tier-extruder-and-tool-config-model.md)) and spec packet(s) (`P97`, splitting into sub-packets at claim time if needed to stay within Tier-C scope ceilings) covering all **20** live keys across three sub-areas:

1. **Nozzle-cluster inventory & grouping (6 keys):**
   - `extruder_max_nozzle_count` (`coInts`, `{1}`, `extruder`), `extruder_nozzle_stats` (`coStrings`, `{}`, `extruder`), `filament_nozzle_map` (`coInts`, `{1}`, `none`), `filament_volume_map` (`coInts`, `nvtStandard`, `none`), `filament_map_2` (`coInts`, `{1}`, `none`), `group_algo_with_time` (`coBool`, `false`, `none`).
   - Canonical: `MultiNozzleUtils.cpp`, `FilamentGroup.cpp`, `GCode/ToolOrdering.cpp`, `Print.cpp::update_filament_maps_to_config`.
2. **Pre-heat / pre-cool second-pass injector (7 keys):**
   - `enable_pre_heating` (`coBool`, `false`), `handle_hotend_as_extruder` (`coBool`, `false`), `hotend_cooling_rate` (`coFloats`, `{2}`, `extruder`), `hotend_heating_rate` (`coFloats`, `{2}`, `extruder`), `filament_preheat_temperature_delta` (`coFloats`, `{0}`, `tool`), `filament_pre_cooling_temperature` (`coInts`, `{0}`, `tool`), `filament_pre_cooling_temperature_nc` (`coInts`, `{0}`, `tool`).
   - Canonical: `GCode/GCodeProcessor.cpp::PreCoolingInjector`, `GCode/WipeTower.cpp::set_extruder`, `GCode.cpp::update_placeholder_parser_with_variant_params`.
3. **Type1 wipe-tower & `_nc` hotend-swap parameters (7 keys — revisit `DEV-201` single-tower union):**
   - `filament_change_length_nc` (`coFloats`, `{10}`, `tool`), `filament_prime_volume_nc` (`coFloats`, `{60}`, `tool`), `filament_ramming_travel_time` (`coFloats`, `{0}`, `tool`), `filament_ramming_travel_time_nc` (`coFloats`, `{0}`, `tool`), `filament_ramming_volumetric_speed` (`coFloats`, `{-1}`, `tool`), `filament_ramming_volumetric_speed_nc` (`coFloats`, `{-1}`, `tool`), `filament_retract_length_nc` (`coFloats`, `{10}`, `tool`).
   - Canonical: `GCode/WipeTower.cpp`, `Print.cpp::_make_wipe_tower`, `GCode.cpp::set_extruder`, `WipeTowerIntegration::tool_change`.

### Authoring Obligations

- Author the 3-tier `Extruder → Nozzle → Tool` ADR and amend `DEV-201` for Type1/`_nc` tower semantics before authoring implementation packets.
- Zero declaration-only keys (Rule 1); single-nozzle / two-tier defaults stay byte-identical.
- **Rule 8 plan:** live differential against installed `orca-slicer.exe` using an H2C/multi-nozzle preset from `target/orca-vendor`.

## Answer
