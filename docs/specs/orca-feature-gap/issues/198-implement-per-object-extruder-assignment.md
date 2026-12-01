# 198 — Implement per-object `extruder` assignment

Type: task
Status: open
Assignee: —
Blocked by: — (gated by `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` implementation; the per-tool/per-extruder axis must exist before a per-object selector has a subject)
Map: ../map.md

## Question

Make canonical `extruder` (`coInt`, 1-based, `0` = inherit; `PrintConfig.cpp`) a
real per-object tool selector instead of the metadata/extension fragment this
port reads today.

Packet [`orca-feature-gaps_57_sequential-print-clearance-validation`](../../../spec_packets/orca-feature-gaps_57_sequential-print-clearance-validation/packet.spec.md)
leaves `extruder` out of scope: the clearance validator reads only the
printer-wide `extruder_clearance_radius`, so a per-object tool assignment does not
change its verdict, and the subject such an assignment selects over (a per-object
tool axis) does not exist yet. This ticket is that Rule 9 deferral's carrier.

### Canonical behaviour (re-derive at claim time)

- `DynamicPrintConfig::normalize_fdm` (`PrintConfig.cpp`) erases `extruder` and,
  when non-zero, propagates the **1-based** value into six feature selectors
  (`sparse_infill_filament_id`, `outer_wall_filament_id`, `inner_wall_filament_id`,
  `internal_solid_filament_id`, `top_surface_filament_id`,
  `bottom_surface_filament_id`) where they are absent or `0`. It deliberately does
  **not** propagate to `support_filament` / `support_interface_filament`.
- `apply_to_print_region_config` (`PrintObject.cpp`) applies object- and
  volume-level `extruder` on top of the region config with an explicit-override
  mask: a non-zero feature id is an explicit override; `0` clears it.
- `auto_assign_extruders` (`Print.cpp`) assigns extruders to multi-volume objects;
  decide whether the port's one-volume-per-object model needs it at all.
- `Print::getObjectExtruderMap` (`Print.cpp`) resolves the first-layer first-wall
  extruder for brim/skirt matching — a consumer to wire only once the emitter has
  a per-object tool identity.

### In-tree anchors

- Today the key exists as 3MF object metadata (`"extruder" =>` in
  `crates/slicer-model-io/src/loader.rs`, with `rebase_authored_extruder_index`
  doing the 1-based → 0-based rebase), as a `RegionMapIR.extensions["extruder"]`
  selector read by `crates/slicer-wasm-host/src/selection.rs`, `dispatch.rs` and
  `crates/slicer-runtime/src/layer_executor.rs`, and as a `HOST_RUNTIME_KEYS` row
  with no default (`crates/slicer-ir/src/resolved_config.rs`).
- ADR-0075 / packet 54 supply `filament_map`, `ConfigScope::Extruder(u32)` and the
  per-tool `ConfigView`; this ticket composes the **object-level selector** on top
  of that axis. Do not duplicate packet 54's scope machinery.
- `FeatureFilamentSelection` / `parse_feature_filament_selection`
  (`crates/slicer-runtime/src/run.rs`) and `feature_tool_for_role`
  (`layer_executor.rs`) are the existing entity-assembly selector chain; the
  per-object value must slot below paint/variant/spatial/modifier overrides, per
  the ADR-0075 precedence.

### Authoring obligations

- Claim only after packet 54 is implemented; re-derive the current extension and
  selector code from disk, not from this ticket.
- A per-object `extruder = 2` on a two-object scene must assign every feature
  selector of that object to tool 2 when no explicit feature override exists, and
  must not touch support selectors; a companion object with no value keeps the
  current fallback.
- Rule 8 differential against the installed `orca-slicer.exe` on a two-object scene
  with distinct per-object extruders.
- Resolved when per-object assignment drives entity tool selection end to end, or a
  re-derived reason shows the port cannot express it.

## Answer
