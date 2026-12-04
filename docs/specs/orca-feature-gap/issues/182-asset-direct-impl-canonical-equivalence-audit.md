# Ticket #182 Asset — Direct-Implementation Canonical-Equivalence Audit & Rule-8 Differential Plan

- **Parent ticket:** [`182-audit-direct-implemented-tickets-for-canonical-equivalence.md`](./182-audit-direct-implemented-tickets-for-canonical-equivalence.md)
- **Audit mode:** Option A split (in-workspace static/code audit + Rule-8 differential test harness authored here; verbatim `OrcaSlicerDocumented` `3e1daccd` oracle verification and live `orca-slicer.exe` vs `pnp_cli` execution run in the coordinator session)
- **Date:** 2026-12-04
- **Audit scope:** All resolved/closed direct-implementation tickets under `docs/specs/orca-feature-gap/issues/` plus cross-cutting item **X2 (`infill_shift_step`)** routed from [`160-graduate-phase2-sota-packet-reauthoring-batches.md`](./160-graduate-phase2-sota-packet-reauthoring-batches.md).

---

## 1. Executive Summary & Roster Reconciliation

### Roster totals
- **Mechanical scan baseline** (`target/tmp/oracle-extracts/182_direct_roster.md`): **65** candidate resolved files.
  - **35** confirmed true direct-implementation tickets.
  - **30** excluded (pure renames, packet authoring/implementation, already-live no-code closures, triage/audit/ruling-only, or dissolved/re-filed/out-of-scope with no code changes — full accounting in §3).
- **Recovered via `map.md` cross-check** (missed by mechanical `Status: resolved` / phrasing filter): **5** additional direct-implementation tickets:
  - **`#40`** (`grab_length` — header uses `Status: closed`)
  - **`#42`** (`enable_pressure_advance`, `pressure_advance` — header uses `Status: closed`)
  - **`#108`** (`wipe_tower_max_purge_speed` — cap & bounds)
  - **`#115`** (`support_sharp_tails` retired, `SHARP_TAIL_OBJECT_BOTTOM_EXCEPTION = true` frozen)
  - **`#127`** (`gyroid-infill` per-role density/width/thick-bridges)
- **Routed cross-cutting item:** **X2 (`infill_shift_step`)** on `rectilinear-infill` (routed from `#160`).
- **Total audited roster:** **41 items** (40 direct-implementation tickets + X2 `infill_shift_step`).

### Risk-tier breakdown
| Risk Class | Count | Rule-8 Re-Verification Disposition |
| --- | ---: | --- |
| **High** (`formula / threshold / unit / enum / geometry`) | **16** | **15** selected for Top-Tier Rule-8 live differential (**T1–T10**, including X2); **1** (`#150`) not re-verified now (requires painted MMU 3MF) |
| **Medium** (`conditional gate / template / ordering`) | **11** | **3** cheapest & highest-signal (`#91`, `#26`, `#50`) included in **T10**; **8** deferred with concrete reasons (§5) |
| **Low** (`pure plumbing / bounds / deletion / already Rule-8 verified`) | **14** | **0** re-verified now (`#161` and `#179` already have Rule-8 closure evidence; remainder are pure defaults/bounds/deletions — §5) |
| **Total** | **41** | **18 items** grouped into **10 Top-Tier Rule-8 differential targets (T1–T10)**; **23 items** in documented remainder |

### Code-level bugs & confirmed/high-confidence divergences already proven in-tree
Before running a single live binary, verbatim inspection of the Rust implementation exposed **8 concrete in-tree defects** ready for Rule-8 live confirmation and Rule-9 ticket filing:

1. **X2 (`infill_shift_step`, `rectilinear-infill`) — CONFIRMED CODE-LEVEL DIVERGENCE:** Manifest default is `0.0` (canonical `0.4`), and `RectilinearInfill::run_infill` (`modules/core-modules/rectilinear-infill/src/lib.rs`) applies alternating `±infill_shift_step` X-shifts to **plain rectilinear `SparseInfill` AND `TopSolidInfill` / `BottomSolidInfill` / `InternalSolidInfill`**. Canonical `Layer::make_fills` (`Fill.cpp`) applies `infill_shift_step` only to CrossZag / LockedZag sparse infill.
2. **`#36` (`support_line_width`) — CONFIRMED IN-TREE PRODUCTION BYPASS BUG:** `ExpansionResolver::expand_key` and `expand_automatic_values` (`crates/slicer-config/src/lib.rs`) intercept `support_line_width == 0` and overwrite it directly with `nozzle_diameter` (shadowing both `ResolvedConfig.support_line_width` and `extensions["support_line_width"]`). Consequently, ticket `#36`'s canonical `0 → line_width → nozzle_diameter` fallback chain in `resolve_support_line_width_mm` (`crates/slicer-ir/src/resolved_config.rs`), `TraditionalSupport::from_config` (`modules/core-modules/traditional-support/src/lib.rs`), and `TreeSupport::from_config` (`modules/core-modules/tree-support/src/lib.rs`) is **unreachable in production** whenever `line_width != nozzle_diameter` (including Orca's standard `0.42 mm` default!).
3. **`#128` (`wipe_speed` & `initial_layer_travel_speed` percent spellings) — CONFIRMED IN-TREE COERCION BUG:** `HostChannels::from_live` (`crates/slicer-config/src/lib.rs`) registers both keys with `field_type == "float"` (from `SpeedField::Float::wire_type()` in `crates/slicer-ir/src/feedrate.rs`, with `SPEED_META` `None`). During ingestion, `coerce_value` (`crates/slicer-config/src/ingestion.rs`, `"float"` arm) calls `parse_finite_float`, which strips trailing `%` and returns `ConfigValue::Float(50.0)`, **destroying `is_percent`**. `FeedrateConfig::from_raw_config`'s `if value.is_percent` branch is therefore dead code on the production path: `"wipe_speed": "50%"` with `travel_speed = 200` emits `50 mm/s` instead of `100 mm/s`. (Additionally, `initial_layer_travel_speed` has zero consumers in `crates/slicer-gcode/src/emit.rs`, tracked by `#208`/`#219`.)
4. **`#34` (`wave-overhangs` zero-width bridges) — CONFIRMED IN-TREE GEOMETRY/EXTRUSION BUG:** `WaveOverhangs::run_infill` (`modules/core-modules/wave-overhangs/src/lib.rs`) constructs `width_ctx` with hardcoded `line_width: 0.0`. Under the manifest default `bridge_line_width = 0.0`, `resolve_role_width(BridgeInfill, ...)` returns `0.0`, `line_width_to_spacing(0.0, layer_h)` fails to `0.0`, causing external rectilinear fallback (when `thick_bridges = false`, the default) to emit **zero scan lines** and internal bridge paths to stamp `width: 0.0` (yielding `E0` in `emit.rs`).
5. **`#34` (`rectilinear-infill` hardcoded nozzle) — CONFIRMED IN-TREE UNIT BUG:** `RectilinearInfill::from_config` (`modules/core-modules/rectilinear-infill/src/lib.rs`) hardcodes `nozzle_diameter: 0.4` instead of reading `nozzle_diameter`, corrupting `%`-spelled `bridge_line_width`, `initial_layer_line_width`, and `canonical_bridging_flow` on any non-`0.4 mm` nozzle (e.g., `0.6 mm`).
6. **`#42` (`pressure_advance` RepRapFirmware multi-tool) — CONFIRMED IN-TREE DIALECT BUG:** `GcodeFlavor::set_pressure_advance` (`crates/slicer-gcode/src/flavor.rs`) takes no tool parameter and hardcodes `M572 D0 S{:.4}` for `GcodeFlavor::RepRapFirmware`, emitting `D0` even when setting PA for `T1+`.
7. **`#22` / `#109` / `#168` (`support-surface-ironing` residual `BASE_SPEED` bug) — CONFIRMED IN-TREE SPEED BUG:** Ticket `#168` retired private `BASE_SPEED = 50.0` from `traditional-support`, `tree-support`, and `top-surface-ironing`, but missed `support-surface-ironing` (`modules/core-modules/support-surface-ironing/src/lib.rs`). It still computes `speed_factor = support_ironing_speed / 50.0` (`30.0 / 50.0 = 0.6`), while `DefaultGCodeEmitter::role_base_speed_mm_per_s` (`crates/slicer-gcode/src/emit.rs`) uses `ironing_speed = 20.0` as the base for `ExtrusionRole::Ironing` — emitting **`12 mm/s` (`F720`) instead of `30 mm/s` (`F1800`)**!
8. **`#35` (`minimum_sparse_infill_area` pre-inset vs post-inset) — KNOWN LIVE DIVERGENCE (no DEV / Rule-9 ticket filed):** `convert_small_sparse_islands` (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`) evaluates gross pre-wall-inset polygon area instead of post-inset sparse infill area; on a `5×5×10 mm` pillar (gross `25 mm²`, post-2-wall `~11 mm²`) at default `15 mm²`, OrcaSlicer converts to `Internal solid infill` while PnP retains `Sparse infill`.

---

## 2. Complete Risk-Ranked Roster Table (All 41 Items)

Sorted **High → Medium → Low**, then by ticket number.

| Ticket # | Key(s) & Behaviour Shipped | In-Tree Owner (crate/module + symbol) | Canonical Oracle Function (`file::function`) | Risk Class | Cheaply Differentiable on Synthetic Model | Disposition |
| --- | --- | --- | --- | --- | --- | --- |
| **X2** | `infill_shift_step` (default `0.0`, shifts alternating layers on rectilinear sparse + solid/top/bottom fills) | `modules/core-modules/rectilinear-infill/src/lib.rs` (`RectilinearInfill::run_infill`, `rectilinear-infill.toml`) | `Fill/Fill.cpp::Layer::make_fills`; `PrintConfig.cpp::PrintConfigDef::init_fff_params` | **High** (default + wrong fill roles + geometry) | **Yes** — 20×20×4 mm cube, compare sparse & solid X-coordinates across layers at default & `infill_shift_step = 0.4` | **Top-tier Rule-8 re-verify (T1)** — confirmed code divergence |
| **#22** | `support_ironing` (enables support-top ironing pass; plus residual `BASE_SPEED = 50.0` speed scaling in `support-surface-ironing`) | `modules/core-modules/support-surface-ironing/src/lib.rs` (`SupportSurfaceIroning::from_config`, `run_infill_postprocess`); `crates/slicer-gcode/src/emit.rs` (`DefaultGCodeEmitter::role_base_speed_mm_per_s`) | `Support/SupportParameters.cpp::SupportParameters::SupportParameters`; `GCode.cpp::GCode::process_layer_single_object` | **High** (speed formula + gate) | **Yes** — simple ∩-arch / overhang block with `enable_support=1`, `support_ironing=1`, check support-interface ironing moves & `F` feedrate | **Top-tier Rule-8 re-verify (T10 / Bonus)** — confirmed `BASE_SPEED` bug |
| **#24** | `staggered_inner_seams` (shifts inner-wall seam starts forward along loop by corner-projected depth) | `modules/core-modules/seam-placer/src/lib.rs` (`SeamPlacer::from_config`, `run_wall_postprocess`, `stagger_inner_wall`) | `GCode/SeamPlacer.cpp::SeamPlacer::place_seam`; `GCode.cpp` inner-seam stagger | **High** (vector math / geometry / direction) | **Yes** — 20×20×4 mm cube with `wall_loops=3`, `staggered_inner_seams=0` vs `1`, compare inner-wall start XY per layer | **Top-tier Rule-8 re-verify (T8)** |
| **#30** | `flush_volumes_matrix`, `flush_multiplier` (multi-material wipe-tower purge volume & scan-line box depth) | `modules/core-modules/wipe-tower/src/lib.rs` (`WipeTower::purge_volume_for`, `purge_depth_for`, `generate_purge_paths`, `wipe-tower.toml`) | `GCode/WipeTower2.cpp::WipeTower2::tool_change`; `PrintConfig.cpp` | **High** (formula / geometry / extra prime entity) | **Yes** — 2-extruder 20×20×4 mm split/two-object plate with `enable_prime_tower=1`, vary `flush_volumes_matrix` & `flush_multiplier`, compare wipe-tower extruded E | **Top-tier Rule-8 re-verify (T6)** |
| **#34** | `thick_bridges`, `bridge_density`, `internal_bridge_density`, `internal_bridge_flow` (bridge spacing, width, flow formula) | `modules/core-modules/rectilinear-infill/src/lib.rs` (`RectilinearInfill::from_config`, `run_infill`); `modules/core-modules/wave-overhangs/src/lib.rs` (`WaveOverhangs::run_infill`); `crates/slicer-core/src/flow.rs` (`canonical_bridging_flow`, `bridging_flow`) | `LayerRegion.cpp::LayerRegion::bridging_flow`; `Flow.cpp::Flow::bridging_flow`; `Fill/Fill.cpp::Layer::make_fills` | **High** (formula / zero-width bug / hardcoded nozzle / bounds) | **Yes** — ∩-arch bridge STL (20×10×6 mm with 10 mm span), test `thick_bridges=0/1`, `bridge_density=50/100`, `nozzle_diameter=0.6`, compare bridge path count, spacing & E/mm | **Top-tier Rule-8 re-verify (T2)** — 2 confirmed code bugs |
| **#35** | `minimum_sparse_infill_area` (converts sparse infill islands ≤ threshold to internal solid infill) | `crates/slicer-runtime/src/slice_postprocess_prepass.rs` (`convert_small_sparse_islands`) | `LayerRegion.cpp::LayerRegion::prepare_fill_surfaces` | **High** (threshold + pre-inset vs post-inset area) | **Yes** — 5×5×6 mm pillar (`25 mm²` gross, `~11 mm²` post-2-wall) & 3×3×6 mm pillar at `minimum_sparse_infill_area=15` and `0` | **Top-tier Rule-8 re-verify (T5)** — confirmed pre-inset divergence |
| **#36** | `support_line_width` (canonical auto fallback `0 → line_width → nozzle_diameter` in support modules & host) | `crates/slicer-config/src/lib.rs` (`ExpansionResolver::expand_key`, `expand_automatic_values`); `crates/slicer-ir/src/resolved_config.rs` (`resolve_support_line_width_mm`); `modules/core-modules/traditional-support/src/lib.rs` (`TraditionalSupport::from_config`); `modules/core-modules/tree-support/src/lib.rs` (`TreeSupport::from_config`) | `Flow.cpp::Flow::support_material_flow`; `Flow.cpp::Flow::new_from_config_width` | **High** (unit / auto-chain bypass bug) | **Yes** — overhang block with `enable_support=1`, `support_line_width=0`, `line_width=0.5` (and `0.42`), `nozzle_diameter=0.4`, compare support E/mm & spacing | **Top-tier Rule-8 re-verify (T3)** — confirmed host expansion bypass bug |
| **#37** | `bridge_no_support` (subtracts square-offset bridge footprint from overhang support contacts) | `crates/slicer-core/src/algos/overhang_annotation.rs` (`detect_support_contacts`, `resolve_contact_params`) | `Support/SupportMaterial.cpp::SupportMaterial::detect_overhangs` | **High** (geometry margin `1.2 mm` + square join) | **Yes** — ∩-arch bridge STL with `enable_support=1`, `bridge_no_support=0` vs `1`, compare support presence under bridge span & abutment margin | **Top-tier Rule-8 re-verify (T10)** |
| **#40** | `grab_length` (subtracts `grab_length * 2.4 mm³` from wipe-tower purge volume) | `modules/core-modules/wipe-tower/src/lib.rs` (`WipeTower::purge_volume_for`, `wipe-tower.toml`) | `GCode/WipeTower2.cpp::WipeTower2::tool_change` (`flush_volumes_matrix` / `grab_length` deduction) | **High** (formula / order of operations / cross-section constant `2.4`) | **Yes** — paired with `#30` on 2-tool plate; test `grab_length=0` vs `10` with `flush_multiplier=0.5` & `1.0`, compare wipe-tower total E | **Top-tier Rule-8 re-verify (T6)** |
| **#42** | `enable_pressure_advance`, `pressure_advance` (emits flavor-specific PA commands per tool/layer) | `crates/slicer-gcode/src/flavor.rs` (`GcodeFlavor::set_pressure_advance`); `crates/slicer-gcode/src/emit.rs` (`DefaultGCodeEmitter::emit_gcode`) | `GCode/GCodeWriter.cpp::GCodeWriter::set_pressure_advance`; `GCode.cpp::GCode::process_layer` | **High** (dialect syntax / multi-tool RRF `D0` bug / decimal precision) | **Yes** — 20×20×2 mm cube across `marlin2`, `klipper`, `reprapfirmware` (single- and 2-tool) with `enable_pressure_advance=1`, `pressure_advance=0.04` & `0.0` | **Top-tier Rule-8 re-verify (T7)** — confirmed RRF `D0` bug |
| **#46** | `*_filament_id` × 6 (`sparse_infill_`, `internal_solid_`, `top_surface_`, `bottom_surface_`, `inner_wall_`, `outer_wall_filament_id`) | `crates/slicer-runtime/src/run.rs` (`parse_feature_filament_selection`); `crates/slicer-runtime/src/layer_executor.rs` (`assemble_ordered_entities_with_support_identities`, `feature_tool_for_role`) | `PrintObject.cpp::PrintObject::extruders`; `GCode.cpp::GCode::process_layer_single_object`; `PrintConfig.cpp::handle_legacy` | **High** (enum/index rebasing, clamping, role mapping, missing legacy aliases) | **Yes** — 2-filament 20×20×4 mm cube setting `outer_wall_filament_id=2`, `sparse_infill_filament_id=2`, `top_surface_filament_id=2`, compare `T0`/`T1` per `;TYPE:` block | **Top-tier Rule-8 re-verify (T9)** |
| **#74** | `support_interface_not_for_body` (prevents support body from reusing explicit support interface tool) | `crates/slicer-runtime/src/run.rs` (`parse_support_tool_selection`) | `GCode/ToolOrdering.cpp::ToolOrdering::collect_extruders`; `GCode.cpp::GCode::process_layer` | **High** (conditional multi-tool selection & collision logic) | **Yes** — 2-filament overhang STL with `enable_support=1`, `support_filament=0` (auto) vs `2`, `support_interface_filament=2`, `support_interface_not_for_body=1` vs `0` | **Top-tier Rule-8 re-verify (T9)** |
| **#108** | `wipe_tower_max_purge_speed` (caps wipe-tower feedrate at `min(max_purge_speed, sparse_infill_speed)`) | `crates/slicer-gcode/src/emit.rs` (`DefaultGCodeEmitter::role_base_speed_mm_per_s`); `crates/slicer-ir/src/feedrate.rs` (`FeedrateConfig`, `SPEED_BOUNDS`) | `GCode/WipeTower2.cpp::WipeTower2::tool_change` (`wipe_tower_max_purge_speed` / volumetric limit) | **High** (speed cap formula + `sparse_infill_speed` clamp) | **Yes** — 2-tool plate with `enable_prime_tower=1`, set `wipe_tower_max_purge_speed=90`, `sparse_infill_speed=50` vs `200`, compare wipe-tower `F` values | **Top-tier Rule-8 re-verify (T4)** |
| **#127** | `gyroid-infill` per-role density, line width, and `thick_bridges` wiring | `modules/core-modules/gyroid-infill/src/lib.rs` (`GyroidInfill::from_config`, `run_infill`) | `Fill/FillGyroid.cpp::FillGyroid::_fill_surface_single`; `Fill/Fill.cpp::Layer::make_fills` | **High** (per-role width/density/bridge formula) | **Yes** — 20×20×4 mm cube with `sparse_infill_pattern=gyroid`, `sparse_infill_line_width=0.6`, `sparse_infill_density=25%`, compare gyroid path spacing & E/mm | **Top-tier Rule-8 re-verify (T2)** |
| **#128** | Percent / `float_or_percent` coercion (`bridge_density` / `internal_bridge_density` re-typed `percent`; `%` spelling on `wipe_speed` & `initial_layer_travel_speed`) | `crates/slicer-config/src/lib.rs` (`HostChannels::from_live`); `crates/slicer-config/src/ingestion.rs` (`coerce_value`, `parse_finite_float`); `crates/slicer-ir/src/feedrate.rs` (`FeedrateConfig::from_raw_config`, `SPEED_KEYS`, `SPEED_META`); `rectilinear-infill.toml`; `wave-overhangs.toml` | `Config.hpp::ConfigOptionPercent::deserialize`; `PrintConfig.cpp` (`wipe_speed`, `initial_layer_travel_speed`, `bridge_density`) | **High** (unit coercion bug dropping `%` on speeds) | **Yes** — 20×20×2 mm cube with `travel_speed=200`, `wipe_speed="50%"`, `wipe=1` (compare wipe `F`: expected `F6000` vs likely `F3000`); plus `bridge_density=50` vs `"50%"` | **Top-tier Rule-8 re-verify (T2 & T4)** — confirmed speed `%` bug |
| **#150** | Phase 5 MMU paint-segmentation width limit returns trimmed area to BASE instead of deleting slice area | `crates/slicer-core/src/algos/paint_segmentation/width_limit.rs` (`run_phase5_width_limit`, `cut_segmented_layers`) | `MultiMaterialSegmentation.cpp::multi_material_segmentation_by_painting` | **High** (geometry / boolean partition) | **No** — requires a 3MF carrying triangle-subdivided `paint_color` strokes narrower than `mmu_segmented_region_max_width` (not producible via plain synthetic STL + CLI flags) | **Not re-verified now** — requires painted 3MF fixture; area-conservation invariant is pinned by in-tree regression tests (§5) |
| **#26** | `printable_height` pre-slice Z-extent rejection (`z_max > printable_height`, default `250.0`) | `crates/slicer-runtime/src/run.rs` (`run_slice_shared` / `validate_printable_height` in `crates/slicer-model-io/src/loader.rs`) | `Print.cpp::Print::validate` (`printable_height` check against last layer Z) | **Medium** (boundary / default `250` vs `100` `DEV-167` / last-layer Z vs mesh `z_max`) | **Yes** — 10×10×10.05 mm cube with `layer_height=0.2`, `printable_height=10.0` (boundary where last layer top is `10.0` or `10.2` vs mesh `10.05`) | **Top-tier Rule-8 re-verify (T10)** |
| **#50** | `manual_filament_change` (emits `; MANUAL_TOOL_CHANGE T<n>` / pauses on tool change; skips `change_filament_gcode` on first toolchange) | `crates/slicer-gcode/src/serialize.rs` (`DefaultGCodeSerializer::serialize`); `modules/core-modules/machine-gcode-emit/src/lib.rs` (`MachineGcodeEmit::run_gcode_postprocess`) | `GCode.cpp::GCode::_do_toolchange` (`manual_filament_change` → `M600` / custom pause G-code) | **Medium** (conditional gate / emitted command vs comment) | **Yes** — 2-tool 20×20×2 mm plate with `manual_filament_change=1`, compare emitted G-code at toolchange (`M600` vs `; MANUAL_TOOL_CHANGE`) | **Top-tier Rule-8 re-verify (T10)** |
| **#91** | `gcode_add_line_number` (prefixes every exported G-code line with `N<1-based> `) | `crates/slicer-runtime/src/run.rs` (`add_line_numbers`, `DEFAULT_GCODE_ADD_LINE_NUMBER`) | `GCode/PostProcessor.cpp::gcode_add_line_number` | **Medium** (line-numbering scope: comments & blank lines vs commands only) | **Yes** — 20×20×1 mm cube with `gcode_add_line_number=1`, inspect first 20 lines & blank/comment lines in both outputs | **Top-tier Rule-8 re-verify (T10)** |
| **#23** | `min_feature_size` (`25%` of `nozzle_diameter` wired into Arachne beading factory) | `modules/core-modules/arachne-perimeters/src/lib.rs` (`arachne_params_from_config`, `to_beading_factory_params`, `arachne-perimeters.toml`) | `Arachne/WallToolPaths.cpp::WallToolPaths::WallToolPaths`; `PrintConfig.cpp` | **Medium** (percent expansion / Arachne threshold) | **Yes** — thin wedge STL (`0.05 mm`–`0.5 mm` wide), though Arachne itself already has dedicated parity test suite | **Not re-verified now** — production path was already live (`#23` only confirmed/pinned existing wiring); covered by `slicer-core` Arachne parity suite (§5) |
| **#27** | `printer_structure` (`enum`, template placeholder + `corexy` gate) | `modules/core-modules/machine-gcode-emit/src/lib.rs` (`MachineGcodeEmit::from_config`, template expansion) | `PrintConfig.cpp` (`printer_structure` enum + `PlaceholderParser`) | **Medium** (enum / template substitution) | **Yes** — pass `{printer_structure}` in `machine_start_gcode` | **Not re-verified now** — pure enum string substitution into G-code template; enum values already checked against `PrintConfig.cpp` (§5) |
| **#47** | `filament_flush_temp`, `filament_flush_volumetric_speed` (template placeholder exposure only) | `modules/core-modules/machine-gcode-emit/src/lib.rs` (`MachineGcodeEmit::from_config`, template context) | `PrintConfig.cpp` (placeholder-only in canonical) | **Medium** (template placeholder formatting) | **Yes** — reference `{filament_flush_temp[0]}` in `change_filament_gcode` | **Not re-verified now** — canonical has zero slicing-algorithm reads; placeholder-only string formatting (§5) |
| **#92** | `post_process` (export-time shell-out scripts on `.pp` working copy; ignores model 3MF `post_process` per `DEV-206`) | `crates/slicer-runtime/src/run.rs` (`parse_post_process_scripts`, `run_post_process_scripts`, `run_slice_shared`) | `GCode/PostProcessor.cpp::run_post_process_scripts` | **Medium** (host process execution + deliberate security divergence `DEV-206`) | **No** — host shell side-effect, not slicer geometry/G-code parity; `DEV-206` intentionally differs on 3MF metadata | **Not re-verified now** — intentional security divergence (`DEV-206`) + OS shell execution tested by unit tests (§5) |
| **#115** | `support_sharp_tails` retired; `SHARP_TAIL_OBJECT_BOTTOM_EXCEPTION = true` frozen | `crates/slicer-core/src/algos/overhang_annotation.rs` (`SHARP_TAIL_OBJECT_BOTTOM_EXCEPTION`) | `Support/SupportMaterial.cpp` (`sharp_tails` removal / bottom-layer exception) | **Medium** (constant gate on object bottom overhang) | **Moderate** — requires angled sharp-tail overhang geometry touching bed | **Not re-verified now** — key was retired from canonical/port and reduced to a documented boolean constant (§5) |
| **#117** | `silent_mode` per-variant `EstimatorLimits` (`Option<f64>` machine max accel/speed/jerk) | `crates/slicer-gcode/src/estimator.rs` (`EstimatorLimits::from_config`); `crates/slicer-ir/src/resolved_config.rs` | `GCode/GCodeProcessor.cpp::GCodeProcessor::process_file` (`silent_mode` machine limit array selection) | **Medium** (estimator limit selection; no toolpath/G-code move changes) | **Moderate** — compares `; estimated printing time` header comment only | **Not re-verified now** — affects print-time estimate comment only, not G-code toolpaths; explicit human-grilled design (Q1–Q4) (§5) |
| **#132** | `CONFIG_BLOCK` reader contract & Orca-loadable key-value count padding | `crates/slicer-gcode/src/serialize.rs` (`ORCA_CONFIG_PADDING`, `write_config_block`); `crates/slicer-config/src/lib.rs` (`ConfigSchemaRegistry::config_block_map`) | `Config.cpp::ConfigBase::load_from_gcode_file`; `GCode.cpp::GCode::append_full_config` | **Medium** (footer serialization format & Orca loader acceptance) | **Moderate** — requires loading exported G-code back in OrcaSlicer G-code viewer | **Not re-verified now** — already audited against `ConfigBase::load_from_gcode_file` acceptance count at closure (§5) |
| **#184** | Typed config resolution accepts real Orca wire spellings (`fan_max_speed` bare numeric string, `filament_cost` numeric list) | `crates/slicer-config/src/ingestion.rs` (`coerce_value`, `parse_percent`); `crates/slicer-ir/src/resolved_config.rs` | `Config.hpp::ConfigOptionPercent::deserialize`; `ConfigOptionFloats::deserialize` | **Medium** (wire coercion across 3MF & JSON) | **No** — ingestion admission bug already verified against real Orca 3MF in closure tests (speed `%` half is covered under `#128` in T4) | **Not re-verified now** — covered by real-3MF integration tests; remaining speed `%` defect is tested in **T4 (`#128`)** (§5) |
| **#98** | `mmu_segmented_region_max_width`, `mmu_segmented_region_interlocking_depth` Tier-A declaration gap closed | `crates/slicer-ir/src/resolved_config.rs` (CLI field declarations) | `PrintConfig.cpp::PrintConfigDef::init_fff_params` | **Low** (pure plumbing / declaration) | **No** — declaration only; behavioural bug already split to `#150` | **Not re-verified now** — pure declaration plumbing (§5) |
| **#110** | `validate_configured_claim_holders` fails when `*_fill_holder` matches no loaded module | `crates/slicer-scheduler/src/validation.rs` (`validate_configured_claim_holders`); `crates/slicer-runtime/src/run.rs` (`configured_fill_holders`) | *None* (PnP-only module-claim architecture) | **Low** (PnP-only validation) | **No** — no OrcaSlicer counterpart | **Not re-verified now** — PnP-only architecture invariant (§5) |
| **#113** | `SPEED_BOUNDS` range validation on `FeedrateConfig` host speed keys | `crates/slicer-ir/src/feedrate.rs` (`SPEED_BOUNDS`, `speed_bounds`) | `PrintConfig.cpp` (GUI spinner hints only; canonical does not enforce at runtime) | **Low** (deliberate divergence: strict bounds validation) | **No** — canonical has no runtime rejection to diff against | **Not re-verified now** — documented deliberate divergence; non-violating values unaffected (§5) |
| **#114** | `sparse_infill_speed` default aligned to `270` and module-side `BASE_SPEED` retired | `crates/slicer-ir/src/resolved_config.rs`; `modules/core-modules/rectilinear-infill/src/lib.rs` (and sibling sparse-fill modules) | `PrintConfig.cpp` (`sparse_infill_speed` default) | **Low** (default alignment & double-counting removal) | **Yes** — trivially reflected in T1/T4 sparse-infill `F` values | **Not re-verified now** — pure default alignment & removal of double-counting factor; implicitly exercised in T1/T4 (§5) |
| **#126** | Closed `overlay_resolved` 29-of-83 field narrowing (later deleted outright by `#162`) | *Deleted* (`crates/slicer-ir/src/resolved_config.rs`) | *N/A* (PnP config-resolution internals) | **Low** (superseded / deleted) | **No** — code deleted by `#162` | **Not re-verified now** — deleted by `#162` (§5) |
| **#133** | Retired invented `max = 300.0` on 3 module-owned speed keys + feedrate table join | `modules/core-modules/*/*.toml`; `crates/slicer-ir/src/feedrate.rs` | `PrintConfig.cpp` (no 300 mm/s upper cap) | **Low** (bounds relaxation + wiring) | **Yes** — speeds > 300 mm/s accepted | **Not re-verified now** — pure bounds relaxation; no formula change (§5) |
| **#134** | Retired `classic-perimeters` module-private `BASE_SPEED` factor bases (`outer_wall_speed`, `inner_wall_speed`, `gap_infill_speed`) | `modules/core-modules/classic-perimeters/src/lib.rs` | `GCode.cpp` (host role feedrates) | **Low** (double-counting removal) | **Yes** — wall `F` values match configured speed directly | **Not re-verified now** — pure removal of double-counting divisor; wall speeds implicitly verified in T8/T9 (§5) |
| **#161** | Canonical part-cooling model (`fan_min_speed`, layer-time interpolation, `full_fan_speed_layer` ramp, `part_cooling_fan_min_pwm`) | `modules/core-modules/part-cooling/src/lib.rs` | `GCode/CoolingBuffer.cpp::CoolingBuffer::apply_layer_cooldown` | **Low** (already Rule-8 verified at closure) | **Yes** — already live-diffed in `#161` | **Not re-verified now** — already has complete Rule-8 live-differential table in [`161-canonical-part-cooling-model.md`](./161-canonical-part-cooling-model.md) (§5) |
| **#162** | Deleted production-dead overlay-composition engine (`__drc_overlay_arms!`, `overlay_onto`) | `crates/slicer-ir/src/resolved_config.rs`; `crates/slicer-core/src/algos/region_mapping.rs` | *N/A* (PnP dead-code deletion) | **Low** (dead-code removal) | **No** — production path unchanged | **Not re-verified now** — dead-code deletion only (§5) |
| **#164** | Aligned `outer_wall_speed` and `inner_wall_speed` defaults from `50` → `60` + speed doc lock | `crates/slicer-ir/src/resolved_config.rs`; `crates/slicer-ir/src/feedrate.rs` | `PrintConfig.cpp` (`outer_wall_speed`, `inner_wall_speed`) | **Low** (default alignment) | **Yes** — default cube wall moves emit `F3600` | **Not re-verified now** — pure default alignment, already measured before/after on `20mm_cube.obj` (§5) |
| **#168** | Retired remaining host-owned `BASE_SPEED` factors in `traditional-support`, `tree-support`, `top-surface-ironing` | `modules/core-modules/{traditional-support,tree-support,top-surface-ironing}/src/lib.rs` | `GCode.cpp` (host role feedrates) | **Low** (double-counting removal — *note: missed `support-surface-ironing`, audited under `#22`*) | **Yes** — support speeds implicitly checked in T3; missed sibling audited in `#22` | **Not re-verified now** — pure removal in the 3 touched modules; missed 4th module (`support-surface-ironing`) escalated under **#22** (§5) |
| **#169** | Retired invented `max = 300.0` on host-owned wall speeds (`outer_wall_speed`, `inner_wall_speed`, `gap_infill_speed`) | `modules/core-modules/classic-perimeters/classic-perimeters.toml` (and manifest rows) | `PrintConfig.cpp` (no 300 mm/s cap) | **Low** (bounds relaxation) | **Yes** — speeds > 300 mm/s accepted | **Not re-verified now** — pure bounds relaxation (§5) |
| **#179** | `filament_cost` statistics (`; filament cost = ...`, `; total filament cost = ...`) | `crates/slicer-gcode/src/emit.rs` (`DefaultGCodeEmitter::emit_gcode`, `filament_cost`) | `GCode.cpp::GCode::finalize`; `GCode/GCodeProcessor.cpp` | **Low** (already Rule-8 verified at closure) | **Yes** — already live-diffed in `#179` | **Not re-verified now** — already has Rule-8 live-differential verification against `orca-slicer.exe` in [`179-implement-filament-cost-statistics.md`](./179-implement-filament-cost-statistics.md) (§5) |
| **#185** | Rule 1 removal of dead advisory `overhang_reverse_threshold` read & tight bound | Removed from `crates/` / `modules/`; real feature re-filed as `#186` | `PrintConfig.cpp` (feature unimplemented here, queued in `#186`) | **Low** (Rule 1 dead-code removal) | **No** — key deleted; feature unimplemented | **Not re-verified now** — dead-code removal only (§5) |

---

## 3. Mechanical-Roster Exclusion & Boundary Reconciliation

To guarantee zero silent omissions or miscounts, every one of the **30** excluded tickets from the 65-candidate mechanical scan (`target/tmp/oracle-extracts/182_direct_roster.md`), plus the pure rename batch and pre-merge stabilization, is accounted for below:

| Category | Count | Ticket Numbers | Reason Excluded from Direct-Impl Roster |
| --- | ---: | --- | --- |
| **True direct-impl from mechanical scan** | 35 | `#22, #23, #24, #26, #27, #30, #34, #35, #36, #37, #46, #47, #50, #74, #91, #92, #98, #110, #113, #114, #117, #126, #128, #132, #133, #134, #150, #161, #162, #164, #168, #169, #179, #184, #185` | **Included in §2** |
| **Pure/mostly key renames** (mechanical hits) | 2 | `#105`, `#106` | Rename-only sweeps (`#105` also re-adjudicated `resolution`/`gcode_resolution` as a gap; `#106` renamed 3 ironing keys — note the incidental `support-surface-ironing` speed bug is audited under `#22`). Also outside mechanical scan: `#99`–`#104`, `#107`, `#109` (pure rename tickets). |
| **Packet authored (no direct feature impl)** | 3 | `#93`, `#95`, `#124` | Authored draft packets (`elefant-foot`, `contour-compensation`, `orca-feature-gaps_57_sequential-print-clearance-validation`). |
| **Packet implemented (not direct impl)** | 2 | `#196`, `#199` | Implemented via formal spec packets (`orca-feature-gaps_58_by-object-emission`, `orca-feature-gaps_59_inter-object-block-completeness`). |
| **Already live — closed with zero code changes** | 2 | `#38`, `#57` | `#38` was already live from packet 172; `#57` (`internal_bridge_flow`) was already live from `#34` (audited under **T2 / `#34`**). (Also `#82` outside mechanical scan.) |
| **Audit / triage / ruling-only (no feature code)** | 3 | `#112`, `#151`, `#158` | `#112` ruled to file `#132` (audited under `#132`); `#151` verified branch gates green; `#158` triaged 52 draft packets. (Also `#153` outside mechanical scan: pre-merge ruling & gate fixes.) |
| **Dissolved / folded / re-filed / out-of-scope (no code)** | 18 | `#28, #31, #32, #39, #45, #48, #49, #68, #69, #70, #71, #75, #85, #86, #87, #88, #89, #90` | Zero code written; keys re-filed as blocked packets, folded into existing packets, or closed out of scope under Authoring Rule 3. |
| **Mechanical scan subtotal** | **65** | — | `35 + 2 + 3 + 2 + 2 + 3 + 18 = 65` (exact reconciliation) |
| **Recovered via `map.md` cross-check** | +5 | `#40`, `#42`, `#108`, `#115`, `#127` | **Added to §2** (`#40`, `#42` had `Status: closed`; `#108`, `#115`, `#127` lacked the mechanical scan keywords). |
| **Routed from `#160`** | +1 | **X2 (`infill_shift_step`)** | **Added to §2 & T1**. |

---

## 4. Top-Risk-Tier In-Tree Code Audit & Rule-8 Differential Test Plan (T1–T10)

### Shared Differential Harness Conventions (matching `#161`)
All live differentials run in the coordinator session under `D:\slicerProject\pinch_n_print_cli_3\target\tmp\ticket182\` using:
- **OrcaSlicer binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe` (record exact `--version` string in each run header).
- **Canonical oracle source:** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented\src\libslic3r\` (commit `3e1daccd`).
- **Vendor presets (OrcaSlicer):** `D:\slicerProject\pinch_n_print_cli_3\target\orca-vendor\` (prepared via `prepare_orca_vendor.ps1`, passing `--load-settings "<machine.json>;<process.json>" --load-filaments "<filament.json>" --slice 0 --outputdir <dir>`, plus per-case override JSON merged into `--load-settings` or `--load-filaments`).
- **PnP CLI binary:** `target\release\pnp_cli.exe` (after confirming `cargo xtask build-guests --check` exits `0`) invoked as `pnp_cli slice --input <model.stl> --output <out.gcode> --config <case.json>`.
- **Synthetic STL set** (`target/tmp/ticket182/gen_models.py`):
  1. `cube_20x20x4.stl` — 20×20×4 mm solid cube (`Z ∈ [0, 4]`, 20 layers at `0.2 mm`). Used by **T1, T4, T7, T8, T9, T10 (`#91`)**.
  2. `pillar_5x5x6.stl` & `pillar_3x3x6.stl` — 5×5×6 mm (`25 mm²` gross, `~11 mm²` post-2-wall inset) and 3×3×6 mm (`9 mm²` gross) pillars. Used by **T5**.
  3. `arch_bridge.stl` — ∩-shaped bridge: two 5×10×4 mm legs (`X ∈ [0, 5]` and `X ∈ [15, 20]`, `Y ∈ [0, 10]`, `Z ∈ [0, 4]`) topped by a 20×10×2 mm deck (`Z ∈ [4, 6]`), creating a clean 10×10 mm horizontal bridge at `Z = 4.0 mm`. Used by **T2, T3, T10 (`#37`, `#22`)**.
  4. `overhang_t.stl` — T-block: 6×10×4 mm stem (`X ∈ [7, 13]`, `Z ∈ [0, 4]`) topped by a 20×10×2 mm cantilevered bar (`X ∈ [0, 20]`, `Z ∈ [4, 6]`), creating two 7×10 mm unanchored overhangs requiring support. Used by **T3, T9 (`#74`), T10 (`#22`)**.
  5. `two_blocks_mm.stl` (or 2-tool `cube_20x20x4.stl` with `outer_wall_filament_id=2` for single-object multi-tool). Used by **T4 (`#108`), T6, T7 (2-tool RRF), T10 (`#50`)**.
  6. `height_boundary.stl` — 10×10×10.05 mm prism (`Z ∈ [0, 10.05]`). Used by **T10 (`#26`)**.

---

### T1 — X2: `infill_shift_step` (`rectilinear-infill`)

- **In-tree owner & symbols:**
  - `modules/core-modules/rectilinear-infill/rectilinear-infill.toml` (`[config.schema.infill_shift_step]`: `default = 0.0`)
  - `modules/core-modules/rectilinear-infill/src/lib.rs`: `RectilinearInfill::from_config`, `RectilinearInfill::run_infill` (`x_shift_units = mm_to_units(self.infill_shift_step) * if layer_index.is_multiple_of(2) { 1 } else { -1 }`, applied to `SparseInfill`, `TopSolidInfill`, `BottomSolidInfill`, AND `InternalSolidInfill`).
- **Canonical oracle to verify verbatim:**
  - `PrintConfig.cpp::PrintConfigDef::init_fff_params` (`infill_shift_step` type, default `0.4`, min/max)
  - `Fill/Fill.cpp::Layer::make_fills` (CrossZag / LockedZag only, never `ipRectilinear` and never solid/top/bottom fills)
- **In-tree audit finding — CONFIRMED CODE-LEVEL DIVERGENCE:** Wrong default (`0.0` vs `0.4`) AND applied to rectilinear sparse + all solid fills.
- **Synthetic live-differential cases (`cube_20x20x4.stl`, `layer_height=0.2`, `sparse_infill_pattern=rectilinear`, `sparse_infill_density=20%`, `infill_direction=0`):**

| Case | Config Override | Metric to Extract (Layers 1, 2, 5, 6) | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| T1-A | Defaults (`infill_shift_step` omitted) | Effective CONFIG_BLOCK value; ΔX of sparse infill scanlines between L5 & L6 | *(run in parent; expected `0.0`, ΔX=`0.0`)* | *(expected `0.4`, ΔX=`0.0` on rectilinear)* | *(fill)* |
| T1-B | `infill_shift_step = 0.4` | ΔX of `Sparse infill` lines (L5 vs L6) and `Bottom shell` / `Top surface` lines (L1 vs L2) | *(expected ΔX=`0.8 mm` on BOTH sparse & solid!)* | *(expected ΔX=`0.0 mm` on rectilinear sparse & solid)* | *(fill)* |
| T1-C | `infill_shift_step = 0.4`, `sparse_infill_pattern = zig-zag` / `crosshatch` | Confirm canonical applies shift only to CrossZag / LockedZag | *(N/A or check)* | *(verify canonical pattern gate)* | *(fill)* |

- **Draft Rule-9 ticket skeleton:** `Fix infill_shift_step default and restrict shift to canonical CrossZag/LockedZag patterns` (`modules/core-modules/rectilinear-infill/src/lib.rs::RectilinearInfill::run_infill`, `rectilinear-infill.toml`).

---

### T2 — `#34` + `#127` + `#128` (Bridge Half): `thick_bridges`, `bridge_density`, `internal_bridge_density`, `internal_bridge_flow`, `gyroid-infill`

- **In-tree owner & symbols:**
  - `modules/core-modules/rectilinear-infill/src/lib.rs` (`RectilinearInfill::from_config`, `RectilinearInfill::run_infill`, `rectilinear-infill.toml`)
  - `modules/core-modules/wave-overhangs/src/lib.rs` (`WaveOverhangs::from_config`, `WaveOverhangs::run_infill`, `wave-overhangs.toml`)
  - `modules/core-modules/gyroid-infill/src/lib.rs` (`GyroidInfill::from_config`, `GyroidInfill::run_infill`)
  - `crates/slicer-core/src/flow.rs` (`canonical_bridging_flow`, `bridging_flow`, `resolve_role_width`, `line_width_to_spacing`, `BRIDGE_EXTRA_SPACING_MM`)
- **Canonical oracle to verify verbatim:**
  - `LayerRegion.cpp::LayerRegion::bridging_flow`, `Flow.cpp::Flow::bridging_flow`, `Fill/Fill.cpp::Layer::make_fills`, `PrintConfig.cpp` (`bridge_density` / `internal_bridge_density` max), `Fill/FillGyroid.cpp::FillGyroid::_fill_surface_single`.
- **In-tree audit findings:**
  1. **Bug T2-1 (`wave-overhangs` zero-width bridge drop):** `WaveOverhangs::run_infill` constructs `width_ctx` with hardcoded `line_width: 0.0`; under default `bridge_line_width = 0.0`, external fallback (`thick_bridges = false`) produces zero scanlines and internal bridge paths stamp `width: 0.0` (`E0`).
  2. **Bug T2-2 (`rectilinear-infill` hardcoded `nozzle_diameter: 0.4`):** `RectilinearInfill::from_config` hardcodes `0.4`, corrupting `%`-spelled `bridge_line_width`, `initial_layer_line_width`, and `canonical_bridging_flow` on non-`0.4 mm` nozzles.
  3. **Risk T2-3:** Verify `bridge_density` max (`125.0` in PnP manifests) & spacing formula, plus `#128` bare int `50` vs `"50%"`.
- **Synthetic live-differential cases (`arch_bridge.stl` & `cube_20x20x4.stl`):**

| Case | Model & Overrides | Metric to Extract | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| T2-A | `arch_bridge.stl`, `nozzle_diameter=0.4`, `thick_bridges=0`, `bridge_density=100`, `bridge_flow=1.0`, `enable_support=0` | Bridge layer (`Z=4.2`): bridge line count, line spacing (mm), E/mm | *(run in parent)* | *(run in parent)* | *(fill)* |
| T2-B | Same + `thick_bridges=1` | Bridge line count, spacing (mm), E/mm | *(run in parent)* | *(run in parent)* | *(fill)* |
| T2-C | Same + `thick_bridges=0`, `bridge_density=50` (bare int) vs `"50%"` | Verify bare `50` == `"50%"` (`#128`) and spacing doubles vs T2-A | *(run in parent)* | *(run in parent)* | *(fill)* |
| T2-D | Same + `nozzle_diameter=0.6`, `thick_bridges=1`, `bridge_flow=1.0` | Bridge E/mm & spacing (exposes `rectilinear-infill` hardcoded `0.4` nozzle!) | *(expected `0.4`-nozzle E/mm!)* | *(expected `0.6`-nozzle E/mm)* | *(fill)* |
| T2-E | `arch_bridge.stl`, `bridge_fill_holder = "com.core.wave-overhangs"`, `thick_bridges=0`, `bridge_line_width=0` | Verify bridge paths & E > 0 (exposes `wave-overhangs` `line_width: 0.0` drop!) | *(expected empty / E=0!)* | *(N/A — PnP module bug)* | *(fill)* |
| T2-F | `cube_20x20x4.stl`, `sparse_infill_pattern=gyroid`, `sparse_infill_density=25%`, `sparse_infill_line_width=0.6`, `layer_height=0.2` | Sparse infill E/mm & wave period (`#127`) | *(run in parent)* | *(run in parent)* | *(fill)* |

- **Draft Rule-9 ticket skeletons:**
  - `Fix WaveOverhangs hardcoded line_width: 0.0 causing dropped/zero-E bridges under default bridge_line_width = 0` (`modules/core-modules/wave-overhangs/src/lib.rs::WaveOverhangs::run_infill`).
  - `Read configured nozzle_diameter in RectilinearInfill::from_config instead of hardcoding 0.4` (`modules/core-modules/rectilinear-infill/src/lib.rs::RectilinearInfill::from_config`).

---

### T3 — `#36`: `support_line_width` Canonical Auto-Chain

- **In-tree owner & symbols:**
  - `crates/slicer-config/src/lib.rs` (`ExpansionResolver::expand_key`, `expand_automatic_values`)
  - `crates/slicer-ir/src/resolved_config.rs` (`resolve_support_line_width_mm`)
  - `modules/core-modules/traditional-support/src/lib.rs` (`TraditionalSupport::from_config`)
  - `modules/core-modules/tree-support/src/lib.rs` (`TreeSupport::from_config`)
- **Canonical oracle to verify verbatim:** `Flow.cpp::Flow::support_material_flow`, `Flow.cpp::Flow::new_from_config_width`, `Flow.cpp::Flow::auto_extrusion_width`.
- **In-tree audit finding — CONFIRMED PRODUCTION BYPASS BUG:** `ExpansionResolver::expand_key` overwrites `support_line_width == 0` with `nozzle_diameter` (`0.40 mm`) before `resolve_support_line_width_mm`, `TraditionalSupport::from_config`, or `TreeSupport::from_config` ever run, defeating `#36`'s `0 → line_width → nozzle_diameter` chain whenever `line_width != nozzle_diameter` (including Orca's default `0.42 mm`!).
- **Synthetic live-differential cases (`overhang_t.stl`, `enable_support=1`, `support_type=normal(auto)`, `nozzle_diameter=0.4`, `layer_height=0.2`):**

| Case | Config Override | Metric to Extract (Support body moves on Layer 5) | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| T3-A | `support_line_width = 0`, `line_width = 0.50` | Support E/mm (inferred width) & spacing | *(expected `0.40 mm` due to `expand_key` bug!)* | *(expected `0.50 mm`)* | *(fill)* |
| T3-B | `support_line_width = 0`, `line_width = 0` | Support E/mm (inferred width) | *(expected `0.40 mm`)* | *(verify `auto_extrusion_width`)* | *(fill)* |
| T3-C | `support_line_width = "90%"`, `line_width = 0.50` | Support E/mm (`0.36 mm` if % of nozzle `0.4`) | *(run in parent)* | *(run in parent)* | *(fill)* |
| T3-D | `support_line_width = 0.36` | Support E/mm (`0.36 mm` explicit) | *(run in parent)* | *(run in parent)* | *(fill)* |

- **Draft Rule-9 ticket skeleton:** `Fix expand_automatic_values bypassing support_line_width == 0 → line_width canonical fallback` (`crates/slicer-config/src/lib.rs::ExpansionResolver::expand_key`).

---

### T4 — `#128` (Speed `%` Half: `wipe_speed`, `initial_layer_travel_speed`) + `#108` (`wipe_tower_max_purge_speed`)

- **In-tree owner & symbols:**
  - `crates/slicer-config/src/lib.rs` (`HostChannels::from_live`), `crates/slicer-config/src/ingestion.rs` (`coerce_value`, `parse_finite_float`), `crates/slicer-ir/src/feedrate.rs` (`FeedrateConfig::from_raw_config`, `SPEED_KEYS`, `SPEED_META`, `SPEED_BOUNDS`), `crates/slicer-gcode/src/emit.rs` (`DefaultGCodeEmitter::role_base_speed_mm_per_s`).
- **Canonical oracle to verify verbatim:** `PrintConfig.cpp` (`wipe_speed`, `initial_layer_travel_speed`, `wipe_tower_max_purge_speed`), `GCode.cpp::GCode::retract_and_wipe`, `GCode/WipeTower2.cpp`.
- **In-tree audit findings:**
  1. **CONFIRMED BUG (`#128` speed `%` stripped at ingest):** `HostChannels::from_live` registers `wipe_speed` and `initial_layer_travel_speed` as `"float"` (`SPEED_META` is `None`); `coerce_value`'s `"float"` arm calls `parse_finite_float`, stripping `%` and discarding `is_percent` before `FeedrateConfig::from_raw_config` runs! Default `wipe_speed` is also absolute `80.0`, not `80%` of `travel_speed`.
  2. **SUSPECTED DIVERGENCE (`#108`):** `emit.rs` caps `WipeTower` at `wipe_tower_max_purge_speed.min(sparse_infill_speed)`. Verify whether canonical couples purge speed to `sparse_infill_speed`.
- **Synthetic live-differential cases:**

| Case | Model & Overrides | Metric to Extract | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| T4-A | `cube_20x20x4.stl`, `wipe=1`, `travel_speed=200`, `wipe_speed="50%"` | Wipe move `F` value | *(expected `F3000` = `50 mm/s` — BUG!)* | *(expected `F6000` = `100 mm/s`)* | *(fill)* |
| T4-B | `cube_20x20x4.stl`, `wipe=1`, `travel_speed=300`, `wipe_speed` omitted | Wipe move `F` value | *(expected `F4800` = `80 mm/s`)* | *(expected `F14400` = `240 mm/s`)* | *(fill)* |
| T4-C | 2-tool `two_blocks_mm.stl`, `enable_prime_tower=1`, `wipe_tower_max_purge_speed=90`, `sparse_infill_speed=40`, `filament_max_volumetric_speed=25` | Wipe-tower extrusion `F` value | *(expected `F2400` = `40 mm/s`)* | *(verify)* | *(fill)* |
| T4-D | Same + `wipe_tower_max_purge_speed=30`, `sparse_infill_speed=200` | Wipe-tower extrusion `F` value | *(expected `F1800` = `30 mm/s`)* | *(verify)* | *(fill)* |

- **Draft Rule-9 ticket skeleton:** `Register wipe_speed and initial_layer_travel_speed as float_or_percent so ConfigIngestor preserves % spellings` (`crates/slicer-ir/src/feedrate.rs::SPEED_META`, `crates/slicer-config/src/lib.rs::HostChannels::from_live`).

---

### T5 — `#35`: `minimum_sparse_infill_area`

- **In-tree owner & symbols:** `crates/slicer-runtime/src/slice_postprocess_prepass.rs` (`convert_small_sparse_islands`).
- **Canonical oracle to verify verbatim:** `LayerRegion.cpp::LayerRegion::prepare_fill_surfaces`.
- **In-tree audit finding — KNOWN LIVE DIVERGENCE (no DEV / Rule-9 ticket):** Runs pre-wall-inset on gross polygon area instead of post-wall-inset internal infill area.
- **Synthetic live-differential cases (`pillar_5x5x6.stl` & `pillar_3x3x6.stl`, `wall_loops=2`, `sparse_infill_density=15%`, `top_shell_layers=2`, `bottom_shell_layers=2`):**

| Case | Model & Overrides | Metric to Extract (Middle Layer 15) | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| T5-A | `pillar_5x5x6.stl`, `minimum_sparse_infill_area=15` | Emitted `;TYPE:` for interior fill | *(expected `Sparse infill` — gross 25 > 15!)* | *(expected `Internal solid infill` — post-wall ~11 < 15)* | *(fill)* |
| T5-B | `pillar_3x3x6.stl`, `minimum_sparse_infill_area=15` | Emitted `;TYPE:` for interior fill | *(expected `Internal solid infill`)* | *(expected `Internal solid infill`)* | *(fill)* |
| T5-C | `pillar_3x3x6.stl`, `minimum_sparse_infill_area=0` | Emitted `;TYPE:` (`0` disables conversion) | *(verify `Sparse infill`)* | *(verify `Sparse infill`)* | *(fill)* |

---

### T6 — `#30` + `#40`: `flush_volumes_matrix`, `flush_multiplier`, `grab_length` (`wipe-tower`)

- **In-tree owner & symbols:** `modules/core-modules/wipe-tower/src/lib.rs` (`WipeTower::purge_volume_for`, `WipeTower::purge_depth_for`, `WipeTower::generate_purge_paths`, `wipe-tower.toml`).
- **Canonical oracle to verify verbatim:** `GCode/WipeTower2.cpp::WipeTower2::tool_change` & `Print.cpp` flush-volume calculation.
- **In-tree audit findings:** Check order of `flush_multiplier` vs `grab_length * 2.4` (`(matrix * mult - grab_length * 2.4).max(0.0)`), cross-section constant `2.4` vs `π·(d/2)²`, `minimal_purge_on_wipe_tower` floor, `purge_depth_for` using `line_width` instead of spacing, and **extra prime entity** appended on top of scanlines already summing to `purge_volume`.
- **Synthetic live-differential cases (2-tool `two_blocks_mm.stl`, `enable_prime_tower=1`, `prime_tower_width=35`, `prime_volume=45`, `layer_height=0.2`):**

| Case | Config Override | Metric to Extract (Per-toolchange Wipe Tower extruded mm³ on Layer 2) | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| T6-A | `flush_volumes_matrix=[0, 140, 140, 0]`, `flush_multiplier=1.0`, `grab_length=0` | Total wipe-tower extruded volume (mm³) | *(run in parent)* | *(run in parent)* | *(fill)* |
| T6-B | Same + `flush_multiplier=0.5`, `grab_length=0` | Linear scaling check | *(run in parent)* | *(run in parent)* | *(fill)* |
| T6-C | Same + `flush_multiplier=0.5`, `grab_length=10` | Distinguish `46 mm³` vs `58 mm³` | *(expected `46 mm³` + extra prime)* | *(verify)* | *(fill)* |
| T6-D | `flush_volumes_matrix=[0, 20, 20, 0]`, `flush_multiplier=1.0`, `grab_length=10` | Floor behavior (`0` vs `minimal_purge_on_wipe_tower`) | *(expected `0 mm³`)* | *(verify)* | *(fill)* |

---

### T7 — `#42`: `enable_pressure_advance` + `pressure_advance` (`slicer-gcode`)

- **In-tree owner & symbols:** `crates/slicer-gcode/src/flavor.rs` (`GcodeFlavor::set_pressure_advance`), `crates/slicer-gcode/src/emit.rs` (`DefaultGCodeEmitter::emit_gcode`).
- **Canonical oracle to verify verbatim:** `GCode/GCodeWriter.cpp::GCodeWriter::set_pressure_advance`.
- **In-tree audit findings:** **CONFIRMED BUG** — `GcodeFlavor::set_pressure_advance` hardcodes `M572 D0 S{:.4}` for RepRapFirmware (takes no tool index, emitting `D0` on `T1+`). Also verify `{:.4}` decimal precision and `pa == 0.0` behavior across `marlin2`, `klipper`, `reprapfirmware`.
- **Synthetic live-differential cases (`cube_20x20x4.stl`, single- and 2-tool):**

| Case | Flavor & Overrides | Metric to Extract (Emitted PA G-code lines) | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| T7-A | `gcode_flavor=marlin2`, `enable_pressure_advance=1`, `pressure_advance=0.04` | Exact PA line & placement | *(expected `M900 K0.0400`)* | *(verify)* | *(fill)* |
| T7-B | `gcode_flavor=klipper`, `enable_pressure_advance=1`, `pressure_advance=0.04` | Exact PA line & placement | *(expected `SET_PRESSURE_ADVANCE ADVANCE=0.0400`)* | *(verify)* | *(fill)* |
| T7-C | `gcode_flavor=reprapfirmware`, 2 tools, `enable_pressure_advance=[1,1]`, `pressure_advance=[0.04, 0.06]` | PA lines at start & after `T1` | *(expected `M572 D0 S0.0600` on T1 — BUG!)* | *(expected `M572 D1 S0.06`)* | *(fill)* |
| T7-D | `gcode_flavor=marlin2`, `enable_pressure_advance=1`, `pressure_advance=0.0` | Emitted vs omitted | *(run in parent)* | *(verify)* | *(fill)* |

- **Draft Rule-9 ticket skeleton:** `Pass active tool index into GcodeFlavor::set_pressure_advance so RepRapFirmware emits M572 D<tool>` (`crates/slicer-gcode/src/flavor.rs::GcodeFlavor::set_pressure_advance`).

---

### T8 — `#24`: `staggered_inner_seams` (`seam-placer`)

- **In-tree owner & symbols:** `modules/core-modules/seam-placer/src/lib.rs` (`SeamPlacer::from_config`, `SeamPlacer::run_wall_postprocess`, `stagger_inner_wall`).
- **Canonical oracle to verify verbatim:** `GCode/SeamPlacer.cpp::SeamPlacer::place_seam` / `GCode.cpp` inner-seam stagger.
- **In-tree audit findings:** `stagger_inner_wall` uses unnormalized `toward_corner = in_dir - out_dir` (`* 0.5`, clamped `>= projected_width`) and shifts forward by `depth % circumference`. Verify formula, sign/direction, and multi-wall progression against canonical on a 3-wall cube.
- **Synthetic live-differential cases (`cube_20x20x4.stl`, `wall_loops=3`, `seam_position=rear`, `wall_generator=classic`):**

| Case | Config Override | Metric to Extract (Layer 5: start XY of Outer, Inner 1, Inner 2; arc offset from outer seam) | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| T8-A | `staggered_inner_seams = 0` | Outer, Inner 1, Inner 2 start XY | *(run in parent)* | *(run in parent)* | *(fill)* |
| T8-B | `staggered_inner_seams = 1` | Arc offset & direction of Inner 1 & Inner 2 relative to Outer seam | *(run in parent)* | *(run in parent)* | *(fill)* |

---

### T9 — `#46` + `#74`: `*_filament_id` × 6 & `support_interface_not_for_body` (`slicer-runtime`)

- **In-tree owner & symbols:** `crates/slicer-runtime/src/run.rs` (`parse_support_tool_selection`, `parse_feature_filament_selection`, `resolved_host_options`), `crates/slicer-runtime/src/layer_executor.rs` (`assemble_ordered_entities_with_support_identities`, `feature_tool_for_role`).
- **Canonical oracle to verify verbatim:** `PrintObject.cpp::PrintObject::extruders`, `GCode.cpp::GCode::process_layer_single_object`, `PrintConfig.cpp::handle_legacy`, `GCode/ToolOrdering.cpp::ToolOrdering::collect_extruders`, `GCode.cpp::GCode::process_layer`.
- **In-tree audit findings:** Check missing legacy aliases (`wall_filament`, `sparse_infill_filament`, `solid_infill_filament`), role analogies (`ThinWall`/`GapFill` → outer, `BridgeInfill`/`InternalBridgeInfill` → sparse), and `support_interface_not_for_body` behavior when `support_filament` is explicit vs auto (`0`).
- **Synthetic live-differential cases (2-extruder profile, `filament_density = [1.24, 1.24]`):**

| Case | Model & Overrides | Metric to Extract (Active `T<n>` per `;TYPE:`) | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| T9-A | `cube_20x20x4.stl`, `outer_wall_filament_id=2`, `sparse_infill_filament_id=2`, others `0` | `T` on Outer/Inner/Sparse/Top/Solid | *(expected `T1` outer+sparse, `T0` rest)* | *(verify)* | *(fill)* |
| T9-B | `arch_bridge.stl`, `sparse_infill_filament_id=2`, `outer_wall_filament_id=1`, `enable_support=0` | `T` on `Bridge` / `Internal bridge` | *(expected `T1`)* | *(verify)* | *(fill)* |
| T9-C | `overhang_t.stl`, `enable_support=1`, `support_filament=2`, `support_interface_filament=2`, `support_interface_not_for_body=1` | `T` on `Support` vs `Support interface` | *(expected `Support=T0`, `Interface=T1`)* | *(verify)* | *(fill)* |
| T9-D | Same as T9-C with `support_interface_not_for_body=0` | `T` on `Support` vs `Support interface` | *(expected both `T1`)* | *(verify)* | *(fill)* |

---

### T10 — Boundary, Support & Export Bundle: `#37` (`bridge_no_support`), `#22` (`support_ironing`), `#91` (`gcode_add_line_number`), `#26` (`printable_height`), `#50` (`manual_filament_change`)

1. **`#37` (`bridge_no_support`):** `crates/slicer-core/src/algos/overhang_annotation.rs` (`detect_support_contacts`) subtracts `offset(bridge_polygons, 1.2 mm, Square)` vs canonical `Support/SupportMaterial.cpp::SupportMaterial::detect_overhangs`.
2. **`#22` (`support_ironing` + residual `BASE_SPEED` bug):** `modules/core-modules/support-surface-ironing/src/lib.rs` still divides `support_ironing_speed` (`30.0`) by `BASE_SPEED = 50.0` (`0.6`), while `emit.rs` uses `ironing_speed = 20.0` as base → **`12 mm/s` (`F720`) instead of `30 mm/s` (`F1800`)**! Draft Rule-9 ticket: `Retire residual BASE_SPEED = 50.0 in support-surface-ironing and route support_ironing_speed cleanly in DefaultGCodeEmitter`.
3. **`#91` (`gcode_add_line_number`):** `crates/slicer-runtime/src/run.rs` (`add_line_numbers`) prefixes every line including `;` comments and blank lines with `N<n> `; verify against `GCode/PostProcessor.cpp::gcode_add_line_number`.
4. **`#26` (`printable_height`):** Pre-slice world-space `z_max > printable_height` (default `250.0`, `DEV-167`) vs canonical `Print.cpp::Print::validate` (last layer print Z).
5. **`#50` (`manual_filament_change`):** `crates/slicer-gcode/src/serialize.rs` emits `; MANUAL_TOOL_CHANGE T<n>` and `machine-gcode-emit` skips `change_filament_gcode` on first toolchange vs canonical `GCode.cpp::GCode::_do_toolchange` (`M600` / pause template).

| Case | Ticket | Model & Overrides | Metric to Extract | Port (`pnp_cli`) | OrcaSlicer (`orca-slicer.exe`) | Verdict |
| --- | --- | --- | --- | --- | --- | --- |
| T10-A | `#37` | `arch_bridge.stl`, `enable_support=1`, `bridge_no_support=0` | Support under 10×10 mm bridge span | *(run in parent)* | *(run in parent)* | *(fill)* |
| T10-B | `#37` | `arch_bridge.stl`, `enable_support=1`, `bridge_no_support=1` | Support suppressed under span & abutment margin | *(run in parent)* | *(run in parent)* | *(fill)* |
| T10-C | `#22` | `overhang_t.stl`, `enable_support=1`, `support_ironing=1`, `support_ironing_speed=30`, `ironing_speed=20` | Support ironing move `F` | *(expected `F720` = `12 mm/s` — BUG!)* | *(expected `F1800` = `30 mm/s`)* | *(fill)* |
| T10-D | `#91` | `cube_20x20x4.stl`, `gcode_add_line_number=1` | Prefix on `;` comments & blank lines | *(expected `N1 ; ...`, `N3 `)* | *(verify)* | *(fill)* |
| T10-E | `#26` | `height_boundary.stl` (`10.05 mm`) & `10.00 mm` at `printable_height=10.0`, `layer_height=0.2` | Accept vs reject | *(expected reject `10.05`, accept `10.00`)* | *(verify)* | *(fill)* |
| T10-F | `#50` | 2-tool `two_blocks_mm.stl`, `manual_filament_change=1` | Exact toolchange G-code block | *(expected `; MANUAL_TOOL_CHANGE T1`)* | *(verify `M600` / pause)* | *(fill)* |

---

## 5. Non-Top-Tier Remainder (23 Items Not Re-Verified Now)

### Already Rule-8 live-differential verified at closure (2 items)
- **`#161` (`fan_min_speed` / canonical part-cooling curve):** Complete 5-case live differential recorded in [`161-canonical-part-cooling-model.md`](./161-canonical-part-cooling-model.md).
- **`#179` (`filament_cost` statistics):** Live differential recorded in [`179-implement-filament-cost-statistics.md`](./179-implement-filament-cost-statistics.md).

### High-risk item requiring non-synthetic painted 3MF fixture (1 item)
- **`#150` (`run_phase5_width_limit`):** Requires a 3MF with triangle-subdivided `paint_color` strokes narrower than `mmu_segmented_region_max_width`; area-conservation invariant is pinned by in-tree regression tests.

### Medium-risk items deferred (8 items)
- **`#23` (`min_feature_size`):** Production path was already live; covered by `slicer-core` `--features host-algos` Arachne parity suite.
- **`#27` (`printer_structure`):** Pure enum declaration + template placeholder + `corexy` string gate; no numeric formula.
- **`#47` (`filament_flush_temp`, `filament_flush_volumetric_speed`):** Placeholder-only in canonical (zero slicing-algorithm reads).
- **`#92` (`post_process`):** Host OS shell-out wrapper; intentional security divergence (`DEV-206`: ignores model 3MF `post_process`).
- **`#115` (`support_sharp_tails` retired):** Reduced to documented boolean constant `SHARP_TAIL_OBJECT_BOTTOM_EXCEPTION = true`.
- **`#117` (`silent_mode` per-variant `EstimatorLimits`):** Affects print-time estimate comment only, never toolpaths; human-grilled Q1–Q4.
- **`#132` (`CONFIG_BLOCK` reader contract):** Footer metadata block already audited against `ConfigBase::load_from_gcode_file` acceptance count at closure.
- **`#184` (`fan_max_speed` / `filament_cost` wire spellings):** Ingestion adapters pinned by real Orca 3MF & multi-tool e2e tests; remaining speed `%` coercion bug is audited under **T4 (`#128`)**.

### Low-risk plumbing, defaults, bounds & removals (12 items)
- **`#98`:** Tier-A declaration plumbing only (`#150` owned the behavioural fix).
- **`#110`:** PnP-only module-claim validation (`validate_configured_claim_holders`); no Orca counterpart.
- **`#113`:** Deliberate divergence (`SPEED_BOUNDS` enforcement; canonical has GUI spinner hints only).
- **`#114`:** Pure `sparse_infill_speed` default alignment (`270`) + module `BASE_SPEED` removal (implicitly seen in T1/T4).
- **`#126`:** Superseded and deleted outright by `#162`.
- **`#133`:** Pure upper-bound relaxation (`max = 300.0` removed) + feedrate join.
- **`#134`:** Pure removal of `classic-perimeters` private `BASE_SPEED` double-counting (implicitly seen in T8/T9).
- **`#162`:** Pure dead-code deletion of legacy overlay engine.
- **`#164`:** Pure `outer_wall_speed`/`inner_wall_speed` default alignment (`50 → 60`), already measured on `20mm_cube.obj`.
- **`#168`:** Pure `BASE_SPEED` removal in `traditional-support`, `tree-support`, `top-surface-ironing` (missed 4th module `support-surface-ironing` is caught and escalated under **T10 / `#22`**).
- **`#169`:** Pure upper-bound relaxation (`max = 300.0` removed on host wall speeds).
- **`#185`:** Pure Rule 1 dead-code removal of `overhang_reverse_threshold` (real feature queued in `#186`).
