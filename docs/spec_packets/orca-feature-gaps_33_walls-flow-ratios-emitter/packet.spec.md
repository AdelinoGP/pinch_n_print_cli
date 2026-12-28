---
packet: orca-feature-gaps_33_walls-flow-ratios-emitter
status: implemented
legacy_id: 287-walls-flow-ratios-emitter (P54); absorbs 288 (P55)
backlog_source: docs/specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md
---

# Extrusion flow ratios and small-area infill flow compensation

## Goal

Port the complete canonical `GCode::_extrude` (`GCode.cpp`) flow-ratio multiplier block — including `print_flow_ratio`, per-filament `filament_flow_ratio` (`VectorScope::Tool`, ADR-0075), `brim_flow_ratio` (ticket 166), unconditional and `set_other_flow_ratios`-gated role ratios, `first_layer_flow_ratio` (including `WipeTower::set_first_layer_flow_ratio` parity), overhang-marked wall selection (`overhang_quartile` / `overhang_distance_mm`), and `SmallAreaInfillFlowCompensator` (`GCode::_needSAFC` / `SmallAreaInfillFlowCompensator.cpp`) — into `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`), feeding the effective ratio into **both** volumetric `E` and ADR-0072's `resolve_extrusion_feedrate` `flow_factor` argument.

## Why

Legacy packets `orca-feature-gaps_33` (P54) and `orca-feature-gaps_34` (P55) carried drifted premises caught by ticket 158 (rows 33, 34) and re-verified against HEAD and `OrcaSlicerDocumented`:

1. **Fragmented `_extrude` block:** splitting P54 and P55 across two packets forced a draft forward dependency on `set_other_flow_ratios` and omitted `brim_flow_ratio` (ticket 166) and per-filament `filament_flow_ratio` (ADR-0075 / packet 54) plus `WipeTower::set_first_layer_flow_ratio` (`Print.cpp`). Packet 34 is now `status: superseded` and folded here.
2. **Wrong canonical attribution (drift S14):** legacy drafts cited `GCode::extrude_entity` instead of `GCode::_extrude`, which scales `_mm3_per_mm` **before** both `E` calculation and automatic volumetric speed (`filament_max_volumetric_speed / _mm3_per_mm`). Feeding the ratio only into `E` would silently desynchronize ADR-0072's `resolve_extrusion_feedrate` (`crates/slicer-gcode/src/emit.rs`).
3. **Padding twins violate the e2e canary (drift S4):** legacy drafts promised "zero `serialize.rs` diff", yet **9** keys have live `ORCA_CONFIG_PADDING` rows in `crates/slicer-gcode/src/serialize.rs`: `top_solid_infill_flow_ratio`, `print_flow_ratio`, `bottom_solid_infill_flow_ratio`, `first_layer_flow_ratio`, `outer_wall_flow_ratio`, `inner_wall_flow_ratio`, `gap_fill_flow_ratio`, `support_interface_flow_ratio`, and `small_area_infill_flow_compensation`. The e2e canary (`crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`) forbids padding rows from naming any registry-declared key — all 9 twins **must** be deleted in the same change.
4. **Frozen `RegionMapIR` layout (drift S8):** all 17 new keys register in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), never as typed `ResolvedConfig` fields.
5. **Wrong SAFC interpolation formula:** `SmallAreaInfillFlowCompensator` (`OrcaSlicerDocumented/src/libslic3r/GCode/SmallAreaInfillFlowCompensator.cpp`) uses **Fritsch-Carlson monotone cubic Hermite (PCHIP)** via `PchipInterpolatorHelper`, NOT linear interpolation, and validates `eLengths[0] == 0.0`, strictly increasing lengths, strictly increasing factors, and `flowComps.back() == 1.0`.
6. **Overhang annotation predicate gap (late-merge delta t142):** `classic-perimeters` and `arachne-perimeters` only stamp `Point3WithWidth.overhang_quartile` / `overhang_distance_mm` (using `SurfaceClassificationIR.overhang_band_width_mm`) when `overhang_annotations_consumed_or_inactive` (`crates/slicer-sdk/src/config_predicates.rs`) returns `true`. Without updating that predicate to check `set_other_flow_ratios && overhang_flow_ratio != 1.0`, `overhang_flow_ratio` would silently do nothing when overhang fan/speed keys are off.
7. **Quality drift (S2, S5, S6):** collided `DEV-179`/`DEV-180` reservations, missing Rule 8 plan, and false-green `| tail -5` commands.

## Scope

- **In:**
  - Declare **17** keys in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), `omit_from_config_block: false` on every row (preserving `omit_from_config_block_is_marked_on_exactly_the_five_keys`), zero new typed `ResolvedConfig` fields:
    - Unconditional (5): `print_flow_ratio`, `filament_flow_ratio` (`VectorScope::Tool`, `SCOPE_FILAMENT`, `TOOL_CAPABLE_SCOPES`), `top_solid_infill_flow_ratio`, `bottom_solid_infill_flow_ratio`, `brim_flow_ratio` (ticket 166).
    - Master gate (1): `set_other_flow_ratios`.
    - Gated by `set_other_flow_ratios` (9): `outer_wall_flow_ratio`, `inner_wall_flow_ratio`, `overhang_flow_ratio`, `sparse_infill_flow_ratio`, `internal_solid_infill_flow_ratio`, `gap_fill_flow_ratio`, `support_flow_ratio`, `support_interface_flow_ratio`, `first_layer_flow_ratio`.
    - Small-area infill flow compensation (2): `small_area_infill_flow_compensation`, `small_area_infill_flow_compensation_model`.
  - Delete the **9** matching `ORCA_CONFIG_PADDING` rows from `crates/slicer-gcode/src/serialize.rs`.
  - Add typed `FlowRatioConfig` / `SmallAreaInfillFlowCompensator` (PCHIP) in `crates/slicer-gcode/src/flow_ratios.rs` (new focused helper module; include AGPLv3 attribution header per `docs/ORCASLICER_ATTRIBUTION.md`) and wire into `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`), bypassing paths with `entity.path.order_lock.is_some()`.
  - Feed `effective_flow_factor = point.flow_factor * role_flow_mult * safc_mult` into **both** `e_delta` and `DefaultGCodeEmitter::resolve_extrusion_feedrate(..., effective_flow_factor)` (ADR-0072).
  - Apply `first_layer_flow_ratio` (when `set_other_flow_ratios == true`) on `layer.global_layer_index == 0` to all roles except `Brim` and `Skirt`, **including** `ExtrusionRole::WipeTower` (canonical `WipeTower::set_first_layer_flow_ratio` parity; note divergence below regarding tower path spacing until packet 20).
  - Update `overhang_annotations_consumed` (`crates/slicer-sdk/src/config_predicates.rs`) so perimeter modules stamp `overhang_quartile` / `overhang_distance_mm` whenever `set_other_flow_ratios && overhang_flow_ratio != 1.0` (late-merge delta t142; note modules must declare/read only if needed or check via host-forwarded predicate — confirm schema contract in Step 3).
  - Update `docs/config/host-keys.toml`, `host_runtime_keys_match_constants` (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`), `crates/slicer-config/tests/registry_census_tdd.rs`, and regenerate `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
- **Out (Rule 9 deferrals — drafts provided in ticket 215 close record / coordinator reply):**
  - `is_infill_first` (runtime ordering, not emission; remains in `ORCA_CONFIG_PADDING`).
  - `max_travel_detour_distance` and `reduce_crossing_wall` (no avoid-crossing-perimeters planner; remain in `ORCA_CONFIG_PADDING`).
  - `scarf_joint_flow_ratio` (belongs to scarf/slope seam packets 31+32; remains in `ORCA_CONFIG_PADDING`).
  - `internal_bridge_flow` (already live in `modules/core-modules/wave-overhangs/wave-overhangs.toml` — not redeclared here).
  - `WipeTower` internal path-spacing adjustment from `m_first_layer_flow_ratio` (lands with prime-tower body packet `orca-feature-gaps_20_prime-tower-body-parity`).
  - Canonical `GCode::_needSAFC` infill-pattern whitelist (deliberate divergence: PnP selects patterns via claim holders, ADR-0076, so SAFC applies to all `InternalSolidInfill | TopSolidInfill | BottomSolidInfill` segments).

## Depends on

- **Satisfied:** `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` (`status: implemented`), which provides `VectorScope::Tool`, `ConfigScope::Tool(u32)`, and `tool_configs: BTreeMap<u32, ResolvedConfig>` on `DefaultGCodeEmitter`.
- **Hard blockers:** none.

## Design notes

### Per-key parity table (Authoring Rules 1 and 5 — zero declaration-only keys)

All 17 keys are `HOST_RUNTIME_KEYS` rows (`crates/slicer-ir/src/resolved_config.rs`), `omit_from_config_block: false`.

| Key | Type / Default / Bounds (`PrintConfig.cpp`) | Scope / `vector_scope` | Gate in `GCode::_extrude` | Padding twin to delete (`serialize.rs`) |
|---|---|---|---|---|
| `print_flow_ratio` | `float`, `1.0`, `min: 0.01`, `max: 2.0` | `SCOPE_PRINT` / `None` | Unconditional (all roles) | Yes — delete |
| `filament_flow_ratio` | `float` (`coFloats`), `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_FILAMENT` / `Tool` (`TOOL_CAPABLE_SCOPES`) | Unconditional (active tool via `tool_configs`) | No |
| `top_solid_infill_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Unconditional (`TopSolidInfill`) | Yes — delete |
| `bottom_solid_infill_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Unconditional (`BottomSolidInfill`) | Yes — delete |
| `brim_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Unconditional (`Brim`) | No |
| `set_other_flow_ratios` | `bool`, `false` | `SCOPE_PRINT` / `None` | Master gate for 9 keys below | No |
| `outer_wall_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Gated (`OuterWall`, unmarked by overhang) | Yes — delete |
| `inner_wall_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Gated (`InnerWall`, `ThinWall`) | Yes — delete |
| `overhang_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Gated (point-level `overhang_quartile.is_some()` on wall) | No |
| `sparse_infill_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Gated (`SparseInfill`) | No |
| `internal_solid_infill_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Gated (`InternalSolidInfill`) | No |
| `gap_fill_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Gated (`GapFill`) | Yes — delete |
| `support_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Gated (`SupportMaterial`) | No |
| `support_interface_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Gated (`SupportInterface`, `SupportBaseInterface`) | Yes — delete |
| `first_layer_flow_ratio` | `float`, `1.0`, `min: 0.0`, `max: 2.0` | `SCOPE_PRINT` / `None` | Gated (`global_layer_index == 0`, excludes `Brim` & `Skirt`; includes `WipeTower`) | Yes — delete |
| `small_area_infill_flow_compensation` | `bool`, `false` | `SCOPE_PRINT` / `None` | Enables SAFC per segment on solid roles | Yes — delete |
| `small_area_infill_flow_compensation_model` | `string` (`coStrings` joined by `\n`), canonical 10-pair default | `SCOPE_PRINT` / `None` | Parsed into PCHIP interpolator when bool is `true` | No |

Canonical 10-pair default for `small_area_infill_flow_compensation_model` (`PrintConfig.cpp::PrintConfigDef::init_fff_params`):
`0,0\n0.2,0.4444\n0.4,0.6145\n0.6,0.7059\n0.8,0.7619\n1.5,0.8571\n2,0.8889\n3,0.9231\n5,0.9520\n10,1`

### Exact canonical arithmetic (`GCode.cpp::_extrude` & `SmallAreaInfillFlowCompensator.cpp`)

1. **No double-counting `filament_flow_ratio`:** canonical multiplies `_mm3_per_mm *= filament_flow_ratio` and then divides `e_per_mm /= filament_flow_ratio` because `m_writer.filament()->e_per_mm3()` already contains `filament_flow_ratio / area`. In this port, `filament_area = PI * (diameter / 2)^2` does **not** include `filament_flow_ratio`, so the exact equivalent is multiplying `point.flow_factor` by `filament_flow_ratio` **once**:
   ```text
   role_mult = print_flow_ratio * active_tool_filament_flow_ratio * unconditional_role_ratio * gated_role_ratio * first_layer_mult
   safc_mult = if safc_active && is_safc_role(role) { pchip.flow_comp_model(seg_len_mm) } else { 1.0 }
   effective_flow_factor = point.flow_factor * role_mult * safc_mult
   e_delta = distance * point.width * height_delta * effective_flow_factor / filament_area
   ```
   (Computed in `f64` where `resolve_extrusion_feedrate` takes `f32` — cast `effective_flow_factor as f32` cleanly after checking finiteness.)
2. **Role precedence and `overhang_flow_ratio` (t142):**
   - `unconditional_role_ratio`: `TopSolidInfill` → `top_solid_infill_flow_ratio`, `BottomSolidInfill` → `bottom_solid_infill_flow_ratio`, `Brim` → `brim_flow_ratio`, else `1.0`.
   - `gated_role_ratio` (only when `set_other_flow_ratios == true`, else `1.0`):
     - If `is_overhang_point` (`point.overhang_quartile.is_some()` on `OuterWall | InnerWall | ThinWall`, stamped against `SurfaceClassificationIR.overhang_band_width_mm`): `overhang_flow_ratio` (takes precedence over `outer_wall_flow_ratio` / `inner_wall_flow_ratio`, matching canonical `erOverhangPerimeter`!).
     - Else `OuterWall` → `outer_wall_flow_ratio`, `InnerWall | ThinWall` → `inner_wall_flow_ratio`, `SparseInfill` → `sparse_infill_flow_ratio`, `InternalSolidInfill` → `internal_solid_infill_flow_ratio`, `GapFill` → `gap_fill_flow_ratio`, `SupportMaterial` → `support_flow_ratio`, `SupportInterface | SupportBaseInterface` → `support_interface_flow_ratio`, else `1.0`.
   - `first_layer_mult`: `if set_other_flow_ratios && layer.global_layer_index == 0 && !matches!(role, ExtrusionRole::Brim | ExtrusionRole::Skirt) { first_layer_flow_ratio } else { 1.0 }`. Note: `TopSolidInfill` / `BottomSolidInfill` on layer 0 receive **both** their unconditional ratio and `first_layer_flow_ratio` (matches `GCode.cpp::_extrude`). `WipeTower` on layer 0 receives `first_layer_flow_ratio` (matches `Print.cpp` → `WipeTower::set_first_layer_flow_ratio`).
3. **ADR-0072 feedrate coupling:**
   - Pass `effective_flow_factor` into `DefaultGCodeEmitter::resolve_extrusion_feedrate` (`crates/slicer-gcode/src/emit.rs`). When a role speed is `0.0` (volumetric AUTO), `mm3_per_mm = width * height_delta * effective_flow_factor`, so halving flow doubles the automatic speed (matching canonical `GCode::_extrude`), capped/checked identically by ADR-0072's existing finite-positive guards.
4. **SAFC PCHIP (`SmallAreaInfillFlowCompensator.cpp`):**
   - Parse lines (trimmed, ignore empty lines, strip trailing `;`), split on `,` → `(length_mm, factor)`.
   - Validation (fail-closed `GCodeEmitError::Config`): first length `== 0.0` (within `nextafter` / `1e-12`), subsequent lengths strictly increasing, factors strictly increasing, last factor `== 1.0`, malformed numbers rejected.
   - `flow_comp_model(len)`: return `1.0` if `len == 0.0 || len > max_length`, else evaluate Fritsch-Carlson monotone cubic Hermite (PCHIP) spline.
   - Eligible roles: `InternalSolidInfill | TopSolidInfill | BottomSolidInfill`.
5. **Bypass on locked paths:** when `entity.path.order_lock.is_some()`, both `role_mult` and `safc_mult` are `1.0` (producer-guaranteed footprint).
6. **`overhang_flow_ratio` with `overhang_annotations_consumed` (t142):** `modules/core-modules/classic-perimeters` and `modules/core-modules/arachne-perimeters` currently call `slicer_sdk::config_predicates::overhang_annotations_consumed_or_inactive(_config)` (`crates/slicer-sdk/src/config_predicates.rs`). When `set_other_flow_ratios && overhang_flow_ratio != 1.0`, `overhang_annotations_consumed` must return `true` so `point.overhang_quartile` / `point.overhang_distance_mm` are populated even when fan/speed overhang keys are disabled. (Verify whether perimeter modules' `ConfigView` whitelist already sees host keys or whether the host exposes the flag via `overhang_annotations_consumed`.)

## Acceptance criteria

- **AC-1. Default identity & padding disjointness:** with default config (all ratios `1.0`, `set_other_flow_ratios = false`, `small_area_infill_flow_compensation = false`), every emitted `E` and `F` on a mixed-role fixture is byte-identical to pre-packet output; the e2e padding canary (`crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`) passes with all 9 deleted padding twins removed and `CONFIG_BLOCK_ACCEPTED_TARGET` still cleared.
- **AC-2. Unconditional ratios & per-filament `filament_flow_ratio`:**
  - `print_flow_ratio = 0.5` scales every unlocked role's `E` by `0.5` regardless of `set_other_flow_ratios`.
  - `tool_config:0:filament_flow_ratio = 1.0`, `tool_config:1:filament_flow_ratio = 0.8` scales tool-1 moves by `0.8` and leaves tool-0 moves at `1.0` (ADR-0075 array ingestion `["1.0", "0.8"]` also works).
  - `top_solid_infill_flow_ratio = 0.5`, `bottom_solid_infill_flow_ratio = 0.5`, and `brim_flow_ratio = 0.5` scale only `TopSolidInfill`, `BottomSolidInfill`, and `Brim` respectively even when `set_other_flow_ratios = false`.
- **AC-3. `set_other_flow_ratios` master gate & all 9 gated keys:** with `set_other_flow_ratios = false`, setting any gated ratio to `0.5` leaves `E` unchanged. With `set_other_flow_ratios = true`, each ratio (`outer_wall`, `inner_wall`, `overhang`, `sparse_infill`, `internal_solid_infill`, `gap_fill`, `support`, `support_interface`) scales **only** its matching role by `0.5`.
- **AC-4. First-layer modifier, exclusions, and `WipeTower`:** with `set_other_flow_ratios = true` and `first_layer_flow_ratio = 0.5`, layer-0 `OuterWall`, `BottomSolidInfill` (compounded with `bottom_solid_infill_flow_ratio`), and `WipeTower` emit scaled `E`, while layer-0 `Brim`, layer-0 `Skirt`, and layer-1 `OuterWall` emit unscaled `E`.
- **AC-5. Overhang-point selection (t142):** with `set_other_flow_ratios = true`, `overhang_flow_ratio = 0.5`, and `outer_wall_flow_ratio = 1.0` (and fan/speed overhang keys off), wall vertices carrying `overhang_quartile: Some(_)` (populated from `overhang_band_width_mm`) emit at `0.5` while unmarked wall vertices on the same entity emit at `1.0`.
- **AC-6. ADR-0072 `flow_factor` coupling:** given a role speed of `0.0` (volumetric AUTO), `filament_max_volumetric_speed = 12.0`, `width = 0.4`, `height = 0.25` (`base mm3_per_mm = 0.1`), and `print_flow_ratio = 0.5`, the emitted `F` equals `12.0 / 0.05 * 60.0 = 14400.0` (double the `7200.0` default), proving the ratio feeds `resolve_extrusion_feedrate`.
- **AC-7. Small-area infill flow compensation (PCHIP):** with `small_area_infill_flow_compensation = true` and the canonical 10-pair default model, short `InternalSolidInfill` / `TopSolidInfill` / `BottomSolidInfill` segments (e.g., `len = 0.5 mm`, `len = 2.0 mm`, `len = 10.0 mm`, `len = 12.0 mm`) emit `E` matching hand-computed Fritsch-Carlson PCHIP factors (`len = 2.0` → exact knot `0.8889`, `len >= 10.0` → `1.0`, `len = 0.5` strictly between `0.6145` and `0.7059` matching PCHIP, not linear). Non-solid roles are unchanged.
- **AC-N1. Negative control — bounds & malformed SAFC rejection:** `print_flow_ratio = 0.0` (below `0.01`), any ratio `-0.1` or `2.1`, `set_other_flow_ratios = "yes"`, and malformed SAFC models (first length `!= 0`, non-increasing lengths, non-increasing factors, final factor `!= 1.0`, non-numeric line) each fail loudly with an error naming the key.
- **AC-N2. Negative control — `order_lock` bypass:** an entity with `order_lock: Some(1)` emits unscaled `E` and `F` even with all ratios at `0.5`, `set_other_flow_ratios = true`, and SAFC enabled, while adjacent unlocked entities of the same role scale.

## Verification

- `cargo test -p slicer-gcode --test flow_ratio_emission_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test e2e wedge_per_region_config_delivery_structural_canary 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-gcode --lib serialize 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-sdk --lib config_predicates 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-config --test registry_census_tdd 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo test -p slicer-ir --lib omit_from_config_block_is_marked_on_exactly_the_five_keys 2>&1 | Tee-Object -FilePath target/test-output.log; rg 'test result: ok\. [1-9]' target/test-output.log`
- `cargo xtask gen-config-docs --check && cargo xtask check-literals && cargo xtask check-test-quality && cargo xtask check-fmt`
- `cargo clippy --workspace --all-targets -- -D warnings`
- Closure gate: `cargo xtask build-guests --check` (exit 0) and `cargo xtask test --summary --workspace` (delegated, returning `FACT pass/fail`).

## Rule 8 live differential plan (executed at `/swarm` closure)

Using installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` and `target/orca-vendor` presets, slice synthetic models (20 mm box with walls/infill/top/bottom/brim, plus a small-island solid infill piece and an overhang ramp) on:

1. Default (`set_other_flow_ratios=0`, all ratios `1.0`, `small_area_infill_flow_compensation=0`) — confirm baseline `E` and `F`.
2. `print_flow_ratio=0.8` + `filament_flow_ratio=0.9` — confirm net `0.72` ratio across all roles.
3. `set_other_flow_ratios=0` + `outer_wall_flow_ratio=0.5` + `top_solid_infill_flow_ratio=0.5` + `brim_flow_ratio=0.5` — confirm outer wall stays `1.0`, top solid & brim scale to `0.5`.
4. `set_other_flow_ratios=1` + `first_layer_flow_ratio=0.5` + `bottom_solid_infill_flow_ratio=0.8` — confirm layer-0 bottom solid is `0.4`, layer-0 brim/skirt stay `1.0`, layer-1 outer wall stays `1.0`.
5. `set_other_flow_ratios=1` + `overhang_flow_ratio=0.5` on overhang ramp — confirm overhang wall segments scale to `0.5`.
6. `small_area_infill_flow_compensation=1` on small-island solid infill — confirm short segment `E` matches PCHIP curve and long segment (`>= 10 mm`) is `1.0`.
7. Volumetric AUTO role speed (`0`) with `print_flow_ratio=0.5` — confirm `F` doubles within rounding tolerance.

Record exact CLI command, installed version, oracle commit, and per-case `E`/`F` table in the closure record. Do **not** commit Orca output or goldens.

## Doc impact

- `docs/config/host-keys.toml` — `[host_runtime]` rows for all 17 keys.
- `docs/15_config_keys_reference.md` — regenerated via `cargo xtask gen-config-docs`.
- `docs/DEVIATION_LOG.md` — record divergences (omitted SAFC pattern gate under ADR-0076, `WipeTower` path-spacing deferred to packet 20) using a re-derived `DEV-###` ID.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` & `05-asset-packet-list.md` — update P54/P55/`brim_flow_ratio` rows at closure.

## Implementation closure record (2026-12-28)

Implemented on branch `pkt/33-flow-ratio`.

### Files changed

- `crates/slicer-ir/src/resolved_config.rs`: added `DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL` and the 17 `HOST_RUNTIME_KEYS` rows (`print_flow_ratio`, `filament_flow_ratio`, `top_solid_infill_flow_ratio`, `bottom_solid_infill_flow_ratio`, `brim_flow_ratio`, `set_other_flow_ratios`, `outer_wall_flow_ratio`, `inner_wall_flow_ratio`, `overhang_flow_ratio`, `sparse_infill_flow_ratio`, `internal_solid_infill_flow_ratio`, `gap_fill_flow_ratio`, `support_flow_ratio`, `support_interface_flow_ratio`, `first_layer_flow_ratio`, `small_area_infill_flow_compensation`, `small_area_infill_flow_compensation_model`), all `omit_from_config_block: false`; `filament_flow_ratio` carries `SCOPE_FILAMENT` / `TOOL_CAPABLE_SCOPES` / `VectorScope::Tool`, the other 16 `SCOPE_PRINT` / `WHOLE_PRINT_ONLY_SCOPES` / `VectorScope::None`; added the 16 print keys to the `WHOLE_PRINT_ONLY_HOST_KEYS` test roster and `filament_flow_ratio` to `TOOL_CAPABLE_HOST_KEYS`.
- `crates/slicer-gcode/src/compat/orca.rs`: deleted all 9 `ORCA_CONFIG_PADDING` twins (`top_solid_infill_flow_ratio`, `print_flow_ratio`, `bottom_solid_infill_flow_ratio`, `first_layer_flow_ratio`, `outer_wall_flow_ratio`, `inner_wall_flow_ratio`, `gap_fill_flow_ratio`, `support_interface_flow_ratio`, `small_area_infill_flow_compensation`); left `is_infill_first`, `max_travel_detour_distance`, `reduce_crossing_wall`, and `scarf_joint_flow_ratio` untouched.
- `crates/slicer-gcode/src/flow_ratios.rs` (new, AGPLv3 porting header): `FlowRatioConfig::from_resolved_config`, `filament_flow_ratio_for_tool`, `role_flow_multiplier` (print × filament × unconditional role × gated role × first-layer, overhang-marked wall precedence), `safc_multiplier` / `effective_flow_factor`, and `SmallAreaInfillFlowCompensator` with strict model validation and Fritsch-Carlson PCHIP interpolation (`PchipInterpolatorHelper` port).
- `crates/slicer-gcode/src/lib.rs`: declared `pub mod flow_ratios`.
- `crates/slicer-gcode/src/emit.rs`: `DefaultGCodeEmitter::emit_instance` parses `FlowRatioConfig` once per instance, caches per-tool `filament_flow_ratio`, computes `effective_flow_factor = point.flow_factor * role_mult * safc_mult` for unlocked paths (locked `order_lock.is_some()` paths bypass all scaling), and feeds it into both `e_delta` and `resolve_extrusion_feedrate` (ADR-0072).
- `crates/slicer-sdk/src/config_predicates.rs`: `overhang_annotations_consumed` returns `true` when `set_other_flow_ratios && overhang_flow_ratio != 1.0` (lenient reads for legacy/partial views), plus unit coverage `overhang_flow_ratio_activates_annotations_when_speed_is_off`.
- `modules/core-modules/classic-perimeters/classic-perimeters.toml` and `modules/core-modules/arachne-perimeters/arachne-perimeters.toml`: declared `set_other_flow_ratios` (bool) and `overhang_flow_ratio` (float) without defaults (host rows own the defaults) so the producer `ConfigView` sees the host keys; `denied_scopes` authored to the whole-print-only policy.
- Config/docs locks: `docs/config/host-keys.toml` (17 `[host_runtime]` rows), `docs/15_config_keys_reference.md` regenerated via `cargo xtask gen-config-docs`, `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` (mirrors all 17 rows), `crates/slicer-config/tests/registry_census_tdd.rs` (101 runtime rows + 17-row assertions + ordered key list), `crates/slicer-config/tests/scope_eligibility_tdd.rs` (AC-1 host rosters updated).
- Tests: `crates/slicer-gcode/tests/flow_ratio_emission_tdd.rs` (new, 11 tests covering AC-1..AC-7 and AC-N1/AC-N2), `crates/slicer-config/tests/flow_ratio_registry_tdd.rs` (new, ADR-0075 array explosion, explicit `tool_config:1` precedence, defaults, resolution bounds).
- Test edit required by the task's padding deletion: `crates/slicer-gcode/src/serialize.rs` `padding_break_counts_accepted_pairs_not_emitted_lines` `.take(40)` → `.take(46)` so the remaining 42 padding rows still reach `CONFIG_BLOCK_ACCEPTED_TARGET` (96) after nine twins became live registry keys; the test's contract (accepted-pair break, not emitted-line break) is unchanged.
- Docs: `docs/DEVIATION_LOG.md` appended `DEV-226` (SAFC pattern-whitelist omission under ADR-0076) and `DEV-227` (WipeTower path-spacing adjustment deferred to packet 20); `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `05-asset-packet-list.md` flow-ratio rows annotated implemented/superseded.

### Deviations from the authored plan

- **SAFC pattern whitelist (DEV-226):** canonical `GCode::_needSAFC` limits SAFC to the four rectilinear/monotonic patterns; PnP selects fill patterns through claim holders (ADR-0076), so SAFC applies to every `InternalSolidInfill` / `TopSolidInfill` / `BottomSolidInfill` segment. With the whitelisted patterns used in Rule 8 D6 the live differential matched the PCHIP curve in both engines.
- **WipeTower path spacing (DEV-227):** `first_layer_flow_ratio` scales WipeTower `E`/`F` on layer 0 through the shared flow chain; the canonical `WipeTower::set_first_layer_flow_ratio` internal spacing adjustment is deferred to packet 20.
- **No workspace test run:** per the implementation brief, `cargo test --workspace` / `cargo xtask test --summary --workspace` was not invoked; all packet-targeted tests and required gates below were run instead.

### Verification results (closing tree)

- `cargo xtask gen-config-docs` and `cargo xtask gen-config-docs --check` — exit 0 (`552 module keys, 119 host keys, 32 Orca deviation(s)`).
- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — exit 0.
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 242 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`84 package(s) clean`).
- `cargo test -p slicer-gcode --test flow_ratio_emission_tdd` — 11 passed, 0 failed.
- `cargo test -p slicer-config --test flow_ratio_registry_tdd` — 3 passed, 0 failed.
- `cargo test -p slicer-gcode --lib flow_ratios` — 7 passed, 0 failed.
- `cargo test -p slicer-gcode --lib serialize` — 25 passed, 0 failed.
- `cargo test -p slicer-sdk --lib config_predicates` — 9 passed, 0 failed.
- `cargo test -p slicer-runtime --test unit host_runtime_keys_match_constants` — 1 passed, 0 failed.
- `cargo test -p slicer-config --test registry_census_tdd` — 8 passed, 0 failed.
- `cargo test -p slicer-ir --lib omit_from_config_block` — 1 passed, 0 failed (`omit_from_config_block_is_marked_on_the_declared_host_only_keys`; the packet's legacy test name `..._five_keys` does not exist in the tree).
- `cargo test -p slicer-config --test scope_eligibility_tdd` — 9 passed, 0 failed.
- `cargo test -p slicer-runtime --test e2e wedge_per_region_config_delivery_structural_canary` — 1 passed, 0 failed.

### Rule 8 live differential

- OrcaSlicer: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, artifact header `; generated by OrcaSlicer 2.5.1`.
- Oracle commit: `3e1daccd7c567a0a3d2b5721841d30845f21307e`.
- Models: generated synthetically by `target/scratch/orca-diff-33/run_diff33.py` — `cube20.stl` (20×20×10 mm box, walls/infill/top/bottom layers), `island5.stl` (5×5×2 mm small island), `ramp.stl` (5 mm-tall wedge expanding 25 mm across X in 0.2 mm layers, steep overhanging slope). Driver/evidence: `target/scratch/orca-diff-33/run_diff33.py`, `target/scratch/orca-diff-33/results.json`, per-case `out/orca_<tag>/plate_1.gcode` and `out/port_<tag>/out.gcode`.
- Orca command shape: `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<filament>" --arrange 0 --outputdir <dir> --export-3mf <tag>.3mf --line-width 0.42 --outer-wall-line-width 0.42 --inner-wall-line-width 0.45 --initial-layer-line-width 0.5 --brim-type outer_only --brim-width 5 --skirt-loops 1 --skirt-distance 3 --wall-loops 2 --sparse-infill-density 15% --top-surface-pattern monotonicline --internal-solid-infill-pattern monotonic --bottom-surface-pattern monotonic --outer-wall-speed 60 --inner-wall-speed 60 --sparse-infill-speed 100 --internal-solid-infill-speed 100 --top-surface-speed 100 --initial-layer-speed 30 --initial-layer-infill-speed 60 --skirt-speed 50 --gap-infill-speed 30 --travel-speed 120 --filament-max-volumetric-speed 21 --filament-flow-ratio 1 [case overrides] <model>`, with `<machine>` = `target\orca-vendor\BBL\machine\Bambu Lab X1 Carbon 0.4 nozzle.json`, `<process>` = `target\orca-vendor\BBL\process\0.20mm Standard @BBL X1C.json`, `<filament>` = `target\orca-vendor\BBL\filament\Bambu PLA Basic @BBL X1C.json`.
- Port command shape: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <per-case JSON> --output <out.gcode> --no-progress-events`; base JSON mirrors the same layer heights, widths, wall loops, density, brim/skirt and speeds (`bottom_surface_speed = 60` matches Orca's `initial_layer_infill_speed` role selection; `filament_max_volumetric_speed = 21`, `filament_flow_ratio = 1`).
- Measurement: per-segment `E` deltas summed per `; FEATURE:`/`;TYPE:` role and layer from the G-code `G1` stream; `F` from the modal/current feedrate word. Baseline D1 totals (OrcaSlicer 2.5.1 vs port, E mm / F mm·min⁻¹): Outer wall 123.18394 / 137.26416; Inner wall 124.29607 / 140.93552; Top surface 31.12459 / 28.23639; Bottom surface 26.84043 / 27.26962; Internal solid infill 143.00654 / 84.09097; Sparse infill 221.85721 / 208.91397; Brim 36.05401 / 39.54358; Skirt 4.92084 / 4.03216; explicit-speed F values match per role where both engines use the same configured speed (`Top surface`, `Bottom surface`, `Internal solid infill`, `Sparse infill` = F6000; skirt = F3000; brim = F1800 on Orca vs F3000 on port because the port emits brim at skirt speed — existing role-speed mapping, not a flow-ratio change). Absolute E differs between engines because layer/role geometry and brim/wall counts differ; every flow-ratio check is compared within each engine against its own D1 baseline and both agree.

| Case | Model / overrides | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| D1 default | `cube20.stl`; `set_other_flow_ratios=0`, all ratios 1, SAFC 0 | baseline per-role E above; explicit F per role (Outer 1800–3600, Inner 1800–3600, Top 6000, Bottom 3600, Internal solid 6000, Sparse 6000, Skirt 3000, Brim 1800) | baseline per-role E above; F (Outer/Inner 3600, Top 6000, Bottom 3600, Internal solid 6000, Sparse 5004.1572, Skirt 3000, Brim 3000) | Baseline recorded; no flow-ratio scaling |
| D2 net ratio | `cube20.stl`; `print_flow_ratio=0.8`, `filament_flow_ratio=0.9` | Outer wall 0.72, Inner wall 0.72, Top surface 0.72, Bottom surface 0.72, Internal solid infill 0.72, Sparse infill 0.71999, Brim 0.72, Skirt 0.72 (Custom start-macro role excluded) | Outer wall 0.72001, Inner wall 0.72, Top surface 0.72004, Bottom surface 0.71999, Internal solid infill 0.71999, Sparse infill 0.72, Brim 0.72, Skirt 0.71996 | Match: net 0.72 on every unlocked role in both |
| D3 unconditional vs gated | `cube20.stl`; `set_other_flow_ratios=0`, `outer_wall_flow_ratio=0.5`, `top_solid_infill_flow_ratio=0.5`, `brim_flow_ratio=0.5` | Outer wall 1.0, Inner wall 1.0, Top surface 0.5, Bottom surface 1.0, Internal solid infill 1.0, Sparse infill 1.0, Brim 0.5, Skirt 1.0 | Outer wall 1.0, Inner wall 1.0, Top surface 0.50006, Bottom surface 1.0, Internal solid infill 1.0, Sparse infill 1.0, Brim 0.5, Skirt 1.0 | Match: gate off leaves Outer wall 1.0; Top surface and Brim scale 0.5 |
| D4 first layer + bottom ratio | `cube20.stl`; `set_other_flow_ratios=1`, `first_layer_flow_ratio=0.5`, `bottom_solid_infill_flow_ratio=0.8` | L0: Bottom surface 0.39999, Outer wall 0.5, Inner wall 0.5, Brim 1.0, Skirt 1.0; L1: Outer wall 1.0, Inner wall 1.0, Internal solid infill 1.0 | L0: Bottom surface 0.4, Outer wall 0.49999, Inner wall 0.5, Brim 1.0, Skirt 1.0; L1: Outer wall 1.00001, Inner wall 1.0, Internal solid infill 1.0 | Match: L0 bottom solid 0.4, L0 brim/skirt 1.0, L1 outer wall 1.0 |
| D5 overhang flow | `ramp.stl`; `set_other_flow_ratios=1`, `overhang_flow_ratio=0.5` | 141/141 Overhang wall segments ratio 0.5, 337 wall segments ratio 1.0; wall E 80.28207 → 73.36861 | 96/200 wall segments ratio 0.5, 104 ratio 1.0; wall E 93.75034 → 70.8775 | Match on overhang segments scaling 0.5 and unmarked walls staying 1.0; Orca splits external overhangs into the `Overhang wall` role, port marks overhang vertices via `overhang_quartile` |
| D6 SAFC | `island5.stl` and `cube20.stl`; `small_area_infill_flow_compensation=1` | island 155 solid segments: ratio range 0.65720–0.96063, max abs error vs PCHIP 0.00042; cube 566 short segments max abs error 0.00291, 286 long (≥10 mm) segments ratio 1.0 | island 71 solid segments: ratio range 0.71383–0.94580, max abs error vs PCHIP 0.00048; cube 316 short segments max abs error 0.00237, 183 long segments ratio 0.99999–1.0 | Match: short solid segments follow PCHIP (not linear), long segments stay 1.0; no non-solid roles changed |
| D7 AUTO speed | `cube20.stl`; role speed 0 + `print_flow_ratio=0.5` | Orca 2.5.1 rejects role speed 0 on every supported surface: CLI `outer_wall_speed: 60,0 not in range [1, 3.40282e+38]`; preset/3MF `outer_wall_speed: 0,0 not in range [1, 3.40282e+38]`. Legal explicit-speed control (`outer_wall_speed=60`): F 3600 → 3600 (ratio 1.0) with `print_flow_ratio=0.5` | `outer_wall_speed=0` + `filament_max_volumetric_speed=21`: layer≥1 Outer wall F 15000.001 → 30000.002 (ratio 2.0) with `print_flow_ratio=0.5` | Port F doubles exactly (rounded 3 decimals) on the AUTO path; Orca live AUTO arm is unreachable through 2.5.1's config range validation `[1, max]` on role speed keys, while its explicit-speed control confirms the flow ratio does not alter explicit F; the AUTO coupling is pinned by AC-6 (`F 7200 → 14400`) |

Live-differential observations and divergences (beyond DEV-226/DEV-227):

- The installed OrcaSlicer 2.5.1 validates every role speed key at `min = 1` (`PrintConfig.cpp` `init_fff_params`), rejecting the spec's `0` volumetric-AUTO input on CLI, preset JSON, and 3MF `project_settings.config` paths; the port accepts `0` per ADR-0072 and the live port run confirms `F` doubles with `print_flow_ratio = 0.5`.
- Orca splits external overhang walls into the `Overhang wall` role (`erOverhangPerimeter`), while the port keeps `Outer wall`/`Inner wall` roles and selects overhang flow per vertex via `Point3WithWidth.overhang_quartile`; both scale the overhang portions by 0.5 in D5 (port also applies `overhang_flow_ratio` to marked inner-wall vertices per the packet's point-level wall scope).
- Absolute E totals differ between engines on the same synthetic models because wall/brim/skirt geometry, role grouping and infill generation differ; every flow-ratio, first-layer, overhang, SAFC and F check was evaluated within each engine against the matching baseline and matched across the two engines.

### Rule 9 deferral drafts (unnumbered — orchestrator assigns IDs)

1. `is_infill_first` — runtime ordering, not emission; remains in `ORCA_CONFIG_PADDING`.
2. `max_travel_detour_distance` and `reduce_crossing_wall` — no avoid-crossing-perimeters planner; remain in `ORCA_CONFIG_PADDING`.
3. `scarf_joint_flow_ratio` — belongs to scarf/slope seam packets 31+32; remains in `ORCA_CONFIG_PADDING`.
4. `internal_bridge_flow` — already live in `modules/core-modules/wave-overhangs/wave-overhangs.toml`; not redeclared here.
5. `WipeTower` internal path-spacing adjustment from `m_first_layer_flow_ratio` — deferred to prime-tower body packet `orca-feature-gaps_20_prime-tower-body-parity` (recorded `DEV-227`).
6. Canonical `GCode::_needSAFC` infill-pattern whitelist — deliberate divergence: PnP selects patterns via claim holders (ADR-0076), so SAFC applies to all `InternalSolidInfill | TopSolidInfill | BottomSolidInfill` segments (recorded `DEV-226`).
