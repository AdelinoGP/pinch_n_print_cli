---
packet: orca-feature-gaps_67_mmu-hardware-wipe-tower
status: implemented
legacy_id: P21 (ticket 28 / ticket 119, + ticket 26 extruder_printable_* + ticket 172 Tier D wipe-tower family)
---

# MMU SEMM unload/load choreography, ramming parameters, and multi-extruder tower bounds

## Goal

Close ticket [119](../../specs/orca-feature-gap/issues/119-author-packet-p21-mmu-hardware-wipe-tower-refiled.md) (P21) using the two-tier Extruder/Tool config model implemented by [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) ([ADR-0075](../../adr/0075-two-tier-extruder-and-tool-config-model.md)) and the existing `wipe-tower` + `machine-gcode-emit` module seams established by ticket [209](../../specs/orca-feature-gap/issues/209-reauthor-prime-tower-stack.md) (`_20`, `_03`, `_04`). Zero new core modules, zero WIT changes, zero typed `ResolvedConfig` additions, zero `ORCA_CONFIG_PADDING` edits:

1. **SEMM Type2 unload/cooling/stamping/dwell/park/load choreography on `modules/core-modules/machine-gcode-emit`** (`PostPass::GCodePostProcess`): declare the 5 P21 hardware keys (`cooling_tube_retraction`, `cooling_tube_length`, `parking_pos_retraction`, `extra_loading_move`, `high_current_on_filament_swap`), the 10 per-tool Tier D unload/load/cooling/stamping/dwell keys (`vector_scope = "tool"`), and `single_extruder_multi_material` (`bool`, default `true`), co-declaring `enable_filament_ramming` identically to [`orca-feature-gaps_03_prime-tower-interface-and-ramming`](../orca-feature-gaps_03_prime-tower-interface-and-ramming/packet.spec.md) and emitting canonical `WipeTower2::toolchange_Unload` / `WipeTower2::toolchange_Load` / `WipeTowerWriter2::set_extruder_trimpot` sequences around each wipe-tower tool change run.
2. **Ramming parameter parsing, multi-tool ramming, and `filament_minimal_purge_on_wipe_tower` ADR-0075 migration on `modules/core-modules/wipe-tower`** (`PostPass::LayerFinalization`): declare `single_extruder_multi_material`, `filament_ramming_parameters`, `filament_multitool_ramming`, `filament_multitool_ramming_volume`, and `filament_multitool_ramming_flow`; migrate existing `filament_minimal_purge_on_wipe_tower` from `float-list` to scalar `float` with `vector_scope = "tool"`; and compute canonical `ramming_depth` / `ram_y_step` / `tool_ramming_enabled` inside `plan_tower_depths` and `generate_purge_paths`.
3. **Multi-extruder shared printable bed and per-extruder printable height on `modules/core-modules/wipe-tower`** (`vector_scope = "extruder"`): declare `extruder_printable_area` (`string`, canonical `coPointsGroups` wire format) and `extruder_printable_height` (`float`, `0.0`–`1000.0`, `0.0` = unspecified) to enforce canonical `Print::get_extruder_shared_printable_polygon` → `WipeTower::set_shared_print_bed` corner clamping and `WipeTower::is_valid_last_layer` skipping using `slicer_sdk::host::{extruder_count, extruder_for_tool}`.
4. **Coordinate `wait_for_temp_on_wipe_tower` with `single_extruder_multi_material`:** once `single_extruder_multi_material` is live here, enforce canonical `WipeTower2::wait_for_temp_enabled` (`wait_for_temp_on_wipe_tower && !single_extruder_multi_material`) inside `machine-gcode-emit`, retiring the temporary divergence recorded in [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md).

**Key accounting (23 ticket-119 keys + 2 gate keys):** **22** of ticket 119's 23 keys are active and live here (`1` already live and migrated: `filament_minimal_purge_on_wipe_tower`), **1** gate key is newly owned here (`single_extruder_multi_material`), **1** gate key is co-declared from `_03` (`enable_filament_ramming`), and **1** ticket-119 key (**`filament_change_length`**) is **excluded** under Authoring Rules 1 & 3 because `WipeTower2.cpp` has zero read sites (Type1 / dual-nozzle only; Rule 9 deferral ticket draft returned in ticket 119's Answer). Zero declaration-only keys.

## Why

Ticket [28](../../specs/orca-feature-gap/issues/28-author-packet-p21-extruder-nozzle-mmu-hardware-wipe-tower.md) deferred P21 solely because three prerequisites were absent: (a) a per-tool / per-extruder config model, (b) `single_extruder_multi_material` and `enable_filament_ramming` gates, and (c) a G-code writer seam for choreography interleaved with tower geometry. All three are now resolved or cleanly specified:

- **ADR-0075 landed (packet 54):** `VectorScope::Tool`, `VectorScope::Extruder`, `ConfigView::for_tool`, `ConfigView::for_extruder`, `slicer_sdk::host::{tool_count, extruder_count, extruder_for_tool}`, and `config_block_map_with_scopes` are all live in the tree.
- **Re-seam onto `machine-gcode-emit` (Authoring Rule 4, ticket 209 precedent):** `modules/core-modules/wipe-tower` runs at `PostPass::LayerFinalization`, where `FinalizationOutputBuilder` (`crates/slicer-sdk/src/traits.rs`) can emit `ExtrusionPath3D` geometry only — not `M907 E750`/`M906 E750`, `G4 S<t>`/`G4 P<ms>`, `M900 K0`/`SET_PRESSURE_ADVANCE ADVANCE=0`/`M572 D<n> S0`, `M400`/`G4 S0`, or stationary/preview-suppressed `G1 E... F...` unload/park/load moves. `modules/core-modules/machine-gcode-emit` (`PostPass::GCodePostProcess`) already owns `GcodeOutputBuilder` (`push_move`, `push_retract`, `push_unretract`, `push_raw`, `push_comment`, `push_temperature`, `push_tool_change`), `FlavorClass`, and (via `_03`) the maximal `ExtrusionRole::WipeTower` run scanner. Hosting the SEMM choreography there avoids adding a new core module or bumping WIT/IR schemas.
- **No `ORCA_CONFIG_PADDING` collision (Authoring Rule 2):** confirmed against `ORCA_CONFIG_PADDING` and `ORCA_CONFIG_REJECTED_KEYS` (`crates/slicer-gcode/src/serialize.rs`) — none of these 24 keys appears in either table. `single_extruder_multi_material` appears only in the `viewer_consumed` test pin inside `padding_never_fabricates_viewer_consumed_keys` (`crates/slicer-gcode/src/serialize.rs`), which forbids *padding* from fabricating it; declaring it as a live manifest key emits its real effective value in `CONFIG_BLOCK` instead.
- **`filament_minimal_purge_on_wipe_tower` drift repaired:** `04-asset-tier-assignment.md` still described it as "zero tree occurrences", but `modules/core-modules/wipe-tower/wipe-tower.toml` already declares it as `float-list` (`min = 0.0`, fallback `DEFAULT_MINIMAL_PURGE = 15.0`). Migrating it to scalar `float` with `vector_scope = "tool"` aligns it with ADR-0075 and removes the one-off manual list indexing.
- **Rule 3 exclusion of `filament_change_length`:** re-reading `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower2.cpp` confirms zero read sites for `filament_change_length`. Its only slicing-pipeline reads live in Type1/BBS `WipeTower::set_toolchange` and `WipeTower::plan_toolchange` (`WipeTower.cpp`, gated on `is_need_ramming` = `!are_filaments_same_nozzle`) and `WipeTowerEstimate.cpp::estimate_wipe_tower_footprint` (`dual_nozzle`). Declaring it before `wipe_tower_type` and multi-nozzle filament grouping exist would violate Authoring Rule 1.

## Scope

- In:
  - `modules/core-modules/wipe-tower/wipe-tower.toml`:
    - Add 7 `[config.schema.*]` tables: `single_extruder_multi_material`, `filament_ramming_parameters`, `filament_multitool_ramming`, `filament_multitool_ramming_volume`, `filament_multitool_ramming_flow`, `extruder_printable_area`, `extruder_printable_height`.
    - Migrate existing `[config.schema.filament_minimal_purge_on_wipe_tower]` from `type = "float-list"` (no `default`) to `type = "float"`, `vector_scope = "tool"`, `default = 15.0`, `min = 0.0`, `denied_scopes = TOOL_CAPABLE`.
  - `modules/core-modules/wipe-tower/src/lib.rs`:
    - Read `single_extruder_multi_material` and `enable_filament_ramming` (owned by `_03`).
    - Parse `filament_ramming_parameters` (`m_semm == true`) or `filament_multitool_ramming*` (`m_semm == false`) per tool via `config.for_tool(tool)` (with root `config.get` fallback for unit tests).
    - Compute `tool_ramming_enabled(tool)` and canonical `ramming_depth` / `ram_y_step` inside `plan_tower_depths` and the `toolchange_Unload` ramming band (upgrading `_03`'s fixed `y_step` band when `do_ramming` is true; preserving `belt_floor.clip_polyline_above_floor` and `belt_purge_tower_enabled` early return).
    - Migrate `minimal_purge_for(tool)` to read scalar `filament_minimal_purge_on_wipe_tower` via `config.for_tool(tool)` (fallback root `config.get`, then `DEFAULT_MINIMAL_PURGE = 15.0`).
    - Read per-extruder `extruder_printable_area` via `config.for_extruder(e)` (also accepting `#`-delimited `ConfigOptionPointsGroups::serialize` form on root when child views are absent) and enforce `Print::get_extruder_shared_printable_polygon` → `WipeTower::set_shared_print_bed` containment for every validated tower corner (including `_20` brim and `_04` rotated wall vertices when present).
    - Read per-extruder `extruder_printable_height` via `config.for_extruder(e)` (mapped via `slicer_sdk::host::extruder_for_tool(tool)`), track `last_layer_id[extruder_id]`, and enforce `WipeTower::is_valid_last_layer` on multi-extruder prints (`extruder_count() >= 2 && height > 0.0`).
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`:
    - Add 16 new `[config.schema.*]` tables: `single_extruder_multi_material`, 5 P21 hardware keys (`cooling_tube_retraction`, `cooling_tube_length`, `parking_pos_retraction`, `extra_loading_move`, `high_current_on_filament_swap`), and 10 per-tool Tier D SEMM keys (`filament_unloading_speed_start`, `filament_unloading_speed`, `filament_loading_speed_start`, `filament_loading_speed`, `filament_cooling_moves`, `filament_cooling_initial_speed`, `filament_cooling_final_speed`, `filament_stamping_distance`, `filament_stamping_loading_speed`, `filament_toolchange_delay`).
    - Co-declare identically: `enable_filament_ramming` (matching `_03`), `wipe_tower_x`, `prime_tower_width` (matching `wipe-tower.toml`), plus no-`default` host-key co-declarations for `line_width` and `travel_speed` (avoiding `RegistryWarning::ModuleDefaultForHostKey`; `enable_prime_tower` is already co-declared by `_20`).
  - `modules/core-modules/machine-gcode-emit/src/lib.rs`:
    - Gate `_20`'s `wait_for_temp_on_wipe_tower` with `!single_extruder_multi_material` (`WipeTower2::wait_for_temp_enabled`).
    - Emit canonical SEMM unload/cooling/stamping/dwell/park/load/trimpot sequences on each maximal `ExtrusionRole::WipeTower` tool-change run when `enable_prime_tower && single_extruder_multi_material && enable_filament_ramming`.
  - Tests:
    - NEW `modules/core-modules/wipe-tower/tests/mmu_hardware_config_schema_tdd.rs` (schema + ADR-0075 `vector_scope` + `filament_change_length` absence).
    - NEW `modules/core-modules/machine-gcode-emit/tests/semm_choreography_tdd.rs` (unload ladder, cooling shuttle, stamping, dwell, park sign, load ladder, trimpot flavor branching, `wait_for_temp_enabled` gate, zero-move guards).
    - Extend `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` (update `minimal_purge` fixture to scalar + `tool_views`, add ramming-parameter parsing & multitool-ramming tests).
    - Extend `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs` (`extruder_printable_area` shared-bed intersection & `extruder_printable_height` `is_valid_last_layer` tests).
    - Extend `modules/core-modules/wipe-tower/tests/finalization_live_tdd.rs` (update `filament_minimal_purge_on_wipe_tower` literal from list to scalar).
    - Extend `crates/slicer-config/tests/registry_assembly_tdd.rs` (shared `single_extruder_multi_material`, `enable_filament_ramming`, `wipe_tower_x`, `prime_tower_width`, `line_width`, `travel_speed` reconciliation).
    - Extend `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (bounds, negative `extra_loading_move`, denied scopes for tool/extruder/whole-print keys).
    - Extend `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs` (leakage guard).
  - Rebuild `wipe-tower` and `machine-gcode-emit` guest WASM via `cargo xtask build-guests`.
  - Regenerate `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
- Out:
  - `filament_change_length` — excluded (Rule 1 & Rule 3: Type1 / dual-nozzle only; zero read sites in `WipeTower2.cpp`; Rule 9 deferral draft returned in ticket 119's Answer).
  - `wipe_tower_type` (`type1`/`type2` selector) — already deferred by ticket 209.
  - `single_extruder_multi_material_priming` front-edge priming lines (`WipeTower2::prime`), `m_is_mk4mmu3` cold-ramming/`M591` sniffing, `GCode.cpp` `is_ramming` travel-to-tower gating, `boundary_wipe_start` wipe-row quantization, and lifting `M907`/`M906`/`M900`/`M572`/`G4`/`M400` into typed `GCodeCommand` variants in `crates/slicer-gcode/src/flavor.rs` — Rule 9 deferral drafts returned in ticket 119's Answer.
  - `WipeTower2::toolchange_Unload`'s `new_temperature` `M104` emission and `cold_ramming` temperature delay (already handled by `_03`/`66` thermal seams; avoiding duplicate `M104`).
  - Zero `ORCA_CONFIG_PADDING` edits, zero new core modules, zero WIT changes, zero new typed `ResolvedConfig` fields.

## Depends on

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — supplies `VectorScope::Tool`, `VectorScope::Extruder`, `ConfigView::{for_tool, for_extruder}`, `slicer_sdk::host::{tool_count, extruder_count, extruder_for_tool}`, and `config_block_map_with_scopes`.
- [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) (`status: draft`, FORWARD-DEP) — supplies `machine-gcode-emit` per-tool config lookup helper conventions (`tool_config_value`).
- [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md) (`status: draft`, FORWARD-DEP) — supplies `plan_tower_depths`, `enable_prime_tower` co-declaration on `machine-gcode-emit.toml`, and `wait_for_temp_on_wipe_tower` (whose `!single_extruder_multi_material` gate closes here).
- [`orca-feature-gaps_03_prime-tower-interface-and-ramming`](../orca-feature-gaps_03_prime-tower-interface-and-ramming/packet.spec.md) (`status: draft`, FORWARD-DEP) — owns `enable_filament_ramming` on `wipe-tower.toml`, supplies the ramming band inside `generate_purge_paths`, and supplies the maximal `ExtrusionRole::WipeTower` run scanner in `machine-gcode-emit/src/lib.rs`.
- Recommended landing order: `66` → `20` → `03` → `04` → `67`.

## Design notes

### Key disposition table (Authoring Rules 1, 3, 4, 6)

Zero declaration-only keys. Scope aliases:
- `WHOLE_PRINT_ONLY = ["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]`
- `TOOL_CAPABLE = ["object", "layer_range", "modifier", "paint_semantic"]`
- `EXTRUDER_CAPABLE = ["object", "layer_range", "modifier", "paint_semantic"]` (matches ADR-0075 `crates/slicer-config` convention; `Extruder(e) < Tool(f)`).

| Key | Owner(s) | Type | Default | Bounds | `vector_scope` | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Non-default AC |
|---|---|---|---|---|---|---|---|---|
| `single_extruder_multi_material` *(gate, new)* | `wipe-tower`, `machine-gcode-emit` | `bool` | `true` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::WipeTower2` ctor, `wait_for_temp_enabled`, `toolchange_Unload`, `toolchange_Load`, `set_extruder` | AC-2, AC-7, AC-8, AC-11 |
| `enable_filament_ramming` *(co-decl from `_03`)* | `machine-gcode-emit` | `bool` | `true` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::WipeTower2` ctor, `toolchange_Unload`, `toolchange_Load`; `WipeTower2.hpp::tool_ramming_enabled` | AC-2, AC-6, AC-8 |
| `cooling_tube_retraction` | `machine-gcode-emit` | `float` | `91.5` | `min = 0.0` | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::WipeTower2` ctor, `toolchange_Unload` (retract ladder & park) | AC-2, AC-5 |
| `cooling_tube_length` | `machine-gcode-emit` | `float` | `5.0` | `min = 0.0` | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::WipeTower2` ctor, `toolchange_Unload` (ladder, shuttle, stamping, park) | AC-2, AC-3, AC-4, AC-5 |
| `parking_pos_retraction` | `machine-gcode-emit` | `float` | `92.0` | `min = 0.0` | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::WipeTower2` ctor, `toolchange_Unload` (park), `toolchange_Load` (load ladder) | AC-5, AC-6 |
| `extra_loading_move` | `machine-gcode-emit` | `float` | `-2.0` | none *(negatives valid)* | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::WipeTower2` ctor, `toolchange_Load` (`edist`) | AC-6 |
| `high_current_on_filament_swap` | `machine-gcode-emit` | `bool` | `false` | — | `"none"` | `WHOLE_PRINT_ONLY` | `WipeTower2.cpp::WipeTower2` ctor, `tool_change` (`750`/`550`), `toolchange_Load` (`550`), `WipeTowerWriter2::set_extruder_trimpot` | AC-7 |
| `filament_unloading_speed_start` | `machine-gcode-emit` | `float` | `100.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Unload` (first 15 mm retract) | AC-2 |
| `filament_unloading_speed` | `machine-gcode-emit` | `float` | `90.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Unload` (0.70/0.20/0.10 ladder & stamping retract) | AC-2, AC-4 |
| `filament_loading_speed_start` | `machine-gcode-emit` | `float` | `3.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Load` (0.20 phase) | AC-6 |
| `filament_loading_speed` | `machine-gcode-emit` | `float` | `28.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Load` (0.70 & 0.10 phases) | AC-6 |
| `filament_cooling_moves` | `machine-gcode-emit` | `int` | `4` | `[0, 20]` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Unload` (shuttle loop count; `0` disables) | AC-3 |
| `filament_cooling_initial_speed` | `machine-gcode-emit` | `float` | `2.2` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Unload` (`speed_inc`) | AC-3 |
| `filament_cooling_final_speed` | `machine-gcode-emit` | `float` | `3.4` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Unload` (`speed_inc`) | AC-3 |
| `filament_stamping_distance` | `machine-gcode-emit` | `float` | `0.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Unload` (stamping between cooling moves) | AC-4 |
| `filament_stamping_loading_speed` | `machine-gcode-emit` | `float` | `0.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Unload` (stamping feed) | AC-4 |
| `filament_toolchange_delay` | `machine-gcode-emit` | `float` | `0.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `toolchange_Unload` (`wait_command`) | AC-5 |
| `filament_ramming_parameters` | `wipe-tower` | `string` | `"120 100 6.6 6.8 7.2 7.6 7.9 8.2 8.7 9.4 9.9 10.0\| 0.05 6.6 0.45 6.8 0.95 7.8 1.45 8.3 1.95 9.7 2.45 10 2.95 7.6 3.45 7.6 3.95 7.6 4.45 7.6 4.95 7.6"` | none | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder` (space-delimited before `\|`), `set_toolchange` (`ramming_depth`) | AC-9 |
| `filament_multitool_ramming` | `wipe-tower` | `bool` | `false` | — | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder` (`!m_semm`), `WipeTower2.hpp::tool_ramming_enabled` | AC-10 |
| `filament_multitool_ramming_volume` | `wipe-tower` | `float` | `10.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder` (`multitool_ramming_time = vol / flow`) | AC-10 |
| `filament_multitool_ramming_flow` | `wipe-tower` | `float` | `10.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder` (`ramming_speed = [flow]`) | AC-10 |
| `filament_minimal_purge_on_wipe_tower` *(migrated)* | `wipe-tower` | `float` | `15.0` | `min = 0.0` | `"tool"` | `TOOL_CAPABLE` | `WipeTower2.cpp::set_extruder`, `extract_wipe_volumes`, `save_on_last_wipe`; `Print.cpp::_make_wipe_tower` | AC-12 |
| `extruder_printable_area` *(from ticket 26)* | `wipe-tower` | `string` | *(none — empty)* | none | `"extruder"` | `EXTRUDER_CAPABLE` | `Print.cpp::get_extruder_shared_printable_polygon` → `WipeTower::set_shared_print_bed`; `Config.hpp::ConfigOptionPointsGroups` | AC-13 |
| `extruder_printable_height` *(from ticket 26)* | `wipe-tower` | `float` | `0.0` | `[0.0, 1000.0]` | `"extruder"` | `EXTRUDER_CAPABLE` | `Print.cpp::get_extruder_printable_height`, `WipeTower.cpp::is_valid_last_layer` | AC-14 |

Reader-only co-declarations on `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: `wipe_tower_x` (`float`, default `10.0`, `[0.0, 300.0]`), `prime_tower_width` (`float`, default `60.0`, `[1.0, 100.0]`), `line_width` (`float`, **no `default`**, host-owned in `ResolvedConfig`), `travel_speed` (`float`, **no `default`**, host-owned in `SPEED_KEYS`). `enable_prime_tower` is already co-declared by `_20`.

**Excluded ticket-119 key (Rule 1 & Rule 3):** `filament_change_length` (`PrintConfig.cpp::init_fff_params`, `coFloats`, default `10.0`) — zero read sites in `WipeTower2.cpp`; Type1/dual-nozzle only (`WipeTower.cpp::set_toolchange` / `plan_toolchange`, `WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`). Rule 9 deferral draft returned in ticket 119's Answer.

### Part 1 — Exact SEMM choreography arithmetic (`modules/core-modules/machine-gcode-emit`)

Triggered around each maximal `ExtrusionRole::WipeTower` run associated with a `GCodeCommand::ToolChange { from: old_tool, to: new_tool, .. }` when `enable_prime_tower && single_extruder_multi_material && enable_filament_ramming`. All per-tool unloading/cooling/stamping/dwell parameters read `old_tool`; loading parameters read `new_tool` (canonical `m_current_tool` before and after `toolchange_Change`). Tower span in X: `xl = wipe_tower_x + line_width`, `xr = wipe_tower_x + prime_tower_width - line_width` for unload (`0.75 * line_width` inset for load); anchor `old_x = xl`, `turning_point = xr` (matching `toolchange_Unload`'s `xl` entry when `m_left_to_right = true`). All feedrates in G-code `F` words are `mm/s * 60.0`.

1. **Pre-unload trimpot (`WipeTower2::tool_change` → `WipeTowerWriter2::set_extruder_trimpot`):** if `high_current_on_filament_swap`, emit `M907 E750` (Marlin/other), `M906 E750` (RepRapFirmware), or nothing (Klipper).
2. **Disable linear advance (`WipeTowerWriter2::disable_linear_advance`):** emit `M900 K0` (Marlin/other), `SET_PRESSURE_ADVANCE ADVANCE=0` (Klipper), or `M572 D<old_tool> S0` (RepRapFirmware) before unload/cooling.
3. **Unload retraction ladder (`WipeTower2::toolchange_Unload`, when `cooling_tube_retraction != 0.0 || cooling_tube_length != 0.0`):**
   - `total_retraction_distance = cooling_tube_retraction + cooling_tube_length / 2.0 - 15.0` (15.0 mm reserved for the initial post-ramming retract).
   - Emit four retracts (at defaults `91.5, 5.0`: `total_retraction_distance = 79.0`, sum `15.0 + 55.3 + 15.8 + 7.9 = 94.0` mm):
     - `push_retract(15.0, unloading_speed_start * 60.0, RetractMode::Gcode)`
     - `push_retract(0.70 * total_retraction_distance, 1.0 * unloading_speed * 60.0, RetractMode::Gcode)`
     - `push_retract(0.20 * total_retraction_distance, 0.5 * unloading_speed * 60.0, RetractMode::Gcode)`
     - `push_retract(0.10 * total_retraction_distance, 0.3 * unloading_speed * 60.0, RetractMode::Gcode)`
4. **Cooling shuttle & stamping (`WipeTower2::toolchange_Unload`, when `cooling_moves > 0 && cooling_tube_length != 0.0`):**
   - `speed_inc = (cooling_final_speed - cooling_initial_speed) / (2.0 * cooling_moves as f32 - 1.0)`.
   - `stamping_dist_e = filament_stamping_distance + cooling_tube_length / 2.0`.
   - For `i in 0..cooling_moves`:
     - If `i > 0 && filament_stamping_distance != 0.0 && filament_stamping_loading_speed > 0.0`:
       - `stamping_turning_point = clamp(old_x + 20.0 * dir, xl, xr)`.
       - If `stamping_dist_e > 5.0`: `load_move_x_advanced(stamping_turning_point, stamping_dist_e - 5.0, stamping_loading_speed, 200.0)` then `load_move_x_advanced(cent, 5.0, stamping_loading_speed, travel_speed)` then travel back to `cent`.
       - Else: `load_move_x_advanced_there_and_back(stamping_turning_point, stamping_dist_e, stamping_loading_speed, travel_speed)`.
       - Stationary `push_retract(stamping_dist_e, unloading_speed * 60.0, RetractMode::Gcode)`.
     - Cooling pair (guard `speed > 0.0` to avoid div-by-zero):
       - `s0 = cooling_initial_speed + speed_inc * (2.0 * i as f32)` → `load_move_x_advanced(turning_point, cooling_tube_length, s0, 50.0)`
       - `s1 = s0 + speed_inc` → `load_move_x_advanced(old_x, -cooling_tube_length, s1, 50.0)`
   - Helper `load_move_x_advanced(farthest_x, loading_dist, loading_speed, max_x_speed)`:
     - `time = (loading_dist / loading_speed).abs()`, `x_distance = (farthest_x - x).abs()`, `x_speed = x_distance / time`.
     - If `x_speed > max_x_speed`: `x_distance = max_x_speed * time; x_speed = max_x_speed;`.
     - Emit `G1 X<end_x> Y<y> E<loading_dist> F<x_speed * 60.0>` via `push_move` (`ExtrusionRole::WipeTower`).
   - Helper `load_move_x_advanced_there_and_back(farthest_x, e_dist, e_speed, x_speed)`:
     - `time = (e_dist / e_speed).abs()`, `x_max_dist = (farthest_x - x).abs()`, `x_dist = x_speed * time`.
     - `n = (x_dist / (2.0 * x_max_dist) + 1.0).trunc() as usize`, `r = 2.0 * n as f32 * x_max_dist / x_dist`, `end_x = x + dir * x_max_dist / r`.
     - Emit `n` out-and-back pairs, each with `e = e_dist / (2.0 * n as f32)` and `f = x_speed * 60.0`.
5. **Dwell & park (`WipeTower2::toolchange_Unload` & `WipeTower.cpp::wait_command`):**
   - If `filament_toolchange_delay > 0.0`: emit `G4 P<round(delay * 1000)>` (Klipper) or `G4 S<delay, 3 dp>` (Marlin/other).
   - `e_park = -cooling_tube_length / 2.0 + parking_pos_retraction - cooling_tube_retraction`.
   - If `e_park != 0.0`: `push_retract(e_park, 2000.0, RetractMode::Gcode)` (note sign: at defaults `92.0, 5.0, 91.5`, `e_park = -2.0`, so `retract(-2.0, 2000.0)` pushes **+2.0 mm forward**).
6. **Toolchange flush (`WipeTower.cpp::flush_planner_queue_command`):** emit `M400` (Klipper) or `G4 S0` (Marlin/other) bracketing `ToolChange`.
7. **Load ladder (`WipeTower2::toolchange_Load`, when `parking_pos_retraction != 0.0 || extra_loading_move != 0.0`):**
   - `edist = parking_pos_retraction + extra_loading_move` (at defaults `92.0 + (-2.0) = 90.0` mm).
   - `push_unretract(0.2 * edist, 60.0 * loading_speed_start, RetractMode::Gcode)`
   - `load_move_x_advanced(turning_point, 0.7 * edist, loading_speed, 50.0)`
   - `load_move_x_advanced(old_x, 0.1 * edist, 0.1 * loading_speed, 50.0)`
   - Travel back to `old_x`.
8. **Post-load / post-tower trimpot reset:** if `high_current_on_filament_swap`, emit `M907 E550` (Marlin/other), `M906 E550` (RepRapFirmware), or nothing (Klipper).
9. **Coordination with `_20`:** update the `wait_for_temp_on_wipe_tower` guard in `machine-gcode-emit/src/lib.rs` to `wait_for_temp_on_wipe_tower && !single_extruder_multi_material` (`WipeTower2::wait_for_temp_enabled`).

### Part 2 — Ramming parameters, multitool ramming, minimal purge migration, and multi-extruder bounds (`modules/core-modules/wipe-tower`)

1. **Ramming parameter resolution (`WipeTower2::set_extruder`):**
   - When `single_extruder_multi_material == true`: split `filament_ramming_parameters` on `'|'`, parse space-separated floats from the prefix: first token ÷ `100.0` → `ramming_line_width_multiplicator`, second token ÷ `100.0` → `ramming_step_multiplicator`, remaining tokens → `ramming_speed: Vec<f32>` (each representing `0.25` s).
   - When `single_extruder_multi_material == false`: `multitool_ramming = filament_multitool_ramming && vol > 0.0 && flow > 0.0`, `ramming_line_width_multiplicator = 2.0`, `ramming_step_multiplicator = 1.0`, `ramming_speed = vec![flow]`, `multitool_ramming_time = if flow > 0.0 { vol / flow } else { 0.0 }`.
   - `tool_ramming_enabled(tool) = (single_extruder_multi_material && enable_filament_ramming) || multitool_ramming(tool)`.
   - `ramming_volume = (if single_extruder_multi_material { 0.25 } else { multitool_ramming_time }) * ramming_speed.iter().sum::<f32>()`.
   - `ram_line_width = line_width * ramming_line_width_multiplicator`, `ram_y_step = ram_line_width * ramming_step_multiplicator`.
   - `ramming_depth = if tool_ramming_enabled(tc.from_tool) { ((ramming_volume / (ram_line_width * layer_height * usable_width)).trunc() + 1.0) * ram_y_step } else { 0.0 }`.
   - Reserves `ramming_depth` inside `plan_tower_depths` and uses `ram_y_step` for `_03`'s ramming band (zero extra entities when `tool_ramming_enabled` is false).
2. **`filament_minimal_purge_on_wipe_tower` migration:**
   - Replace `float-list` declaration with scalar `type = "float"`, `default = 15.0`, `min = 0.0`, `vector_scope = "tool"`, `denied_scopes = TOOL_CAPABLE`.
   - Read per-tool value via `config.for_tool(to_tool).and_then(|v| v.get_float("filament_minimal_purge_on_wipe_tower")).or_else(|| config.get_float("filament_minimal_purge_on_wipe_tower")).unwrap_or(DEFAULT_MINIMAL_PURGE as f64) as f32`.
   - Existing `effective_purge_volume` (`max(minimum, planned - absorbed)`) logic is unchanged.
3. **`extruder_printable_area` shared-bed check (`Print::get_extruder_shared_printable_polygon` → `WipeTower::set_shared_print_bed`):**
   - Canonical `ConfigOptionPointsGroups` (`Config.hpp`) serializes each extruder polygon as `"x0xy0,x1xy1,..."` (`vserialize()`) or joins extruders with `'#'` (`serialize()`).
   - When `slicer_sdk::host::extruder_count() >= 2`, collect per-extruder polygons from `config.for_extruder(e)` (falling back to `#`-split on root `extruder_printable_area` when child views are absent). If every extruder `0..extruder_count()` parses to `>= 3` valid vertices via `slicer_ir::parse_orca_point_string`, validate every tower corner `(cx, cy)` against `point_in_polygon(cx, cy, &poly_e)` for **every** extruder `e` (equivalent to containment in their intersection polygon, requiring zero boolean-clipping crate). Fail with `ModuleError::fatal(3, ...)` naming `extruder_printable_area`, the extruder index, and `(cx, cy)`.
   - On single-extruder (`extruder_count() < 2`), absent, or any degenerate (`< 3` vertices) polygon, fall back to `self.printable_area` (matching canonical).
4. **`extruder_printable_height` last-layer skip (`WipeTower::is_valid_last_layer`):**
   - Precompute `last_layer_id[extruder_id]` over `layers` using `extruder_id = slicer_sdk::host::extruder_for_tool(tool).unwrap_or(0)`.
   - When `slicer_sdk::host::extruder_count() >= 2`, `height = extruder_printable_height(extruder_id) > 0.0`, `layer_id == last_layer_id[extruder_id]`, and `layer_z > height`, skip that extruder's purge / finish-layer emission. Single-extruder or `height == 0.0` (canonical nullable default) leaves all layers untouched.

### Recorded divergences (re-derive `DEV-###` IDs at closure via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`)

- **Re-seam of SEMM G-code choreography onto `machine-gcode-emit`:** canonical emits `toolchange_Unload` / `toolchange_Load` inside `WipeTower2.cpp` during G-code export. Hosting it in `machine-gcode-emit` (`PostPass::GCodePostProcess`) preserves PnP's geometry-vs-command stage boundary with zero new core modules or WIT changes.
- **Unresolved `filament_change_length` (excluded):** Type1/dual-nozzle only; deferred until `wipe_tower_type` and multi-nozzle grouping exist (Rule 9 draft returned in ticket 119's Answer).
- **Default-slice impact of `single_extruder_multi_material = true`:** canonical defaults (`single_extruder_multi_material = true`, `enable_filament_ramming = true`, `cooling_tube_retraction = 91.5`, `cooling_tube_length = 5.0`, `parking_pos_retraction = 92.0`, `extra_loading_move = -2.0`) are all non-zero, so multi-tool prints with `enable_prime_tower = true` emit SEMM unload/cooling/park/load moves by default (matching canonical `WipeTower2.cpp`). Single-material prints (`enable_prime_tower = false` or zero `ToolChange`s) are untouched.
- **Point-in-all-polygons vs explicit polygon intersection:** mathematically identical for corner containment without adding a boolean-clipping dependency inside `wipe-tower`.
- **`extruder_printable_height == 0.0` treated as unset:** matches canonical nullable `{0}` (`BuildVolume.cpp` fallback to `printable_height`) so default slices never suppress layers at `z > 0.0`.
- **No `m_is_mk4mmu3`, `single_extruder_multi_material_priming`, `boundary_wipe_start`, or `GCode::is_ramming` travel gating:** Rule 9 deferral drafts returned in ticket 119's Answer.

### Guest WASM & coordinate constraints

- Coordinate system: both modules operate in plain mm `f32` (`docs/08_coordinate_system.md`); never port `scale_()` / `unscale()`.
- Guest WASM: editing `wipe-tower` or `machine-gcode-emit` dirties both guests. Run `cargo xtask build-guests --check` and judge strictly by exit code (`0` fresh, `1` stale, `3` infra error; `AGENTS.md` §Guest WASM Staleness).

## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_fff_params`: declarations, types, defaults, and bounds for all 24 active keys plus excluded `filament_change_length`.
- `OrcaSlicerDocumented/src/libslic3r/Config.hpp` `ConfigOptionPointsGroups` (`serialize`, `vserialize`, `deserialize`): `#`-delimited groups of comma-separated `x0xy0` points.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower2.cpp` `WipeTower2::WipeTower2` ctor, `wait_for_temp_enabled`, `set_extruder`, `set_toolchange`, `tool_change`, `toolchange_Unload`, `toolchange_Load`, `WipeTowerWriter2::{load_move_x_advanced, load_move_x_advanced_there_and_back, set_extruder_trimpot, disable_linear_advance}`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower2.hpp` `tool_ramming_enabled`, `boundary_wipe_start_enabled`.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTower.cpp` `wait_command`, `flush_planner_queue_command`, `WipeTower::is_valid_last_layer`, `WipeTower::set_toolchange` & `plan_toolchange` (confirming `filament_change_length` is Type1-only).
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTowerEstimate.cpp` `estimate_wipe_tower_footprint` (confirming `filament_change_length` is dual-nozzle/Type1 only).
- `OrcaSlicerDocumented/src/libslic3r/Print.cpp` `get_extruder_shared_printable_polygon`, `get_extruder_printable_height`.
- `OrcaSlicerDocumented/src/libslic3r/BuildVolume.cpp` `BuildVolume::BuildVolume` (height fallback).

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, and test comments naming the canonical oracle function.

- **AC-1** Manifest schema guard & `filament_change_length` exclusion. `wipe-tower.toml` declares all 8 keys (7 new + migrated scalar `filament_minimal_purge_on_wipe_tower`); `machine-gcode-emit.toml` declares all 16 new keys plus identical co-declarations (`enable_filament_ramming`, `wipe_tower_x`, `prime_tower_width`, and no-`default` `line_width`, `travel_speed`); `filament_change_length` is absent from both manifests; `assemble_registry` reconciles all shared declarations cleanly with zero new `ModuleDefaultForHostKey` warnings. `cargo test -p wipe-tower --test mmu_hardware_config_schema_tdd 2>&1 | tee target/test-output.log` and `cargo test -p slicer-config --test registry_assembly_tdd 2>&1 | tee target/test-output.log`
- **AC-2** Unload retraction ladder (`WipeTower2::toolchange_Unload`). With `enable_prime_tower = true`, `single_extruder_multi_material = true`, `enable_filament_ramming = true`, `cooling_tube_retraction = 91.5`, `cooling_tube_length = 5.0`, tool 0 `filament_unloading_speed_start = 100.0`, `filament_unloading_speed = 90.0`: emits exact 4 retracts `15.0 @ F6000`, `55.3 @ F5400`, `15.8 @ F2700`, `7.9 @ F1620` (total `94.0` mm). Changing tool 0 to `unloading_speed = 60.0` scales the last three feedrates to `3600`/`1800`/`1080` while tool 1 stays unaffected. Setting `cooling_tube_retraction = 0.0` and `cooling_tube_length = 0.0` emits zero unload retracts. `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
- **AC-3** Cooling shuttle (`WipeTower2::toolchange_Unload`). With `cooling_tube_length = 5.0`, `filament_cooling_moves = 2`, `filament_cooling_initial_speed = 2.0`, `filament_cooling_final_speed = 5.0`: `speed_inc = (5.0 - 2.0) / (4 - 1) = 1.0`, emitting 4 alternating moves (`E+5.0` / `E-5.0`) at filament speeds `2.0, 3.0, 4.0, 5.0` mm/s clamped by `max_x_speed = 50.0`. Setting `filament_cooling_moves = 0` emits zero cooling moves (disabling the shuttle use of `cooling_tube_length`). `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
- **AC-4** Stamping between cooling moves (`WipeTower2::toolchange_Unload`). With `filament_cooling_moves = 2`, `cooling_tube_length = 5.0`, `filament_stamping_distance = 1.0`, `filament_stamping_loading_speed = 20.0`: emits zero stamping on `i = 0`, and on `i = 1` emits `stamping_dist_e = 3.5` mm (`<= 5.0` branch: `load_move_x_advanced_there_and_back`) plus stationary retract `3.5 @ F<unloading_speed * 60>`. With `filament_stamping_distance = 4.0` (`stamping_dist_e = 6.5 > 5.0`), emits the `1.5` mm / `5.0` mm split branch. With `0.0`, emits zero stamping. `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
- **AC-5** Dwell & cooling park sign (`WipeTower2::toolchange_Unload` & `wait_command`). With `filament_toolchange_delay = 1.5`: Marlin emits `G4 S1.500`, Klipper emits `G4 P1500`; `0.0` emits no dwell. With defaults `(91.5, 5.0, 92.0)`, `e_park = -2.5 + 92.0 - 91.5 = -2.0` emits `Retract { length: -2.0, speed: 2000.0 }` (forward `+2.0` mm); with `parking_pos_retraction = 100.0`, `e_park = 6.0` emits `Retract { length: 6.0, speed: 2000.0 }`. `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
- **AC-6** Load ladder (`WipeTower2::toolchange_Load`). With `parking_pos_retraction = 92.0`, `extra_loading_move = -2.0` (`edist = 90.0`), tool 1 `filament_loading_speed_start = 4.0`, `filament_loading_speed = 30.0`: emits `Unretract { length: 18.0, speed: 240.0 }`, fast X-move `E63.0`, slow X-move `E9.0`, and return travel. Changing `extra_loading_move = 8.0` yields `edist = 100.0` (`20.0`, `70.0`, `10.0`). Setting `enable_filament_ramming = false` omits unload, cooling, park, and load entirely. `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
- **AC-7** High-current trimpot & flavor branching (`WipeTowerWriter2::set_extruder_trimpot`). With `high_current_on_filament_swap = true`: Marlin emits `M907 E750` before unload and `M907 E550` after load/tower; RepRapFirmware emits `M906 E750` / `M906 E550`; Klipper emits neither. With `false` (default) or `single_extruder_multi_material = false`, neither is emitted. `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
- **AC-8** `single_extruder_multi_material` gate & `wait_for_temp_enabled` closure. With `single_extruder_multi_material = false`: zero SEMM unload/cooling/stamping/dwell/park/load/trimpot commands are emitted, and `wait_for_temp_on_wipe_tower = true` activates deferred wait. With `single_extruder_multi_material = true` and `wait_for_temp_on_wipe_tower = true`, deferred wait is suppressed (matching `WipeTower2::wait_for_temp_enabled`). `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
- **AC-9** `filament_ramming_parameters` parsing (`WipeTower2::set_extruder` & `set_toolchange`). With `single_extruder_multi_material = true` and tool 0 set to `"120 100 6.6 10.0| 0.05 6.6"`, `ramming_line_width_multiplicator = 1.2`, `ramming_step_multiplicator = 1.0`, `ramming_volume = 0.25 * 16.6 = 4.15` mm³ — changing `ramming_speed` changes `ramming_depth` proportionally and preserves `tool_views[1]` independently. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-10** Multi-tool ramming (`!m_semm`). With `single_extruder_multi_material = false`, tool 0 `filament_multitool_ramming = true`, `volume = 12.0`, `flow = 6.0`, tool 1 `filament_multitool_ramming = false`: tool 0 reserves `ramming_volume = 12.0` mm³ (`multitool_ramming_time = 2.0` s, `ramming_line_width_multiplicator = 2.0`), while tool 1 reserves `0.0`. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-11** Bounds & scope rejections + generated docs. `cooling_tube_retraction = -1.0`, `cooling_tube_length = -0.1`, `parking_pos_retraction = -1.0`, `filament_cooling_moves = 21`, `filament_minimal_purge_on_wipe_tower = -1.0`, `extruder_printable_height = 1001.0`, `tool_config:0:cooling_tube_length = 10.0` (denied scope), and `extruder_config:0:single_extruder_multi_material = false` (denied scope) fail validation naming the key; `extra_loading_move = -5.0`, `tool_config:1:filament_cooling_moves = 0`, and `extruder_config:1:extruder_printable_height = 180.0` pass. `docs/15_config_keys_reference.md` lists all 24 keys under their owners and `cargo xtask gen-config-docs --check` exits 0. `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- **AC-12** Migrated `filament_minimal_purge_on_wipe_tower` (ADR-0075 `vector_scope = "tool"`). With `tool_views[0] = 5.0` and `tool_views[1] = 25.0`, flush-into floors incoming tool 0 at `5.0` mm³ and incoming tool 1 at `25.0` mm³; when absent, both default to `15.0` mm³. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- **AC-13** `extruder_printable_area` shared-bed check (`Print::get_extruder_shared_printable_polygon` → `WipeTower::set_shared_print_bed`). With `extruder_count = 2`, extruder 0 polygon `0x0,200x0,200x200,0x200`, extruder 1 polygon `50x0,250x0,250x200,50x200`: a tower at `x = 10.0` (inside `printable_area` and extruder 0, outside extruder 1) fails with `ModuleError::fatal(3, ...)` naming `extruder_printable_area`, extruder `1`, and the offending corner; moving it to `x = 60.0` succeeds. With `extruder_count = 1` or a degenerate (`< 3` vertices) entry, falls back to `printable_area`. `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`
- **AC-14** `extruder_printable_height` last-layer skip (`WipeTower::is_valid_last_layer`). With `extruder_count = 2`, `filament_map = [0, 1]`, extruder 0 `height = 100.0`, extruder 1 `height = 1.0`, and a tower print reaching `z = 2.0`: tool 1's last-layer purge / finish-layer above `1.0` mm is skipped while tool 0's emits normally. At `extruder_printable_height = 0.0` (unset sentinel) or `extruder_count = 1`, nothing is skipped. `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`
- **AC-N1** Cross-module leakage guard. A module declaring none of these keys sees `None` for all of them via `bind_module_config_view`. `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`
- **AC-N2** Single-material / disabled-tower silence. With `enable_prime_tower = false` (or a stream containing zero `ToolChange` commands), zero SEMM unload/cooling/stamping/dwell/park/load/trimpot commands are emitted even when all P21/Tier D keys are non-default. `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
- **AC-N3** Belt-printer compatibility. With `belt_floor = Some(_)` and `belt_purge_tower_enabled = true`, `WipeTower::run_finalization` returns early (zero entities); with `belt_purge_tower_enabled = false`, ramming-band entities are clipped via `belt_floor.clip_polyline_above_floor`. `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

- `cargo test -p wipe-tower --test mmu_hardware_config_schema_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p wipe-tower --test wipe_tower_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p wipe-tower --test bed_bounds_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p wipe-tower --test finalization_live_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p machine-gcode-emit --test semm_choreography_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test registry_assembly_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd integrated_parity_wipe_tower_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- finalization_live_tdd 2>&1 | tee target/test-output.log`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit `0` after rebuilding `wipe-tower` and `machine-gcode-emit`)
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 5.

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` (adds all 23 new declarations + migrated scalar `filament_minimal_purge_on_wipe_tower`). Verify: `cargo xtask gen-config-docs --check`.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md`: update `filament_minimal_purge_on_wipe_tower` row (was stale "zero tree occurrences") and record `filament_change_length` deferral at closure.
- `docs/DEVIATION_LOG.md`: append rows for the output-affecting divergences above (re-derive next free `DEV-###` IDs via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).


## Implementation closure record (2026-12-28)

Implemented on branch `pkt/67-mmu-hardware-wipe-tower` from `pkt/04` commit `6d35f371`.

### Files changed

- `modules/core-modules/wipe-tower/wipe-tower.toml`: declared `single_extruder_multi_material`, `filament_ramming_parameters`, `filament_multitool_ramming`, `filament_multitool_ramming_volume`, `filament_multitool_ramming_flow`, `extruder_printable_area`, `extruder_printable_height`; migrated `filament_minimal_purge_on_wipe_tower` from `float-list` to scalar `float` (`default = 15.0`, `vector_scope = "tool"`, `TOOL_CAPABLE` denied scopes); `filament_change_length` absent; added explicit `vector_scope = "none"` to `wipe_tower_x` / `prime_tower_width`.
- `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declared all 16 new keys (`single_extruder_multi_material`, 5 P21 hardware keys, 10 per-tool Tier D keys), co-declared `enable_filament_ramming`, `wipe_tower_x`, `prime_tower_width`, and no-default host-key declarations for `line_width` / `travel_speed`.
- `modules/core-modules/wipe-tower/src/lib.rs`: reads `single_extruder_multi_material`; parses per-tool `filament_ramming_parameters` (`ToolRamming::from_config` / `parse_ramming_parameters`) and multi-tool ramming; computes `tool_ramming_enabled`, `ramming_volume_for`, `ram_y_step_for`, `ramming_depth_for`; reserves `ramming_depth` in `plan_tower_depths` and block tiling, runs wipe rows below the reserved band, emits the ramming zigzag only when enabled; migrates `minimal_purge_for` to scalar per-tool map with root fallback; parses per-extruder `extruder_printable_area` (`#`-group / child-view forms) and enforces point-in-every-polygon on every validated corner/wall vertex with fatal code 3 naming `extruder_printable_area`, extruder index and `(cx, cy)`; implements per-extruder `extruder_printable_height` `is_valid_last_layer` skip for purge and finish-layer body on multi-extruder prints; leaves `0.0` as unset sentinel and single-extruder untouched.
- `modules/core-modules/machine-gcode-emit/src/lib.rs`: adds `SemmChoreography` (`emit_unload`, `emit_load`, `load_move_x_advanced`, `load_move_x_advanced_there_and_back`, `wait_command`, `flush_queue`, `disable_linear_advance`, `trimpot`), absolute-E tracking (`advance_e_position` / `push_semm_move`) matching the serializer's `Move.e` anchor contract, run-to-`ToolChange` association in `scan_wipe_tower_runs`, and gates `wait_for_temp_on_wipe_tower` by `!single_extruder_multi_material`.
- `crates/slicer-gcode/src/serialize.rs`: relative-mode `Retract` now formats signed lengths (`-length` with no hardcoded extra minus) so negative park retracts serialize as forward `G1 E2.00000 F2000`; existing positive retract output unchanged.
- `crates/slicer-gcode/src/emit.rs`: `MissingToolchangePurge` guard tolerates a height-limited last layer when `extruder_printable_height` is configured (the wipe-tower module legitimately emits no tower entity there).
- Tests: new `modules/core-modules/wipe-tower/tests/mmu_hardware_config_schema_tdd.rs` (AC-1), new `modules/core-modules/machine-gcode-emit/tests/semm_choreography_tdd.rs` (AC-2..AC-8, AC-N2); extended `wipe_tower_tdd.rs` (AC-9, AC-10, AC-12, updated canonical ramming-depth fixtures), `bed_bounds_tdd.rs` (AC-13, AC-14), `finalization_live_tdd.rs`, `wipe_tower_body_tdd.rs`, `wipe_tower_wall_tdd.rs`, `wipe_tower_config_schema_tdd.rs` (retired `single_extruder_multi_material` from the deferred list); `machine_gcode_emit_tdd.rs` (`wait_for_temp` fixture sets `single_extruder_multi_material=false` per canonical gate); `crates/slicer-config/tests/registry_assembly_tdd.rs` (shared reconciliation + no new host-default warning), `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (AC-11), `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs` (AC-N1).
- `docs/15_config_keys_reference.md`: regenerated (`541 module keys, 82 host keys, 34 Orca deviation(s)`).
- `docs/DEVIATION_LOG.md`: appended `DEV-229` (SEMM re-seam / tower-local Y / pre-T ordering), `DEV-230` (single zigzag over reserved ramming depth and deferred boundary/MK4 machinery), `DEV-231` (multi-extruder validation diagnostics + `filament_change_length` deferral).
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md`: updated `filament_minimal_purge_on_wipe_tower` row to implemented and recorded the `filament_change_length` exclusion/deferral.

### Implementation notes

- **Ramming depth and band:** default SEMM ramming parameters `"120 100 ..."` produce `ram_line_width = 0.48`, `usable_width = 58.8`, `ramming_volume = 21.525`, `ramming_depth = 4 * 0.48 = 1.92 mm` at `60 x 0.4 x 0.2`; `plan_tower_depths` / block tiling reserve it and scan rows start below it. The ramming entity itself remains one 4-point zigzag over `ram_y_step` (`DEV-230`).
- **SEMM association and E contract:** a wipe-tower run maps to the nearest preceding `ToolChange` when no non-WipeTower move intervened; unload emits before the `ToolChange`, load after the `FilamentStart` injection; synthesized `Move.e` is the absolute anchor (`e_position + delta`) so the serializer emits the intended relative G-code `E` (verified live in D1-D4; initial naive relative-in-Move emission produced 10x deltas and was fixed).
- **Tower Y coordinate:** `machine-gcode-emit` does not co-declare `wipe_tower_y` (per key accounting); SEMM moves therefore use tower-local `y = line_width / 2` while X uses absolute `wipe_tower_x` span. Recorded as `DEV-229` / Rule 9 draft 1.

### Verification results (closing tree)

- `cargo xtask gen-config-docs` and `--check` - exit 0 (`541 module keys, 82 host keys, 34 Orca deviation(s)`).
- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` - exit 0 (48 lockfiles synced, 27 root-workspace members skipped; `machine_gcode_emit_guest` and `wipe-tower-guest` rebuilt; final `--check` exit 0).
- `cargo build --workspace` - exit 0.
- `cargo check --workspace --all-targets` - exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` - exit 0.
- `cargo xtask check-literals` - exit 0 (`0 violation(s) in 0 file(s)`).
- `cargo xtask check-test-quality` - exit 0 (`0 finding(s) in 0 file(s)`).
- `cargo xtask check-fmt` - exit 0 (`80 package(s) clean`).
- `cargo test -p wipe-tower --test mmu_hardware_config_schema_tdd` - 3 passed, 0 failed.
- `cargo test -p wipe-tower --test wipe_tower_tdd` - 30 passed, 0 failed.
- `cargo test -p wipe-tower --test bed_bounds_tdd` - 15 passed, 0 failed.
- `cargo test -p wipe-tower --test finalization_live_tdd` - 11 passed, 0 failed.
- `cargo test -p machine-gcode-emit --test semm_choreography_tdd` - 8 passed, 0 failed.
- `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd` - 41 passed, 0 failed.
- `cargo test -p slicer-config --test registry_assembly_tdd` - 31 passed, 0 failed.
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd` - 40 passed (71 filtered), 0 failed.
- `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd integrated_parity_wipe_tower_tdd` - 23 passed (302 filtered), 0 failed.
- `cargo test -p slicer-runtime --test executor -- finalization_live_tdd` - 2 passed (262 filtered), 0 failed.
- `cargo test -p slicer-gcode --lib` - 35 passed, 0 failed.

### Rule 8 live differential

- OrcaSlicer: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`; output header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`.
- Presets: `target/orca-vendor` (`BBL/machine/Custom X1 Carbon 0.4 nozzle.json`, `BBL/process/0.20mm Standard @Custom X1C.json`, `BBL/filament/P92 Filament A.json` + `P92 Filament B.json`; per-tool D5/D6 values supplied through temporary filament-preset edits restored after the run). Model: `target/scratch/orca-diff-20/models/two_tool_10.3mf`.
- Orca command shape: `orca-slicer.exe --slice 0 --load-settings <machine>;<process> --load-filaments <A;B> --arrange=0 --auxiliary-fan=0 --additional-cooling-fan-speed=0 --machine-start-gcode=START --machine-end-gcode=END --change-filament-gcode=CHANGE --enable-prime-tower=1 --wipe-tower-x=30 --wipe-tower-y=50 --prime-tower-width=60 --wipe-tower-type=type2 --layer-change-gcode=G92\ E0 --enable-filament-ramming=1 --single-extruder-multi-material=1 [per-case overrides] --outputdir <dir> <model>`.
- Port command shape: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <per-case JSON> --output <out.gcode> --no-progress-events` with port base `layer_height=0.2`, `initial_layer_print_height=0.2`, `nozzle_diameter=0.4`, `line_width=0.5`, `wipe_tower_x=30`, `wipe_tower_y=50`, `prime_tower_width=60`, `prime_volume=45`, `retract_length=2`, matching start/end/change macros, nozzles `[200,230]`.
- Driver/evidence: `target/scratch/orca-diff-67/run_diff67.py`, `results.json`, per-case `out/{orca,port}_<case>.gcode` (all ignored under `target/`). Windows Python subprocess exit codes are shown unsigned (e.g. Orca rejection `4294967232` = negative exit).

| Case | CLI overrides | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| D1 | 2-tool SEMM defaults | unload pure-E `-15@6000, -55.3@5400, -15.8@2700, -7.9@1620`; 8 cooling strokes `E +5/-5` alternating (`F 519..802`); park `E +2.0@2000`; load pure-E `18@180`; load X moves `E 63` and `E 9` | unload pure-E identical `-15@6000, -55.3@5400, -15.8@2700, -7.9@1620`; 8 cooling strokes `E +5/-5` alternating (`F 1557.6..2407.2`); park `E +2.0@2000`; load `18@180`, `E 63`, `E 9` | Match on ladder/park/load distances and counts; cooling `F` differs because Orca rib-square width ~27.5 mm vs port 60 mm (`DEV-215`/`DEV-226`) |
| D2 | `--cooling-tube-retraction 60 --cooling-tube-length 8 --filament-unloading-speed-start 80 --filament-unloading-speed 60` | ladder `-15@4800, -34.3@3600, -9.8@1800, -4.9@1080`; 8 cooling strokes `E +8/-8`; park `-28@2000` | ladder identical `-15@4800, -34.3@3600, -9.8@1800, -4.9@1080`; 8 cooling strokes `E +8/-8`; park `-28@2000` | Match |
| D3 | `--filament-cooling-moves 2 --filament-cooling-initial-speed 2 --filament-cooling-final-speed 5 --filament-stamping-distance 1 --filament-stamping-loading-speed 20` | 4 cooling strokes `E +5/-5`; stamping only on `i=1`: stationary retract `-3.5@5400` + 6 alternating `E 0.5833` moves (total 3.5 mm); second cooling pair after | 4 cooling strokes `E +5/-5`; stamping only on `i=1`: stationary retract `-3.5@5400` + 2 there-and-back moves `E 1.75` each (total 3.5 mm); second cooling pair after | Match on placement (`i=1` only), stamping E total 3.5 and retract `-3.5@5400`; sub-move count differs with tower width (`DEV-226`) |
| D4 | `--filament-toolchange-delay 1.5 --parking-pos-retraction 100 --extra-loading-move 8 --high-current-on-filament-swap=1` | `G4 S1.500`; park `-6.0@2000`; load `E 21.6@180`, X moves `E 75.6` / `E 10.8`; `M907 E750` before unload; `M907 E550` after load | `G4 S1.500`; park `-6.0@2000`; load `E 21.6@180`, X moves `E 75.6` / `E 10.8`; `M907 E750` before unload; `M907 E550` after load | Match |
| D5 | `--single-extruder-multi-material=0 --wait-for-temp-on-wipe-tower=1 --filament-multitool-ramming 1,0 --filament-multitool-ramming-volume 12,10 --filament-multitool-ramming-flow 6,10` | CLI vector override materialized `1,1 / 12,12 / 6,6` in CONFIG_BLOCK (Orca CLI limitation); preset-file rerun materialized `1,0 / 12,10 / 6,10`: zero unload ladder (`E-15` absent), `M109` deferred wait present at tower (`50` wait commands), ramming band at tower entry with tool 0 enabled | zero unload ladder (`E-15` absent); deferred wait `M109` present at tower (`98` wait commands, run-frequency divergence); multitool ramming zigzag at tower entry for old-tool 0 block (`Y50..51`), tool 1 disabled | Match on zero SEMM choreography, deferred wait enabled, tool-0-only ramming; wait-run frequency differs (existing run scanning) |
| D6 | `--filament-minimal-purge-on-wipe-tower 5,25` with flush-into + `--prime-volume=10` | CLI override materialized `5,5`; preset-file rerun materialized `5,25`. With default Orca `flush_volumes_matrix = 0,137,69,0`, tower_e default `8300.6254` -> floors `8300.561` (floors mostly masked by matrix) | port config `filament_minimal_purge_on_wipe_tower = 5,25` (no matrix -> `prime_volume=10`), tower_e default `7508.6304` -> floors `8017.7313` (+509.1009, floors bind) | Partial live oracle: Orca default matrix exceeds 5/25 floors; port per-tool floors bind and AC-12 unit test pins floors 5/25 exactly |
| D7 | 2-extruder `--nozzle-diameter 0.4,0.4 --extruder-printable-area 0x0,200x0,200x200,0x200#50x0,250x0,250x200,50x200 --extruder-printable-height 100,1`, tower x 10 vs 60 | x=10 rejected (`Prime tower is partially outside the printable area...`, exit unsigned `4294967232`); x=60 accepted (rc 0, `1,114,265` bytes, 3 prime-tower sections on last layer) | x=10 rejected fatal code 3: `wipe_tower corner (6.800, 46.800) lies outside extruder_printable_area bed polygon for extruder 1`; x=60 accepted (rc 0, `398,165` bytes, 0 prime-tower sections on last layer) | Match on shared-bed reject/accept; last-layer live shape differs because the model's last layer has a single toolchange to extruder 1 (port skips its purge/body per AC-14; Orca retains 3 tower sections); AC-14 unit test pins tool-1 skip with tool-0 emit |

Live observations beyond the recorded rows:

- Port SEMM moves emit at tower-local `Y = line_width / 2` (`0.25`) while Orca emits transformed tower-frame `Y` around `40..80`; recorded as `DEV-229` (Rule 9 draft 1).
- Host-emitted pre-`T<n>` retract (`E-2 F2400`) appears before the port unload ladder; Orca places its `E-2 F1800` inside the toolchange sequence (`DEV-229`).
- Port `M104/M109` temperature count is higher than Orca (`99` vs `51` preheat in D1-D4; `400/98` vs `103/50` in D5) because `machine-gcode-emit`'s run scanner and host tool-change emission fire at higher frequency; the deferred wait itself is present and correctly gated.
- Orca `--filament-minimal-purge-on-wipe-tower` / `--filament-multitool-ramming` CLI vector overrides broadcast the first value across tools (`5,5` / `1,1`), so per-tool live oracle verification used temporary per-filament preset values in `target/orca-vendor` (restored after the run).

### Rule 9 deferral drafts (unnumbered - orchestrator assigns IDs)

1. **Tower-origin Y placement for SEMM choreography / `wipe_tower_y` co-declaration.** Port SEMM moves use tower-local `y = line_width / 2` and absolute `wipe_tower_x`; either co-declare `wipe_tower_y` on `machine-gcode-emit` or re-seam through a host tower-origin transform, and reconcile pre-`T<n>` retract ordering (`DEV-229`).
2. **`filament_change_length`.** Type1 / dual-nozzle only; zero `WipeTower2.cpp` read sites; declare when `wipe_tower_type` + multi-nozzle filament grouping exist (`DEV-231`).
3. **Multi-row ramming loop + boundary wipe start + MK4 cold ramming.** Fill the full reserved `ramming_depth` with repeated ramming rows, port `boundary_wipe_start` wipe-row quantization, `m_is_mk4mmu3` cold-ramming/`M591`, `single_extruder_multi_material_priming`, `GCode::is_ramming` travel gating, and typed `GCodeCommand` variants for `M907`/`M906`/`M900`/`M572`/`G4`/`M400` (`DEV-230`).
4. **Port selection / rib square-tower replanning.** `wipe_tower_type` selector and `WipeTower::plan_tower_new`-style rib square width replanning (already tracked by `DEV-215` / `DEV-226`) plus port-side shared-polygon clipping equivalence notes (`DEV-231`).
