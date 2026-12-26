---
packet: orca-feature-gaps_68_per-extruder-identity-geometry-tool-map
status: draft
---

# Per-extruder XY offset, physical tool-map emission, and `printer_extruder_id` reconciliation

## Goal

Close the actionable emitter half of P32 (re-filed ticket [136](../../specs/orca-feature-gap/issues/136-author-packet-p32-per-extruder-keys-refiled.md)) on top of the implemented ADR-0075 seams from packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) with **zero declaration-only keys** (Authoring Rule 1):

1. Declare and wire `extruder_offset` in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, `field_type: "string"`, `default: Some("0x0")`, `vector_scope: VectorScope::Extruder`, `denied_scopes: EXTRUDER_CAPABLE_SCOPES`), validated via `slicer_ir::parse_orca_point_string`, and subtract the active tool's mapped extruder XY offset from every emitted XY `GCodeCommand::Move` in `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`), keeping volumetric `e_delta` in unshifted model space and emitting a continuity move when the offset changes across a mid-layer `ToolChange`.
2. Declare and wire `physical_extruder_map` in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, `field_type: "int-list"`, `default: None`, `vector_scope: VectorScope::None`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`), validated as a 0-based non-negative integer list, and apply logical-to-physical tool remapping in `DefaultGCodeSerializer::serialize_commands_chunk` (`crates/slicer-gcode/src/serialize.rs`) for `ToolChange` (`T<phys>`) and `Temperature` (`M104`/`M109`/`G10`).
3. Reconcile `printer_extruder_id` as **already declared and live** in `HOST_RUNTIME_KEYS` via `ImexConfig::physical_tool_id` (`crates/slicer-ir/src/imex.rs`, landed by ticket 09) — zero duplicate declaration — and verify it does not collide with `physical_extruder_map`.
4. **Shed** the three keys whose sole slicing-pipeline consumers live in the absent multi-nozzle filament-grouping engine (`extruder_type`, `master_extruder_id`, `printer_extruder_variant`) under Authoring Rules 1 and 9 — zero declarations in this packet — and hand them to a Rule 9 deferral ticket draft alongside fold candidates [142](../../specs/orca-feature-gap/issues/142-author-packet-p63-extruder-ams-count-refiled.md) (`extruder_ams_count`, `has_filament_switcher`) and [143](../../specs/orca-feature-gap/issues/143-author-packet-p64-nozzle-volume-type-tool-ordering-refiled.md) (`nozzle_volume_type`).

## Why

When [ticket 39](../../specs/orca-feature-gap/issues/39-author-packet-p32-extruder-nozzle-extruder-geometry-mapping-emitter.md) re-filed P32 as [ticket 136](../../specs/orca-feature-gap/issues/136-author-packet-p32-per-extruder-keys-refiled.md), all six remaining keys were blocked on the per-tool/per-extruder configuration model (now implemented as ADR-0075 by packet 54) and ticket 39 recorded all six as zero-occurrence. Re-grounding against the current tree and `OrcaSlicerDocumented` changes three things:

- **`printer_extruder_id` is no longer absent.** Tickets 09 (IMEX) and 10 (belt printer) landed `printer_extruder_id` in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), consumed live by `ImexConfig::physical_tool_id` (`crates/slicer-ir/src/imex.rs`) and parsed into `BeltConfig.extruder_ids` by `parse_belt_config` (`crates/slicer-ir/src/resolved_config.rs`).
- **`extruder_offset` and `physical_extruder_map` are now cleanly buildable on ADR-0075.** `VectorScope::Extruder`, `per_extruder_configs_map`, `ToolTopology::filament_map`, `slicer_ir::parse_orca_point_string`, and `ConfigSchemaRegistry::config_block_map_with_scopes` all already exist on `master`. No WIT bump, no `RegionMapIR` version bump, no guest WASM rebuild, and no edits to `modules/core-modules/machine-gcode-emit` (currently targeted by draft packet 66) are required.
- **`extruder_type`, `master_extruder_id`, and `printer_extruder_variant` still lack their entire feature.** Re-reading `OrcaSlicerDocumented` confirms their real slicing-pipeline consumers belong to `FilamentGroup.cpp` / `ToolOrdering.cpp::build_filament_group_context` / `Print::get_filament_unprintable_flow` / `extend_extruder_variant`, none of which exists in-tree. Declaring them here would violate Authoring Rule 1. Building the whole multi-nozzle filament-grouping engine inside a P32 emitter packet would bundle two unrelated features (and leave fold candidates `142` and `143` out of sync). Shedding them to one dedicated deferral ticket keeps packet 68 cohesive and fully rule-compliant.

## Scope

- In:
  - `crates/slicer-ir/src/resolved_config.rs`:
    - Add `extruder_offset` and `physical_extruder_map` rows to `HOST_RUNTIME_KEYS` (exact schema in Design notes).
    - Add `parse_extruder_offset_xy(value: &ConfigValue) -> Option<(f64, f64)>` (wrapping existing `parse_orca_point_string`) and `parse_physical_extruder_map(value: &ConfigValue) -> Result<Vec<u32>, ConfigResolutionError>` (0-based non-negative integers; accepts `Int`, integral `Float`, numeric `String`).
    - Update the in-file `HOST_RUNTIME_KEYS` unit tests.
  - `crates/slicer-config/src/resolution.rs`:
    - Add `ResolutionError::InvalidExtruderOffset { scope: ConfigScope, value: String }` and `ResolutionError::InvalidPhysicalExtruderMap { index: usize, value: i64 }`.
    - Validate `extruder_offset` in every `Global` and `Extruder(e)` delta that states it (fatal on malformed `"XxY"` strings or non-finite coordinates) and validate `physical_extruder_map` in `Global` during runtime scope resolution (or via a dedicated host helper `resolve_physical_extruder_map(&ScopedConfig)` called from `run_slice_shared`).
  - `crates/slicer-gcode/src/emit.rs`:
    - Add `extruder_configs: BTreeMap<u32, ResolvedConfig>` and `filament_map: Vec<u32>` fields on `DefaultGCodeEmitter`, plus builder methods `with_extruder_configs` and `with_filament_map` (default empty = `(0.0, 0.0)` offset, byte-identical to today).
    - Add `extruder_offset_for_tool(&self, tool: u32) -> (f32, f32)` mapping `tool` → `e = self.filament_map.get(tool as usize).copied().unwrap_or(0)` → `extruder_configs.get(&e)` (fallback `resolved_config`) → `parse_orca_point_string`.
    - Subtract `(ox, oy)` from every emitted XY `GCodeCommand::Move` in `DefaultGCodeEmitter::emit_instance` (path extrusion moves and anchored travel moves `tm.x`/`tm.y`) and `DefaultGCodeEmitter::emit_inter_object_block` (`next_start`), keeping volumetric `e_delta` computed from **unshifted** model-space coordinates.
    - Track `last_unshifted_xy: Option<(f32, f32)>` inside `emit_instance` across extrusion and travel moves; on a mid-layer `ToolChange { from, to, .. }`, when `extruder_offset_for_tool(from) != extruder_offset_for_tool(to)` and `last_unshifted_xy` is `Some((lx, ly))`, emit a travel continuity move `GCodeCommand::Move { x: Some(lx - new_ox), y: Some(ly - new_oy), z: None, e: None, f: Some(self.travel_feedrate_mm_per_min()), role: ExtrusionRole::Custom("Travel".to_string()) }` immediately after the `ToolChange`.
  - `crates/slicer-gcode/src/serialize.rs`:
    - Add `physical_extruder_map: Vec<u32>` and `filament_map: Vec<u32>` fields on `DefaultGCodeSerializer`, plus builder methods `with_physical_extruder_map` and `with_filament_map`.
    - Add `physical_extruder_for(&self, tool: u32) -> u32` (exact identity guards in Design notes so unauthored `[]` and canonical single-extruder default `[0]` never collapse AMS tools `T1..Tn`).
    - Apply `physical_extruder_for` in `DefaultGCodeSerializer::serialize_commands_chunk` for `GCodeCommand::ToolChange { to, .. }` and `GCodeCommand::Temperature { tool, celsius, wait }`.
  - `crates/slicer-runtime/src/run.rs`:
    - Wire `.with_extruder_configs(per_extruder_configs_map.clone())` and `.with_filament_map(topology.filament_map.clone())` onto `DefaultGCodeEmitter::new_with_config(...)` in `run_slice_shared`.
    - Wire `physical_extruder_map` (validated via `resolve_physical_extruder_map`; omitted when `imex_plan.active` so `ImexConfig::physical_tool_id` is never double-remapped) and `topology.filament_map.clone()` onto `DefaultGCodeSerializer::with_extrusion_mode(...)` in `run_slice_shared`.
  - Update `HOST_RUNTIME_KEYS` roster/lock artifacts:
    - `docs/config/host-keys.toml` (add `extruder_offset` and `physical_extruder_map` under `[host_runtime]`) and `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`.
    - `crates/slicer-config/tests/registry_census_tdd.rs` and `crates/slicer-config/tests/scope_eligibility_tdd.rs`.
- Out:
  - `extruder_type`, `master_extruder_id`, and `printer_extruder_variant` (shed to Rule 9 deferral ticket draft for the multi-nozzle filament-grouping engine, alongside [142](../../specs/orca-feature-gap/issues/142-author-packet-p63-extruder-ams-count-refiled.md) and [143](../../specs/orca-feature-gap/issues/143-author-packet-p64-nozzle-volume-type-tool-ordering-refiled.md)).
  - `machine-gcode-emit` physical-extruder placeholders (`first_tools`, `first_filaments`, `curr_physical_extruder_id`, `most_used_physical_extruder_id`), `old_extruder_variant`/`new_extruder_variant`, and `wrapping_detection_gcode` (Rule 9 deferral ticket draft; keeps this packet disjoint from draft packet `orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`).
  - `WipeTowerWriter::format_line_M104` / `format_line_M109` physical tool target formatting inside the wipe-tower body (belongs to the prime-tower stack re-authoring workstream, ticket [209](../../specs/orca-feature-gap/issues/209-reauthor-prime-tower-stack.md)).
  - `GCode::gcode_to_point` inverse conversion (this port does not re-parse emitted G-code coordinates back into scaled model points; Rule 9 note).
  - Belt-frame vs machine-frame ordering of `extruder_offset` when `belt_printer = true` (documented divergence below; standard non-belt prints are exact).
  - Zero `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) edits (Authoring Rule 2).
  - Zero edits to `modules/core-modules/` manifests, WIT definitions, or `RegionMapIR` wire version (no guest WASM rebuild needed).

## Depends on

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — supplies `ConfigScope::Extruder(u32)`, `VectorScope::Extruder`, `ToolTopology::filament_map`, `per_extruder_configs_map`, and `ConfigSchemaRegistry::config_block_map_with_scopes`.

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

### Key disposition table (Authoring Rules 1, 3, 6, 9)

Zero declaration-only keys in packet 68. Every ticket-136 key is accounted for below (`extruder_colour` was already closed by [ticket 39](../../specs/orca-feature-gap/issues/39-author-packet-p32-extruder-nozzle-extruder-geometry-mapping-emitter.md)):

| Key | Packet 68 disposition | Host channel / type / default / `vector_scope` / `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Evidence / deferral |
|---|---|---|---|---|
| `extruder_offset` | **Added & wired** | `HOST_RUNTIME_KEYS`, `"string"`, `Some("0x0")`, `VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES` | `GCode.cpp::GCode::point_to_gcode`, `GCode.hpp::WipeTowerIntegration` ctor, `GCode.cpp::WipeTowerIntegration::post_process_wipe_tower_moves` | AC-1, AC-2, AC-3, AC-7, AC-N1 |
| `physical_extruder_map` | **Added & wired** | `HOST_RUNTIME_KEYS`, `"int-list"`, `None`, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES` | `GCode.cpp::GCode::_do_export`, `GCode::generate_timelapse_gcode`, `GCode/WipeTower.cpp::WipeTowerWriter::format_line_M104`/`format_line_M109`, `GCode/GCodeProcessor.cpp` tool-change `real_tool` | AC-4, AC-5, AC-7, AC-N2 |
| `printer_extruder_id` | **Already live (unchanged)** | `HOST_RUNTIME_KEYS`, `"int-list"`, `Some("1")`, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES` *(existing row from tickets 09/10)* | `PrintConfig.cpp::extend_extruder_variant`, `ParameterUtils.cpp::get_index_for_extruder_parameter`, `GCode/GCodeProcessor.cpp::GCodeProcessor::apply_config` | AC-6 (existing `ImexConfig::physical_tool_id` preserved; canonical variant-slot role deferred with `printer_extruder_variant`) |
| `extruder_type` | **Shed (not declared)** | — | `GCode/ToolOrdering.cpp::build_filament_group_context` (`prefer_non_model_filament`), `GCode/GCodeProcessor.cpp` (`has_mixed_extruder_types`), `PrintConfig.cpp::get_index_for_extruder` | Rule 9 deferral draft (absent `FilamentGroup` engine; cross-linked to 142/143) |
| `master_extruder_id` | **Shed (not declared)** | — | `GCode/ToolOrdering.cpp::build_filament_group_context`, `ToolOrdering::get_recommended_filament_maps`, `FilamentGroup.cpp::FilamentGroup::calc_group_by_kmedoids`, `GCode.hpp::WipeTowerIntegration` ctor | Rule 9 deferral draft (absent `FilamentGroup` engine; cross-linked to 142/143) |
| `printer_extruder_variant` | **Shed (not declared)** | — | `Print.cpp::Print::get_filament_unprintable_flow`, `GCode.cpp::WipeTowerIntegration::append_tcr` & `GCode::set_extruder`, `PrintConfig.cpp::extend_extruder_variant` | Rule 9 deferral draft (absent `FilamentGroup` + variant-array machinery; cross-linked to 142/143) |

### Why `extruder_offset` uses `"string"` + `VectorScope::Extruder`

Canonical OrcaSlicer declares `extruder_offset` as `coPoints` (`default { Vec2d(0, 0) }`), serialized on the wire as `"XxY"` strings (e.g., `["0x0", "18x0"]`). Declaring it as `field_type: "float-list"` would trigger flat-list concatenation instead of per-extruder scoping under ADR-0075. Declaring it as `field_type: "string"`, `default: Some("0x0")`, `vector_scope: VectorScope::Extruder`:

- Explodes `["0x0", "18x0"]` in `ConfigIngestor::tolerant` (`crates/slicer-config/src/ingestion.rs`) so `"0x0"` lands in `Global` (never clobbering lower-tier scopes for extruder `0`) and `"18x0"` lands in `Extruder(1)`.
- Accepts explicit scoped overrides such as `extruder_config:1:extruder_offset = "-2.5x1.25"`.
- Reuses `slicer_ir::parse_orca_point_string` (`crates/slicer-ir/src/resolved_config.rs`) for parsing `(f64, f64)` with finite-coordinate checking.
- Reconstructs canonical `; extruder_offset = 0x0,18x0` in `CONFIG_BLOCK` automatically via `ConfigSchemaRegistry::config_block_map_with_scopes` (`crates/slicer-config/src/lib.rs`) when `topology.extruder_count > 1`, and stays `; extruder_offset = 0x0` for single-extruder prints.

### Exact offset subtraction & continuity move semantics

Canonical `GCode::point_to_gcode` (`OrcaSlicerDocumented/src/libslic3r/GCode.cpp`) computes:

```text
gcode_xy = unscale(point) + m_origin - extruder_offset[filament_map[tool]]
```

In `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`):

- `extruder_offset_for_tool(tool)`:
  1. `let extruder = self.filament_map.get(tool as usize).copied().unwrap_or(0);`
  2. Read `extensions.get("extruder_offset")` from `self.extruder_configs.get(&extruder)`, falling back to `self.resolved_config.extensions.get("extruder_offset")`.
  3. Parse via `slicer_ir::parse_orca_point_string(s)` → `(ox as f32, oy as f32)`. Absence or default `"0x0"` returns `(0.0, 0.0)`.
- **Single-axis travel move preservation:** For a travel move with `(tm.x, tm.y)`, shift only `Some` axes (`tm.x.map(|x| x - ox)`, `tm.y.map(|y| y - oy)`). Pure-Z moves (`x: None, y: None`) stay untouched.
- **Unshifted `e_delta` invariant:** Compute 3D move distance `(dx, dy, dz)` and `e_delta` from the unshifted model-space `point` and `prev_point`. Non-zero `extruder_offset` must never change `e` values or `metadata.filament_used_mm`.
- **Mid-layer toolchange continuity move:** Inside `emit_instance`, track `last_unshifted_xy: Option<(f32, f32)>`, updated whenever a `Move` emits `x` and/or `y` (replacing only the present axes). On a mid-layer `ToolChange { from, to, .. }`, after pushing `GCodeCommand::ToolChange`, let `(old_ox, old_oy) = self.extruder_offset_for_tool(tc.from_tool)` and `(new_ox, new_oy) = self.extruder_offset_for_tool(tc.to_tool)`. If `(old_ox, old_oy) != (new_ox, new_oy)` and `let Some((lx, ly)) = last_unshifted_xy`, push:
  ```rust
  GCodeCommand::Move {
      x: Some(lx - new_ox),
      y: Some(ly - new_oy),
      z: None,
      e: None,
      f: Some(self.travel_feedrate_mm_per_min()),
      role: ExtrusionRole::Custom("Travel".to_string()),
  }
  ```
  (mirrors `WipeTowerIntegration::post_process_wipe_tower_moves`'s extra `G1 X<tx - ox> Y<ty - oy>` continuity move when the active offset changes at `[change_filament_gcode]`). When offsets are equal (including default `(0, 0)`), emit zero extra moves.
- **By-object inter-instance travel:** In `DefaultGCodeEmitter::emit_inter_object_block`, shift `next_start` by `extruder_offset_for_tool(next_first_tool)` (because `ToolChange` to `next_first_tool` precedes the XY travel).
- **Recorded divergence (belt printers):** `slicer_ir::belt::apply_to_gcode` (`crates/slicer-ir/src/belt.rs`) runs after `emit_instance` inside `DefaultGCodeEmitter::emit_from_reconciled_layers`, so on `belt_printer = true` the offset is subtracted before the belt rotation/remap rather than in the final machine frame. Standard non-belt prints are unaffected.

### Exact `physical_extruder_map` remapping & AMS/IMEX safety guards

Canonical `physical_extruder_map` is **0-based** (`coInts`, default `{0}` — unlike 1-based `filament_map`). `DefaultGCodeSerializer` (`crates/slicer-gcode/src/serialize.rs`) translates logical tool indices to physical wire indices without mutating logical `tool_index` inside `GCodeIR` (so `extruder_offset_for_tool`, `filament_per_tool`, `retract_length_for_tool`, and `pressure_advance_command_for_tool` stay strictly consistent in logical space):

```rust
fn physical_extruder_for(&self, tool: u32) -> u32 {
    if self.physical_extruder_map.is_empty()
        || (self.physical_extruder_map.len() == 1 && self.physical_extruder_map[0] == 0)
    {
        return tool;
    }
    let logical_extruder = self.filament_map.get(tool as usize).copied().unwrap_or(tool);
    self.physical_extruder_map
        .get(logical_extruder as usize)
        .copied()
        .unwrap_or(logical_extruder)
}
```

Why each guard is load-bearing:
1. **`is_empty()`:** Unauthored `physical_extruder_map` is an identity no-op (`T0, T1, T2, T3` preserved).
2. **`len() == 1 && [0]`:** Canonical single-extruder presets serialize `physical_extruder_map = ["0"]`. Without this guard, a single-extruder 4-color AMS print (`filament_map = [0, 0, 0, 0]`) carrying that default would collapse `T1`, `T2`, `T3` to `T0`.
3. **Two-hop chain `filament_map[tool]` → `physical_extruder_map[logical_extruder]`:** Matches canonical `GCode::_do_export`'s `match_physical_extruder_for_each_filament` (maps logical extruder → physical extruder). When `filament_map` is empty (direct serializer unit tests), `logical_extruder` falls back to `tool`, matching `GCodeProcessor.cpp`'s `tool_number < m_physical_extruder_map.size() ? m_physical_extruder_map[tool_number] : tool_number`.
4. **IMEX mutual exclusion:** When `imex_plan.active` is `true`, `slicer_ir::imex::apply_imex_to_gcode` (`crates/slicer-ir/src/imex.rs`) has already rewritten `ToolChange.to` via `ImexConfig::physical_tool_id` (driven by `printer_extruder_id`). `run_slice_shared` therefore passes an empty `physical_extruder_map` to `DefaultGCodeSerializer` when `imex_plan.active` is `true` so physical IDs are never double-remapped.

### Note on `printer_extruder_id` (already live, dual-meaning divergence)

`printer_extruder_id` is already declared in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, `int-list`, default `"1"`, `WHOLE_PRINT_ONLY_SCOPES`). Its live behaviour-changing consumer today is `ImexConfig::physical_tool_id` (`crates/slicer-ir/src/imex.rs`, 1-based physical tool ID per nozzle grid slot, padded with `i + 1` when short). `parse_belt_config` (`crates/slicer-ir/src/resolved_config.rs`) also parses it into `BeltConfig.extruder_ids`, though `crates/slicer-ir/src/belt.rs` does not currently read `extruder_ids`. Canonical OrcaSlicer's `extend_extruder_variant` (`PrintConfig.cpp`) pairs `printer_extruder_id` with `printer_extruder_variant` to reshape variant-indexed option arrays; that variant-slot role is deferred alongside `printer_extruder_variant` in the Rule 9 filament-grouping deferral draft.

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_fff_params`: declares `extruder_offset` (`coPoints`, default `{ Vec2d(0, 0) }`), `physical_extruder_map` (`coInts`, default `{0}`), `printer_extruder_id` (`coInts`, default `{1}`, `nocli`), `printer_extruder_variant` (`coStrings`, default `{"Direct Drive Standard"}`, `nocli`), `extruder_type` (`coEnums`, default `ExtruderType::etDirectDrive`), and `master_extruder_id` (`coInt`, default `1`).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::point_to_gcode` (both `Point` and `Point3` overloads): subtracts `EXTRUDER_CONFIG(extruder_offset)` from `unscale(point) + m_origin`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::gcode_to_point`: inverse addition of `m_config.extruder_offset.get_at(extruder->extruder_id())` when an active extruder is assigned (not ported; no inverse reader in PnP).
- `OrcaSlicerDocumented/src/libslic3r/GCode.hpp` `WipeTowerIntegration` constructor: builds `m_extruder_offsets` via `print_config.extruder_offset.get_at(filament_map[idx] - 1)` (fallback `master_extruder_id.value - 1`).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `WipeTowerIntegration::post_process_wipe_tower_moves`: subtracts active `m_extruder_offsets[tool]` and emits an extra `G1 X<tx - ox> Y<ty - oy>` continuity move when the offset changes at `[change_filament_gcode]`. *(Note: `GCode.cpp`'s `transform_gcode` uses a hardcoded local `Vec2f extruder_offset(0, 0)` and does **not** read the config key.)*
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::_do_export` (`match_physical_extruder_for_each_filament` lambda): remaps `first_filaments` / `first_tools` and `first_non_support_filaments` through `config.physical_extruder_map.get_at(extruder_id)`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::generate_timelapse_gcode` and `insert_wrapping_detection_gcode` (in `GCode::process_layer`): sets `most_used_physical_extruder_id` / `curr_physical_extruder_id` via `m_config.physical_extruder_map.get_at(...)` (deferred to placeholder ticket draft).
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower.cpp` `WipeTowerWriter::format_line_M104` / `WipeTowerWriter::format_line_M109`: emits `T{m_physical_extruder_map[target_extruder]}` (deferred to prime-tower ticket `209`).
- `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp`: maps `tool_number < m_physical_extruder_map.size() ? m_physical_extruder_map[tool_number] : tool_number` on preheat/cooldown `M104`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` `build_filament_group_context` & `ToolOrdering::get_recommended_filament_maps` and `OrcaSlicerDocumented/src/libslic3r/FilamentGroup.cpp` (`calc_group_by_kmedoids`, exhaustive scorer): consumers of `extruder_type` (`prefer_non_model_filament`) and `master_extruder_id` (shed to deferral draft).
- `OrcaSlicerDocumented/src/libslic3r/Print.cpp` `Print::get_filament_unprintable_flow`, `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `extend_extruder_variant`, `OrcaSlicerDocumented/src/libslic3r/ParameterUtils.cpp` `get_index_for_extruder_parameter`, and `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `WipeTowerIntegration::append_tcr` / `GCode::set_extruder`: consumers of `printer_extruder_variant` (shed to deferral draft).

## Acceptance criteria

All tests comply with `docs/22_test_quality.md`: independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, and test comments naming the canonical oracle function.

- **AC-1** Host schema & array-explosion guard. `HOST_RUNTIME_KEYS` declares `extruder_offset` (`"string"`, `Some("0x0")`, `VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES`) and `physical_extruder_map` (`"int-list"`, `None`, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES`), and keeps `printer_extruder_id` intact. `ConfigIngestor::tolerant` explodes `extruder_offset = ["0x0", "18x-2.5"]` so `"0x0"` lands in `Global` and `"18x-2.5"` lands in `Extruder(1)`. `cargo test -p slicer-config --test typed_scope_ingestion_tdd -- extruder_offset_explodes_per_extruder` and `cargo test -p slicer-config --test registry_census_tdd`
- **AC-2** Non-default `extruder_offset` shifts emitted XY and keeps `e_delta` invariant. With `filament_map = [0, 1]`, `extruder_configs[0]` at `"0x0"`, and `extruder_configs[1]` at `"18x-2.5"`, a layer containing tool-0 and tool-1 entities emits tool-0 XY unchanged, shifts every tool-1 XY `Move` (extrusion and travel) by `(-18.0, +2.5)`, leaves pure-Z travel moves unshifted, and yields `metadata.filament_used_mm` identical to an equal `(0, 0)`-offset control run. `cargo test -p slicer-gcode --test gcode_emit_tdd -- extruder_offset_shifts_xy_and_preserves_e`
- **AC-3** Mid-layer `ToolChange` continuity move & by-object travel shift.
  - Mid-layer `ToolChange` from tool 0 (`0x0`) to tool 1 (`18x0`) after an extrusion ending at model `(50.0, 40.0)` emits a `G0`/`Custom("Travel")` continuity move to `(32.0, 40.0)` immediately after `ToolChange`; when both tools share `(0, 0)`, zero continuity move is emitted.
  - In a 2-object sequential print where object 1 uses tool 0 (`0x0`) and object 2 uses tool 1 (`10x5`), `emit_inter_object_block` shifts object 2's `next_start` travel by `(-10.0, -5.0)`.
  - `cargo test -p slicer-gcode --test gcode_emit_tdd -- extruder_offset_toolchange_continuity_move` and `cargo test -p slicer-gcode --test by_object_emission_tdd -- extruder_offset_shifts_inter_object_travel`
- **AC-4** `physical_extruder_map` remaps `ToolChange` and `Temperature` wire indices. With `physical_extruder_map = [1, 0]` and `filament_map = [0, 1]`, `DefaultGCodeSerializer::serialize_commands_chunk` serializes `ToolChange { to: 0 }` as `T1`, `ToolChange { to: 1 }` as `T0`, `Temperature { tool: 0, celsius: 210.0, wait: false }` as `M104 T1 S210`, and `Temperature { tool: 1, celsius: 230.0, wait: true }` as `M109 T0 S230` (and with `GcodeFlavor::RepRapFirmware`, `G10 P1 S210`). Multi-filament mapping `filament_map = [0, 0, 1]` with `physical_extruder_map = [1, 0]` maps tools `0, 1 → T1` and tool `2 → T0`. `cargo test -p slicer-gcode --test gcode_emit_tdd -- physical_extruder_map_remaps_tool_and_temp`
- **AC-5** `physical_extruder_map` identity guards protect AMS prints. Empty `[]` and canonical single-extruder default `[0]` leave `ToolChange { to: 0..=3 }` serialized verbatim as `T0`, `T1`, `T2`, `T3` even when `filament_map = [0, 0, 0, 0]`. `cargo test -p slicer-gcode --test gcode_emit_tdd -- physical_extruder_map_default_keeps_ams_tools`
- **AC-6** `printer_extruder_id` live IMEX path intact and mutually exclusive with `physical_extruder_map`. `ImexConfig::physical_tool_id` continues mapping 1-based `printer_extruder_id = [2, 1]` to physical `T1`/`T0` when `is_imex = true`, and `run_slice` does not double-remap an active IMEX plan through `physical_extruder_map`. `cargo test -p slicer-ir --lib -- imex::tests` and `cargo test -p slicer-runtime --test integration -- two_tier_tool_identity_run_path_tdd::imex_skips_physical_extruder_map`
- **AC-7** Full `run_slice` + `CONFIG_BLOCK` end-to-end parity. A 2-extruder slice with `nozzle_diameter = ["0.4", "0.6"]`, `extruder_offset = ["0x0", "12x-3"]`, `filament_map = ["1", "2"]`, and `physical_extruder_map = ["1", "0"]` emits `; extruder_offset = 0x0,12x-3` and `; physical_extruder_map = 1,0` (or equivalent serialized int-list) in `CONFIG_BLOCK`, shifts tool-1 XY coordinates by `(-12.0, +3.0)` with unchanged `filament_used_mm`, and emits swapped physical `T1`/`T0`. A default single-extruder slice emits unchanged coordinates, unchanged `T` commands, and omits `physical_extruder_map`. `cargo test -p slicer-runtime --test integration -- two_tier_tool_identity_run_path_tdd::extruder_offset_and_physical_map_end_to_end`
- **AC-N1** Malformed `extruder_offset` rejected fatally. `"18"`, `"18x0x5"`, `"NaNx0"`, `"axb"` in `Global` or `extruder_config:1:extruder_offset` fail resolution with `ResolutionError::InvalidExtruderOffset` naming the scope and raw value; `object:obj1:extruder_offset = "1x0"` fails with `ResolutionError::ScopeDenied`. `cargo test -p slicer-config --test scope_resolution_tdd -- invalid_extruder_offset_is_fatal`
- **AC-N2** Invalid `physical_extruder_map` rejected fatally. Negative entries (`[-1, 0]`), non-integer strings (`["abc"]`), and non-list/scoped statements (`extruder_config:0:physical_extruder_map = [0]`) fail with `ResolutionError::InvalidPhysicalExtruderMap` / `ResolutionError::ScopeDenied`. `cargo test -p slicer-config --test scope_resolution_tdd -- invalid_physical_extruder_map_is_fatal`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` (AGENTS.md §Test Discipline).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo test -p slicer-ir --lib -- resolved_config imex::tests 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test typed_scope_ingestion_tdd --test scope_resolution_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- two_tier_tool_identity_run_path_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 5.

## Docs impact

- `docs/config/host-keys.toml`: add `extruder_offset` and `physical_extruder_map` under `[host_runtime]` (verified by `host_runtime_keys_match_constants` in `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`).
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` and verify `cargo xtask gen-config-docs --check` exits `0`. Check: `rg -q 'extruder_offset' docs/15_config_keys_reference.md && rg -q 'physical_extruder_map' docs/15_config_keys_reference.md`
- `docs/specs/orca-feature-gap/map.md` (orchestrator commit, outside concurrent authoring): record ticket `136` resolved, file the two Rule 9 deferral tickets from ticket `136`'s Answer, and cross-link `142`/`143`.
