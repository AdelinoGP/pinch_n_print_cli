---
packet: orca-feature-gaps_37_slow-down-layers-initial-layer-speed
status: implemented
legacy_id: 291-slow-down-layers-initial-layer-speed (P58)
backlog_source: docs/specs/orca-feature-gap/issues/219-reauthor-first-layer-and-slow-down-speeds.md
---

# First-layer speeds and `slow_down_layers` ramp

## Goal

Wire the three live-but-unread `FeedrateConfig` keys (`initial_layer_speed`, `initial_layer_infill_speed`, `initial_layer_travel_speed`) and the new scalar host key `slow_down_layers` into `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) and `postpass.rs` (`crates/slicer-runtime/src/postpass.rs`) at parity with canonical `GCode::_extrude` (`GCode.cpp`) and `GCodeWriter` (`GCodeWriter.cpp`), including raft-prefix indexing via `support_raft_layers` and `global_layer_index`.

## Why

Two defects compound into a single seam:

1. **Ticket 208 (absorbed into this packet by ticket 219):** `initial_layer_speed`, `initial_layer_infill_speed`, and `initial_layer_travel_speed` are `FeedrateConfig` fields (`crates/slicer-ir/src/feedrate.rs`) with `SPEED_KEYS` rows, `SPEED_BOUNDS` rows, and `docs/config/host-keys.toml` `[speeds]` defaults (`30.0`, `60.0`, `120.0`), plus percent resolution for `initial_layer_travel_speed` in `FeedrateConfig::from_raw_config`. Yet no production code outside `crates/slicer-ir/src/feedrate.rs` reads any of the three. Users who set them get zero output change — a Rule 1 defect on master.
2. **Legacy packet 37 (`slow_down_layers`, ticket 65 / P58):** `slow_down_layers` has zero implementation anywhere in `crates/`, `modules/`, or `xtask/`. The legacy five-file draft also carried multiple drifted premises caught by ticket 158 (rows 37 and X1) and re-verified here against the tree and oracle:
   - It proposed adding a typed `ResolvedConfig` field via `declare_resolved_config!`, which breaks the frozen `RegionMapIR` Postcard layout (drift S8; `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`).
   - It targeted `extract_int_as_u32` and "no runtime bound" instead of the live `assemble_registry` → `resolve_scope_stack` → `validate_extension` / `check_extension_scalar` path (`crates/slicer-config/src/resolution.rs`, drift S3).
   - It claimed `initial_layer_travel_speed` does not participate in canonical emission. That is true only of the `slow_down_layers` blend; in canonical `GCodeWriter.cpp`, `initial_layer_travel_speed` drives all first-layer travel and Z-travel moves via `m_is_first_layer`.
   - It claimed the port emits no raft layers and left the raft offset as a comment. In fact `support_raft_layers` is a live key (`classic-perimeters.toml`, `arachne-perimeters.toml`, `tree-support-planner.toml`, `layer-planner-default.toml`, `crates/slicer-config/src/resolution.rs`, `crates/slicer-runtime/src/builtins/support_analysis_producer.rs`), and `SupportPlanEntry` (`crates/slicer-ir/src/slice_ir.rs`) places raft layers at `0..support_raft_layers-1` and model layers at `support_raft_layers..`.
   - It targeted `resolve_feedrate` instead of the ADR-0072 extrusion seam `resolve_extrusion_feedrate` (`crates/slicer-gcode/src/emit.rs`, drift S14).
   - It omitted the layer-0 change to existing test fixtures (`crates/slicer-gcode/tests/gcode_feedrate_emission_tdd.rs`, `crates/slicer-gcode/tests/volumetric_auto_speed_tdd.rs`, and sibling `global_layer_index: 0` tests).
   - It reserved a `DEV-###` ID that has since been taken (drift S5), lacked a Rule 8 live differential plan (drift S2), and used false-green `| tail -5` verification commands (drift S6).

## Scope

- **In:**
  - Declare `slow_down_layers` in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) as scalar `field_type: "int"`, `scope: SCOPE_PRINT`, `default: Some("0")`, `meta: HostKeyMeta { min: Some(0.0), ..HostKeyMeta::NONE }`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`, `vector_scope: VectorScope::None`, plus typed accessor `ResolvedConfig::slow_down_layers(&self) -> u32`.
  - Add `[host_runtime.slow_down_layers]` to `docs/config/host-keys.toml`, assert it in `host_runtime_keys_match_constants` (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`), and regenerate `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
  - Port canonical first-layer speed selection and the `slow_down_layers` linear ramp from `GCode::_extrude` (`GCode.cpp`) onto `DefaultGCodeEmitter::resolve_extrusion_feedrate` (`crates/slicer-gcode/src/emit.rs`), including:
    - `is_perimeter(role)` matching canonical `ExtrusionEntity.hpp::is_perimeter`;
    - `support_raft_layers` offset via `layer.global_layer_index` (raft layer 0 = `on_first_layer`, `1..raft_layers-1` = normal role speed, `raft_layers` = `object_layer_over_raft`, `raft_layers+1..raft_layers+slow_down_layers-1` = linear blend);
    - `BottomSolidInfill` canonical `erBottomSurface` layer-0 speed (`initial_layer_infill_speed`), held unblended at PnP's `bottom_surface_speed` on layers above first;
    - `Brim` first-layer speed (`initial_layer_speed`), matching canonical `erBrim`;
    - post-branch `Skirt` override when `skirt_speed > 0.0`, matching canonical `erSkirt`;
    - `f64` `lerp` matching `libslic3r.h::lerp` with the `first_layer_speed < speed` guard, applied *before* `feedrate_from_base_mm_per_s` so the ADR-0052 `clamp(0.05, 5.0)` factor clamp never distorts the blend ratio.
  - Wire `initial_layer_travel_speed` into all layer-0 travel sites:
    - `DefaultGCodeEmitter::emit_instance` z-hop up/down and `layer.travel_moves` fallback (`crates/slicer-gcode/src/emit.rs`);
    - a default trait method `GCodeEmitter::travel_feedrate_for_layer_mm_per_min(&self, layer_index: u32) -> Option<f32>` (defaulting to `travel_feedrate_mm_per_min`) overridden on `DefaultGCodeEmitter`, consumed per layer by `execute_postpass_with_owned_capture` (`crates/slicer-runtime/src/postpass.rs`) when calling `reconcile_finalization_travel`.
  - Update affected existing `global_layer_index: 0` test fixtures (e.g. `crates/slicer-gcode/tests/gcode_feedrate_emission_tdd.rs`, `crates/slicer-gcode/tests/volumetric_auto_speed_tdd.rs`) to match canonical-correct layer-0 behaviour without weakening production code (AGENTS.md §Test Discipline).
  - Add permanent TDD coverage (`crates/slicer-gcode/tests/first_layer_and_slow_down_speeds_tdd.rs`) complying with `docs/22_test_quality.md`.
- **Out (Rule 9 deferrals — follow-up ticket drafts provided in ticket 219's close record / coordinator reply):**
  - Per-extruder `vector_scope = "extruder"` migration for `initial_layer_speed`, `initial_layer_infill_speed`, and `initial_layer_travel_speed` (canonical `coFloats` / `coFloatsOrPercents` indexed by `NOZZLE_CONFIG` / `m_cached_extruder_idx`; follows packet 54 / ADR-0075).
  - Coordinating `com.core.part-cooling`'s layer-time model and `SetPointSpeedFactors` denominator (packet `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model`) with emitter first-layer / `slow_down_layers` speeds so short layer-0 / blended layers are not double-slowed once packet 56 lands.
  - Canonical `travel_speed_z` precedence on Z-hop moves (`GCodeWriter::_travel_to_z` / `_spiral_travel_to_z`: use `travel_speed_z` when `> 0.0`, else `initial_layer_travel_speed` / `travel_speed`). Currently `emit_instance` always uses `Custom("Travel")`.
  - Canonical post-blend `filament_max_volumetric_speed` cap on non-zero role speeds (`GCode.cpp::_extrude`: `speed = std::min(speed, filament_max_volumetric_speed / _mm3_per_mm)`).
  - Canonical `#if 0`-disabled `first_layer_speed_over_raft` branch in `GCode.cpp::_extrude` (dead upstream; not borrowed).
  - `ORCA_CONFIG_PADDING` edits (`crates/slicer-gcode/src/serialize.rs`): zero padding twins exist for any of the four keys (verified by `rg`); table stays untouched (Authoring Rule 2).

## Depends on

- **Hard blockers:** none. `HOST_RUNTIME_KEYS`, `VectorScope`, `FeedrateConfig`, `resolve_extrusion_feedrate`, `support_raft_layers`, and `reconcile_finalization_travel` all exist on HEAD.
- **Cross-packet coordination:**
  - `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` (draft) shares the per-move speed site conceptually: packet 56 emits `EntityMutation::SetPointSpeedFactors` from `com.core.part-cooling` using `base_speed_for_role` (no first-layer or `slow_down_layers` awareness). Packet 37 lands canonical `GCode::_extrude` / `GCodeWriter` in `crates/slicer-gcode` (upstream of `CoolingBuffer` in canonical); harmonising `part-cooling`'s time model and factor denominator with packet 37 is tracked as a Rule 9 follow-up ticket rather than blocking either packet.
  - `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` owns `vector_scope = "extruder"` migration of the three `initial_layer_*` keys (follow-up ticket).

## Design notes

### Per-key parity table (Authoring Rules 1 and 5 — zero declaration-only keys)

| Key | Canonical oracle (`PrintConfig.cpp` / `GCode.cpp` / `GCodeWriter.cpp`) | Canonical type / default / bounds | In-tree carrier | Disposition |
|---|---|---|---|---|
| `initial_layer_speed` | `PrintConfigDef::init_fff_params`; `GCode::_extrude` (`is_perimeter(role) \|\| role == erBrim` on first layer / over raft; `is_perimeter(role)` base in `slow_down_layers` ramp) | `coFloats`, `30`, `min = 1`, per-nozzle (`print_options_with_variant`) | `FeedrateConfig::initial_layer_speed` (`crates/slicer-ir/src/feedrate.rs`) — already live in schema, unread | **Wired** on first layer, over raft, and as perimeter ramp base (scalar-global; per-extruder deferred to follow-up after packet 54) |
| `initial_layer_infill_speed` | `PrintConfigDef::init_fff_params`; `GCode::_extrude` (`erBottomSurface` base speed; non-perimeter roles on first layer / over raft; non-perimeter ramp base) | `coFloats`, `60.0`, `min = 1`, per-nozzle (`print_options_with_variant`) | `FeedrateConfig::initial_layer_infill_speed` (`crates/slicer-ir/src/feedrate.rs`) — already live in schema, unread | **Wired** on first layer (incl. `BottomSolidInfill`), over raft, and as non-perimeter ramp base (scalar-global; per-extruder deferred) |
| `initial_layer_travel_speed` | `PrintConfigDef::init_fff_params`; `GCodeWriter::{travel_to_xy, travel_to_xyz, _travel_to_z, _spiral_travel_to_z}` gated on `m_is_first_layer` | `coFloatsOrPercents` over `travel_speed`, `100%` (`120.0` at default `travel_speed = 120.0`), `min = 1`, per-nozzle (`print_options_with_variant`) | `FeedrateConfig::initial_layer_travel_speed` (`crates/slicer-ir/src/feedrate.rs`, `%` already resolved in `from_raw_config`) — unread | **Wired** into `emit_instance` z-hop/travel fallback and `postpass.rs` `reconcile_finalization_travel` via `travel_feedrate_for_layer_mm_per_min` (scalar-global; per-extruder deferred) |
| `slow_down_layers` | `PrintConfigDef::init_fff_params`; `GCode::_extrude` (`m_config.slow_down_layers > 1` master gate, plain & raft-offset linear ramp arms) | `coInt`, `0`, `min = 0`, scalar (not in `print_options_with_variant`) | **New** `HOST_RUNTIME_KEYS` row (`crates/slicer-ir/src/resolved_config.rs`) + `ResolvedConfig::slow_down_layers(&self) -> u32` + `docs/config/host-keys.toml` `[host_runtime]` row | **New, live** (`omit_from_config_block: false` — real canonical key emitted naturally by `CONFIG_BLOCK`; zero padding twins) |

### Canonical arithmetic & exact control flow

Read directly from `OrcaSlicerDocumented/src/libslic3r/GCode.cpp::GCode::_extrude`, `OrcaSlicerDocumented/src/libslic3r/ExtrusionEntity.hpp::is_perimeter`, `OrcaSlicerDocumented/src/libslic3r/libslic3r.h::lerp`, and `OrcaSlicerDocumented/src/libslic3r/GCodeWriter.cpp`:

1. **Perimeter predicate** (`is_perimeter_role(role: &ExtrusionRole) -> bool`):
   - Canonical `is_perimeter`: `erPerimeter || erExternalPerimeter || erOverhangPerimeter`.
   - Port `ExtrusionRole` (`crates/slicer-ir/src/slice_ir.rs`): `OuterWall | InnerWall | ThinWall`. Overhang walls are `OuterWall` with speed profiles; `ThinWall` emits as `;TYPE:Inner wall` (`orca_type_label`); `GapFill` maps to `erGapFill`, which is **not** in canonical `is_perimeter`.
2. **Raft-aware layer classification** (from `layer.global_layer_index: u32` and `raft_layers: u32 = self.resolved_config.support_raft_layers()`, matching `extension_u32` in `crates/slicer-runtime/src/builtins/support_analysis_producer.rs`; note `SupportPlanEntry.global_layer_index` is `i32` for off-grid negative support rows, while `LayerCollectionIR.global_layer_index` is `u32` where raft layers occupy `0..support_raft_layers-1` and model layers start at `support_raft_layers`):
   - `on_first_layer = layer_index == 0` (matching canonical `layer.id() == 0 && abs(layer.bottom_z()) < EPSILON` in both by-layer and by-object emission; inter-object transitions in `emit_by_object_transition` run above `max_printed_z` after object 0 and never enter this path).
   - `object_layer_over_raft = raft_layers > 0 && layer_index == raft_layers`.
3. **Extrusion speed adjustment** (`adjust_layer_speed_mm_per_s(role, base_speed_mm_per_s, layer_index, raft_layers, slow_down_layers, feedrate_config) -> f32`):
   - Runs inside `DefaultGCodeEmitter::resolve_extrusion_feedrate` **after** `role_base_speed_mm_per_s` and ADR-0072 volumetric AUTO resolution (`base_speed == 0.0`), and **before** `feedrate_from_base_mm_per_s(adjusted_speed, speed_factor)`.
   - Travel / non-extrusion roles (`ExtrusionRole::Custom("Travel")`, `Retract` commands) never enter this helper.
   - Branch 1 — `on_first_layer || object_layer_over_raft`:
     - `BottomSolidInfill` → `initial_layer_infill_speed` (canonical `erBottomSurface` base-speed arm).
     - `is_perimeter_role(role) || matches!(role, ExtrusionRole::Brim)` → `initial_layer_speed`.
     - All other print roles → `initial_layer_infill_speed`.
   - Branch 2 — `else if slow_down_layers > 1`:
     - Compute `model_layer = layer_index.saturating_sub(raft_layers)`.
     - Condition: `layer_index > raft_layers && model_layer < slow_down_layers` (for `raft_layers == 0`, this is `0 < layer_index < slow_down_layers`; for `raft_layers > 0`, raft layers `1..raft_layers-1` are untouched and model layers `1..slow_down_layers-1` blend).
     - Explicit skip for `BottomSolidInfill` (recorded divergence: PnP has `bottom_surface_speed` with no canonical counterpart; canonical's `erBottomSurface` base equals `initial_layer_infill_speed`, so `first_layer_speed < speed` is always false there).
     - Explicit skip for `Brim` above first layer (recorded divergence: canonical has no `erBrim` role-speed arm in `_extrude` and emits brim only on layer 0 / over raft; this port maps `Brim` to `skirt_speed`).
     - Otherwise:
       ```text
       first_layer_speed = if is_perimeter_role(role) { initial_layer_speed } else { initial_layer_infill_speed }   // f64
       speed = base_speed_mm_per_s                                                                                   // f64
       if first_layer_speed < speed {
           t = (layer_index - raft_layers) as f64 / slow_down_layers as f64
           blended = (1.0 - t) * first_layer_speed + t * speed   // libslic3r.h::lerp
           speed = speed.min(blended)
       }
       ```
       (Computed in `f64` and narrowed to `f32` before `feedrate_from_base_mm_per_s`, matching canonical double precision and avoiding rounding drift.)
   - Post-branch `Skirt` override (canonical `GCode.cpp::_extrude`):
     - `if matches!(role, ExtrusionRole::Skirt) && feedrate_config.skirt_speed > 0.0 { speed = feedrate_config.skirt_speed; }`
     - When `skirt_speed == 0.0`, `Skirt` keeps whatever Branch 1 or Branch 2 selected (canonical behaviour).
4. **Clamp separation (ADR-0052 conformance):**
   - `feedrate_from_base_mm_per_s(adjusted_speed, speed_factor)` applies `speed_factor.clamp(0.05, 5.0)` strictly to `speed_factor` (the entity scalar or per-point profile factor, fallback never composition). It **never** clamps `adjusted_speed / base_speed`, so a deep ramp (e.g. `initial_layer_speed = 2`, `outer_wall_speed = 100`, ratio `0.02 < 0.05`) emits the exact un-clamped speed.
   - E computation (`distance * point.width * height_delta * point.flow_factor / filament_area`) is untouched; total extruded filament is conserved.
5. **First-layer travel speed (`GCodeWriter.cpp`):**
   - `travel_feedrate_for_layer_mm_per_min(&self, layer_index: u32) -> Option<f32>` returns `Some(self.feedrate_config.initial_layer_travel_speed * 60.0)` when `layer_index == 0`, else `Some(self.feedrate_config.travel_speed * 60.0)`.
   - `emit_instance` uses `self.travel_feedrate_for_layer_mm_per_min(layer.global_layer_index)` for z-hop up, z-hop down, and `tm.f.or_else(...)` on `layer.travel_moves`.
   - `execute_postpass_with_owned_capture` (`crates/slicer-runtime/src/postpass.rs`) calls `emitter.travel_feedrate_for_layer_mm_per_min(layer.global_layer_index)` inside the per-layer loop instead of hoisting one print-wide `travel_f` outside the loop. Without that change, `reconcile_finalization_travel` would stamp `travel_speed * 60.0` onto layer-0 skirt/brim/wipe-tower travels and mask `initial_layer_travel_speed`.
   - Note: `emit_by_object_transition` (`crates/slicer-gcode/src/emit.rs`) moves between already-printed objects above `max_printed_z`, where `on_first_layer` is false, so it keeps `travel_speed`.
   - Note on `object_layer_over_raft` travels: canonical `GCode.cpp::process_layer` sets `m_writer.set_is_first_layer(layer.id() == 0 && abs(layer.bottom_z()) < EPSILON)` — it does **not** set `m_is_first_layer` for `object_layer_over_raft`. So `initial_layer_travel_speed` applies only to `layer_index == 0`, matching canonical.
6. **Config carrier, bounds, and `CONFIG_BLOCK`:**
   - `slow_down_layers` lives in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), **not** as a fixed field on `ResolvedConfig` — preserving the frozen `RegionMapIR` Postcard layout (`crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`).
   - Validation runs through the production `assemble_registry` → `resolve_scope_stack` → `validate_extension` / `check_extension_scalar` path (`crates/slicer-config/src/resolution.rs`). `meta: HostKeyMeta { min: Some(0.0), ..HostKeyMeta::NONE }` rejects negative integers (`-1`) and non-integer spellings (`2.5`, `"3"`, `true`).
   - `omit_from_config_block` stays `false` (default in `HostKeyMeta::NONE`), so `seed_registry_defaults` seeds `slow_down_layers = 0` and `CONFIG_BLOCK` emits `; slow_down_layers = 0` naturally without editing `ORCA_CONFIG_PADDING` or `omit_from_config_block_is_marked_on_exactly_the_five_keys` (`crates/slicer-ir/src/resolved_config.rs`).
   - The three `initial_layer_*` keys stay in `FeedrateConfig` / `SPEED_KEYS` / `SPEED_BOUNDS` (`crates/slicer-ir/src/feedrate.rs`), unchanged.
7. **By-layer & by-object emission (`emit_instance`):**
   - `resolve_extrusion_feedrate` gains `layer_index: u32` (read from `layer.global_layer_index` inside `emit_instance`).
   - Both `emit_gcode` (by-layer) and `emit_gcode_for` (by-object, packet 58) route through `emit_instance`, so every object's layer 0 (`global_layer_index == 0`) gets first-layer speeds and ramps identically to canonical.
8. **Rule 4 & ADR-0062:**
   - Rule 4 trigger test does not fire: all four keys parameterise one emitter's feedrate arithmetic over moves it already emits; no cross-module algorithm selection or `claim:*` holder is needed.
   - ADR-0062: speed-side `F` scaling preserves sequence, geometry, widths, and `E`, so locked paths remain conformant.

### Recorded divergences (re-derive next free `DEV-###` at implementation time!)

Do **not** reuse legacy draft `DEV-183` (already taken). At implementation time, run `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1` and take the next free ID for these intentional divergences:

1. **Scalar-global `initial_layer_*` keys.** Canonical declares `initial_layer_speed`, `initial_layer_infill_speed`, and `initial_layer_travel_speed` as per-nozzle arrays (`coFloats` / `coFloatsOrPercents`, `PrintConfig.cpp::print_options_with_variant`); this packet wires the existing scalar `FeedrateConfig` fields. Per-extruder migration follows packet 54 (ADR-0075) via follow-up ticket.
2. **`BottomSolidInfill` above first layer & `Brim` above first layer.** Canonical gives `erBottomSurface` base speed `initial_layer_infill_speed` unconditionally (so it never blends above layer 0 because `first_layer_speed == speed`) and has no `erBrim` role-speed arm (emitting brim only on layer 0 / over raft). This port has PnP-only `bottom_surface_speed` and maps `Brim` to `skirt_speed`, so both match canonical on layer 0 / over raft (`initial_layer_infill_speed` and `initial_layer_speed` respectively) and are explicitly skipped in the `slow_down_layers` blend branch above first layer.
3. **`slow_down_layers` runtime `min = 0` enforcement.** Canonical declares `def->min = 0` as a GUI hint (`ConfigBase::set_deserialize` does not reject `-1`); this port enforces `min: Some(0.0)` through `validate_extension` / `check_extension_scalar` (matching ticket 113's `SPEED_BOUNDS` enforcement precedent).
4. **Dead `#if 0` `first_layer_speed_over_raft` omitted.** Disabled upstream in `GCode.cpp::_extrude`; not borrowed.
5. **Pre-existing `travel_speed_z` gap on Z-hops and post-blend volumetric cap omitted.** Tracked as Rule 9 follow-up tickets, not silently mixed into this packet.
6. **Packet 56 (`part-cooling`) coordination deferred.** `com.core.part-cooling`'s time model and `SetPointSpeedFactors` denominator are not yet aware of first-layer / `slow_down_layers` speeds; tracked as a Rule 9 follow-up ticket.

### Existing-test blast radius

Because `global_layer_index: 0` previously emitted normal layer 1+ role speeds, wiring canonical first-layer speeds changes layer-0 `F` tokens for 12 test files under `crates/slicer-gcode/tests/` that build fixtures at `global_layer_index: 0` (at minimum `gcode_feedrate_emission_tdd.rs::per_role_speed_resolves_to_f_token` and 7 of 8 tests in `volumetric_auto_speed_tdd.rs`, plus `by_object_emission_tdd.rs`, `emit_tool_guard_tdd.rs`, `estimator.rs`, `gcode_emit_tdd.rs`, `gcode_emit_owned_parity_tdd.rs`, `gcode_emit_per_role_tolerance_tdd.rs`, `gcode_emit_travel_anchor_tdd.rs`, `gcode_toolchange_wrapping.rs`, `pressure_advance_emission_tdd.rs`, and `property_gcode.rs` — inspect every one in Step 4). **Never weaken canonical layer-0 selection to keep stale fixtures green** (AGENTS.md §Test Discipline): move fixtures that test non-first-layer behaviour (e.g. role speeds, volumetric AUTO) to `global_layer_index: 1` (or set explicit `initial_layer_*` values when layer 0 is intentional), and update any genuine layer-0 expectation to canonical-correct `F`.

## OrcaSlicer references

Read `OrcaSlicerDocumented/` only as needed; cite by file + function name, never line number.

- `src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params` (declarations, defaults, `min` bounds, and nullable/vector types of `initial_layer_speed`, `initial_layer_infill_speed`, `initial_layer_travel_speed`, `slow_down_layers`) and `print_options_with_variant` (confirming `slow_down_layers` is scalar while the three `initial_layer_*` keys are per-nozzle).
- `src/libslic3r/GCode.cpp` — `GCode::_extrude` (`erBottomSurface` base speed, ADR-0072 volumetric auto order, `on_first_layer() || object_layer_over_raft()` branch, `slow_down_layers > 1` plain and `raft_layers > 0` branches, post-branch `erSkirt` override, dead `#if 0` `first_layer_speed_over_raft`, post-blend volumetric cap) and `GCode::process_layer` (`m_writer.set_is_first_layer(first_layer)` and `m_object_layer_over_raft` calculation).
- `src/libslic3r/ExtrusionEntity.hpp` — `is_perimeter` (`erPerimeter || erExternalPerimeter || erOverhangPerimeter`).
- `src/libslic3r/libslic3r.h` — `lerp` (`(Number(1) - t) * a + t * b`).
- `src/libslic3r/GCodeWriter.cpp` — `GCodeWriter::travel_to_xy`, `travel_to_xyz`, `_travel_to_z`, `_spiral_travel_to_z` (`m_is_first_layer` selection of `initial_layer_travel_speed` vs `travel_speed`).
- `tests/fff_print/test_skirt_brim.cpp` and `tests/fff_print/test_extrusion_processor.cpp` — canonical usage of `initial_layer_speed`, `initial_layer_infill_speed`, and `slow_down_layers = 0`.

## Rule 8 live differential plan (closure gate at `/swarm` time)

Authoring this packet does **not** satisfy Rule 8; `/swarm` runs this differential against the installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` using presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`) and pastes the exact command, OrcaSlicer version, models, and per-case port-vs-Orca `F` table into the closure record. **Do not commit recorded Orca outputs or goldens.**

Synthetic models: (A) 6-layer 20×20×1.2 mm cube (0.2 mm layers, sparse infill + walls + bottom/top solid), (B) same cube with `raft_layers = 2` (2 raft layers + 6 model layers), (C) cube with outer brim and skirt (`skirt_loops = 1`).

Cases (CLI overrides `--key value`, booleans as `--key=0`):

1. **Defaults identity:** `slow_down_layers = 0`, default speeds (`30 / 60 / 120`, `outer = 60`, `sparse = 100`) — verify layer 0 uses `F1800` (walls/brim), `F3600` (bottom/sparse/infill), `F7200` (travel), `F3000` (skirt at `skirt_speed = 50`); layer 1+ uses full role speeds.
2. **Master gate `slow_down_layers = 1`:** identical `F` per layer/role to case 1.
3. **Linear ramp `slow_down_layers = 4`:** `--initial-layer-speed 12 --initial-layer-infill-speed 24 --outer-wall-speed 60 --sparse-infill-speed 100` — verify layers 0, 1, 2, 3, 4, 5 match hand-derived `lerp(first, role, layer / 4)` for both perimeter and non-perimeter roles.
4. **Never-slow guard:** `--slow-down-layers 4 --initial-layer-speed 80 --outer-wall-speed 60` — verify layer 0 uses `80` (`F4800`), layers 1+ stay at `60` (`F3600`) and are never raised/blended downward.
5. **Raft offset (`raft_layers = 2`, `slow_down_layers = 3`):** `--initial-layer-speed 10 --initial-layer-infill-speed 20 --outer-wall-speed 70` — verify layer 0 (raft bed) uses first-layer speed + `initial_layer_travel_speed`, layer 1 (raft body) uses role speed + `travel_speed`, layer 2 (object over raft) uses first-layer extrusion speed + normal `travel_speed`, layers 3–4 ramp at `t = 1/3` and `2/3`, layer 5+ uses full role speed.
6. **Skirt override vs `skirt_speed = 0`:** test `skirt_speed = 45` (overrides to `F2700` on layer 0) and `skirt_speed = 0` (keeps `initial_layer_infill_speed`).
7. **First-layer travel speed (`%` and absolute):** `--initial-layer-travel-speed 50% --travel-speed 160` (layer 0 travels `F4800`, layer 1+ `F9600`) and `--initial-layer-travel-speed 90` (layer 0 travels `F5400`, layer 1+ `F9600`).

Where the installed binary and `OrcaSlicerDocumented` disagree, record both versions and file a ticket instead of choosing silently.

## Acceptance criteria

All tests live in `crates/slicer-gcode/tests/first_layer_and_slow_down_speeds_tdd.rs` unless another file is named. Expected values are hand-derived from the cited canonical formulas (`GCode.cpp::_extrude`, `libslic3r.h::lerp`, `GCodeWriter.cpp`), every loop asserts a non-empty population first, and every test complies with `docs/22_test_quality.md` (zero source-greps, zero silent skips, zero self-referential oracles).

- **AC-1 (`slow_down_layers` registry declaration & doc lock).** `HOST_RUNTIME_KEYS` contains `slow_down_layers` (`field_type = "int"`, `scope = SCOPE_PRINT`, `default = Some("0")`, `meta.min = Some(0.0)`, `omit_from_config_block = false`, `vector_scope = VectorScope::None`); `ResolvedConfig::default().slow_down_layers() == 0`; `ResolvedConfig` with `extensions["slow_down_layers"] = Int(3)` returns `3`; `host_runtime_keys_match_constants` (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`) passes with `[host_runtime.slow_down_layers]`. Regression caught: missing/mis-typed host key or doc drift.
  - `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- **AC-2 (First-layer extrusion speed selection, `raft_layers == 0`).** At `global_layer_index == 0` with `initial_layer_speed = 20`, `initial_layer_infill_speed = 40`, `outer_wall_speed = 60`, `inner_wall_speed = 70`, `thin_wall_speed = 55`, `sparse_infill_speed = 100`, `internal_solid_infill_speed = 90`, `top_surface_speed = 80`, `bottom_surface_speed = 100`, `gap_infill_speed = 35`, `skirt_speed = 50`, and a non-empty move population asserted per role:
  - `OuterWall`, `InnerWall`, `ThinWall`, `Brim` emit `F1200` (`20 × 60`, canonical `is_perimeter(role) || role == erBrim`).
  - `BottomSolidInfill`, `SparseInfill`, `InternalSolidInfill`, `TopSolidInfill`, `GapFill` emit `F2400` (`40 × 60`).
  - `Skirt` emits `F3000` (`50 × 60`, post-branch `skirt_speed > 0` override).
  - Negative control: at `global_layer_index == 1` with `slow_down_layers = 0`, every role emits its own base speed (`F3600`, `F4200`, `F3300`, `F6000`, `F5400`, `F4800`, `F6000`, `F2100`, `F3000`).
  - Regression caught: ticket 208 (unread `initial_layer_speed` / `initial_layer_infill_speed`), wrong `is_perimeter` membership (`ThinWall`/`GapFill`), or wrong `Brim`/`BottomSolidInfill` layer-0 speed.
- **AC-3 (First-layer `Skirt` with `skirt_speed = 0`).** At `global_layer_index == 0` with `skirt_speed = 0` and `initial_layer_infill_speed = 35`, `Skirt` emits `F2100` (`35 × 60`), matching canonical `if (skirt_speed > 0.0) speed = skirt_speed;`. Regression caught: unconditional `skirt_speed` override emitting `F0`.
- **AC-4 (Master gate: `slow_down_layers = 0` vs `1`).** Over layers `0..=2` with `initial_layer_speed = 15`, `outer_wall_speed = 60`, `initial_layer_infill_speed = 25`, `sparse_infill_speed = 100`, both `slow_down_layers = 0` and `slow_down_layers = 1` emit identical command streams: layer 0 uses `F900`/`F1500`; layers 1 and 2 use `F3600`/`F6000` (unblended). Regression caught: `>= 1` gate bug or off-by-one ramp on `slow_down_layers = 1`.
- **AC-5 (Linear ramp arithmetic & `f64` precision, `raft_layers == 0`).** With `slow_down_layers = 4`, `initial_layer_speed = 10`, `outer_wall_speed = 50`, `initial_layer_infill_speed = 20`, `sparse_infill_speed = 100`, emit layers `0..=4` and assert exact hand-derived `F` from `libslic3r.h::lerp`:
  - Layer 0: `OuterWall` `F600` (`10`), `SparseInfill` `F1200` (`20`).
  - Layer 1 (`t = 0.25`): `OuterWall` `F1200` (`20`), `SparseInfill` `F2400` (`40`).
  - Layer 2 (`t = 0.50`): `OuterWall` `F1800` (`30`), `SparseInfill` `F3600` (`60`).
  - Layer 3 (`t = 0.75`): `OuterWall` `F2400` (`40`), `SparseInfill` `F4800` (`80`).
  - Layer 4 (`t = 1.0`, outside ramp): `OuterWall` `F3000` (`50`), `SparseInfill` `F6000` (`100`).
  - Total extruded `E` equals an identical `slow_down_layers = 0` run (conservation check).
  - Regression caught: missing ramp, inverted `t`, `integer` division truncation, or accidental `E` mutation.
- **AC-6 (Never-slow guard).** With `slow_down_layers = 3`, `initial_layer_speed = 80`, `outer_wall_speed = 60`, `initial_layer_infill_speed = 25`, `gap_infill_speed = 20`:
  - Layer 0 uses `80` (`F4800`) and `25` (`F1500`).
  - Layers 1 and 2 stay at role speed `60` (`F3600`) and `20` (`F1200`) — never raised toward a faster first-layer speed.
  - Regression caught: unconditional `lerp` without `if first_layer_speed < speed`.
- **AC-7 (Deep blend bypasses factor clamp).** With `slow_down_layers = 4`, `initial_layer_speed = 2`, `outer_wall_speed = 100` (ratio `0.02 < 0.05` ADR-0052 factor clamp):
  - Layer 0 emits `F120` (`2 × 60`, NOT `5 × 60 = F300`).
  - Layer 1 (`t = 0.25`) emits `F1590` (`26.5 × 60`).
  - Regression caught: applying blend through `speed_factor.clamp(0.05, 5.0)`.
- **AC-8 (Raft-prefix offset via `support_raft_layers`).** With `support_raft_layers = 2`, `slow_down_layers = 3`, `initial_layer_speed = 10`, `initial_layer_infill_speed = 20`, `outer_wall_speed = 70`, `sparse_infill_speed = 80`, `initial_layer_travel_speed = 60`, `travel_speed = 120`, emit `global_layer_index` `0..=5`:
  - Layer 0 (raft bed, `on_first_layer`): extrusion `F600`/`F1200`, travel `F3600` (`60 × 60`).
  - Layer 1 (upper raft layer, `0 < layer < raft_layers`): extrusion `F4200`/`F4800` (unblended role speed), travel `F7200` (`120 × 60`).
  - Layer 2 (first object layer over raft, `layer == raft_layers`): extrusion `F600`/`F1200`, travel `F7200` (canonical `m_is_first_layer` is false over raft).
  - Layer 3 (`model_layer = 1`, `t = 1/3`): `OuterWall` `F1800` (`30`), `SparseInfill` `F2400` (`40`), travel `F7200`.
  - Layer 4 (`model_layer = 2`, `t = 2/3`): `OuterWall` `F3000` (`50`), `SparseInfill` `F3600` (`60`), travel `F7200`.
  - Layer 5 (`model_layer = 3`, outside ramp): `OuterWall` `F4200` (`70`), `SparseInfill` `F4800` (`80`), travel `F7200`.
  - Regression caught: counting raft layers against `slow_down_layers`, applying first-layer speeds to raft layer 1, missing `object_layer_over_raft`, or wrongly applying `initial_layer_travel_speed` over raft.
- **AC-9 (`BottomSolidInfill` and `Brim` divergence above first layer).** With `slow_down_layers = 3`, `initial_layer_infill_speed = 20`, `bottom_surface_speed = 100`, `skirt_speed = 50`:
  - At layer 0: `BottomSolidInfill` emits `F1200` (`20 × 60`); `Brim` emits `F1800` (`30 × 60` at default `initial_layer_speed = 30`).
  - At layer 1 (blended): `BottomSolidInfill` emits `F6000` (`100 × 60`, skipped); `Brim` emits `F3000` (`50 × 60`, skipped).
  - Regression caught: inventing a `slow_down_layers` ramp on `BottomSolidInfill` or `Brim` above layer 0.
- **AC-10 (ADR-0072 volumetric AUTO interaction).** With `outer_wall_speed = 0.0`, `filament_max_volumetric_speed = 8.0` (width `0.4`, height `0.2`, flow `1.0` → auto speed `100.0 mm/s` = `F6000`), `initial_layer_speed = 20`, `slow_down_layers = 4`:
  - Layer 0 emits `F1200` (`20 × 60`, first-layer overrides auto).
  - Layer 1 (`t = 0.25`) emits `F2400` (`lerp(20, 100, 0.25) = 40 × 60`).
  - Layer 4 emits `F6000` (`100 × 60`).
  - Regression caught: applying first-layer/blend before volumetric AUTO resolution (which would treat `0.0` as slower than `initial_layer_speed` or fail closed).
- **AC-11 (`initial_layer_travel_speed` across all layer-0 travel sites including postpass reconciliation).** With `initial_layer_travel_speed = 60`, `travel_speed = 150`:
  - On `global_layer_index == 0`: z-hop up, z-hop down, and `TravelMove` with `f: None` emit `F3600` (`60 × 60`); a `TravelMove` with an explicit `f: Some(1234.0)` preserves `F1234`.
  - On `global_layer_index == 1`: z-hop up, z-hop down, and `TravelMove` with `f: None` emit `F9000` (`150 × 60`).
  - Through `execute_postpass_with_owned_capture` (`crates/slicer-runtime/src/postpass.rs`) or `reconcile_finalization_travel` with `travel_feedrate_for_layer_mm_per_min`: a layer-0 skirt→wall reconciled travel emits `F3600` and a layer-1 reconciled travel emits `F9000`.
  - Also verifies `%` spelling through `FeedrateConfig::from_raw_config` (`initial_layer_travel_speed = 50%`, `travel_speed = 160` → layer 0 `F4800`, layer 1 `F9600`).
  - Regression caught: ticket 208 (`initial_layer_travel_speed` unread) and `postpass.rs` stamping a print-wide `travel_speed * 60.0` onto layer-0 travels.
- **AC-12 (By-object emission per-instance layer 0).** Under `print_sequence = "by object"` with two objects each having `global_layer_index` `0` and `1`, both objects' layer 0 emit `initial_layer_speed` / `initial_layer_travel_speed`, both objects' layer 1 emit role speeds / `travel_speed`, and the inter-object transition move emits `travel_speed` (never `initial_layer_travel_speed`). Regression caught: state leakage across instances in `emit_owned_reconciled` / `emit_by_object_transition`.
- **AC-N1 (`slow_down_layers` registry validation rejects negative & non-integer spellings).** Through `assemble_registry` → `resolve_scope_stack` (`crates/slicer-config`), each of `Int(-1)`, `Float(2.5)`, `String("3")`, and `Bool(true)` for `slow_down_layers` returns `Err`. Regression caught: missing `min: Some(0.0)` bound or broken `field_type: "int"` validation (drift S3).
- **AC-N2 (`CONFIG_BLOCK` disjointness & single line).** In `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` (`wedge_per_region_config_delivery_structural_canary`), `ORCA_CONFIG_PADDING` remains disjoint from the registry and the emitted default `CONFIG_BLOCK` contains `; slow_down_layers = 0` once (no shadowing twin). Regression caught: Rule 2 padding collision.

## Verification

Capture every `cargo test` run with `2>&1 | Tee-Object -FilePath target/test-output.log` (PowerShell) or `2>&1 | tee target/test-output.log` (bash) and verify a non-zero test count via `rg 'test result: ok\. [1-9]' target/test-output.log` (AGENTS.md §Test Discipline; drift S6).

- `cargo test -p slicer-gcode --test first_layer_and_slow_down_speeds_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_feedrate_emission_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test volumetric_auto_speed_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test e2e wedge_per_region_config_delivery_structural_canary 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask check-fmt`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit 0 required; host-only change — no guest edit expected)
- Closure gate (after all narrow checks pass): `cargo xtask test --summary --workspace` plus the Rule 8 live differential table pasted into the closure record.

## Docs impact

- `docs/config/host-keys.toml` § `[host_runtime]`: add `slow_down_layers` row (`owner = "resolved_config.rs::HOST_RUNTIME_KEYS"`). Check: `rg -q '^slow_down_layers\b' docs/config/host-keys.toml`.
- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs` (never hand-edit). Check: `cargo xtask gen-config-docs --check` and `rg -q 'slow_down_layers' docs/15_config_keys_reference.md`.
- `docs/DEVIATION_LOG.md`: append one row using the next free `DEV-###` ID re-derived at implementation time (`rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`) covering the six recorded divergences above.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `docs/specs/orca-feature-gap/issues/05-asset-packet-list.md`: update the `slow_down_layers` / P58 row to reflect absorbed ticket 208 (`initial_layer_speed`, `initial_layer_infill_speed`, `initial_layer_travel_speed`) and modern packet path.

## Open questions

- None blocking.
- `[FWD]` Follow-up tickets to file from the Rule 9 deferrals (drafts carried in ticket 219's re-authoring report):
  1. Per-extruder `vector_scope = "extruder"` migration for `initial_layer_speed`, `initial_layer_infill_speed`, `initial_layer_travel_speed` (after packet 54 / ADR-0075).
  2. Coordinate `com.core.part-cooling` (packet `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model`) layer-time model and `SetPointSpeedFactors` denominator with first-layer / `slow_down_layers` effective speeds.
  3. Canonical `travel_speed_z` Z-hop selection (`GCodeWriter::_travel_to_z` / `_spiral_travel_to_z`).
  4. Canonical post-blend `filament_max_volumetric_speed` cap on non-zero role speeds (`GCode.cpp::_extrude`).

## Closure record — Rule 8 live differential

- **Port:** `pnp_cli 0.1.0` (`target/debug/pnp_cli.exe`), modules from
  `modules/core-modules`, `--no-default-module-paths --no-progress-events`,
  config JSON per case under `target/rule8/pkt37/out/<case>_pnp.json`.
  Command shape: `pnp_cli.exe slice --model <model> --config
  target/rule8/pkt37/out/<case>_pnp.json --output
  target/rule8/pkt37/out/<case>_pnp.gcode --module-dir modules/core-modules
  --no-default-module-paths --no-progress-events`.
- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, installed
  version header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`.
  Command shape: `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>"
  --load-filaments "<filament>" --arrange 0 --outputdir <dir> --logfile <dir>/log.txt
  [overrides] <model>`, with per-case overrides passed as `--key value` (booleans
  `--key=0|1`). Presets: `target/orca-vendor/BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`,
  `target/orca-vendor/BBL/process/0.20mm Standard @BBL X1C.json`,
  `target/orca-vendor/BBL/filament/Bambu PLA Basic @BBL X1C.json` (staged with
  `prepare_orca_vendor.ps1 -RepoRoot D:\slicerProject\pinch_n_print_cli_2`).
- **Models:** synthetic binary STLs generated by the differential driver:
  `target/rule8/pkt37/models/cube_20x20x1.2.stl` (models A/B, 6 × 0.2 mm layers)
  and `cube_20x20x1.2_brim.stl` (model C, same cube with outer-only brim 5 mm +
  skirt_loops 1). Driver/evidence: `target/rule8/pkt37/run37.py`,
  `target/rule8/pkt37/run37.log`, `target/rule8/pkt37/out/**` (all under ignored
  `target/`; no recorded Orca outputs or goldens are committed).
- **Common geometry/speed overrides:** both engines sliced with
  `layer_height=0.2`, `initial_layer_print_height=0.2`, `line_width=0.45`,
  `wall_loops=2`, `top_shell_layers=2`, `bottom_shell_layers=2`,
  `sparse_infill_density=20%`, `enable_prime_tower=0`, `skirt_loops=1`,
  `skirt_height=1`, `skirt_distance=3`, `brim_width=0` (case 6: `brim_width=5`),
  `enable_support=0` (case 5: `enable_support=1`), `initial_layer_speed=30`,
  `initial_layer_infill_speed=60`, `initial_layer_travel_speed=100%` (default
  120 mm/s), `outer_wall_speed=60`, `inner_wall_speed=60`, `top_surface_speed=100`,
  `sparse_infill_speed=100`, `internal_solid_infill_speed=100`, `gap_infill_speed=30`,
  `skirt_speed=50`, `travel_speed=120`. Port config mirrors the same values plus
  `bottom_surface_speed=initial_layer_infill_speed` (canonical `erBottomSurface`
  base) and `filament_max_volumetric_speed=21`. Orca was given the port's
  `top_shell_thickness=0` so the same 6-layer shell layout results, and for
  case 6 its temporary process copy set `brim_type=outer_only` (restored after
  the run: the installed 2.5.1 CLI silently ignored `--brim-type` and kept the
  preset's `auto_brim`, measured in the first run).

### Per-case `F` table (OrcaSlicer 2.5.1 vs port)

| Case | Overrides | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| 1 defaults identity, `slow_down_layers=0` | `--slow-down-layers 0` | L0 `OuterWall 1800`, `InnerWall 1800`, `BottomSolidInfill 3600`, `Skirt 3000`, travel `7200`; L1+ `OuterWall 3600`, `InnerWall 3600`, spell `InternalSolidInfill/SparseInfill 6000`, `InternalBridgeInfill 2250`, L1.2 `TopSolidInfill 6000`, travel `7200` all layers | identical: L0 `1800/1800/3600/3000`, travel `7200`; L1+ `3600/3600/6000/2250/6000`, travel `7200` | Match |
| 2 master gate `slow_down_layers=1` | `--slow-down-layers 1` | identical to case 1 (layer 0 `1800/3600/3000`, layer 1+ role speeds `3600/6000/2250`) | identical to case 1 | Match |
| 3 linear ramp `slow_down_layers=4` | `--slow-down-layers 4 --initial-layer-speed 12 --initial-layer-infill-speed 24 --outer-wall-speed 60 --sparse-infill-speed 100` | L0 `Outer/Inner 720`, `BottomSolidInfill 1440`, `Skirt 3000`; L1 `Outer/Inner 1440`, `InternalSolidInfill 2580`; L2 `Outer/Inner 2160`, `SparseInfill 3720`; L3 `Outer/Inner 2880`, `SparseInfill/InternalSolidInfill 4860`; L4 `Outer/Inner 3600`, `InternalBridge 2250`; L5 `Outer 3600`, `Top 6000` | identical (L1 `1440/2580`, L2 `2160/3720`, L3 `2880/4860`, L4 `3600/2250`, L5 `3600/6000`) | Match; hand-derived `lerp(first, role, layer/4)` exact |
| 4 never-slow guard | `--slow-down-layers 4 --initial-layer-speed 80 --outer-wall-speed 60` | L0 `Outer/Inner 4800`, `Bottom 3600`, `Skirt 3000`; L1+ `Outer/Inner 3600` (never raised), L1 `InternalSolidInfill 4200`, L2 `SparseInfill 4800`, L3 `SparseInfill 5400`, L4 `InternalBridge 2250`, L5 `Top 6000`; travel `7200` all layers | identical | Match |
| 5 raft offset (`raft_layers=2, slow_down_layers=3`) | `--enable-support=1 --raft-layers 2 --slow-down-layers 3 --initial-layer-speed 10 --initial-layer-infill-speed 20 --outer-wall-speed 70 --sparse-infill-speed 80 --initial-layer-travel-speed 60 --travel-speed 120` (port `support_raft_layers=2`) | Orca layers z `.2/.5` raft (`SupportMaterial 1200`, `SupportInterface 4800`, travel L0 `3600` then `7200`), object z `.8..1.8`: L0 `Outer/Inner 600`, `Bottom 1200`; L1 `Outer 1800`, `Inner 1600`, `InternalSolid 2800`; L2 `Outer 3000`, `Inner 2600`, `Sparse 3600`; L3 `Outer 4200`, `Inner 3600`, `Sparse 4800`, `InternalSolid 6000`; L4 `Outer 4200`, `InternalBridge 2250`; L5 `Outer 4200`, `Top 6000` | port layers z `.2/.4` raft (`SupportMaterial 1200`, layer1 `RaftInfill(;TYPE:Support) 4200`, travel L0 `3600` then `7200`), object z `.6..1.2` (4 model layers emitted): L0 `600/600/1200`; L1 `Outer 1800`, `Inner 1600`, `InternalSolid 2800`; L2 `Outer 3000`, `Inner 2600`, `InternalSolid 4400`; L3 `Outer 4200`, `Inner 3600`, `Top 6000`; travel `7200` L1+ | Match on all emitted layer speeds/ramps (raft bed L0 `1200` + `L0 travel 3600`; object over raft `600/1200` + `travel 7200`; model layers 1–3 Outer/Inner `1800/1600 → 3000/2600 → 4200/3600`). Pre-existing live raft-plan differences recorded below: port raft layer heights/z differ (`.2/.4` vs `.2/.5`), port raft body role is `RaftInfill` (`4200`) vs Orca `SupportInterface` (`4800`), and port shifts layer planes without lifting STL geometry so only 4 object layers emit (z `.6..1.2`) vs Orca's 6 (z `.8..1.8`); see Rule 9 follow-up candidate 5 in Closure observations |
| 6a skirt override `skirt_speed=45` (model C) | `--brim-width 5 --brim-type outer_only (preset) --skirt-loops 1 --skirt-speed 45` | L0 `Skirt 2700`, `Brim 1800`, `Outer/Inner 1800`, `Bottom 3600`, travel `7200`; L1+ `Outer/Inner 3600`, `Sparse/InternalSolid 6000`, `InternalBridge 2250`, `Top 6000` | identical (`Skirt 2700`, `Brim 1800`, L1+ same) | Match |
| 6b skirt_speed=0 (model C) | same with `--skirt-speed 0` | L0 `Skirt 3600` (keeps `initial_layer_infill_speed = 60`), `Brim 1800`, walls/bottom same; L1+ same as 6a | identical (`Skirt 3600`, `Brim 1800`, same L1+) | Match |
| 7a travel `50%` of `160` | `--initial-layer-travel-speed 50% --travel-speed 160` | travel L0 `4800`, L1..5 `9600`; extrusion speeds unchanged from case 1 | travel L0 `4800`, L1..5 `9600`; extrusion speeds identical to Orca | Match |
| 7b travel absolute `90` | `--initial-layer-travel-speed 90 --travel-speed 160` | travel L0 `5400`, L1..5 `9600`; extrusion identical | travel L0 `5400`, L1..5 `9600`; extrusion identical | Match |

### Closure observations

- **Live `%` schema fix (Rule 8 case 7a):** the first live run of 7a emitted
  port L0 travel `F3000` because `initial_layer_travel_speed` was declared in
  `FEEDRATE` metadata as plain `float`, so the tolerant config ingestor stripped
  `%` to `50` before `FeedrateConfig::from_raw_config` could resolve it over
  `travel_speed`. `SPEED_META` now carries `wire_type: Some("float_or_percent")`
  for `initial_layer_travel_speed` (matching canonical `coFloatsOrPercents`) and
  `docs/config/host-keys.toml` mirrors that type; after rebuilding `pnp_cli`,
  live 7a emitted exactly `F4800` / `F9600` matching Orca.
- **Orca `; FEATURE:` labels:** Orca labels solid `erSolidInfill` as
  `Internal solid infill` and sparse `erInternalInfill` as `Sparse infill`;
  because the port's 6-layer cube has the same `bottom/top shell = 2` layout and
  default patterns, the only extra label in the direct tables is Orca layer 0.8
  emitting both `SparseInfill` and `InternalSolidInfill` (adjacent feature runs);
  all emitted `F` values match.
- **Case 5 live raft geometry/role gap (pre-existing, not introduced by this
  packet):** port live raft layers require the support planner module to be
  active (`enable_support=1`), then the layer planner shifts layer Z planes by
  `raft_top = 0.4` without shifting mesh geometry, so a 1.2 mm cube only fills
  four object layers (`0.6..1.2`) instead of Orca's six (`0.8..1.8`); Orca's raft
  uses `.2/.5` z planes and `SupportInterface` on the second raft layer while the
  port uses `.2/.4` and `RaftInfill` (base `outer_wall_speed`). The emitter's
  raft-prefix speed arithmetic itself is verified by AC-8 at IR level and by
  every emitted case-5 layer above; live raft placement requires a separate
  layer-planner/prepass geometry fix.
- **Rule 9 follow-up candidates (not filed in this packet):** (1) per-extruder
  `vector_scope = "extruder"` migration for `initial_layer_speed`,
  `initial_layer_infill_speed`, `initial_layer_travel_speed`; (2) `part-cooling`
  packet-56 coordination of layer-time model / `SetPointSpeedFactors`; (3)
  canonical `travel_speed_z` precedence on Z-hop moves; (4) post-blend
  `filament_max_volumetric_speed` cap; (5) live raft-plane/mesh placement and
  raft-layer role parity (case-5 observation above).
