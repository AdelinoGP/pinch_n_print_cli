---
packet: orca-feature-gaps_31_seam-scarf-joint-emitter
status: implemented
---

# Scarf/slope seam emission, seam-gap loop clipping, and loop/inward wipes

## Goal

Merge legacy drafts `orca-feature-gaps_31_seam-scarf-joint-emitter` (P52) and `orca-feature-gaps_32_seam-slope-wipe-emitter` (P53) plus ticket `165`'s folded `wipe_inward` and `wipe_inward_distance` into one cohesive SOTA packet implementing **seventeen** canonical slicing-pipeline keys inside `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`), gated on canonical `seam_slope_type` (never the viewer-only `has_scarf_joint_seam`), with canonical `ExtrusionLoopSloped` ramp geometry, exact per-point Z mapping into `GCodeIR`, shared `GCode::_extrude` flow-factor semantics coordinated with ticket `215`, and deletion of all twelve active `ORCA_CONFIG_PADDING` twins.

## Why

Both legacy drafts (`285` and `286`) had major architectural and canonical defects (triage rows 31 and 32 in `docs/specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md` and ticket `214`):

1. **Wrong enable gate.** Legacy `_31` repurposed viewer-only `has_scarf_joint_seam` (`GCodeProcessor::apply_config` only — zero slicing-pipeline reads!) as the scarf master enable gate. Canonical `GCode::extrude_loop` (`src/libslic3r/GCode.cpp`) gates sloped seams on **`seam_slope_type`** (`none` / `external` / `all`).
2. **Invented overlap length.** Legacy `_31` set scarf overlap length equal to `seam_gap`. Canonical `ExtrusionLoopSloped::ExtrusionLoopSloped` (`src/libslic3r/ExtrusionEntity.cpp`) builds the sloped ramp over `slope_min_length` (`seam_slope_entire_loop ? loop_length : min(seam_slope_min_length, loop_length)`), subdivides to `slope_max_segment_length = scale_(slope_min_length / seam_slope_steps)`, and trims `seam_gap` from the end / `2 * seam_gap` from the front (`clip_slope`).
3. **Padding/registry shadowing hazard (S4).** Both legacy drafts claimed `ORCA_CONFIG_PADDING` stays untouched (and legacy `_32` misread `("wipe_on_loops", "1")` when the live row in `crates/slicer-gcode/src/serialize.rs` is `("wipe_on_loops", "0")`). The padding/registry disjointness check in `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` **fails** if any registry key shares a name with an `ORCA_CONFIG_PADDING` row.
4. **Dead manifest declarations & typed `ResolvedConfig` bloat (S8, S9, Rule 1).** Both drafts declared `machine-gcode-emit.toml` rows for keys that module never reads and added sixteen typed fields to `ResolvedConfig`, breaking the frozen `RegionMapIR` postcard layout.
5. **Missing `GCodeIR` per-point Z mapping and Rule 4 seam evaluation.** Neither draft specified how sloped Z interpolates into `GCodeCommand::Move`, how E avoids double-counting `dz`, or why host emission vs a loop-transform module seam is chosen.
6. **Missing folded ticket `165` keys.** `wipe_inward` and `wipe_inward_distance` belong directly beside `wipe_on_loops` and `wipe_before_external_loop` in `GCode::extrude_loop`.
7. **`seam_gap` coordination across packets 14, 64, and 31 (ticket `212`).** Packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_64_narrow-internal-solid-concentric` declare `seam_gap` as a fill-module schema key (`type = "float_or_percent"`, `base_key = "nozzle_diameter"`, `default = "10%"`, `min = 0.0`, no `max`, `denied_scopes = ["tool"]`). Any wall-side reader here must match that contract identically — or, if promoting to `HOST_RUNTIME_KEYS`, remove the module declarations in the same change.
8. **False-green verification commands (S6) and missing Rule 8 differential plan (S2).**

## Scope

- In:
  - Seventeen `HOST_RUNTIME_KEYS` declarations in `crates/slicer-ir/src/resolved_config.rs` (zero new typed `ResolvedConfig` fields; zero `RegionMapIR` or `GCodeIR` bump; all canonical scalars, `VectorScope::None`):
    1. `seam_slope_type` (`string`/`enum`: `none`, `external`, `all`, default `"none"`) — canonical master gate
    2. `seam_slope_conditional` (`bool`, default `"false"`)
    3. `scarf_angle_threshold` (`int`, default `"155"`, `min: 0.0`, `max: 180.0`)
    4. `scarf_overhang_threshold` (`percent`, default `"40"`, `min: 0.0`)
    5. `scarf_joint_speed` (`float_or_percent`, default `"100%"`, `min: 1.0`, base = emitting role speed; **not** in `SPEED_KEYS`)
    6. `scarf_joint_flow_ratio` (`float`, default `"1.0"`, `min: 0.0`, `max: 2.0`)
    7. `seam_slope_start_height` (`float_or_percent`, default `"0"`, `min: 0.0`, `base_key = "layer_height"`)
    8. `seam_slope_entire_loop` (`bool`, default `"false"`)
    9. `seam_slope_min_length` (`float`, default `"20.0"`, `min: 0.0`)
    10. `seam_slope_steps` (`int`, default `"10"`, `min: 1.0`)
    11. `seam_slope_inner_walls` (`bool`, default `"false"`)
    12. `seam_gap` (`float_or_percent`, default `"10%"`, `min: 0.0`, `base_key = "nozzle_diameter"`, `denied_scopes = ["tool"]` — **exact contract match** with packets `14` and `64`; see § `seam_gap` coordination below)
    13. `role_based_wipe_speed` (`bool`, default `"true"`)
    14. `wipe_on_loops` (`bool`, default `"false"`)
    15. `wipe_before_external_loop` (`bool`, default `"false"`)
    16. `wipe_inward` (`bool`, default `"false"`) — folded from ticket `165`
    17. `wipe_inward_distance` (`float_or_percent`, default `"50%"`, `min: 0.0`, `max: 100.0`, `max_literal = 2.0` mm, base = **actual** outer-wall extrusion width `paths.front().width`) — folded from ticket `165`
  - **Delete the twelve active `ORCA_CONFIG_PADDING` rows** in `crates/slicer-gcode/src/serialize.rs`: `seam_slope_type`, `seam_slope_conditional`, `scarf_angle_threshold`, `scarf_overhang_threshold`, `scarf_joint_flow_ratio`, `seam_slope_entire_loop`, `seam_slope_min_length`, `seam_slope_steps`, `seam_slope_inner_walls`, `wipe_on_loops`, `wipe_before_external_loop`, and `seam_gap` (delete `("seam_gap", "10%")` only if neither packet `14` nor packet `64` has already deleted it).
  - Exact gate-ordered stage inside `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`), keeping `order_lock` paths strictly untouched (ADR-0062/0063):
    1. `order_lock` bypass (`entity.path.order_lock.is_some()` skips clip, slope, and loop wipes).
    2. `wipe_before_external_loop` pre-external inward move (when `region_perimeters.len() > 1`, `ExternalWall`/`OuterWall`, touching-line check `discovered_touching_lines > 1`).
    3. `seam_slope_type` gate + `seam_slope_conditional` (`is_smooth` angular test + `scarf_overhang_threshold` gate against existing `Point3WithWidth::overhang_quartile` / follow-up overhang metadata — see Design notes § Overhang gate contract).
    4. Either `seam_gap` loop-end clip (when `!enable_seam_slope`) **or** canonical `ExtrusionLoopSloped` ramp builder + `clip_slope(seam_gap)` (when `enable_seam_slope`), mapping interpolated Z and E directly onto `GCodeCommand::Move`.
    5. Sloped flow scaling (`scarf_joint_flow_ratio`) and speed cap (`scarf_joint_speed`) feeding `resolve_extrusion_feedrate` (ADR-0072), using the **shared flow-factor chain** with ticket `215`.
    6. `wipe_on_loops` post-loop inward destination (`wipe_on_loops_destination`, `wall_loops > 1`, `OuterWall`) and `wipe_inward` / `wipe_inward_distance` offset wipe (`offset_wipe_path_toward_support` over printed-prefix inner lines from earlier entities in emission order).
    7. Coincidence precedence with packet `23`'s retract wipe (at most one wipe when coinciding at a loop boundary).
  - Docs & census updates: `docs/config/host-keys.toml`, `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`, `crates/slicer-config/tests/registry_census_tdd.rs`, `docs/15_config_keys_reference.md` (via `cargo xtask gen-config-docs`), fresh `docs/DEVIATION_LOG.md` row (re-derived at implementation time).
  - **No `machine-gcode-emit.toml` edits** (that module never reads any of these 17 keys; Rule 1) and therefore **no guest WASM rebuild** required by this packet alone.
- Out:
  - **`has_scarf_joint_seam` (`coBool`, default `false`):** viewer-only flag read solely in `GCodeProcessor::apply_config` (`src/libslic3r/GCode/GCodeProcessor.cpp`) for tag-based layer detection. Zero slicing-pipeline reads; excluded per Rules 1 & 3 (keep its residual `("has_scarf_joint_seam", "0")` padding row untouched; tracked by Rule 9 follow-up ticket draft in ticket `214` Answer).
  - Exact continuous `seam_overhang` distance from `SeamPlacer::place_seam` (`src/libslic3r/GCode/SeamPlacer.cpp`): today `Point3WithWidth` (`crates/slicer-ir/src/slice_ir.rs`) carries `overhang_quartile: Option<u8>` rather than a float mm overhang distance. See Design notes § Overhang gate contract and Rule 9 follow-up ticket draft.
  - `Layer::is_perimeter_compatible` grouping (`src/libslic3r/Layer.cpp`): dropped unless Rule 8 differential proves loop-role gating insufficient (recorded in `docs/DEVIATION_LOG.md`).
  - Concentric-fill `seam_gap` clipping (`Layer::make_fills`): owned by packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_64_narrow-internal-solid-concentric`.
  - Packet `23`'s retract-wipe move and `retract_before_wipe` / `retract_after_wipe` split (`orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter`).
  - Flow ratios for non-scarf roles (`top_solid_infill_flow_ratio`, `outer_wall_flow_ratio`, `filament_flow_ratio`, etc.): owned by ticket `215` (packets `33`+`34`).
  - `Layer::SeamLoopTransform` community module seam: weighed and rejected for v1 below (Option A selected).

## Depends on

- `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` (status: `implemented` on `master`; provides `nozzle_diameter` in `HOST_RUNTIME_KEYS` and `extruder_configs` / `tool_configs`).
- Soft coordination (no hard block):
  - `orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter` (if landed first, AC-10 wires `role_based_wipe_speed` directly into `calculate_wipe_retraction_lengths` and checks loop-wipe coincidence precedence; if packet `31` lands first, `role_based_wipe_speed` is live on `HOST_RUNTIME_KEYS` and verified via `effective_wipe_speed_mm_s` until packet `23` invokes it — sequence packet `23` before Step 4 for full end-to-end wipe-move coverage).
  - `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_64_narrow-internal-solid-concentric` (shared `seam_gap` schema contract and padding-row deletion — see below).
  - Ticket `215` (`orca-feature-gaps_33+34`): shared `GCode::_extrude` flow-factor chain.

## Design notes

### Key schema table (17 active keys, all canonical scalars, `VectorScope::None`)

| # | Key | Canonical type (`PrintConfigDef::init_fff_params`) | `field_type` | Default | Bounds | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Padding row to delete? |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `seam_slope_type` | `coEnum` (`none`/`external`/`all`) | `"string"` (`wire_type: Some("enum")`) | `"none"` | 3 values | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | yes (`"none"`) |
| 2 | `seam_slope_conditional` | `coBool` | `"bool"` | `"false"` | — | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | yes (`"0"`) |
| 3 | `scarf_angle_threshold` | `coInt` | `"int"` | `"155"` | `[0, 180]` | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | yes (`"155"`) |
| 4 | `scarf_overhang_threshold` | `coPercent` | `"percent"` | `"40"` | `min: 0.0` | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | yes (`"40%"`) |
| 5 | `scarf_joint_speed` | `coFloatOrPercent` | `"float_or_percent"` | `"100%"` | `min: 1.0` | `&[]` | `GCode::_extrude` (`GCode.cpp`) | no |
| 6 | `scarf_joint_flow_ratio` | `coFloat` | `"float"` | `"1.0"` | `[0.0, 2.0]` | `&[]` | `GCode::_extrude` (`GCode.cpp`) | yes (`"1"`) |
| 7 | `seam_slope_start_height` | `coFloatOrPercent` (`ratio_over = "layer_height"`) | `"float_or_percent"` | `"0"` | `min: 0.0` | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | no |
| 8 | `seam_slope_entire_loop` | `coBool` | `"bool"` | `"false"` | — | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | yes (`"0"`) |
| 9 | `seam_slope_min_length` | `coFloat` | `"float"` | `"20.0"` | `min: 0.0` | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | yes (`"20"`) |
| 10 | `seam_slope_steps` | `coInt` | `"int"` | `"10"` | `min: 1.0` | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | yes (`"10"`) |
| 11 | `seam_slope_inner_walls` | `coBool` | `"bool"` | `"false"` | — | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | yes (`"0"`) |
| 12 | `seam_gap` | `coFloatOrPercent` (`ratio_over = "nozzle_diameter"`) | `"float_or_percent"` | `"10%"` | `min: 0.0` | `&["tool"]` | `GCode::extrude_loop` (`GCode.cpp`), `Layer::make_fills` | yes (`"10%"`, coord. w/ 14 & 64) |
| 13 | `role_based_wipe_speed` | `coBool` | `"bool"` | `"true"` | — | `&[]` | `Wipe::calculateWipeRetractionLengths` (`GCode.cpp`) | no |
| 14 | `wipe_on_loops` | `coBool` | `"bool"` | `"false"` | — | `&[]` | `GCode::extrude_loop` (`GCode.cpp`), `wipe_on_loops_destination` (`WipePathHelpers.cpp`) | yes (`"0"`) |
| 15 | `wipe_before_external_loop` | `coBool` | `"bool"` | `"false"` | — | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | yes (`"0"`) |
| 16 | `wipe_inward` | `coBool` | `"bool"` | `"false"` | — | `&[]` | `GCode::extrude_loop` (`GCode.cpp`), `offset_wipe_path_toward_support` (`WipePathHelpers.cpp`) | no |
| 17 | `wipe_inward_distance` | `coFloatOrPercent` (`ratio_over = "outer_wall_line_width"`) | `"float_or_percent"` | `"50%"` | `min: 0.0`, `max: 100.0` (literal clamp `min(req, actual_width)`) | `&[]` | `GCode::extrude_loop` (`GCode.cpp`) | no |

*(Note: verify `ORCA_CONFIG_PADDING` row count against disk before editing; `seam_gap` plus the 11 other rows listed as `yes` total 12 rows. `has_scarf_joint_seam` stays out of `HOST_RUNTIME_KEYS` and retains its residual padding row.)*

### `seam_gap` coordination contract (packets `14`, `64`, and `31`)

Packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_64_narrow-internal-solid-concentric` declare `seam_gap` on their fill modules as:
- `type = "float_or_percent"`
- `base_key = "nozzle_diameter"`
- `default = "10%"`
- `min = 0.0`, no `max`
- `denied_scopes = ["tool"]`

To avoid `RegistryLoadError::TypeDisagreement` and keep `ModuleDefaultForHostKey` clean:
- **If packet `31` promotes `seam_gap` into `HOST_RUNTIME_KEYS`:** it uses the **identical** schema (`float_or_percent`, `base_key = "nozzle_diameter"`, `default = "10%"`, `min = 0.0`, no `max`, `denied_scopes = ["tool"]`), removes `default = "10%"` from `concentric-infill` / packet-64 holder manifests in the **same change** (if they have already landed), and deletes `("seam_gap", "10%")` from `ORCA_CONFIG_PADDING` (if still present).
- **If packet `14` or `64` has already landed first:** packet `31` promotes `seam_gap` cleanly by verifying the registry entry already matches, stripping the module-level `default = "10%"` (or reading the already-expanded `extensions["seam_gap"]` float mm value without re-declaring it in `HOST_RUNTIME_KEYS`!), and confirming `("seam_gap", "10%")` is already absent from `ORCA_CONFIG_PADDING`.
- **Important value note for wall-side `seam_gap`:** `expand_automatic_values` resolves `seam_gap` against the active extruder's `nozzle_diameter` into absolute mm (`0.04` mm at `0.4` mm nozzle). Do **not** multiply by `nozzle_diameter` a second time inside `emit_instance`.

### Rule 4 weighing: host emitter stage vs loop-transform module seam

Per ticket `214`, we weigh three homes for scarf/slope seam generation and loop wipes:

| Option | Seam | Pros | Cons | Verdict |
| --- | --- | --- | --- | --- |
| **A. Host emitter stage** (`DefaultGCodeEmitter::emit_instance`, `crates/slicer-gcode/src/emit.rs`) | Existing emission-time loop walk | Matches canonical `GCode::extrude_loop` / `_extrude`; sees `order_lock`, `layer_z`, `height_delta`, active tool's `nozzle_diameter`, `resolve_extrusion_feedrate` (ADR-0072), and printed-prefix `WipeInwardSupport` directly; zero IR/WIT/stage churn; passes Rule 4 Q8 trigger test (one canonical algorithm, not cross-module selection) | Not swappable by community modules without a future hook | **Selected for v1** |
| **B. New `Layer::SeamLoopTransform` stage** | New Tier-2 stage between `SeamPlacement` and `PathOptimization` | Community-swappable scarf algorithms | Violates Q8 today (only one algorithm exists); forces new WIT/IR schema for `ExtrusionPathSloped` (since `LayerCollectionIR` has no slope metadata), duplicates `flow_factor`/`speed` coupling with emitter's ADR-0072 `resolve_extrusion_feedrate`, and must defer wipe-inward support to emission order anyway | Rejected for v1; revisit if competing scarf algorithms emerge |
| **C. `PostPass::GCodePostProcess` module** | Existing PostPass (`GCodeIR → GCodeIR`) | Swappable without new stage | Loses `order_lock`, `ExtrusionRole` per-loop identity, `is_hole`, `region_perimeters`, and `layer_id` — would have to reverse-engineer flattened `GCodeCommand` moves | Rejected |

**Decision:** Option A. Record in `docs/DEVIATION_LOG.md` only if a divergence arises; the architecture conforms to Rule 4 Q8 and ADR-0062/0063.

### Per-point Z mapping into `GCodeIR` (zero `GCodeIR` bump)

`GCodeCommand::Move` (`crates/slicer-ir/src/slice_ir.rs`) already carries `x: Option<f32>, y: Option<f32>, z: Option<f32>, e: Option<f32>, f: Option<f32>`, and `DefaultGCodeSerializer::serialize_commands_chunk` (`crates/slicer-gcode/src/serialize.rs`) already emits `Z<val>` whenever `z` is `Some`. Therefore **no `GCodeIR` schema change or version bump is needed**:

- Each subdivided vertex on a sloped start or end ramp emits:
  ```text
  GCodeCommand::Move {
      x: Some(p.x),
      y: Some(p.y),
      z: Some(lerp(layer_z - height_delta, layer_z, z_ratio)),
      e: Some(state.e_position),
      f: Some(capped_feedrate_mm_min),
      role: entity.path.role.clone(),
  }
  ```
- **Exact E arithmetic (no `dz` double-counting):** canonical `GCode::_extrude` (`GCode.cpp`) computes `d_xy` in **2D XY** (not 3D Euclidean length) and multiplies by `e_ratio`:
  - `e_delta = (d_xy * point.width * height_delta * point.flow_factor * scarf_joint_flow_ratio * e_ratio) / filament_area`
  - where `z_ratio` and `e_ratio` come from `ExtrusionPathSloped::interpolate(path_length / total_length)` (`ExtrusionEntity.cpp`): linear lerp between `(slope_begin.z_ratio, slope_begin.e_ratio)` and `(slope_end.z_ratio, slope_end.e_ratio)`.
  - On flat (non-sloped) segments, `e_delta` keeps existing `emit_instance` calculation unchanged.
- **No `seam_gap` invented overlap:**
  - `start_slope_ratio = if start_height.is_percent { start_height.value / 100.0 } else { start_height.value / height_delta }`, clamped to `0.99` if `>= 1.0`.
  - `slope_min_length = if seam_slope_entire_loop { loop_length_mm } else { seam_slope_min_length.min(loop_length_mm) }`.
  - `slope_max_segment_length = slope_min_length / seam_slope_steps.max(1) as f64`.
  - Recursive midpoint split guarantees no segment exceeds `slope_max_segment_length`.
  - Start ramp runs `start_slope_ratio → 1.0` (`z_ratio = r, e_ratio = r`); overlapping end ramp runs `(1.0, 1.0 - start_ratio) → (1.0, 1.0 - end_ratio)` with terminal `seam_gap` bit removed (matching `ExtrusionLoopSloped::ExtrusionLoopSloped`), then `clip_slope(seam_gap)` trims `seam_gap` from end and `2 * seam_gap` from front (note: canonical `clip_front` uses `slope_path_length * slope_inner_outer_wall_gap` on inner walls — verify exact constant from `ExtrusionEntity.cpp` during Step 2).

### Shared flow-factor contract with ticket `215` (packets `33`+`34`)

Canonical `GCode::_extrude` (`GCode.cpp`) multiplies `_mm3_per_mm` in one ordered chain:
1. First mutually-exclusive branch: `top_solid_infill_flow_ratio` | `bottom_solid_infill_flow_ratio` | `internal_bridge_flow` | `brim_flow_ratio` | `else if (sloped) scarf_joint_flow_ratio`.
2. Then role multiplier (`outer_wall_flow_ratio`, `inner_wall_flow_ratio`, …) and `first_layer_flow_ratio` (ticket `215`).
3. Finally feed the combined `flow_factor` into `DefaultGCodeEmitter::resolve_extrusion_feedrate` (`crates/slicer-gcode/src/emit.rs`, ADR-0072), and cap sloped wall speed to `min(role_speed, scarf_joint_speed_abs)` where `scarf_joint_speed_abs = if is_percent { role_speed * value / 100.0 } else { value }` (both `OuterWall` and `InnerWall`).

This packet defines the single helper `sloped_flow_factor_multiplier(role, is_sloped, cfg)` so ticket `215` extends branch (1)+(2) cleanly without duplicating or conflicting with `scarf_joint_flow_ratio`.

### Overhang gate contract (`scarf_overhang_threshold`)

Canonical `GCode::extrude_loop` computes a continuous `seam_overhang` distance in `SeamPlacer::place_seam` (`SeamPlacer.cpp`) and disables scarf when `seam_overhang >= scarf_overhang_threshold * 0.01 * line_width`. Today in PnP, `Point3WithWidth` (`crates/slicer-ir/src/slice_ir.rs`) carries `overhang_quartile: Option<u8>` (0–3), not continuous mm:
- When `seam_slope_conditional == true && scarf_overhang_threshold > 0.0`:
  - Map `overhang_quartile` conservatively using quarter-width thresholds (`None` or `0` → supported / `0.0 * width`, quartile `1` → `0.25 * width`, quartile `2` → `0.50 * width`, quartile `3` → `0.75 * width`) so `scarf_overhang_threshold = 40%` disables scarf on quartiles `>= 2` and keeps it on quartiles `0`–`1`!
  - Record this quartile-approximation divergence in `docs/DEVIATION_LOG.md` and file a Rule 9 follow-up ticket draft for exact continuous `seam_overhang` output from `seam-placer`.

### Loop-wipe & `wipe_inward` notes

- **`wipe_before_external_loop` (`GCode::extrude_loop`):** when `enabled && role == OuterWall && region_perimeters.len() > 1`, computes inward start point rotated by `ccw_angle(a, b) / 3` at `2 * min(nozzle_diam, line_width) * 0.5`, verifies at least 2 touching perimeter lines within `nozzle_diam`, and prepends a zero-extrusion inward lead-in `Move` before the loop.
- **`wipe_on_loops` (`wipe_on_loops_destination`, `WipePathHelpers.cpp`):** when `enabled && role == OuterWall && wall_loops > 1`, computes the inward post-loop destination point and emits a zero-extrusion `Move` before leaving the loop.
- **`wipe_inward` + `wipe_inward_distance` (`offset_wipe_path_toward_support`, `WipePathHelpers.cpp`):** uses **actual** extrusion width `paths.front().width` (NOT config default `outer_wall_line_width`, which may be `0` / auto or Arachne-varied!), clamps `offset_dist = min(requested_offset, outer_wall_line_width)`, tracks earlier printed inner/all perimeter lines per region in emission order (`WipeInwardSupport`), and offsets the wipe path toward inner-wall support. Only applies when `wipe = true` and `wipe_distance > 0`.
- **Coincidence with packet `23` retract wipe:** when a loop end coincides with an entity retract wipe, `wipe_on_loops` / `wipe_inward` owns the loop-end wipe position and suppresses a duplicate retract wipe move (at most one wipe per boundary).

### Rule 8 canonical-equivalence plan (closure gate at `/swarm`)

- Before coding: re-verify `GCode::extrude_loop`, `GCode::_extrude`, `ExtrusionLoopSloped::ExtrusionLoopSloped`, `ExtrusionLoop::is_smooth`, `Wipe::calculateWipeRetractionLengths`, and `WipePathHelpers.cpp` in `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`.
- At `/swarm` closure: run live differential against installed `orca-slicer.exe` (`C:\Program Files\OrcaSlicer`, presets from `target/orca-vendor`) on synthetic smooth cylinder + sharp cube fixtures covering: default (`seam_slope_type = none`, `seam_gap = 10%`), `seam_slope_type = external` vs `all` (+ `seam_slope_inner_walls = 1`), `seam_slope_conditional = 1` (`scarf_angle_threshold = 155`, `scarf_overhang_threshold = 40%`), `seam_slope_steps = 5` vs `10`, `seam_slope_min_length = 20`, `seam_slope_entire_loop = 1`, `seam_slope_start_height = 20%` vs `0.05`, `scarf_joint_flow_ratio = 0.5`, `scarf_joint_speed = 50%` vs `30`, `wipe_on_loops = 1`, `wipe_before_external_loop = 1`, `wipe_inward = 1` + `wipe_inward_distance = 50%`. Commit no goldens.

### Context & ledger hygiene

- Re-derive next free `DEV-###` (`rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`) and `HOST_RUNTIME_KEYS.len()` at implementation time.

## OrcaSlicer references

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: declares all 17 active keys (plus viewer-only `has_scarf_joint_seam`), types, defaults, bounds, `ratio_over` bases, and `max_literal = 2` on `wipe_inward_distance`.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::extrude_loop`, `GCode::_extrude`, `GCode::extrude_perimeters`, `Wipe::calculateWipeRetractionLengths`: canonical `seam_slope_type` gate, smoothness/overhang checks, `ExtrusionLoopSloped` invocation, sloped Z/E interpolation, `scarf_joint_flow_ratio` + `scarf_joint_speed` cap, `wipe_before_external_loop`, `wipe_on_loops`, `wipe_inward` printed-prefix support, and `role_based_wipe_speed`.
- `OrcaSlicerDocumented/src/libslic3r/ExtrusionEntity.cpp` `ExtrusionLoop::is_smooth`, `ExtrusionLoopSloped::ExtrusionLoopSloped`, `ExtrusionLoopSloped::clip_slope`, `ExtrusionLoopSloped::clip_end`, `ExtrusionLoopSloped::clip_front`: arm-length angle test, recursive midpoint subdivision, start/end ratio ramp, and `seam_gap` trimming.
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipePathHelpers.cpp` `wipe_offset_direction`, `offset_wipe_path_toward_support`, `wipe_on_loops_destination`: material-side sign, inward support validation, and loop-end destination.
- `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp` `GCodeProcessor::apply_config`: confirms `has_scarf_joint_seam` is viewer-only.

## Acceptance criteria

- **AC-1 (Registry & padding disjointness).** All 17 keys exist in `HOST_RUNTIME_KEYS` (zero new `ResolvedConfig` typed fields; zero `GCodeIR` / `RegionMapIR` bump; `has_scarf_joint_seam` NOT declared), match `docs/config/host-keys.toml`, `seam_gap` matches packets `14`/`64` identically (`float_or_percent`, `base_key = "nozzle_diameter"`, `default = "10%"`, `min = 0.0`, `denied_scopes = ["tool"]`), and **zero** of the 17 keys remain in `ORCA_CONFIG_PADDING` (verified by the padding/registry disjointness check in `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`). `cargo test -p slicer-config --test registry_census_tdd` and `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd`
- **AC-2 (Default path clips `seam_gap`, zero slope, zero loop wipe).** At default config (`seam_slope_type = "none"`, `seam_gap = "10%"`, `nozzle_diameter = 0.4`), unlocked closed loops clip by exactly `0.04` mm (`10% * 0.4`) with unchanged move count, zero sloped Z moves (`move.z == layer_z`), and zero loop wipes. `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- default_path_clips_gap_no_scarf`
- **AC-3 (`seam_slope_type` master gate + `seam_slope_inner_walls`).** On a layer `> 0` with an `OuterWall` contour, an `OuterWall` hole, and an `InnerWall`: `none` ramps none; `external` ramps only the contour (not hole, not inner wall); `all` with `seam_slope_inner_walls = false` ramps contour + hole only; `all` with `seam_slope_inner_walls = true` ramps all three. Layer `0` never ramps. `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- slope_type_and_inner_walls_gate`
- **AC-4 (`seam_slope_conditional`, `scarf_angle_threshold`, `scarf_overhang_threshold`).** With `seam_slope_type = "external"` and `seam_slope_conditional = true`: a smooth circular loop (all angles `> 155°`) with `overhang_quartile = Some(0)` ramps; a sharp 90° square loop does not; a smooth loop with `overhang_quartile = Some(3)` does not when `scarf_overhang_threshold = 40%` (and does when `scarf_overhang_threshold = 0%`). With `seam_slope_conditional = false`, both sharp and overhanging loops ramp. `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- conditional_gates_smoothness_and_overhang`
- **AC-5 (`ExtrusionLoopSloped` ramp geometry, steps, min-length, entire-loop, start-height, and Z mapping).** On a `100` mm perimeter loop with `layer_z = 0.4`, `height_delta = 0.2`, `seam_slope_type = "external"`: (a) `seam_slope_min_length = 20.0`, `seam_slope_steps = 10` subdivides ramp segments to `<= 2.0` mm (strictly more moves than `steps = 5`, max `<= 4.0` mm) and emits `GCodeCommand::Move.z` values strictly interpolated in `[0.2, 0.4]`; (b) `seam_slope_entire_loop = true` ramps the full `100` mm length rather than `20` mm; (c) `seam_slope_start_height = "50%"` (or absolute `0.1` mm) starts the ramp at `z = 0.3` (`z_ratio = 0.5`). `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- slope_ramp_geometry_and_z_mapping`
- **AC-6 (Sloped E arithmetic — no `dz` double-counting — + `scarf_joint_flow_ratio`).** On a sloped segment of XY length `d_xy = 2.0` mm, `width = 0.4`, `height_delta = 0.2`, interpolated `e_ratio = 0.5`, `scarf_joint_flow_ratio = 0.8`: emitted `e_delta` matches `2.0 * 0.4 * 0.2 * 0.8 * 0.5 / filament_area` within `1e-5` (using **2D `d_xy`**, not 3D length) and differs proportionally at `scarf_joint_flow_ratio = 1.0`. `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- sloped_e_and_flow_ratio`
- **AC-7 (`scarf_joint_speed` cap, `SPEED_KEYS` untouched).** With `OuterWall` speed `60` mm/s: `scarf_joint_speed = "50%"` caps sloped moves at `30` mm/s (`F1800`); absolute `scarf_joint_speed = "20"` caps at `20` mm/s (`F1200`); `scarf_joint_speed = "200%"` caps at `min(60, 120) = 60` mm/s (`F3600`, never speeds up!). `SPEED_KEYS` remains unchanged. `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- scarf_speed_caps_without_raising`
- **AC-8 (`wipe_on_loops` and `wipe_before_external_loop`).** On a multi-wall (`wall_loops = 2`) fixture: `wipe_on_loops = true` emits one zero-extrusion inward `Move` at the end of the `OuterWall` loop; `wipe_before_external_loop = true` emits one zero-extrusion inward lead-in `Move` before the `OuterWall` loop when two perimeters touch within `nozzle_diameter`; both `false` emit neither. `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- loop_wipes_at_boundaries`
- **AC-9 (`wipe_inward` + `wipe_inward_distance`, actual line width).** With `wipe = true`, `wipe_distance = 2.0`, `wipe_inward = true`, `wipe_inward_distance = "50%"`, and an inner wall already emitted before the `OuterWall` (actual `point.width = 0.44` mm, distinct from config default `0.4`): the wipe path shifts inward by `0.22` mm (`50% * 0.44`, clamped at `<= 0.44` even when `wipe_inward_distance = "100%"` or absolute `2.0` mm). With no earlier inner wall printed, falls back to the un-offset wipe path. `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- wipe_inward_offsets_toward_inner_wall`
- **AC-10 (`role_based_wipe_speed` selection & coincidence precedence).** The wipe-speed resolver returns active emitting role speed when `role_based_wipe_speed = true` (default) and `FeedrateConfig::wipe_speed` when `false` (wired into packet `23`'s `calculate_wipe_retraction_lengths`). When a loop-end wipe and a retract wipe coincide at the same boundary, at most one wipe emits. `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- wipe_speed_and_coincidence`
- **AC-N1 (Negative: out-of-range bounds & unknown `seam_slope_type`).** `seam_slope_type = "diagonal"`, `scarf_angle_threshold = 200`, `scarf_joint_flow_ratio = 3.0`, `scarf_joint_speed = 0`, `scarf_overhang_threshold = -1`, `seam_gap = -1`, `seam_slope_steps = 0`, `seam_slope_min_length = -1`, `seam_slope_start_height = -1`, `wipe_inward_distance = -1` each reject fatally naming the key. `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- out_of_range_and_unknown_enum_reject`
- **AC-N2 (Negative: `order_lock` bypass).** Paths carrying `order_lock: Some(_)` bypass `seam_gap` clipping, slope ramping, `wipe_before_external_loop`, `wipe_on_loops`, and `wipe_inward` verbatim while adjacent unlocked loops apply them normally (ADR-0062/0063). `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd -- locked_paths_bypass_all_seam_transforms`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo test -p slicer-config --test registry_census_tdd --test typed_scope_ingestion_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --test seam_scarf_joint_emission_tdd --test gcode_emit_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log && rg 'test result: ok\. [1-9]' target/test-output.log` (verifies `ORCA_CONFIG_PADDING` disjointness!)
- Closure gate (after every narrow command above passes): `cargo xtask test --summary --workspace` plus the Rule 8 live differential against installed `orca-slicer.exe`.

## Docs impact

- `docs/config/host-keys.toml`: add the 17 `[host_runtime]` rows (excluding `has_scarf_joint_seam`).
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs`.
- `docs/DEVIATION_LOG.md`: append one row (re-derived next free `DEV-###`) documenting the `overhang_quartile` approximation for `scarf_overhang_threshold` (pending continuous `seam_overhang` follow-up ticket) and any `Layer::is_perimeter_compatible` finding.
- `crates/slicer-gcode/src/serialize.rs`: delete the 12 active `ORCA_CONFIG_PADDING` rows (keeping residual `has_scarf_joint_seam`).

## Open questions

- `[FWD]` Check exact `slope_inner_outer_wall_gap` constant and `wipe_on_loops_destination` vector math in `OrcaSlicerDocumented/src/libslic3r/ExtrusionEntity.cpp` and `src/libslic3r/GCode/WipePathHelpers.cpp` during Step 2/Step 3 before writing production code.
- `[FWD]` Confirm at implementation time whether packet `14` or packet `64` has already landed `seam_gap`; follow § `seam_gap` coordination contract strictly.


## Deviations

- `seam_gap` is declared in `HOST_RUNTIME_KEYS` with `denied_scopes = ["extruder", "tool"]` (not `["tool"]`): current master's ADR-0075 whole-print/tool-denial rule requires both scopes and the `concentric-infill` manifest already carries `["extruder", "tool"]`; the module-level `default = "10%"` was removed and `slicer-scheduler`'s manifest host-ownership check now also recognizes `HOST_RUNTIME_KEYS` / `SPEED_KEYS` for host-owned `float_or_percent`/`percent` omissions. Recorded in `docs/DEVIATION_LOG.md` as `DEV-247` together with the `overhang_quartile` approximation, the AC-3 `external + seam_slope_inner_walls` gate interpretation, the bounded `wipe_inward` candidate subset, and the dropped `Layer::is_perimeter_compatible` grouping.
- `docs/specs/orca-feature-gap/map.md` and `docs/07_implementation_status.md` are untouched per packet scope; no new numbered issue files were allocated.

## Closure record — Rule 8 live differential

- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe` (installed binary; generated header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`). Presets: `target/orca-vendor/BBL/machine/Bambu Lab A1 0.4 nozzle.json`, `target/orca-vendor/BBL/process/0.20mm Standard @BBL A1.json`, `target/orca-vendor/BBL/filament/Bambu PLA Basic @BBL A1.json`.
- **Models:** synthetic ASCII STLs `target/rule8/pkt31/models/cylinder_r10.stl` (radius 10 mm, 64-segment smooth cylinder, 1.2 mm tall = 6 × 0.2 mm layers) and `target/rule8/pkt31/models/cube20.stl` (20 mm sharp cube, 1.2 mm tall = 6 layers), generated by `target/rule8/pkt31/make_models.py`.
- **Driver / artifacts:** `target/rule8/pkt31/run31.py`, `target/rule8/pkt31/run31.log`, `target/rule8/pkt31/results.json`, per-case Orca/port G-code under `target/rule8/pkt31/out/**` (all gitignored under `target/`; no recorded Orca outputs or goldens committed). Port command shape: `target/debug/pnp_cli.exe slice --model <model> --config <case>/cfg.json --output <case>/port.gcode --module-dir modules/core-modules --no-default-module-paths --no-progress-events`; Orca command shape: `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<filament>" --arrange 0 <kebab-case merged overrides> --outputdir <dir> <model>`.
- **Common overrides both engines:** `layer_height=0.2`, `initial_layer_print_height=0.2`, `line_width=0.4`, `wall_loops=2`, `top_shell_layers=1`, `bottom_shell_layers=1`, `top_shell_thickness=0`, `bottom_shell_thickness=0`, `sparse_infill_density=0%`, `enable_support=0`, `enable_prime_tower=0`, `skirt_loops=0`, `brim_width=0`, `enable_arc_fitting=0`, `gcode_comments=1`, `use_relative_e_distances=1`, `outer_wall_speed=60`, `inner_wall_speed=60`, `initial_layer_speed=30`, `initial_layer_infill_speed=60`, `retract_when_changing_layer=0`, `retraction_minimum_travel=2`, `role_based_wipe_speed=1`, plus the per-case overrides below. For case `c13_wipe_inward` only, the port used `wall_sequence = "OuterInner"` so its `InnerWall` emits before `OuterWall` (matching Orca's default `inner wall/outer wall` order and the AC-9 printed-prefix precondition; PnP's `InnerOuter` mapping emits outer-first).

### Per-case OrcaSlicer 2.5.1 vs port metrics (cylinder / cube)

| Case | Overrides | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| c0 default (`seam_slope_type=none`, `seam_gap=10%`) | none | cylinder: 0 outer ramp moves, seam gap L1 0.0407 / L2 0.0398 mm; cube: 0 ramp, seam gap 0.04 / 0.04 mm | cylinder: 0 ramp, seam gap 0.04 / 0.04 mm; cube: 0 ramp, seam gap 0.04 / 0.04 mm | Match on default clip and zero scarf |
| c1 `seam_slope_type=external` | `--seam-slope-type=external` | cylinder: 100 outer ramp moves, dz range [-0.191, -0.008], E/mm 0.023208; cube: 80 ramp, dz [-0.189, -0.004], E/mm 0.024497; inner ramp 0 | cylinder: 100 ramp, dz [-0.192, -0.008], E/mm 0.025127; cube: 80 ramp, dz [-0.189, -0.004], E/mm 0.026522; inner ramp 0 | Ramp counts and dz range match; E/mm differs by line-width/overhang-profile ratio (same relative deltas below) |
| c2 `all` + `seam_slope_inner_walls=0` | `--seam-slope-type=all --seam-slope-inner-walls=0` | cylinder: 100 outer ramp, inner ramp 0; cube: 80 outer, inner 0 | cylinder: 100 outer, inner 0; cube: 80 outer, inner 0 | Match |
| c3 `all` + `seam_slope_inner_walls=1` | `--seam-slope-type=all --seam-slope-inner-walls=1` | cylinder: 100 outer, 52 inner ramp; cube: 80 outer, 40 inner | cylinder: 100 outer, 64 inner; cube: 80 outer, 50 inner | Outer match; inner per-layer ramp geometry matches (13/12 moves per layer cylinder), delta is PnP emitting an extra top-layer InnerWall (5 layers vs Orca 4) |
| c4 `external` + `seam_slope_inner_walls=1` | `--seam-slope-type=external --seam-slope-inner-walls=1` | cylinder: inner ramp 52; cube: inner ramp 40 | inner ramp 0 | AC-3 literal gate (`external` = contour only); divergence recorded in `DEV-247` |
| c5 `seam_slope_conditional=1` (`155°`, `40%`) | `--seam-slope-type=external --seam-slope-conditional=1 --scarf-angle-threshold=155 --scarf-overhang-threshold=40%` | cylinder: 100 outer ramp; cube: 0 ramp | cylinder: 100 ramp; cube: 0 ramp | Match (smooth cylinder ramps, sharp cube rejected) |
| c6 `seam_slope_steps=5`, `min_length=20` | `--seam-slope-type=external --seam-slope-steps=5 --seam-slope-min-length=20` | cylinder: 100 ramp, dz min -0.191; cube: 40 ramp, dz min -0.176 | cylinder: 100 ramp, dz min -0.192; cube: 40 ramp, dz min -0.176 | Match |
| c7 `seam_slope_entire_loop=1` | `--seam-slope-type=external --seam-slope-entire-loop=1` | cylinder: 315 ramp, dz [-0.197, -0.003], E/mm 0.015368, L2 gap 0.1588; cube: 75 ramp, dz [-0.188, -0.013], E/mm 0.015368, L2 gap 0.1131 | cylinder: 315 ramp, dz [-0.197, -0.003], E/mm 0.016635, L2 gap 0.16; cube: 75 ramp, dz [-0.188, -0.013], E/mm 0.016634, L2 gap 0.1131 | Match |
| c8a `seam_slope_start_height=20%` | `--seam-slope-start-height=20%` | cylinder: dz min -0.153; cube: dz min -0.151 | cylinder: dz min -0.154; cube: dz min -0.151 | Match (z_ratio 0.2) |
| c8b `seam_slope_start_height=0.05` | `--seam-slope-start-height=0.05` | cylinder: dz min -0.143; cube: dz min -0.141 | cylinder: dz min -0.144; cube: dz min -0.141 | Match (0.05/0.2 = 0.25 ratio) |
| c9 `scarf_joint_flow_ratio=0.5` | `--scarf-joint-flow-ratio=0.5` | cylinder: E/mm 0.019441 vs c1 0.023208 (ratio 0.8377); cube: 0.021376 vs 0.024497 (0.8726) | cylinder: 0.021053 vs 0.025127 (0.8379); cube: 0.023147 vs 0.026522 (0.8727) | Match on relative E ratio (exact 2 × 0.4 × 0.2 × 0.5 × e_ratio / area pinned by AC-6) |
| c10a `scarf_joint_speed=50%` | `--seam-slope-type=external --scarf-joint-speed=50%` | cylinder/cube sloped F=1800 (30 mm/s = 50% of 60), non-sloped F up to 3600 | cylinder/cube sloped F=1800 (30 mm/s), non-sloped F up to 3600 | Match cap without raising |
| c10b `scarf_joint_speed=30` (absolute) | `--seam-slope-type=external --scarf-joint-speed=30` | cylinder/cube sloped F=1800 (30 mm/s), non-sloped up to 3600 | cylinder/cube sloped F=1800, non-sloped up to 3600 | Match |
| c11 `wipe_on_loops=1` | `--wipe-on-loops=1` | cube outer zero-E 52 → 58 (+1 per layer); cylinder 52 → 58 (+1 per layer) | cube 6 → 12 (+1 per layer); cylinder 6 → 12 (+1 per layer) | Match +1 inward zero-E Move per OuterWall loop (baseline zero-E totals differ in how Orca attaches spiral-lift/travel zero-E moves) |
| c12 `wipe_before_external_loop=1` | `--wipe-before-external-loop=1` | cube outer zero-E 52 → 57 (lead-in on 4/6 layers; layer 2/6 geometry did not trigger); cylinder 52 → 57 | cube 6 → 12, cylinder 6 → 12 (+1 per layer) | Port emits lead-in on all 6 layers; AC-8 single-layer touching fixture matches canonical point (0.2, 0.4 × cos 30°) |
| c13 `wipe_inward=1`, `wipe_distance=2`, `wipe_inward_distance=50%`, `wipe=1` | port `wall_sequence=OuterInner` (inner emitted first); Orca default inner/outer | Orca emits 4 WIPE_START blocks with negative-E retract wipes (7.09 mm total on cube; 7.998 mm on cylinder), no zero-E inward wipe moves | Port emits a 2.0 mm zero-E inward wipe path per OuterWall layer (cube: 0.256 + 1.744 mm; cylinder: ~0.203 + 0.943 + 0.854 mm), retract retrace suppressed at the boundary | AC-9 unit fixture pins 0.22/0.44 mm shift and un-offset fallback; installed 2.5.1 binary accepts `wipe_inward` but did not emit the inward zero-E path (`DEV-247` note) |

### Rule 8 observations and follow-up candidates

- Outer-wall ramp counts, Z-depth ranges, seam gaps, steps subdivision, entire-loop extension, start-height ratios, flow-ratio relative scaling and scarf speed caps match OrcaSlicer 2.5.1 across every tested case on both the smooth cylinder and sharp cube; the port's absolute E/mm baseline differs by the existing PnP-vs-Orca line-width/overhang-profile factor (same case-to-case ratios).
- `seam_slope_type=external` + `seam_slope_inner_walls=1` is the one intentional AC-3 literal divergence from canonical `GCode::extrude_loop` (recorded in `DEV-247`; follow-up ticket draft: clarify whether External should honour `seam_slope_inner_walls` as canonical does).
- `scarf_overhang_threshold` uses continuous `overhang_distance_mm` when available and otherwise the conservative `overhang_quartile` mapping (recorded in `DEV-247`; Rule 9 follow-up ticket draft: emit continuous `seam_overhang` from `seam-placer` for exact threshold parity).
- `wipe_inward` live differential against the installed 2.5.1 binary is port-only because the binary accepts the config keys but emits only negative-E retract wipes; source-level canonical behaviour is implemented and AC-9 pins the exact actual-width offset and clamped fallback.
- Review artifacts for visual Z-ramp inspection: `D:\slicerProject\review_artifacts\gcode\pkt31-scarf-off.gcode` (`seam_slope_type=none`), `pkt31-scarf-contour.gcode` (`seam_slope_type=external`), and `pkt31-scarf-all-walls.gcode` (`seam_slope_type=all`, `seam_slope_inner_walls=true`), all sliced from the 64-segment cylinder with 2 wall loops.
- Pre-existing e2e note: `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd` reports 34 passed / 1 failed with the documented pre-existing `wedge_mvp_layer_z_is_monotonic_with_two_distinct_layers` MVP blocker (slope-lift travel `Z` before the next layer header; carried on `master` per packet 21 closure notes), while the CONFIG_BLOCK/padding canary passes.
