# 216 — Re-author G-code output modes, arc fitting and PressureEqualizer (packets 24, 25, 30, 36)

Type: task
Status: resolved
Assignee: design sub-agent
Blocked by: 159 (resolved 2026-12-02)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P8).

- **`_24`.** Drop `gcode_flavor`, which is live.
  - Key object labels on packet 58's `;OBJECT:<id>` per-instance seam.
  - `support_object_skip_flush` stays with 203.
  - `reduce_infill_retraction` may land directly.
- **`_25`.** The SpiralVase post-stage.
  - Claim forcing goes through selector values.
  - The legacy spelling goes through `CONFIG_KEY_ALIASES`.
  - Verify any slicing-side changes canonical makes in spiral mode.
- **`_30`.** `resolution` is dissolved (already live at the canonical site).
  Author `enable_arc_fitting` only: the ArcFitter G2/G3 conversion plus the
  `0.2 × resolution` tightening in the perimeter modules.
- **`_36`.** Re-seat PressureEqualizer as a module-claimed
  `PostPass::GCodePostProcess` stage (Rule 4), not a host special case.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 24, 25, 30 and 36.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** upstream ticket 11 added the `gcode-postprocess-plugin` world plus `slicer:plugin-pages@1.0.0` (`e5da8dca`). PressureEqualizer (36) should target this module seam.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `gcode_skip_config_block` (`coBool` `false`, Tier A, `GCode::_do_export` — eligible for direct impl).

## Answer

Resolved 2026-12-25. All four packets are re-authored into the two-file SOTA layout (`packet.spec.md` + `implementation-plan.md`), with superseded legacy `requirements.md`, `design.md`, and `task-map.md` removed. Every in-tree symbol and path was verified against `D:\slicerProject\pinch_n_print_cli`, and every canonical declaration/consumer was verified against `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (cited by file + function name, no line numbers).

### Packet summaries

1. **[`orca-feature-gaps_24_gcode-output-emitter-modes`](../../../spec_packets/orca-feature-gaps_24_gcode-output-emitter-modes/packet.spec.md)** (5 retained keys, zero declaration-only)
   - Dropped `gcode_flavor` (already live in `HOST_RUNTIME_KEYS`, `machine-gcode-emit.toml`, `run.rs`, and `GcodeFlavor` in `crates/slicer-gcode/src/flavor.rs`).
   - Kept `support_object_skip_flush` with ticket [203](./203-by-object-m624-skip-flush-mask.md); returned `filename_format` to host-export/CLI (`Cmd::Slice` in `crates/pnp-cli/src/main.rs`).
   - Folded `gcode_skip_config_block` (`coBool`, `false`, `GCode::_do_export` in `GCode.cpp`) from [165](./165-audit-post-snapshot-upstream-additions.md) — gated inside `ThumbnailAwareSerializer::serialize_gcode` (`crates/slicer-gcode/src/serialize.rs`); eligible for direct implementation.
   - Re-seated `exclude_object`, `gcode_label_objects`, `gcode_comments`, and `gcode_skip_config_block` on `HOST_RUNTIME_KEYS` (zero new typed `ResolvedConfig` fields, preserving `RegionMapIR` postcard layout).
   - Keyed object labels/markers on packet 58's `;OBJECT:<id>` sentinel in by-object mode (emitting start labels immediately *after* `;OBJECT:<id>` so `machine-gcode-emit`'s splice site before `;OBJECT:<id>` stays intact) and on `PrintEntity.region_key.object_id` contiguous runs in by-layer mode.
   - Kept `reduce_infill_retraction` in `modules/core-modules/path-optimization-default` (eligible for direct implementation), added canonical `sparse_infill_density > 0` gate (`GCode::needs_retraction`), and scheduled deletion of `("reduce_infill_retraction", "0")` from `ORCA_CONFIG_PADDING` (S4 canary compliance).
   - Added Rule 8 live differential plan against `C:\Program Files\OrcaSlicer\orca-slicer.exe` and `docs/22_test_quality.md`-compliant verification commands.

2. **[`orca-feature-gaps_25_spiral-vase-modes`](../../../spec_packets/orca-feature-gaps_25_spiral-vase-modes/packet.spec.md)** (5 retained keys, zero declaration-only)
   - Routed legacy `spiral_vase` → `spiral_mode` through `CONFIG_KEY_ALIASES` (`crates/slicer-ir/src/config_schema.rs`, paired with `reject_alias_conflicts` in `crates/slicer-scheduler/src/config_resolution.rs`).
   - Registered `spiral_mode` as `selector: true` in `HOST_RUNTIME_KEYS` (matching `wall_generator` precedent, driving `execution_plan_live.rs` → `dedup_same_claim_modules_with_typed_wall_generator`) and the four companion keys (`spiral_mode_smooth`, `spiral_mode_max_xy_smoothing`, `spiral_starting_flow_ratio`, `spiral_finishing_flow_ratio`) as `HOST_RUNTIME_KEYS` extensions (no new typed `ResolvedConfig` fields).
   - Scheduled deletion of `("spiral_mode", "0")` from `ORCA_CONFIG_PADDING` and removal of `("spiral_mode", "spiral_vase")` from `ORCA_CONFIG_ALIAS_KEYS` (`crates/slicer-gcode/src/serialize.rs`).
   - Verified slicing-side `spiral_mode` consumers directly in `OrcaSlicerDocumented`: classic-forcing (`PerimeterGenerator.hpp`, live), `alternate_extra_wall` suppression (`classic-perimeters`, live), `G2`/`G3` suppression (`GCode::_extrude`, `Layer::simplify_support_*`), `Print::validate` (copy count, `filament_is_mixed`, `Layer::is_perimeter_compatible`), and `PrintObject.cpp` / `Fill/Fill.cpp` (`interface_shells` suppression, `bottom_shell_layers` cap, top-ironing rule).
   - Corrected default `0.0` flow-ratio semantics to match canonical `SpiralVase::process_layer` (`0% → 100%` and `100% → 0%`) rather than inventing "`0` disables the ramp", and closed the `!spiral_mode` clause in `modules/core-modules/machine-gcode-emit/src/lib.rs` (manifest entry without `default`, S9).
   - Added Rule 8 live differential plan and `docs/22_test_quality.md` compliance.

3. **[`orca-feature-gaps_30_quality-precision-emitter`](../../../spec_packets/orca-feature-gaps_30_quality-precision-emitter/packet.spec.md)** (1 retained key: `enable_arc_fitting`; `resolution` dissolved)
   - Dissolved `resolution` (already live via `ResolvedConfig::resolution()`, `RESOLUTION_FLOOR_MM = 0.001`, `slicer_sdk::contour_resolution::tolerance_units`, both perimeter modules, and `ORCA_CONFIG_ALIAS_KEYS`); left `tolerance_for_role` (`crates/slicer-gcode/src/serialize.rs`) untouched.
   - Registered `enable_arc_fitting` in `HOST_RUNTIME_KEYS`, scheduled deletion of `("enable_arc_fitting", "0")` from `ORCA_CONFIG_PADDING`, and omitted module `default` in both perimeter manifests (S4/S8/S9).
   - Added `0.2 × resolution` tightening when `enable_arc_fitting && !has_fuzzy_skin` in **both** `modules/core-modules/classic-perimeters/src/lib.rs` and `modules/core-modules/arachne-perimeters/src/lib.rs` (matching `PerimeterGenerator::process_classic` and `process_arachne` in `PerimeterGenerator.cpp`).
   - Added XY-plane `crates/slicer-gcode/src/arc_fitter.rs` emitting `G2`/`G3` `Raw` commands with active `M83`/`M82` E accounting, bypassing `spiral_mode = true`, travel moves, `order_lock`, and non-constant-Z segments.
   - Dropped stale `DEV-176` reservation (S5). Added Rule 8 live differential plan.

4. **[`orca-feature-gaps_36_speed-advanced-emitter`](../../../spec_packets/orca-feature-gaps_36_speed-advanced-emitter/packet.spec.md)** (3 retained keys, zero declaration-only)
   - Re-seated `PressureEqualizer` as a standalone `PostPass::GCodePostProcess` WASM core module `modules/core-modules/pressure-equalizer` (`com.core.pressure-equalizer`), targeting `slicer:root/gcode-postprocess-plugin` (`crates/slicer-schema/wit/root.wit`) and exporting `slicer:plugin-pages/pages@1.0.0` (`"status"` JSON page), per Rule 4 and ticket 159's late-merge delta.
   - Kept all three keys module-owned in `pressure-equalizer.toml` (`compatibility.before = ["com.core.machine-gcode-emit"]`); zero `ResolvedConfig` / `HOST_RUNTIME_KEYS` entries and zero `ORCA_CONFIG_PADDING` twins.
   - Documented that `postpass_preserves_kinematics` (`crates/slicer-runtime/src/postpass.rs`) already invalidates the cached `GCodeEmit` estimate automatically when `F` or `Move` count changes (zero edits to `postpass.rs` or `estimator.rs`).
   - Documented WIT reality check: `gcode-move-cmd` carries `role` (not `overhang_quartile`), and `ExtrusionRole::OverhangPerimeter` awaits ticket [189](./189-implement-canonical-overhang-wall-geometric-split.md); `external_only` gates on `ExtrusionRole::OuterWall` today and automatically picks up `OverhangPerimeter` when ticket 189 lands with zero WIT bump.
   - Verified canonical math in `PressureEqualizer.cpp` (`slope * 60 * 60`, `NON_TRIVIAL_RATE_DELTA = 10`, `max_look_back_limit = 128`, `max_ignored_gap_between_extruding_segments = 3`, accel-then-decel peak test, `M82`/`M83` bridged via `dispatch.rs`).
   - Dropped stale `DEV-182` reservation (S5). Added Rule 8 live differential plan.

### Deferred / follow-up ticket drafts (forwarded to coordinator for sequential ID assignment)

- Strict unknown-value rejection for `gcode_flavor` (`GcodeFlavor::from_config_str` currently warns and falls back to `Marlin`).
- `filename_format` host-export template expansion in `pnp_cli` (`Cmd::Slice` in `crates/pnp-cli/src/main.rs`).
- Per-instance copy exclusion identity in `LayerCollectionIR` + Klipper `EXCLUDE_OBJECT_DEFINE` `CENTER=`/`POLYGON=` metadata.
- `spiral_mode` `filament_is_mixed` validation (`Print::validate`) and `PrintObject` `interface_shells` / `bottom_shell_layers` cap / `Fill.cpp` top-ironing spiral rules.
- Retire legacy `spiral_vase` alias from `CONFIG_KEY_ALIASES` after transition window.
- Support / wipe-tower / spiral-travel arc-fitting fan-out (`Layer::simplify_support_*`, `LayerRegion.cpp`, `WipeTower*`, `GCodeWriter::_spiral_travel_to_z`) and `estimator.rs` `Raw` `G2`/`G3` arc-length parsing (if absent).

Note: `map.md` update and sequential ticket creation were handed back to the coordinator per parallel-authoring concurrency rules.
