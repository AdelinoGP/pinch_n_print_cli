---
packet: orca-feature-gaps_33_walls-flow-ratios-emitter
status: draft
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
