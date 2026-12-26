# 233 — Author packet P95 — Multimaterial / Prime tower — fast-purge (`prime_volume_mode`)

Type: task
Status: resolved
Assignee: —
Blocked by: 171 (packet 54 `vector_scope = "tool"`), 209 (prime-tower stack re-authoring)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Filed by [165](./165-audit-post-snapshot-upstream-additions.md) per HITL ruling (2026-12-04, Cluster 1d: queue all three fast-purge keys together post-`171`/`209`; see [165 asset](./165-asset-post-snapshot-upstream-additions.md)).

Author a two-file Tier-B spec packet (`P95`) implementing OrcaSlicer's fast-purge / `prime_volume_mode` branch (3 keys, `modules/core-modules/wipe-tower` + `machine-gcode-emit`):

| Key | Canonical Type | Default | `vector_scope` | Canonical Read Sites (`OrcaSlicerDocumented` `3e1daccd`) |
|---|---|---|---|---|
| `prime_volume_mode` | `coEnum` (`Default`/`Saving`/`Fast`) | `Default` | `none` | `GCode.cpp::set_extruder`, `Print.cpp::_make_wipe_tower`, `GCode/ToolOrdering.cpp::prepare_flush_matrices`, `GCode/WipeTowerEstimate.cpp` |
| `flush_multiplier_fast` | `coFloats` | `{1.2}` | `tool` | `GCode/ToolOrdering.cpp::prepare_flush_matrices`, `reorder_extruders_for_minimum_flush_volume`, `Print.cpp::_make_wipe_tower` |
| `filament_flush_temp_fast` | `coInts` | `{0}` | `tool` | `GCode.cpp::set_extruder`, `update_placeholder_parser_with_variant_params`, `WipeTowerIntegration::tool_change` |

### Authoring Obligations

- Zero declaration-only keys (Rule 1); default `prime_volume_mode = Default` stays byte-identical.
- **Rule 8 plan:** live differential against installed `orca-slicer.exe` on a 2-tool plate comparing `Default` vs `Saving` vs `Fast` purge volumes and flush temperatures.
- Re-derive the next free `orca-feature-gaps_<NN>_<slug>` packet number from disk at claim time.

## Answer

Authored two-file SOTA spec packet [`orca-feature-gaps_72_fast-purge-prime-volume-mode`](../../../spec_packets/orca-feature-gaps_72_fast-purge-prime-volume-mode/packet.spec.md) (`status: draft`) with companion [`implementation-plan.md`](../../../spec_packets/orca-feature-gaps_72_fast-purge-prime-volume-mode/implementation-plan.md).

### Summary

- **Zero declaration-only keys (Rule 1), zero `ORCA_CONFIG_PADDING` edits (Rule 2):** All 3 keys (`prime_volume_mode`, `flush_multiplier_fast`, `filament_flush_temp_fast`) are verified live in `OrcaSlicerDocumented/src/libslic3r/`, absent from `ORCA_CONFIG_PADDING` and `ORCA_CONFIG_REJECTED_KEYS` (`crates/slicer-gcode/src/serialize.rs`), and drive behavior directly across `modules/core-modules/wipe-tower/` and `modules/core-modules/machine-gcode-emit/`.
- **Default byte-identity via `config_block = false`:** Canonical `GCode.cpp::GCode::append_full_config` excludes all three keys via `banned_keys` to keep default prints byte-identical. Setting `config_block = false` (`omit_from_config_block = true`) in both manifests reproduces that exact contract in `crates/slicer-scheduler/src/manifest.rs` and `crates/slicer-config/src/lib.rs`.
- **Canonical oracle corrections vs this ticket's table:**
  1. `flush_multiplier_fast` is **`vector_scope = "extruder"`**, not `"tool"` — `Print.cpp::Print::_make_wipe_tower`, `GCode/ToolOrdering.cpp::prepare_flush_matrices`, `GCode/ToolOrdering.cpp::reorder_extruders_for_minimum_flush_volume`, `PresetBundle.cpp::PresetBundle::get_full_flush_matrix`, and `GCode.cpp::GCode::append_full_config` all index it by `extruder_id` / `nozzle_id`. Packet `72` reads it per mapped extruder via `slicer_sdk::host::extruder_for_tool(to_tool)`.
  2. The `GCode.cpp` toolchange read site is **`WipeTowerIntegration::append_tcr`** (there is no `WipeTowerIntegration::tool_change`).
  3. All three `GCode.cpp` sites (`GCode::update_placeholder_parser_with_variant_params`, `GCode::set_extruder`, `WipeTowerIntegration::append_tcr`) switch the derived plural vector placeholder **`flush_temperatures`** (with `0` → `nozzle_temperature_range_high`); raw `filament_flush_temp` is never overwritten.
- **Dependencies:** `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` (`implemented`), `orca-feature-gaps_66_per-filament-nozzle-chamber-temperature` (`draft`, must land first for `vector_lookup`, `[key[i]]` substitution, and `tool_config_value`), and recommended `orca-feature-gaps_20_prime-tower-body-parity` (`draft`, for `filament_prime_volume`, `plan_tower_depths`, and `toml` in `wipe-tower/Cargo.toml`).
- **Rule 8 differential plan:** Concrete 6-case matrix (`D1`–`D6`) against `C:\Program Files\OrcaSlicer\orca-slicer.exe` using `target/orca-vendor` presets in `implementation-plan.md` Step 5.
- **Rule 9 deferral drafts** returned to the orchestrator for sequential numbering:
  1. Align existing `flush_multiplier` to `vector_scope = "extruder"` and support `E` blocks of `N*N` in `flush_volumes_matrix` (`wipe-tower`).
  2. `ToolOrdering::reorder_extruders_for_minimum_flush_volume`, `PresetBundle::get_full_flush_matrix`, and `GCode::append_full_config` pre-dump matrix scaling (no equivalent in-tree passes).
  3. Dual-channel `wipe_volume_ec` / `wipe_volume_nc` + `volume_to_purge` tower planning (`WipeTower::plan_toolchange`) and `WipeTowerEstimate::estimate_wipe_tower_footprint`.
  4. Multi-nozzle variant-slot indexing (`fi = get_filament_config_index(idx)`) for `filament_flush_temp_fast` (depends on ticket `235` / P97).
