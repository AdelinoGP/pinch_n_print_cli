---
packet: orca-feature-gaps_68_per-extruder-identity-geometry-tool-map
status: implemented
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

## Implementation closure record (2026-12-28)

Implemented on branch `pkt/68-per-extruder-identity-geometry-tool-map`.

### Files changed

- `crates/slicer-ir/src/resolved_config.rs`: added `extruder_offset` (`"string"`, default `"0x0"`, `VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES`) and `physical_extruder_map` (`"int-list"`, no default, `VectorScope::None`, `WHOLE_PRINT_ONLY_SCOPES`) rows to `HOST_RUNTIME_KEYS`; added `parse_extruder_offset_xy` and `parse_physical_extruder_map`; added the packet-68 schema/parser tests. Also caught up `omit_from_config_block_is_marked_on_the_declared_host_only_keys` with the already-declared packet-16 `support_interface_fill_holder` host-only key (a pre-existing roster miss exposed by running the res_config gate).
- `crates/slicer-config/src/resolution.rs`: added `ResolutionError::InvalidExtruderOffset` and `ResolutionError::InvalidPhysicalExtruderMap`; validated authored `extruder_offset` in every applied delta and added `resolution::resolve_physical_extruder_map`.
- `crates/slicer-gcode/src/emit.rs`: added `extruder_configs`/`filament_map` builder state on `DefaultGCodeEmitter`, `extruder_offset_for_tool`, offset subtraction on extrusion and travel XY moves (keeping unshifted model-space E), the mid-layer `ToolChange` continuity `Custom("Travel")` move, and the inter-object `next_start` shift.
- `crates/slicer-gcode/src/serialize.rs`: added `physical_extruder_map`/`filament_map` builder state on `DefaultGCodeSerializer`, the `[]` / canonical `[0]` identity guards in `physical_extruder_for`, remapping on `ToolChange` and `Temperature`, and canonical comma joining for the `extruder_offset` `coPoints` list in `CONFIG_BLOCK`.
- `crates/slicer-runtime/src/run.rs`: wired per-extruder configs + `filament_map` onto `DefaultGCodeEmitter`, and validated `physical_extruder_map` (emptied under an active IMEX plan so `ImexConfig::physical_tool_id` is never double-remapped) + `filament_map` onto `DefaultGCodeSerializer` in `run_slice_shared`.
- Tests: `crates/slicer-ir/src/resolved_config.rs` (packet-68 unit tests), `crates/slicer-config/tests/{registry_census_tdd,scope_eligibility_tdd,scope_resolution_tdd,typed_scope_ingestion_tdd}.rs`, `crates/slicer-gcode/tests/{gcode_emit_tdd,by_object_emission_tdd}.rs`, `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`, `crates/slicer-runtime/tests/integration/two_tier_tool_identity_run_path_tdd.rs`.
- Docs: `docs/config/host-keys.toml` (two `[host_runtime]` rows) and regenerated `docs/15_config_keys_reference.md` (480 module keys, 84 host keys, 33 Orca deviations).

### Deviations from the authored plan

- **Rule 8 D4 uses `--physical-extruder-map=0,1` (not the plan's literal `1,0`)** because the H2D preset's own `filament_map = 2,1` makes `physical_extruder_map = 1,0` an algebraic identity for the physical wire pair; `0,1` is the non-identity map that exposes the swap on both engines.
- **Rule 8 D2–D7 align the port to H2D's preset `filament_map = 2,1`** (`filament_map = ["2","1"]` in the port config; `--filament-map` is not a CLI-settable Orca option) and disable skirt/brim on both engines (`--skirt-loops=0 --brim-width=0`) so only the packet's offset/tool-map surface is measured.
- **D7 sequential model swaps object extruder assignments** (object 1 extruder 2, object 2 extruder 1) so the incoming second object is the offset `12x-3` extruder under H2D's `filament_map = 2,1`; Orca requires the objects farther apart for sequential clearance (object 2 at x 200–220), and both engines emit the shifted inter-object travel to `(198, 93)`.
- **Rule 8 D3 observation:** canonical `WipeTowerIntegration::post_process_wipe_tower_moves` inserts the extra `G1 X<tx-ox> Y<ty-oy>` continuity move at `[change_filament_gcode]` only on the prime-tower path; installed OrcaSlicer 2.5.1 emits no extra continuity move after a non-tower toolchange, while the port emits its explicit AC-3 `Custom("Travel")` continuity move after every offset-changing `ToolChange`. With prime tower enabled, Orca's post-`T0` travel differs between the offset run (`G1 X25.575 Y30.051`) and the equal-offset control (`G1 X31.04 Y27.051`), matching the canonical offset-aware tower postprocessing path.
- **Rule 8 D4 observation:** live OrcaSlicer emits the `M104 T<physical>` preheat/pre-cooling lines through the physical map (D2 first `M104 T0 S196`, D4 `M104 T1 S196`) while its bare `T` commands remain filament-index driven (`GCodeWriter::toolchange` does not consult `physical_extruder_map`). The port applies the map to both `ToolChange` and `Temperature` per AC-4; the preheat `M104 T` injection gap is already tracked by Rule 9 issue `300` (`printer-notes-xl-m104-1-and-physical-extruder-map-preheat`) and recorded as a deferral candidate below.
- **Rule 9 deferral drafts:** returned unnumbered below; no numbered issue files created on this branch, and `map.md` / `07_implementation_status.md` were left untouched.

### Verification results (closing tree)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — all exit 0 (48 lockfiles synced, 75 guests built, final check fresh). The synced guest lockfiles are included so `--check` stays exit 0 against the built guest artifacts.
- `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check` — exit 0 (`OK: doc 15 generated sections current (480 module keys, 84 host keys, 33 Orca deviation(s))`); `rg -q 'extruder_offset'` and `rg -q 'physical_extruder_map'` both match `docs/15_config_keys_reference.md`.
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s)`).
- `cargo xtask check-fmt` — exit 0 (`80 package(s) clean`).
- `cargo test -p slicer-ir --lib -- resolved_config imex::tests` — 47 passed, 0 failed.
- `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test typed_scope_ingestion_tdd --test scope_resolution_tdd` — 8 + 9 + 14 + 30 passed, 0 failed.
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test by_object_emission_tdd` — 22 + 51 passed, 0 failed.
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd` — 4 passed, 0 failed.
- `cargo test -p slicer-runtime --test integration -- two_tier_tool_identity_run_path_tdd gcode_header_thumbnail_config_blocks_tdd` — 31 passed, 0 failed.

### Rule 8 live differential

- OrcaSlicer: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code header `; generated by OrcaSlicer 2.5.1`.
- Presets: `target/orca-vendor` (`Bambu Lab A1 0.4 nozzle.json`, `0.20mm Standard @BBL A1.json`, `Bambu PLA Basic @BBL A1.json` for D1/D5; `Bambu Lab H2D 0.4 nozzle.json`, `0.20mm Standard @BBL H2D.json`, two `Bambu PLA Basic @BBL H2D.json` filaments for D2–D4/D6/D7).
- Models: `target/scratch/orca-diff-68/make_models.py` generates `cube20.stl` (20×20×10 mm), `two_tool.3mf` (object A x30–50 extruder 1, object B x130–150 extruder 2), `four_color.3mf` (four 10 mm cubes extruders 1–4), and `two_obj_seq.3mf` (object 1 x30–50 extruder 2, object 2 x200–220 extruder 1).
- Driver/evidence: `target/scratch/orca-diff-68/run_diff68.py`, `diff68_results.json`, `run_output.txt`, per-case `out/<case>/plate_1.gcode` and `port/<case>.gcode`.
- Orca command shape: `orca-slicer.exe --slice 0 --load-settings <machine>;<process> --load-filaments <filaments> --arrange 0 --enable-prime-tower=<0|1> --skirt-loops=0 --brim-width=0 --machine-start-gcode=START --machine-end-gcode=END --change-filament-gcode "T[next_filament_id]" [per-case overrides] --outputdir <dir> <model>`; D3 adds `--wipe-tower-x=30 --wipe-tower-y=30`.
- Port command shape: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <per-case JSON> --output <out.gcode> --no-progress-events`, with matching `line_width = 0.42`, `initial_layer_line_width = 0.5`, `skirt_loops = 0`, `brim_width = 0`, and the case's offset/map keys.

| Case | CLI / preset overrides | OrcaSlicer 2.5.1 | Port | Verdict |
|---|---|---|---|---|
| D1 default single extruder | A1 preset, `--extruder-offset=0x0`, unauthored map | `; extruder_offset = 0x0`; `; physical_extruder_map = 0` (preset default); no `T` lines; XY 100.21–119.79 × 80.21–99.79 (unshifted); zero continuity moves | `; extruder_offset = 0x0`; `physical_extruder_map` omitted (unauthored); no `T` lines; XY unshifted in port frame; zero continuity moves | Match on body parity points; CONFIG_BLOCK differs only in unauthored-map omission vs preset default |
| D2 `extruder_offset = 0x0,12x-3` | H2D preset, `--physical-extruder-map=1,0`; port `filament_map = ["2","1"]`; zero-offset control `0x0,0x0` | tool-0 bbox shifts `(30.21–49.79, 80.21–99.79)` → `(18.21–37.79, 83.21–102.79)` = (-12, +3); tool-1 unchanged `(130.21–149.79, 80.21–99.79)`; total abs E unchanged 1416.105 | tool-0 bbox shifts `(30.21–49.79, 80.21–99.79)` → `(18.21–37.79, 83.21–102.79)` = (-12, +3); tool-1 unchanged; total abs E unchanged 1431.150 | Match (offset vector and E invariance exact within each engine) |
| D3 mid-layer tool change continuity | D2 config; port layer path; Orca no-prime-tower path + prime-tower probe with `--enable-prime-tower=1 --wipe-tower-x=30 --wipe-tower-y=30` | No-prime-tower: `T1` followed by `M400`/`M104` toolchange block with no continuity move. Prime-tower offset run after `T0` emits `G1 X25.575 Y30.051` vs control `G1 X31.04 Y27.051` (offset-aware `post_process_wipe_tower_moves` branch) | After `T1` immediately emits `G0 X37.514 Y81.06 F7200` = last model XY `(37.514, 81.06)` (emitted `(25.514, 84.06)` under old `(12,-3)` offset) in the new `(0,0)` frame; `T0` followed by `G0 X118.21 Y83.21 F7200` = model `(130.21, 80.21)` minus new offset `(12,-3)`; zero-offset control `T1` followed directly by `;TYPE:Outer wall` (no continuity move) | Match on port AC-3; Orca's continuity branch is prime-tower-only (recorded observation) |
| D4 `physical_extruder_map` remap | H2D preset, `--physical-extruder-map=0,1` vs D2 `1,0`; port `physical_extruder_map = ["0","1"]`, `filament_map = ["2","1"]` | `M104 T` preheat/pre-cool lines swap: D2 first `M104 T0 S196 N0`; D4 first `M104 T1 S196 N0` (and subsequent T targets swap); bare `T` lines unchanged (`T1`/`T0` stream) because `GCodeWriter::toolchange` is filament-index driven | T stream swaps: D2 first emitted change `T1` → D4 `T0`, next D2 `T0` → D4 `T1`; port serializer applies the map to `ToolChange` and `Temperature` | Match on physical map swap for `M104 T` (Orca) vs `T`/`Temperature` (port AC-4); T-line remap scope note and preheat `M104` gap recorded (Rule 9) |
| D5 single-extruder 4-color AMS | A1 preset, 4 filaments, `--physical-extruder-map=0`; port `physical_extruder_map = ["0"]` | tool lines `T0,T1,T2,T3` (150 tool changes); no collapse; each cube unshifted at x 20/60/100/140 | tool lines `T0,T1,T2,T3` (150 tool changes); no collapse; each cube unshifted at x 20/60/100/140 | Match |
| D6 CONFIG_BLOCK | D2 keys both authored on H2D (`extruder_offset=0x0,12x-3`, `physical_extruder_map=1,0`) | `; extruder_offset = 0x0,12x-3`; `; physical_extruder_map = 1,0`; `; filament_map = 2,1` | `; extruder_offset = 0x0,12x-3`; `; physical_extruder_map = 1,0`; `; filament_map = 2,1` | Match |
| D7 2-object sequential with D2 offsets | H2D preset, `--print-sequence=by object`, `extruder_offset=0x0,12x-3`, `physical_extruder_map=1,0`; port matches | object 1 unshifted `(30.21–49.79, 80.21–99.79)`; object 2 shifted `(188.21–207.79, 83.21–102.79)`; inter-object travel `G1 X198 Y93 F60000` = bbox centre `(210, 90)` + (-12, +3) | object 1 (T1) unshifted `(30.21–49.79, 80.21–99.79)`; object 2 (T0) shifted `(188.21–207.79, 83.21–102.79)`; inter-object travel `G0 X198 Y93 F7200` | Match |

Unrecorded divergences found: none beyond the recorded T-line/preheat-M104 and non-tower continuity scope notes above (both listed as Rule 9 candidates below). Disabling skirt/brim on both engines keeps unrelated first-layer skirt/brim tool-change ordering out of the D2–D7 measurements.

### Rule 9 deferral drafts (unnumbered — orchestrator assigns IDs)

1. **Shed `extruder_type`, `master_extruder_id`, and `printer_extruder_variant` to the multi-nozzle filament-grouping engine.** All three still lack their real slicing-pipeline consumers (`FilamentGroup.cpp::calc_group_by_kmedoids`, `ToolOrdering.cpp::build_filament_group_context` / `get_recommended_filament_maps`, `Print.cpp::get_filament_unprintable_flow`, `PrintConfig.cpp::extend_extruder_variant`, `GCode.cpp::WipeTowerIntegration::append_tcr` / `GCode::set_extruder`); cross-link fold candidates `142` (`extruder_ams_count`, `has_filament_switcher`) and `143` (`nozzle_volume_type`).
2. **Reconcile `physical_extruder_map` scope on emitted `ToolChange` vs canonical `GCodeWriter::toolchange`.** Live Orca 2.5.1 leaves bare `T` commands filament-index driven and applies the physical map to `M104 T` preheat/pre-cool lines and wipe-tower `M104`/`M109`; the port remaps `ToolChange` and `Temperature` per packet AC-4. Decide whether to keep AC-4's wire-remap contract or move the T-remap to the `GCodeProcessor`-style consumer; overlaps existing Rule 9 issue `300`.
3. **Port `GCodeProcessor`-style multi-extruder preheat/pre-cool `M104 T<physical>` injection.** Live Orca emits `M104 T<physical> S<temp> N0 ;Multi extruder pre cooling/pre heating` around tool changes driven by `GCodeProcessor.cpp::add_M104_lines`; the port currently emits no such injection; overlaps existing Rule 9 issue `300`.
4. **Decide continuity-move scope on non-prime-tower toolchanges.** Canonical `WipeTowerIntegration::post_process_wipe_tower_moves` emits the offset-change continuity `G1` only inside the prime-tower path; the port emits its AC-3 `Custom("Travel")` continuity move for every offset-changing `ToolChange`. Confirm whether non-tower output should retain the extra move or gate it to wipe-tower toolchanges.
5. **Port `GCode::gcode_to_point` inverse conversion** (already recorded in Scope out): canonical adds back the active extruder offset when reading G-code back into scaled model points; PnP has no inverse reader.
6. **Belt-frame vs machine-frame ordering of `extruder_offset`** (already recorded in Scope out): `slicer_ir::belt::apply_to_gcode` runs after offset subtraction when `belt_printer = true`; standard non-belt prints are exact.
7. **Physical-extruder placeholders and wipe-tower M104/M109 formatting outside this packet** (already recorded in Scope out): `machine-gcode-emit` `first_tools`/`first_filaments`/`curr_physical_extruder_id`/`most_used_physical_extruder_id`, `old_extruder_variant`/`new_extruder_variant`, `wrapping_detection_gcode`; `WipeTowerWriter::format_line_M104`/`format_line_M109` physical target formatting belongs to ticket `209`.
