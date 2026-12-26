# 214 — Re-author retraction emitter and scarf/slope seam (packets 22, 23, 31+32)

Type: task
Status: resolved
Assignee: design sub-agent (Phase 2 SOTA re-authoring)
Blocked by: 159 (resolved 2026-12-02), 171 / packet 54 (`implemented` on `master`)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P6).

- **`_22` and `_23`.** Use per-filament `coFloats` through ADR-0075
  `vector_scope`, not scalar `ResolvedConfig` fields. Use extensions and
  the live per-tool pattern (`tool_extension_f32`,
  `retract_length_for_tool`). Preserve packet 58's by-object Z-hop
  semantics.
- **Merge `_32` into `_31`** as one dedicated scarf/slope packet:
  - The canonical gate is `seam_slope_type`, not the viewer-only
    `has_scarf_joint_seam`.
  - No invented `seam_gap` overlap.
  - Weigh a Rule 4 loop-transform module seam.
  - Specify how per-point Z maps into `GCodeIR`.
  - The canonical flow factor (the `GCode::_extrude` sloped branch) is
    shared with ticket 215.

- *Coordination (added by [212](./212-reauthor-infill-holders.md), 2026-12-10):* packets `orca-feature-gaps_14_top-bottom-surface-keys` and `orca-feature-gaps_64_narrow-internal-solid-concentric` declare `seam_gap` on their fill modules (`float_or_percent`, ratio over `nozzle_diameter`, default `10%`, no min/max), and whichever lands first deletes the `("seam_gap", "10%")` `ORCA_CONFIG_PADDING` row. Any wall-side `seam_gap` reader here must declare an identical table, or, if it promotes the key to a host key, remove the module declarations in the same change.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 22, 23, 31 and 32.

**Late-merge delta ([159](./159-gate-merge-closed-perf-and-proptest-into-branch.md)):** IMEX multi-gantry (`a72bf524`: `imex_*`, `printer_extruder_id`) changes toolchange semantics; account for gantry switches in the retraction/toolchange design.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `retract_after_wipe` (`vector_scope = tool`), `wipe_inward`, and `wipe_inward_distance`.

## Answer

Re-authored all four legacy draft packets into the modern two-file SOTA layout (`packet.spec.md` + `implementation-plan.md`), removing the 12 superseded legacy files (`requirements.md`, `design.md`, `task-map.md`) inside those four packet directories only. No Rust code, `map.md`, or new issue files were touched.

### Re-authored packets

| Packet | Status | Keys | Summary |
| --- | --- | --- | --- |
| [`orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter`](../../../spec_packets/orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter/packet.spec.md) | `draft` | 8 | Re-seated onto `HOST_RUNTIME_KEYS` + ADR-0075 `VectorScope::Extruder` (`TOOL_CAPABLE_SCOPES` so `Extruder(e) < Tool(f)`) and `VectorScope::Tool` (`long_retractions_when_cut`). Zero new typed `ResolvedConfig` fields / zero `RegionMapIR` bump. Fixes singular `[long_retraction_when_cut]` vs plural `[long_retractions_when_cut]` placeholders (`GCode::update_placeholder_parser_with_variant_params` / `GCode::set_extruder` / `WipeTowerIntegration::append_tcr`, `GCode.cpp`), removes `default` from `machine-gcode-emit.toml`, pins canonical `int(floor(v + 0.5))` deretraction rounding (`Extruder::deretract_speed`), inclusive lift bounds (`GCodeWriter::lazy_lift` / `eager_lift`), canonical `last_non_gap_role` tracking for `retract_lift_enforce` (`GCode::retract`), preserves packet 58 `emit_inter_object_block` semantics, and documents IMEX `apply_imex_to_gcode` (`crates/slicer-ir/src/imex.rs`) interaction. |
| [`orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter`](../../../spec_packets/orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter/packet.spec.md) | `draft` | 12 | Re-seated onto `HOST_RUNTIME_KEYS` + ADR-0075 `vector_scope` (zero new typed `ResolvedConfig` fields). Folds ticket `165`'s `retract_after_wipe` (`VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`). Ports canonical three-part wipe split (`Wipe::calculateWipeRetractionLengths`, `Extruder::retract_before_wipe` / `retract_after_wipe`), minimum-travel gate (`GCode::needs_retraction`), layer-change retract (`GCode::change_layer`), firmware `G10`/`G11` mode override, slope-lift trigonometry (`GCodeWriter::travel_to_xyz`), and `z_offset`. Fixes singular `[retraction_distance_when_cut]`/`[retraction_distance_when_ec]` vs plural array placeholders, removes `default` from `machine-gcode-emit.toml`, preserves packet 58 incoming-tool `z_hop_for_tool`, and documents IMEX copy/mirror wipe transform behaviour. |
| [`orca-feature-gaps_31_seam-scarf-joint-emitter`](../../../spec_packets/orca-feature-gaps_31_seam-scarf-joint-emitter/packet.spec.md) | `draft` | 17 | Merges legacy `_31` (7 generation keys; viewer-only `has_scarf_joint_seam` excluded) + legacy `_32` (8 keys) + folded ticket `165` keys `wipe_inward` and `wipe_inward_distance` (2 keys). Re-seated onto `HOST_RUNTIME_KEYS` (`VectorScope::None`, zero `ResolvedConfig` typed fields, zero `GCodeIR` bump, zero `machine-gcode-emit.toml` edits). Uses canonical `seam_slope_type` gate (`GCode::extrude_loop`), canonical `ExtrusionLoopSloped` ramp builder (no invented `seam_gap` overlap), `GCodeCommand::Move` per-point Z mapping with 2D-XY E arithmetic (`GCode::_extrude`), shared flow-factor chain with ticket `215`, `seam_gap` contract matching packets `14` and `64`, Rule 4 weighing of Option A (emitter stage) vs Option B (`Layer::SeamLoopTransform`) vs Option C (`PostPass::GCodePostProcess`), and deletion of all 12 active `ORCA_CONFIG_PADDING` twins (noting live `("wipe_on_loops", "0")`, not `"1"`). |
| [`orca-feature-gaps_32_seam-slope-wipe-emitter`](../../../spec_packets/orca-feature-gaps_32_seam-slope-wipe-emitter/packet.spec.md) | `superseded` | 0 (8 moved) | Clean two-file tombstone (`superseded_by: orca-feature-gaps_31_seam-scarf-joint-emitter`) with full key-disposition crosswalk proving zero dropped keys. |

### Rule 8 & Rule 9 follow-ups returned to coordinator for sequential ID assignment

1. **IMEX gantry-switch retract/unretract synthesis** (`crates/slicer-ir/src/imex.rs::apply_imex_to_gcode`, `printer_extruder_id` vs `filament_map`).
2. **`long_retractions_when_ec` placeholder-only key** (`coBools`, `nullable = true`; zero slicing-pipeline geometry read in `src/libslic3r/`).
3. **Viewer-only flags `has_scarf_joint_seam` (`GCodeProcessor::apply_config`) and `GCodeProcessorResult::long_retraction_when_cut` (`GCode::do_export`)** (deferred while PnP has no `GCodeProcessor` viewer pipeline; residual `("has_scarf_joint_seam", "0")` stays in `ORCA_CONFIG_PADDING`).
4. **Full helical `z_hop_types = "spiral"` emission and `spiral_lift_fits_printable_area` check** (`GCodeWriter::lazy_lift` / `eager_lift`, `GCodeWriter.cpp`).
5. **Continuous `seam_overhang` mm output from `seam-placer`** (`SeamPlacer::place_seam`, `SeamPlacer.cpp`; replaces packet `31`'s conservative `Point3WithWidth::overhang_quartile` mapping for `scarf_overhang_threshold`).

### Verified highlights

- All canonical OrcaSlicer citations come directly from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (zero line numbers).
- Every in-tree path and symbol cited was verified against disk.
- Every verification command tees to `target/test-output.log` and asserts `rg 'test result: ok\. [1-9]'` (`docs/22_test_quality.md`).
- Zero declaration-only keys remain in any active packet (`has_scarf_joint_seam` and `long_retractions_when_ec` excluded via Rule 9 ticket drafts).
- `seam_gap` matches packets `14` and `64` byte-for-byte (`float_or_percent`, `base_key = "nozzle_diameter"`, `default = "10%"`, `min = 0.0`, no `max`, `denied_scopes = ["tool"]`).
