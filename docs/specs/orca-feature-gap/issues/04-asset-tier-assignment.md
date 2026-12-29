# Asset — Cost-tier rubric and tier assignment (ticket 04)

Derived from ticket 03's scoped list (414 keys) by applying the rubric below.
**Amended by ticket 07: +2 keys** — `ironing_type` and `support_ironing`
reclassified from 03's "already implemented (narrowed)" rows to genuine gaps
(see 07's answer). **Amended by ticket 99: +2 keys** — `fan_max_speed` and
`fan_min_speed` reclassified from false gaps (rename-exposed percent-vs-raw
scale deviation). Tier counts below include both amendments.
Every owner was **verified against the code** — first by read-site inspection
in PnP, then by **five adversarial review passes against canonical
OrcaSlicer** (parallel reviewers, each tracing canonical consumers). The
reviews corrected ~90 placements and ruled 11 keys out of scope. This asset
reflects the final converged map — pass 5 confirmed convergence (30-key
sample, zero real findings).

## The rubric

### Tier A — plumbing into an existing decision point

The owning module/crate exists **and** the decision point exists (the
behaviour is already implemented — under a different key, a typed
`ResolvedConfig` field, or a hardcoded path). Work: declare the key in the
owner's manifest + wire it to the existing decision point. No IR change, no
WIT change, no new module.

Detection (mechanical proxy, refined at authoring time): the owner reads a
sibling key from the same Orca section — exact Orca name or a Pinch rename
(03's alias table). The proxy sizes the queue; it is not a proof. Each packet
verifies its own keys' decision points at authoring time (in-map execution).

### Tier B — new logic in an existing owner

The owner exists (assigned at the correct seam) but the decision point does
not. Work: new behaviour inside the owner. No new module.

### Tier C — new module at a new seam

No existing owner at the correct seam. Work: a new core-module (granular —
one feature per module, per the effort's modularity principle), plus an ADR
where the repo gates new surfaces. New modules are **plural and
feature-coherent**, not one catch-all.

### Tier D — deferred (fog)

The seam itself is unresolved. **Emptied 2026-11-27 by [ticket 172](./172-triage-tier-d-per-filament-keys-into-packets.md):** ADR-0075 settled the per-filament model (two-tier `Extruder(u32)` / `Tool(u32)` scopes + registry-driven `vector_scope` Orca array explosion), and all 47 formerly deferred keys were re-verified against the oracle, re-tiered, and dispositioned — 2 to A (`filament_max_volumetric_speed`, already live; `filament_cost`, existing statistics block) and 45 to B. No key remains in Tier D. `04`'s original definition (per-filament config model fog) is retained here for history.

### Out of scope (X)

Keys ruled out by the reviews and the human: dead-in-canonical (OrcaSlicer
itself never reads them in the pipeline), preset-management (matching
ticket 03's ruling), and dead alternate spellings. 11 keys at 04's closure;
the scoped target earns its 12th at ticket 89 (`default_nozzle_volume_type`,
preset-management) — see Tier counts and the `default_nozzle_volume_type`
row; the arithmetic at HEAD is 403 + ticket 07's two reclassified ironing
keys + ticket 99's two fan-scale reclassifications + ticket 46's three
source-missing `*_filament_id` siblings − ticket 89's preset-management
`default_nozzle_volume_type` − ticket 98's two already-live
`mmu_segmented_region_*` keys = **407**.

### Special rulings

- **ResolvedConfig-only keys** (5): `disable_m73`, `filament_density`,
  `filament_diameter`, `mmu_segmented_region_interlocking_depth`,
  `mmu_segmented_region_max_width` are implemented via typed fields and
  consumed at decision points, but are **not declared in any module
  manifest** — a contract violation. They are Tier A work: declare in the
  owning module's manifest + wire. (User ruling, ticket 04 session.)
  **This ruling was right and the per-key tier table was wrong** — the table
  filed the two `mmu_segmented_region_*` keys as Tier C new-module work
  (P91) anyway. Ticket 98 re-derived them and corrected both rows to A.
  **Amended by ticket 98 on where "declare" lands:** where the consumer is a
  host built-in rather than a module (as it is for the two
  `mmu_segmented_region_*` keys — `run_phase5_width_limit` in
  `crates/slicer-core/src/algos/paint_segmentation/`), the declaration home is
  `docs/config/host-keys.toml` `[resolved_config]`, whose stated purpose is
  host-registered keys in no module manifest and whose
  `host_keys_doc_lock_tdd.rs` lock test ties each documented default to the
  live `ResolvedConfig::default()`. Declaring a host built-in's key on an
  unrelated module manifest would be the map's "re-derive the owner" error
  (old packet 96 planned exactly that, onto `mesh-segmentation`; it never
  landed and should not). The remaining three keys in this list are
  unadjudicated.
- **Tie-breaker within a tier:** owning module — keeps each owner's diff
  local across the whole queue. (User ruling.)
- **Decision-point detection:** mechanical proxy (sibling-key read) for the
  bulk; the ambiguous remainder is flagged for per-key judgment at
  packet-authoring time. (User ruling.)
- **`hole_to_polyhole_max_edges`** — a 4th polyhole key exists in canonical
  but is missing from the 414 inventory (ticket 01 blind spot). Flagged for
  the inventory; not added to the queue here.
- **Citation fixes** (owners unchanged): `has_scarf_joint_seam` consumer is
  `GCodeProcessor.cpp` (layer-tag detection), not `extrude_loop`;
  `extruder_ams_count` consumer is `ToolOrdering::build_filament_group_context`
  → `FilamentGroupUtils::calc_max_group_size`, not `calc_extruder_count`;
  `default_bed_type`'s function is defined in `Preset.cpp` (preset-management),
  called from GUI.

## Tier counts

*(Reconciled 2026-12-04 after tickets [167](./167-rule-on-input-shaping-divergence.md) [+6], [166](./166-queue-pre-snapshot-source-omissions.md) [+21], and [165](./165-audit-post-snapshot-upstream-additions.md) [+59 = 57 new gaps + 2 newly carried reconciliations `hole_to_polyhole_max_edges` & `initial_layer_fan_speed`]; also reconciles pre-existing `04` header drift on `brim_ears` `A→X` [ticket 12] and `mmu_segmented_region_*` [−2, ticket 98]. Full per-key additions live in [166-asset-pre-snapshot-queue-plan.md](./166-asset-pre-snapshot-queue-plan.md) §5 and [165-asset-post-snapshot-upstream-additions.md](./165-asset-post-snapshot-upstream-additions.md).)*

| Tier | keys | meaning |
|---:|---:|---|
| A | 121 | plumbing into an existing decision point (`114` reconciled pre-166 baseline + `3` from 166 [`#226`] + `4` from 165 [`#229` lightning ×3, `gcode_skip_config_block`]) |
| B | 322 | new logic in an existing owner (`279` reconciled pre-166 baseline + `6` from 167 [`input_shaping_*` → `#215`] + `11` from 166 + `26` from 165 [incl. `initial_layer_fan_speed` carried in `#181`, 15 clear-cut folds/new, 3 fast-purge `#233`, 7 H2C/Type1 B-tier]) |
| C | 50 | new granular modules (`14` reconciled pre-166 baseline + `7` from 166 [`#228` ZAA ×4 + P07 ripple ×3] + `29` from 165 [`hole_to_polyhole_max_edges` carried in `#217`, `#234` mixed-color ×8, `#235` multi-nozzle engine ×20]) |
| D | 0 | deferred — emptied 2026-11-27 by ticket 172 |
| X | 40 | out of scope (`13` pre-165 [incl. `brim_ears` `A→X` ticket 12] + `27` from 165 [24 Rule-3 dead + 2 plugin machinery + 1 Bambu `farthest_point_timelapse`]) |
| **in scope** | **493** | `407` reconciled pre-166 baseline + `6` (`#167`) + `21` (`#166`) + `59` (`#165`) = **493** |

## Owner map (verified + five times adversarially reviewed)

| Section | Tier | Owner | Evidence |
|---|---|---|---|
| Support / Support, Interface, Raft, Advanced, Support filament | A/B | support-planner | canonical consumers in SupportMaterial.cpp / TreeSupport.cpp / SupportCommon.cpp / Slicing.cpp |
| Support / Tree supports | B | tree-support | canonical consumers in TreeSupport.cpp / TreeSupport3D.cpp / TreeSupportCommon.hpp |
| Support / Support ironing | A/B | support-surface-ironing | `support_ironing_pattern` in SupportParameters.hpp; `support_air_filtration` is emission-time → emitter |
| Multimaterial / Prime tower | A/B | wipe-tower | canonical consumers in WipeTower2.cpp / WipeTower.cpp ctors; `manual_filament_change` + `single_extruder_multi_material_priming` are emission-time → emitter |
| Multimaterial / Flush options | B | wipe-tower + tool-ordering + emitter | `flush_multiplier`/`flush_volumes_matrix` in WipeTower2.cpp; `flush_into_*` in ToolOrdering.cpp; `filament_flush_*` in GCode.cpp |
| Extruder / Nozzle / MMU Hardware | B | wipe-tower + emitter | cooling-tube/parking/ramming in WipeTower2.cpp; `grab_length`/`start_end_points` in GCode.cpp toolchange |
| Extruder / Nozzle / Retraction | B | **crates/slicer-gcode** | canonical `GCode::retract`/`GCode::travel`/`GCodeWriter::retract` — emission-time, NOT path-optimization |
| Quality / Seam | A/B | **crates/slicer-gcode** (16) + seam-placer (1) | canonical `GCode::extrude_loop` clipping + `GCodeProcessor.cpp`; only `staggered_inner_seams` in SeamPlacer.cpp |
| Quality / Ironing | A | top-surface-ironing + support-surface-ironing | canonical `Fill.cpp::Layer::make_ironing` |
| Quality / Layer height | B | tool-ordering | canonical `ToolOrdering.cpp::apply_first_layer_order`; 2 keys out of scope (dead spellings) |
| Quality / Walls and surfaces | B | crates/slicer-gcode (flow scaling, travel, ordering) + ticket 124 (`extruder` — **P80 dissolved, folded into 124** by ticket 87, 2026-09-10: canonical's `extruder` assigns objects/volumes to tools and normalises onto the six `*_filament_id` selectors (`apply_to_print_region_config` + `normalize_fdm`, `PrintObject.cpp`; ticket 46's runtime seam already resolves those), so a standalone packet would be declaration-only (rule 1); the per-object identity the assignment needs is 124's sequential-printing feature) | canonical `GCode::_extrude` mm3_per_mm scaling, `AvoidCrossingPerimeters.cpp`, `Print.cpp` per-object extruder |
| Quality / Wall generator — Arachne | A | arachne-perimeters | `min_feature_size` in Arachne/WallToolPaths.cpp |
| Quality / Line width | B | support-planner | `support_line_width` in Flow.cpp / TreeSupport.cpp (support flow) |
| Quality / Overhangs | B | `com.core.conical-overhang` (`PrePass::SliceTransform`) | canonical `PrintObjectSlice.cpp::apply_conical_overhang` |
| Quality / Bridging | B (split) | pattern keys (2) → infill modules; bridge-over-infill (3) → host prepass qualification + InfillPostProcess construction seam; bridge-angle + flow (2) → perimeters/emitter; perimeter (1) → classic/arachne | canonical `Fill.cpp::Layer::make_fills`, `PrintObject.cpp::bridge_over_infill`, `GCode::_extrude`, `PerimeterGenerator::process_no_bridge`, `LayerRegion.cpp` |
| Quality / Precision | C/B | new modules: elefant-foot (2), polyhole (3), contour-compensation (2); `enable_arc_fitting` → emitter (`crates/slicer-gcode`) + both perimeter modules (`classic-perimeters`, `arachne-perimeters`); `precise_z_height` → layer-planner; `resolution` → **dissolved (already live)** in `ResolvedConfig`/`slicer-sdk::contour_resolution`/both perimeter modules (re-adjudicated in ticket 105) | canonical `PrintObject::slice` transforms; arc fitting is G2/G3 emission plus the `0.2 × resolution` perimeter simplification tightening; z-height is layer-z generation |
| Others / Fuzzy Skin | A | fuzzy-skin | canonical `Feature/FuzzySkin/FuzzySkin.cpp::apply_fuzzy_skin` |
| Others / Brim, Skirt | A | skirt-brim | canonical `Brim.cpp::make_brim`, `Print.cpp::_make_skirt`, `GCode.cpp::generate_skirt` |
| Cooling / Notes | A/B | part-cooling (17) + tool-ordering (1) + layer-planner (1) | canonical CoolingBuffer.cpp / GCode.cpp emission-time cooling; `max_layer_height` in ToolOrdering.cpp; `min_layer_height` in Slicing.cpp |
| Strength / Infill, pattern-specific | A | infill modules | canonical `Fill.cpp::group_fills` |
| Strength / Top/bottom shells | A/B | infill modules (pattern/density) + object-level solid-fill planning (thickness) | canonical `Fill.cpp::group_fills` vs `PrintObject.cpp::discover_vertical_shells` |
| Strength / Advanced (Strength) | B | infill modules + object-level planning | `combine_infill`, `discover_vertical_shells` in PrintObject.cpp |
| Others / Special mode | B | emitter (spiral, timelapse) + **slicer-core prepass** (`slicing_mode`; owner corrected from layer-planner — no slicing behaviour lives in that module) + ticket 124 sequential printing (`print_sequence`, folded from P69 at claim time) + wipe-tower (timelapse_type) | canonical SpiralVase.cpp, Print.cpp object ordering, PrintObjectSlice.cpp; `spiral_mode` is cross-cutting; `slicing_mode` lands in the prepass mesh-slice fill-rule union (packet `296-slicing-mode`) |
| Speed / Acceleration, Jerk, Advanced, Other layers, Initial layer | B | **crates/slicer-gcode** (host emitter) | canonical `GCode::_extrude`, `GCodeWriter::set_print_acceleration` / `set_jerk_xy`, PressureEqualizer.cpp |
| Others / G-code output | B | crates/slicer-gcode (6) + host export orchestration (1) | canonical GCodeWriter.cpp, GCode.cpp, Print.cpp::output_filename; `gcode_add_line_number` is GUI post-processor → host export |
| Others / Post-processing Scripts | B | host export orchestration (crates/slicer-runtime) | canonical GUI/PostProcessor.cpp::run_post_process_scripts |
| Printer / Machine / Motion limits, Timing, Resonance, Bed mesh | B | crates/slicer-gcode | canonical `GCode::print_machine_envelope` (M201/M203), GCodeProcessor.cpp, GCode.cpp G29 |
| Printer / Machine / Power / recovery | A/B | crates/slicer-gcode | `disable_m73` consumed in emit.rs; canonical GCodeWriter::set_m73; envelope + recovery emission built by packet 267 (mixed A/B) |
| Printer / Machine / Printer identity | A | crates/slicer-gcode | `printer_model`/`printer_structure` in GCode.cpp / GCodeProcessor.cpp; 3 keys out of scope (preset-management) |
| Printer / Machine / Print volume | A/B | wipe-tower + crates/slicer-gcode + print/orchestration | `bed_shape` read by wipe-tower; `printable_height` in emitter; clearance keys in Print.cpp arrangement |
| Extruder / Nozzle / Extruder geometry, Nozzle, Pressure advance | B | crates/slicer-gcode + config-resolution + tool-ordering + skirt-brim | canonical GCode.cpp toolchange, GCodeProcessor.cpp, AdaptivePAProcessor.cpp; `extruder_ams_count`/`nozzle_volume_type` in ToolOrdering.cpp; `default_nozzle_volume_type` in PresetBundle.cpp; `nozzle_height` in Print.cpp skirt check |
| Multimaterial / Ooze prevention | B | crates/slicer-gcode | canonical `GCode::OozePrevention::pre_toolchange` |
| Calibration / Flow / PA calibration | B | infill modules | canonical `FillBase.cpp::fill` |
| Multimaterial / Multimaterial advanced | C/B | new interlocking module (6), new mmu-segmented-region module (2); `interface_shells` → classic-perimeters; `support_object_skip_flush` → emitter | canonical InterlockingGenerator.cpp (Feature/Interlocking/), MultiMaterialSegmentation.cpp, PrintObject.cpp, GCode.cpp |
| Filament / Notes, Bed temperature, Temperature (Nozzle), Filament for Features | B/A | Tier D emptied 2026-11-27 by [ticket 172](./172-triage-tier-d-per-filament-keys-into-packets.md): 12 plate-temperature vectors → ticket 138; `idle_temperature` → ticket 139; 16 wipe-tower/SEMM values → ticket 119; 3 temperature controls → ticket 173; 3 flow/speed keys → ticket 174; 2 shrinkage keys → ticket 175; `filament_soluble`/`filament_is_support` → ticket 176; `filament_type` + 2 temperature ranges → ticket 177; 3 ironing overrides → ticket 178; `filament_cost` → ticket 179; `filament_max_volumetric_speed` is already live (A) | ADR-0075 two-tier model: all surviving keys are `vector_scope = tool` except `filament_cost` (whole-list, indexed by tool); `default_bed_type`/`support_chamber_temp_control` remain GUI-only |

## Adversarial review corrections (five passes, summary)

**Pass 1** (six reviewers) corrected ~50: flow-ratio keys (15) are
emission-time scaling; spiral keys (5) are emission-time; shell thickness /
infill combination (6) are object-level planning; `enable_arc_fitting` is
G2/G3 emission; toolchange keys (6) are emission-time; `flush_into_*` (3) are
tool-ordering; `print_sequence`/`slicing_mode` are object-ordering / slicing
prepass; 11 filament keys are global; bridging split refined.

**Pass 2** (three reviewers) corrected the corrections: Seam (16/17) and
Retraction (20) are emission-time; print-volume clearance keys (3) are
arrangement; 5 tree-support keys are live (not config-only); **9 keys ruled
out of scope** (user ruling); `precise_z_height` folded into layer-planner;
`spiral_mode` recorded cross-cutting.

**Pass 3** (three reviewers) corrected 7: `post_process` +
`gcode_add_line_number` are host-export (GUI post-processor in canonical);
`extruder_ams_count` + `nozzle_volume_type` are tool-ordering;
`default_nozzle_volume_type` is config-resolution; `nozzle_height` is
skirt-brim; `bridge_angle` is consumed in LayerRegion.cpp + PerimeterGenerator.cpp
(config value), not the fill stage.

**Pass 4** (two reviewers) corrected 5: `max_layer_height` is tool-ordering;
`min_layer_height` is layer-planner; `support_multi_bed_types` is
print/orchestration; `default_bed_type` + `support_chamber_temp_control` have
no pipeline consumer → out of scope (matching the established classes).

**Pass 5** (two reviewers) — **converged**: all pass-4 corrections
re-verified and confirmed; 30-key random-sample audit found zero real
findings (the one flagged row was a stale-asset artifact).

## Per-key assignment


### Calibration / Flow / Pressure advance calibration
| `calib_flowrate_topinfill_special_order` | B | infill modules (FillBase.cpp) |

### Cooling / Notes
| `activate_air_filtration` | A | part-cooling (emission-time cooling) |
| `activate_chamber_temp_control` | A | part-cooling (emission-time cooling) |
| `additional_cooling_fan_speed` | A | part-cooling (emission-time cooling) |
| `auxiliary_fan` | A | part-cooling (emission-time cooling) |
| `complete_print_exhaust_fan_speed` | A | part-cooling (emission-time cooling) |
| `dont_slow_down_outer_wall` | A | part-cooling (emission-time cooling) |
| `during_print_exhaust_fan_speed` | A | part-cooling (emission-time cooling) |
| `fan_cooling_layer_time` | A | part-cooling (emission-time cooling) |
| `fan_kickstart` | A | part-cooling (emission-time cooling) |
| `fan_max_speed` | B | part-cooling (emission-time cooling) | (ticket 99 finding — rename exposed percent-vs-raw scale gap; Orca 0–100 % vs Pinch raw 0–255) |
| `fan_min_speed` | B | part-cooling (emission-time cooling) | (ticket 99 finding — same scale gap; key declared but never read; wire to consumer via P01's reduce_fan_stop_start_freq work) |
| `fan_speedup_overhangs` | A | part-cooling (emission-time cooling) |
| `fan_speedup_time` | A | part-cooling (emission-time cooling) |
| `full_fan_speed_layer` | A | part-cooling (emission-time cooling) |
| `internal_bridge_fan_speed` | A | part-cooling (emission-time cooling) |
| `ironing_fan_speed` | A | part-cooling (emission-time cooling) |
| `max_layer_height` | B | tool-ordering (ToolOrdering.cpp calc_max_layer_height) — **blocked, unimplemented** by ticket 69: per-extruder `coFloats` vector (`0` = auto → `0.75 × nozzle_diameter[i]`) whose every live consumer rides a missing subsystem — tower partitions (purge-only tower, no partitions/idle layers/marking; sequences after ticket 122), skirt intermediate marking (skirt emits first-N-layers by count), slicing min/max envelope (uniform layer steps, no variable profile; canonical's own adaptive switch commented out); `Print.cpp::object_skirt_offset` is a named non-borrow (offset never reaches skirt gen — ticket 32; its live caller is ticket 124's validator). No per-extruder vector model (`nozzle_diameter` is an `extensions` scalar); re-filed as ticket 141, blocked on 122 + 125 |
| `min_layer_height` | B | layer-planner (Slicing.cpp min_layer_height_from_nozzle) — **blocked, unimplemented** by ticket 75: per-nozzle `coFloats` (default `{0.07}`) whose only live consumer is the `SlicingParameters` min/max envelope + adaptive profile clamp — the port's planner is uniform-only (no variable profile) and has no per-extruder vector model; re-filed as ticket 144, blocked on 06 + 125 (fold candidate with 141 at claim time — same envelope; kept separate now so it is not over-blocked behind 141's tower-body gate) |
| `overhang_fan_threshold` | A | part-cooling (emission-time cooling) |
| `reduce_fan_stop_start_freq` | A | part-cooling (emission-time cooling) |
| `support_material_interface_fan_speed` | A | part-cooling (emission-time cooling) |

### Extruder / Nozzle / Extruder geometry / mapping
| `extruder_ams_count` | B | tool-ordering (ToolOrdering.cpp calc_max_group_size) — **blocked, unimplemented** by ticket 70: machine-inventory `coStrings` (per-extruder `"<slots>#<count>"` tokens, default `{}`) whose live reads all sit in `build_filament_group_context` (group-slot capacity + machine filament inventory, `has_filament_switcher` override) feeding the absent `FilamentGroup.cpp` grouping scorer (ticket-39 `master_extruder_id` subject); `Print.cpp` gate entry is invalidation bookkeeping, `PrintApply`/`PresetBundle` are GUI/preset plumbing; zero tree occurrences, no per-extruder vector model; re-filed as ticket 142, blocked on 06 + 125 |
| `extruder_colour` | B | **covered** (ticket 39): canonical's only pipeline read is the CONFIG_BLOCK alias to `filament_colour` (`GCode::append_full_config`); the port emits the directive in HEADER_BLOCK + CONFIG_BLOCK with the authored palette when supplied |
| `extruder_offset` | B | — **blocked, unimplemented** by ticket 39: per-extruder XY offsets at emission (`GCode::point_to_gcode`, `WipeTowerIntegration::post_process_wipe_tower_moves` toolchange bridge move); the port has no offset term and no per-extruder vector model; re-filed as ticket 136, blocked on ticket 125 |
| `extruder_type` | B | — **blocked, unimplemented** by ticket 39: per-extruder bowden/direct feeding `ToolOrdering.cpp::build_filament_group_context` and `Print::update_filament_maps_to_config`; no such machinery in the tree; re-filed as ticket 136, blocked on ticket 125 |
| `extruder_variant_list` | B | — **blocked, unimplemented** by ticket 88: per-extruder `coStrings` vector (default `{"Direct Drive Standard"}`, dynamic-only) gating variant grouping (`DynamicPrintConfig::support_different_extruders`, `PrintConfig.cpp`) + fallback slot (`get_index_for_extruder`); zero tree occurrences, no per-extruder vector model or variant index maps; re-filed as ticket 146, blocked on ticket 125 |
| `filament_extruder_variant` | B | — **blocked, unimplemented** by ticket 88: per-filament-variant `coStrings` feeding `Print::get_filament_config_indx` + `Print::get_filament_unprintable_flow` (`Print.cpp`); zero tree occurrences; re-filed as ticket 146, blocked on ticket 125 |
| `filament_self_index` | B | — **blocked, unimplemented** by ticket 88: per-filament-variant `coInts` (default `{1}`) loaded by `Print::update_filament_self_index_cache` and consumed by `get_filament_config_indx` + `get_filament_unprintable_flow`; zero tree occurrences; re-filed as ticket 146, blocked on ticket 125 |
| `master_extruder_id` | B | — **blocked, unimplemented** by ticket 39: feeds the absent filament-grouping algorithm (`FilamentGroup.cpp`, `FilamentGroup::calc_group_by_kmedoids`); re-filed as ticket 136, blocked on ticket 125 |
| `physical_extruder_map` | B | — **blocked, unimplemented** by ticket 39: internal→physical T-index map at emission (`GCode::_do_export` reorder, placeholder seeds, `WipeTower` M104/M109 targets); port emits plain runtime tool indices; re-filed as ticket 136, blocked on ticket 125 |
| `print_extruder_id` | B | — **blocked, unimplemented** by ticket 88: per-process-variant `coInts` (default `{1}`) feeding `Print::get_nozzle_config_index` + `get_index_for_extruder` (`Print.cpp`); zero tree occurrences; re-filed as ticket 146, blocked on ticket 125 |
| `print_extruder_variant` | B | — **blocked, unimplemented** by ticket 88: per-process-variant `coStrings` feeding `Print::get_nozzle_config_index` + `get_index_for_extruder`; zero tree occurrences; re-filed as ticket 146, blocked on ticket 125 |
| `printer_extruder_id` | B | — **blocked, unimplemented** by ticket 39: shape key of per-extruder option arrays (`ParameterUtils.cpp::get_index_for_extruder_parameter`, `update_values_to_printer_extruders`); port has no per-extruder vector model; re-filed as ticket 136, blocked on ticket 125 |
| `printer_extruder_variant` | B | — **blocked, unimplemented** by ticket 39: same variant-array machinery + `Print::get_filament_unprintable_flow`; re-filed as ticket 136, blocked on ticket 125 |

### Extruder / Nozzle / MMU Hardware
| `cooling_tube_length` | B | wipe-tower (Type2 SEMM unload/load choreography) — **blocked, unimplemented** by ticket 28: dead in canonical's BBS `WipeTower` (`#if 0`, delegated to `change_filament_gcode`), live only in `WipeTower2::toolchange_Unload`, fused with Tier D per-filament ramming values and gated on `single_extruder_multi_material` + `enable_filament_ramming` (neither in this tree); re-filed as ticket 119, blocked on ticket 118 |
| `cooling_tube_retraction` | B | wipe-tower (Type2 SEMM unload/load choreography) — **blocked, unimplemented** by ticket 28: dead in canonical's BBS `WipeTower` (`#if 0`, delegated to `change_filament_gcode`), live only in `WipeTower2::toolchange_Unload`, fused with Tier D per-filament ramming values and gated on `single_extruder_multi_material` + `enable_filament_ramming` (neither in this tree); re-filed as ticket 119, blocked on ticket 118 |
| `extra_loading_move` | B | wipe-tower (Type2 SEMM unload/load choreography) — **blocked, unimplemented** by ticket 28: dead in canonical's BBS `WipeTower` (`#if 0`, delegated to `change_filament_gcode`), live only in `WipeTower2::toolchange_Load`, fused with Tier D per-filament ramming values and gated on `single_extruder_multi_material` + `enable_filament_ramming` (neither in this tree); re-filed as ticket 119, blocked on ticket 118 |
| `grab_length` | B | wipe-tower — **live** (ticket 40, direct implementation): declared on `wipe-tower.toml` (scalar float, default 0, min 0) and consumed by `WipeTower::purge_volume_for`, which subtracts `grab_length × 2.4` (canonical's `(diameter/2)^2*PI` cross-section) from the purge volume, clamped at 0 — canonical `GCode.cpp` toolchange path + `Print.cpp` wipe-tower planning. Scalar, not canonical's per-extruder `coFloats` (blocked on ticket 118); divergences in `DEV-170` |
| `high_current_on_filament_swap` | B | wipe-tower (Type2 SEMM unload/load choreography) — **blocked, unimplemented** by ticket 28: dead in canonical's BBS `WipeTower` (`#if 0`, delegated to `change_filament_gcode`), live only in `WipeTower2::toolchange_Load`, fused with Tier D per-filament ramming values and gated on `single_extruder_multi_material` + `enable_filament_ramming` (neither in this tree); re-filed as ticket 119, blocked on ticket 118 |
| `parking_pos_retraction` | B | wipe-tower (Type2 SEMM unload/load choreography) — **blocked, unimplemented** by ticket 28: dead in canonical's BBS `WipeTower` (`#if 0`, delegated to `change_filament_gcode`), live only in `WipeTower2::toolchange_Unload/Load`, fused with Tier D per-filament ramming values and gated on `single_extruder_multi_material` + `enable_filament_ramming` (neither in this tree); re-filed as ticket 119, blocked on ticket 118 |
| `start_end_points` | B | — **blocked, unimplemented** by ticket 40: canonical's only read site is `get_path_of_change_filament` (`GCode.cpp`), which computes the `travel_point_*` placeholders for `change_filament_gcode` from `start_end_points` + `bed_exclude_area` + object bounding boxes — and returns the safe default path when `bed_exclude_area.size() != 4`. `bed_exclude_area` is packet 256's scope (authored, not implemented), so wiring this key alone would be declaration-only (Authoring rule 1); the path computation also needs object bounding boxes at a seam that reaches the postpass substitution (new `ResolvedConfig` fields or extensions + `travel_point_*` schema on `machine-gcode-emit`). Missing feature: the filament-change travel path. Re-file when packet 256's implementation lands |

### Extruder / Nozzle / Nozzle
| `default_nozzle_volume_type` | X | out of scope — preset-management (ticket 89): the printer-profile side of the default/current pair; every canonical read is `PresetBundle` seeding / GUI-plate volume-map composition (`load_selections`, `reset_default_nozzle_volume_type`, `get_default_nozzle_volume_types_for_filaments`), zero slicing-pipeline decision points (`default_bed_type` precedent) |
| `nozzle_height` | B | skirt-brim (Print.cpp skirt/draft-shield height) |
| `nozzle_hrc` | B | — **blocked, unimplemented** by ticket 41: canonical's reads are all in `GCodeProcessor` (`apply_config` both overloads copy the scalar to every extruder; `update_slice_warnings` compares vs per-filament `required_nozzle_HRC` with the `Print::get_hrc_by_nozzle_type` fallback → non-fatal `NOZZLE_HRC_CHECKER` warning); the port has no warning-list seam and the comparison needs the per-tool axis; re-filed as ticket 137, blocked on ticket 125 |
| `nozzle_type` | B | — **blocked, unimplemented** by ticket 41: `coEnums` per-extruder vector (default `{ntUndefine}`), canonical's only role is the fallback-HRC source on the same `update_slice_warnings` path; no tree decision point; re-filed as ticket 137, blocked on ticket 125 |
| `nozzle_volume` | B | — **blocked, unimplemented** by ticket 41: `coFloats` per-extruder vector whose only behavioural effect is Elegoo-`M6211` flush attribution (`process_filaments` remaining-volume reset + `process_elegoo_M6211` statistics, ignored on non-Elegoo); no Elegoo seam and no per-tool ingestion in tree; re-filed as ticket 137, blocked on ticket 125 (vendor-scope ruling rides the re-file) |
| `nozzle_volume_type` | B | — **blocked, unimplemented** by ticket 71: per-extruder `coEnums` machine-inventory key (default `nvtStandard`), every live slicing consumer inside the absent multi-nozzle grouping subject (`ToolOrdering.cpp::build_nozzle_groups` / `build_default_nozzle_list` nozzle list + `add_volume_type_limits` unprintable-volume marking, feeding the `FilamentGroup.cpp` scorer — same subject as tickets 136/142); no grouping engine, no `NozzleGroupInfo`/`NozzleInfo` model, no per-extruder vector model in tree; re-filed as ticket 143, blocked on 06 + 125 (fold candidate with 136/142; sibling `default_nozzle_volume_type` stays ticket 89/P82) |
| `required_nozzle_HRC` | B | — **blocked, unimplemented** by ticket 41: `coInts` per-filament vector, the requirement side of canonical's `update_slice_warnings` HRC comparison; needs the per-tool axis (today `extract_float_or_first` keeps element 0); re-filed as ticket 137, blocked on ticket 125 |

### Extruder / Nozzle / Pressure advance
| `adaptive_pressure_advance` | B | — **unimplemented** by ticket 42: needs the AdaptivePAProcessor-style per-feature prediction (per-tool interpolators over the `adaptive_pressure_advance_model` flow/accel triplets, `process_layer` G-code post-pass, bridge/overhang overrides); no tree decision point; returned to the queue with the missing feature named |
| `adaptive_pressure_advance_bridges` | B | — **unimplemented** by ticket 42: static bridge override inside the same processor (`AdaptivePAProcessor.cpp` bridge branch, `coFloats` 0.0 max 2, 0 = follow walls); returned with the processor |
| `adaptive_pressure_advance_model` | B | — **unimplemented** by ticket 42: per-tool calibration triplets (`coStrings` `"0,0,0\n0,0,0"`, parsed + validated per `Print.cpp`); returned with the processor |
| `adaptive_pressure_advance_overhangs` | B | — **unimplemented** by ticket 42: in-feature flow-change arm of the same processor (`GCode.cpp` overhang branches); returned with the processor |
| `enable_pressure_advance` | B | — **live** by ticket 42: host emitter gates the PA prefix on this (`coBools` false) at print start + after every toolchange |
| `pressure_advance` | B | — **live** by ticket 42: host emitter emits the flavor-specific PA line for this value (`coFloats` 0.02 max 2) via `GcodeFlavor::set_pressure_advance`; per-tool values ride the existing `tool_config:<idx>:` axis, Orca vector ingest rides ticket 125 |

### Extruder / Nozzle / Retraction
| `deretraction_speed` | B | crates/slicer-gcode (GCode::retract) |
| `long_retractions_when_cut` | B | machine-gcode-emit placeholder seam — **in packet 276** by ticket 43: canonical's only reads are the export flag + `update_placeholder_parser_with_variant_params` publication, so the port publishes it through the module's existing substitution with a key-specific `1`/`0` guarantee (ADR-0050); scalar-global + `ResolvedConfig` field, vector model stays with ticket 125 |
| `long_retractions_when_ec` | B | — **returned to the queue, unimplemented** by ticket 43: `ConfigOptionBoolsNullable` with no geometric read site (placeholder publication only); the `_cut` wiring in packet 276 names its landing pattern when claimed |
| `retract_before_wipe` | B | crates/slicer-gcode (GCode::retract) — **shed to P37** by ticket 43: partitions retraction around wipe moves this tree does not emit yet; wiring it in 276 would be declaration-only (rule 1) |
| `retract_length_toolchange` | B | crates/slicer-gcode (GCode::retract) |
| `retract_lift_above` | B | crates/slicer-gcode (GCode::retract) |
| `retract_lift_below` | B | crates/slicer-gcode (GCode::retract) |
| `retract_lift_enforce` | B | crates/slicer-gcode (GCode::retract) |
| `retract_restart_extra` | B | crates/slicer-gcode (GCode::retract) |
| `retract_restart_extra_toolchange` | B | crates/slicer-gcode (GCode::retract) |
| `retract_when_changing_layer` | B | crates/slicer-gcode (GCode::retract) |
| `retraction_distances_when_cut` | B | machine-gcode-emit placeholder seam — **in packet 277** by ticket 44: canonical's reads are `append_tcr` / `update_placeholder_parser_with_variant_params` publication plus the `do_export` long-retraction flag (no cut motion is generated), so the port publishes it through the module's existing substitution with float spelling (276 `_cut`-bool precedent); scalar-global + `ResolvedConfig` field, vector model stays with ticket 125 |
| `retraction_distances_when_ec` | B | machine-gcode-emit placeholder seam — **in packet 277** by ticket 44: placeholder-only in canonical (`update_placeholder_parser_with_variant_params`; EC remains placeholder-only in `GCode.cpp`), published through the module's existing substitution with float spelling; canonical's null state is not represented (unset means default); scalar-global + `ResolvedConfig` field, vector model stays with ticket 125 |
| `retraction_minimum_travel` | B | crates/slicer-gcode (GCode::retract) |
| `travel_slope` | B | crates/slicer-gcode (GCode::travel) |
| `use_firmware_retraction` | B | crates/slicer-gcode (GCodeWriter::retract) |
| `wipe` | B | crates/slicer-gcode (GCode::retract) |
| `wipe_distance` | B | crates/slicer-gcode (GCode::retract) |
| `z_hop_types` | B | crates/slicer-gcode (GCode::travel) |
| `z_offset` | B | crates/slicer-gcode (GCode::travel) |

### Filament / Bed temperature
| `bed_temperature_formula` | B | — **blocked, unimplemented** by ticket 45: highest-vs-first-filament selector (`GCode::_print_first_layer_bed_temperature`, `GCode::process_layer`, `GCode::_do_export`) over per-filament `bed_temperature` vectors that do not exist in this tree (only PnP scalar `bed_temperature_initial_layer_single` in `machine-gcode-emit`); re-filed as ticket 138, blocked on ticket 125 |
| `cool_plate_temp` | B | emitter — plate-temperature vector read through `get_bed_temp_key` (`GCode::_do_export`, `GCode::process_layer`, `Print::validate`'s filament-vs-plate arm); zero tree occurrences; **folded into ticket 138** (P38+P78 now 15 keys, blocked on 171); `vector_scope = tool` |
| `cool_plate_temp_initial_layer` | B | emitter — first-layer plate vector read through `get_bed_temp_1st_layer_key` (same call sites); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `curr_bed_type` | B | — **blocked, unimplemented** by ticket 45: plate-type selector (`GCode::get_highest_bed_temperature`, `GCode::_print_first_layer_bed_temperature`, `GCode::process_layer`, `GCode::_do_export`) over six plate-temperature vector pairs with zero occurrences in tree; re-filed as ticket 138, blocked on ticket 125 |
| `default_bed_type` | X | out of scope — no pipeline consumer (GUI Plater.cpp only, preset-management) |
| `eng_plate_temp` | B | emitter — plate-temperature vector (`get_bed_temp_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `eng_plate_temp_initial_layer` | B | emitter — first-layer plate vector (`get_bed_temp_1st_layer_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `hot_plate_temp` | B | emitter — plate-temperature vector (`get_bed_temp_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `hot_plate_temp_initial_layer` | B | emitter — first-layer plate vector (`get_bed_temp_1st_layer_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `supertack_plate_temp` | B | emitter — plate-temperature vector (`get_bed_temp_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `supertack_plate_temp_initial_layer` | B | emitter — first-layer plate vector (`get_bed_temp_1st_layer_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `support_chamber_temp_control` | X | out of scope — no pipeline consumer (GUI only, dead-in-canonical) |
| `support_multi_bed_types` | B | — **blocked, unimplemented** by ticket 85: gate over the absent plate-selection domain (`is_BBL_printer() \|\| support_multi_bed_types` on `Print::validate`'s filament-vs-plate arm, `get_bed_temp_key(curr_bed_type)` vector lookup over six plate pairs); folded into ticket 138 with P38's `curr_bed_type`, blocked on ticket 125 |
| `textured_cool_plate_temp` | B | emitter — plate-temperature vector (`get_bed_temp_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `textured_cool_plate_temp_initial_layer` | B | emitter — first-layer plate vector (`get_bed_temp_1st_layer_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `textured_plate_temp` | B | emitter — plate-temperature vector (`get_bed_temp_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |
| `textured_plate_temp_initial_layer` | B | emitter — first-layer plate vector (`get_bed_temp_1st_layer_key`); zero tree occurrences; **folded into ticket 138** (blocked on 171); `vector_scope = tool` |

### Filament / Notes
| `filament_adaptive_volumetric_speed` | B | emitter (`GCode::_extrude` adaptive branch → `GCode::calc_max_volumetric_speed`); zero tree occurrences; **ticket 174** (direct); `vector_scope = tool` |
| `filament_change_length` | B | wipe-tower/emitter (`WipeTower::set_toolchange` nozzle-change ramming length; `WipeTowerEstimate` tower footprint); zero tree occurrences; **packet 67 closure: excluded/deferred** — `WipeTower2.cpp` has zero read sites (Type1 / dual-nozzle only; Rule 9 deferral draft returned in ticket 119); re-size when `wipe_tower_type` + multi-nozzle filament grouping exist; `vector_scope = tool` |
| `filament_cooling_final_speed` | B | wipe-tower/emitter (`WipeTower2::tool_change` / `toolchange_Unload` cooling shuttle, gated on `enable_filament_ramming` + SEMM); zero tree occurrences; **folded into ticket 119** (ticket 28's fusion table); `vector_scope = tool` |
| `filament_cooling_initial_speed` | B | wipe-tower/emitter (same cooling shuttle); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_cooling_moves` | B | wipe-tower/emitter (same cooling shuttle; `0` disables the only use of `cooling_tube_length`); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_cost` | A | `slicer-gcode` statistics (`GCode::do_export` / `Extruder::filament_cost`; `GCodeProcessor` cost tags) — declared as a `string-list` host key but no consumer; the stats block (`filament_stats_comment_block`, `crates/slicer-gcode/src/m73.rs`) emits mm/cm³/g only and the cost total is deliberately omitted in packet `orca-feature-gaps_29_printer-timing-emitter`'s design note (its local clause (d)); **ticket 179** (direct); `vector_scope = none` (whole-list, packet 54's classification — the consumer indexes the list by tool) — **implemented 2026-11-30 (ticket 179)**: the block now emits `; filament cost = ` + `; total filament cost = ` at the canonical nested guard (DEV-209; the `!is_bbl_printers` totals family, `is_BBL_printer` gate, `GCodeProcessor` rewrite and wipe-tower share defer to [183](183-author-export-statistics-totals-family-and-stats-rewrite.md); numeric-list spelling to [184](184-typed-config-resolution-rejects-real-wire-spellings.md)) |
| `filament_density` | A | declare in manifest (consumed in emit.rs); blocked on filament fog |
| `filament_diameter` | A | declare in manifest (consumed in emit.rs); blocked on filament fog |
| `filament_flow_ratio` | B | emitter (`GCode::_extrude`: `_mm3_per_mm *= filament_flow_ratio`, `e_per_mm /= filament_flow_ratio`; `Extruder::filament_flow_ratio`); **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (`HOST_RUNTIME_KEYS`, `VectorScope::Tool`, per-tool `extensions` read in `DefaultGCodeEmitter`); `vector_scope = tool` |
| `filament_ironing_flow` | B | top-surface-ironing (`Layer::make_ironing`: nil-able per-filament override of `ironing_flow`); zero tree occurrences; **ticket 178** (direct; needs packet 54's `for-tool` view and the module's tool-denied feedrate table relaxed); `vector_scope = tool` |
| `filament_ironing_inset` | B | top-surface-ironing (same override of `ironing_inset`); zero tree occurrences; **ticket 178** — note the global `ironing_inset` is itself still only a padding row pending packet `orca-feature-gaps_18_top-surface-ironing-keys`, so the override is second-order until that lands; `vector_scope = tool` |
| `filament_ironing_spacing` | B | top-surface-ironing (same override of `ironing_spacing`); zero tree occurrences; **ticket 178**; `vector_scope = tool` |
| `filament_is_support` | B | wipe-tower + host tool ordering (`WipeTower2::set_extruder` `m_filpar.is_support`; `WipeTower2::first_toolchange_to_nonsoluble_nonsupport`; `GCode::process_layer` purge skip; `ToolOrdering`); zero tree occurrences; **ticket 176** (direct); `vector_scope = tool` |
| `filament_loading_speed` | B | wipe-tower/emitter (`WipeTower2::toolchange_Load` load ladder); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_loading_speed_start` | B | wipe-tower/emitter (same load ladder); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_max_volumetric_speed` | A | **covered (live)** — `HOST_RUNTIME_KEYS` row with a per-tool accessor, consumed by `DefaultGCodeEmitter`'s automatic role-speed path (`crates/slicer-gcode/src/emit.rs`); per-tool via `tool_config:<idx>:`; Orca vector ingest + `vector_scope = tool` land in packet 54 (171). No follow-on ticket |
| `filament_minimal_purge_on_wipe_tower` | A | **implemented (packet 67, 2026-12-28)** as scalar `float` with ADR-0075 `vector_scope = "tool"` (`modules/core-modules/wipe-tower/wipe-tower.toml`); read per incoming tool in `minimal_purge_for` / `effective_purge_volume` (canonical `WipeTower2::set_extruder` / `extract_wipe_volumes` / `save_on_last_wipe`), default 15.0; `vector_scope = tool` |
| `filament_multitool_ramming` | B | wipe-tower/emitter (`WipeTower2::set_extruder` `m_filpar.multitool_ramming`; `WipeTower2::tool_change`; `WipeTowerIntegration::append_tcr2`'s `tool_ramming_enabled`, `GCode.cpp`); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_multitool_ramming_flow` | B | wipe-tower/emitter (same ramming path); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_multitool_ramming_volume` | B | wipe-tower/emitter (same ramming path); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_ramming_parameters` | B | wipe-tower/emitter (`WipeTower2::set_extruder` parses the piecewise ramp; `WipeTower2::tool_change` / `WipeTower::set_toolchange` ramming band); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_shrink` | B | prepass model transform (`Print::shrinkage_compensation` / `has_same_shrinkage_compensations`, consumed by `print_objects_from_model_object` and `PrintObject::update_slicing_parameters`; canonical applies one whole-print scale only when every used filament agrees); zero tree occurrences; **ticket 175** (direct); `vector_scope = tool` |
| `filament_shrinkage_compensation_z` | B | prepass model transform (same `shrinkage_compensation().z()` scale and build-height gate in `Print::validate`); zero tree occurrences; **ticket 175**; `vector_scope = tool` |
| `filament_soluble` | B | wipe-tower + support-planner (`WipeTower2::set_extruder` `m_filpar.is_soluble`; `WipeTower2::first_toolchange_to_nonsoluble_nonsupport`; `GCode::process_layer` purge skip; `SupportParameters` soluble interface); zero tree occurrences; **ticket 176** (direct); `vector_scope = tool` |
| `filament_stamping_distance` | B | wipe-tower/emitter (`WipeTower2::toolchange_Change` stamping block); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_stamping_loading_speed` | B | wipe-tower/emitter (same stamping block); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_toolchange_delay` | B | wipe-tower/emitter (`WipeTower2::set_extruder` `m_filpar.delay`; `toolchange_Change` dwell); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_type` | B | runtime validation + `machine-gcode-emit` (`Print::check_multi_filament_valid` → `check_multi_filaments_compatibility`; `GCode::_do_export`'s `has_tpu_in_first_layer` placeholder; `GCode::append_tcr2`'s PETG branch, dev-gated on `has_filament_switcher`; grouping reads in `ToolOrdering` are absent here); zero tree occurrences; **ticket 177** (direct); `vector_scope = tool` |
| `filament_unloading_speed` | B | wipe-tower/emitter (`WipeTower2::toolchange_Unload` retraction ladder); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `filament_unloading_speed_start` | B | wipe-tower/emitter (same retraction ladder); zero tree occurrences; **folded into ticket 119**; `vector_scope = tool` |
| `temperature_vitrification` | B | `machine-gcode-emit` placeholder + `GCodeProcessor` statistics (`GCode::_do_export`'s `min_vitrification_temperature`); zero tree occurrences; **ticket 173** (grouped temperature packet); `vector_scope = tool` |
| `volumetric_speed_coefficients` | B | emitter (`GCode::calc_max_volumetric_speed` polynomial fit, consumed by `GCode::_extrude` when `filament_adaptive_volumetric_speed` is on); zero tree occurrences; **ticket 174**; `vector_scope = tool` |

### Filament / Temperature (Nozzle)
| `chamber_temperature` | B | emitter + `machine-gcode-emit` (`GCode::_do_export` takes the max over extruders into `GCodeWriter::set_chamber_temperature`, and publishes the `chamber_temperature` / `overall_chamber_temperature` placeholders); zero tree occurrences (one 3MF-array ingest test only); **ticket 173** (grouped temperature packet); `vector_scope = tool` |
| `idle_temperature` | B | emitter / ooze prevention (`OozePrevention::_get_temp` absolute standby branch, `GCode.cpp`; falls back to `standby_temperature_delta` when 0) — zero tree occurrences, and the emitter emits no `Temperature` commands itself; **folded into ticket 139** (P42 ooze prevention, now 5 keys); `vector_scope = tool` |
| `nozzle_temperature` | B | emitter (`GCode::process_layer` first-to-second-layer transition; `GCode::set_extruder` toolchange target; `OozePrevention::_get_temp` restore; `GCode::_do_export` placeholders) — the port's only nozzle temperature is the scalar `nozzle_temperature_initial_layer` `machine-gcode-emit` start value; zero occurrences of the other-layers key; **ticket 173** (grouped temperature packet); `vector_scope = tool` |
| `nozzle_temperature_range_high` | B | **partial**: live as the scalar flush-fallback (`machine-gcode-emit` `[config.schema.nozzle_temperature_range_high]`, ticket 47) with `vector_scope = tool` owed to packet 54; the remaining canonical consumer is `Print::check_multi_filament_valid`'s compatibility arm; **ticket 177** (direct); scalar-subset declaration today |
| `nozzle_temperature_range_low` | B | runtime validation (`Print::check_multi_filament_valid` → `check_multi_filaments_compatibility`, the lower bound of the filament-vs-filament temperature-range check); zero tree occurrences; **ticket 177** (direct); `vector_scope = tool` |

### Multimaterial / Filament for Features
| `filament_map` | B | — **blocked, unimplemented** by ticket 90: the grouping engine's manual input *and* auto-mode write-back output (`Extruder::extruder_id`, `Print::get_extruder_id` / `get_filament_maps`, the `fmmManual` / `fmmNozzleManual` direct wraps + multi-nozzle verification throw in `ToolOrdering::get_recommended_filament_maps`); every live read resolves a filament slot onto a per-extruder / nozzle inventory this port lacks (scalar `nozzle_diameter`, no nozzle list, no grouping scorer, no result table); zero tree occurrences; re-filed as ticket 147, blocked on ticket 125 |
| `filament_map_mode` | B | — **blocked, unimplemented** by ticket 90: the grouping dispatch (`Print::get_filament_map_mode` / `is_dynamic_group_reorder`, the static/dynamic branch + `map_mode < fmmManual` write-back gate, the Flush/Match/manual/nozzle-manual/TPU dispatch inside `ToolOrdering::get_recommended_filament_maps` — `coEnum` over `FilamentMapMode`, default `fmmAutoForFlush`); zero tree occurrences; re-filed as ticket 147, blocked on ticket 125 |
| `solid_infill_filament` → `internal_solid_filament_id` | B | runtime entity assembly (`assemble_ordered_entities_with_support_identities`, `crates/slicer-runtime/src/layer_executor.rs`) — **live** (ticket 46, direct implementation): canonical coInt 0=Default/inherit adopted as the declared name; explicit 1..N rebased to 0-based and clamped to tool count, resolved per entity by role below all paint-derived tools |
| `sparse_infill_filament` → `sparse_infill_filament_id` | B | runtime entity assembly — **live** (ticket 46, direct implementation, same seam) |
| `wall_filament` → `outer_wall_filament_id` | B | runtime entity assembly — **live** (ticket 46, direct implementation, same seam) |
| `top_surface_filament_id` | B | runtime entity assembly — **live** (ticket 46, direct implementation, same seam; never queued — absent from the gap source, the queue, and the tree; queue +1) |
| `bottom_surface_filament_id` | B | runtime entity assembly — **live** (ticket 46, direct implementation, same seam; never queued; queue +1) |
| `inner_wall_filament_id` | B | runtime entity assembly — **live** (ticket 46, direct implementation, same seam; never queued; queue +1) |
| `wipe_tower_filament` | B | wipe-tower (tower filament, global) — **blocked, unimplemented** by ticket 29: a selector over the tower's *finish extrusions* (`ToolOrdering::insert_wipe_tower_extruder`, `WipeTower2::first_toolchange_to_nonsoluble_nonsupport`), and this port's tower is purge-only — no shell/brim/infill, no idle-layer body, every path stamped `tool_index = tc.to_tool`; folded into ticket 122 (prime tower body parity), which the user ruled in scope at full canonical parity |

### Multimaterial / Flush options
| `filament_flush_temp` | B | machine-gcode-emit placeholder seam — **live** (ticket 47, direct implementation): scalar-global `ResolvedConfig` field (canonical default 0) + manifest row, published as-is through the module's generic `[key]` substitution into custom templates; per-tool via `tool_config:<idx>:` axis, Orca vector ingest rides 125. Owner re-derived from `crates/slicer-gcode` (ticket-27 hazard — canonical's reads are all `GCode.cpp` placeholder publication, and this tree's substitution lives in the module). Divergences in `DEV-171` (scalar not per-filament, 0 with no Tier D fallback, raw names not canonical's plural derived names) |
| `filament_flush_volumetric_speed` | B | machine-gcode-emit placeholder seam — **live** (ticket 47, direct implementation, same seam): scalar-global `ResolvedConfig` field (canonical default 0.0, max 200) + manifest row; same owner note and `DEV-171` |
| `flush_into_infill` | B | wipe-tower — **implemented at packet 294** (ticket 72): tier-table `tool-ordering` owner corrected — ordering ignores config and owns sequence only; the purge decision point is `WipeTower::purge_volume_for`; canonical default `false`, absorbs post-anchor new-tool `SparseInfill` (`erInternalInfill`) volume only (DEV-255) |
| `flush_into_objects` | B | wipe-tower — **implemented at packet 294** (ticket 72, same owner correction): canonical default `false`, absorbs post-anchor new-tool object extrusion volume (walls/solids and other non-support, non-tower, non-bridge roles) (DEV-255) |
| `flush_into_support` | B | wipe-tower — **implemented at packet 294** (ticket 72, same owner correction): canonical default `true`, absorbs post-anchor new-tool support-role volume (`SupportMaterial`/`SupportInterface`/`SupportBaseInterface`) (DEV-255) |
| `flush_multiplier` | B | wipe-tower — **live** (ticket 30, direct implementation): scales `flush_volumes_matrix` entries in `WipeTower::purge_volume_for`. Scalar, not canonical's per-extruder `coFloats` (blocked on ticket 118); divergences in `DEV-169` |
| `flush_volumes_matrix` | B | wipe-tower — **live** (ticket 30, direct implementation): flat row-major `N*N` per-pair purge volumes driving the purge-box depth and prime length in `WipeTower::generate_purge_paths`; falls back to `prime_volume` when unset; divergences in `DEV-169` |
| `flush_volumes_vector` | X | out of scope — preset-management metadata (03 class) |
| `wiping_volumes_extruders` | X | out of scope — dead in canonical |

### Multimaterial / Multimaterial advanced
| `interface_shells` | B | **implemented** by packet `orca-feature-gaps_47` (P76, 2026-12-28): `HOST_RUNTIME_KEYS` bool default `false` (object-capable, denied at extruder/tool scopes), host prepass `PrePass::ShellClassification` Pass-1 neighbour-source gate (collective all-regions/objects union at `false`, same-timeline region neighbour at `true`, canonical `!spiral_mode` conjunct); defaults byte-identical on single-body prints; padding twin `interface_shells` deleted; `DEV-249` records the cross-object collective scope and vertical-shell/perimeter-mask/reslice non-borrows |
| `interlocking_beam` | C | new interlocking module |
| `interlocking_beam_layer_count` | C | new interlocking module |
| `interlocking_beam_width` | C | new interlocking module |
| `interlocking_boundary_avoidance` | C | new interlocking module |
| `interlocking_depth` | C | new interlocking module |
| `interlocking_orientation` | C | new interlocking module |
| `mmu_segmented_region_interlocking_depth` | A | **already live**, re-derived by ticket 98: host built-in `run_phase5_width_limit` (`crates/slicer-core/src/algos/paint_segmentation/`), not a module. This row contradicted this file's own "ResolvedConfig-only keys" special ruling, which was right. Declared in `docs/config/host-keys.toml` `[resolved_config]` by ticket 98; P91 dissolved |
| `mmu_segmented_region_max_width` | A | **already live**, re-derived by ticket 98: host built-in `run_phase5_width_limit` (`crates/slicer-core/src/algos/paint_segmentation/`), not a module. Declared in `docs/config/host-keys.toml` `[resolved_config]` by ticket 98; P91 dissolved. Parity defect in the shipped pass filed as ticket 150 |
| `support_object_skip_flush` | B | crates/slicer-gcode (exclude-object emission) — **returned to queue, unimplemented** by ticket 48: both canonical reads (`GCode.cpp` sequential-toolchange + by-layer extrusion loop) are gated on `m_enable_exclude_object` (BBL + non-calib + exclude) and emit `M624` label codes. Packet `orca-feature-gaps_24` landed the exclude-object seam; the Bambu `M624` skip-flush mask stays with ticket 203 (`203-by-object-m624-skip-flush-mask.md`) |

### Multimaterial / Ooze prevention
| `ooze_prevention` | B | crates/slicer-gcode (standby_temperature in serialize.rs) — **blocked, unimplemented** by ticket 49: standby arms need per-filament nozzle-temp vectors (Tier D) the host cannot see (its only temp field is the unrelated `filament_flush_temp`); re-filed as ticket 139, blocked on ticket 125 |
| `preheat_steps` | B | crates/slicer-gcode (standby_temperature in serialize.rs) — **blocked, unimplemented** by ticket 49: `GCodeProcessor` backtrace injector has no port seam (no usage-block builder, no XL concept, no filament count); re-filed as ticket 139, blocked on ticket 125 |
| `preheat_time` | B | crates/slicer-gcode (standby_temperature in serialize.rs) — **blocked, unimplemented** by ticket 49: same backtrace injector gap as `preheat_steps`; re-filed as ticket 139, blocked on ticket 125 |
| `standby_temperature_delta` | B | crates/slicer-gcode (standby_temperature in serialize.rs) — **blocked, unimplemented** by ticket 49: same missing base-temp source as `ooze_prevention` (`idle_temperature` is Tier D); re-filed as ticket 139, blocked on ticket 125 |

### Multimaterial / Prime tower
| `enable_filament_ramming` | A | wipe-tower |
| `enable_tower_interface_cooldown_during_tower` | A | wipe-tower |
| `enable_tower_interface_features` | A | wipe-tower |
| `filament_tower_interface_pre_extrusion_dist` | A | wipe-tower |
| `filament_tower_interface_pre_extrusion_length` | A | wipe-tower |
| `filament_tower_interface_print_temp` | A | wipe-tower |
| `filament_tower_interface_purge_volume` | A | wipe-tower |
| `filament_tower_ironing_area` | A | wipe-tower |
| `manual_filament_change` | B | crates/slicer-gcode (toolchange emission) + machine-gcode-emit (first-`change_filament_gcode` skip) — **live** (ticket 50, direct implementation): `ResolvedConfig` bool (default false) + serializer `; MANUAL_TOOL_CHANGE T<n>` tag line + module `FilamentChange` skip at 1-based count 1; later toolchanges unaffected |
| `prime_tower_brim_width` | A | wipe-tower |
| `prime_tower_enable_framework` | A | wipe-tower |
| `prime_tower_flat_ironing` | A | wipe-tower |
| `prime_tower_infill_gap` | A | wipe-tower |
| `prime_tower_skip_points` | A | wipe-tower |
| `purge_in_prime_tower` | A | wipe-tower |
| `single_extruder_multi_material` | A | wipe-tower |
| `single_extruder_multi_material_priming` | B | crates/slicer-gcode (toolchange emission) — **returned to queue, unimplemented** by ticket 50: every canonical read sits in `WipeTowerType::Type2` priming-tower flows (`initial_extruder` selection, `has_single_extruder_multi_material_priming` placeholder, `set_extruder` skip, `m_wipe_tower->prime()`), none of which exists in this tree (purge-only tower, ticket 29 census); sequences after ticket 122 (prime tower body parity), the same seat as `wipe_tower_filament` |
| `wipe_tower_bridging` | A | wipe-tower |
| `wipe_tower_cone_angle` | A | wipe-tower |
| `wipe_tower_extra_flow` | A | wipe-tower |
| `wipe_tower_extra_rib_length` | A | wipe-tower |
| `wipe_tower_extra_spacing` | A | wipe-tower |
| `wipe_tower_fillet_wall` | A | wipe-tower |
| `wipe_tower_max_purge_speed` | A | wipe-tower |
| `wipe_tower_no_sparse_layers` | A | wipe-tower |
| `wipe_tower_rib_width` | A | wipe-tower |
| `wipe_tower_rotation_angle` | A | wipe-tower |
| `wipe_tower_wall_type` | A | wipe-tower |

### Others / Brim
| `brim_ears` | A | skirt-brim |
| `brim_ears_detection_length` | A | skirt-brim |
| `brim_ears_max_angle` | A | skirt-brim |
| `brim_object_gap` | A | skirt-brim |
| `brim_type` | A | skirt-brim |
| `brim_use_efc_outline` | A | skirt-brim |

### Others / Fuzzy Skin
| `fuzzy_skin` | A | fuzzy-skin |
| `fuzzy_skin_first_layer` | A | fuzzy-skin |
| `fuzzy_skin_mode` | A | fuzzy-skin |
| `fuzzy_skin_noise_type` | A | fuzzy-skin |
| `fuzzy_skin_octaves` | A | fuzzy-skin |
| `fuzzy_skin_persistence` | A | fuzzy-skin |
| `fuzzy_skin_scale` | A | fuzzy-skin |

### Others / G-code output
| `exclude_object` | B | crates/slicer-gcode (`DefaultGCodeEmitter`; `HOST_RUNTIME_KEYS` extension accessor) — **live** (packet `orca-feature-gaps_24`): Klipper `EXCLUDE_OBJECT_DEFINE`/`START`/`END`, Marlin/Marlin2/RepRapFirmware `M486`, none for Repetier |
| `filename_format` | B | **returned to host-export/CLI** (not the emitter; `DefaultGCodeEmitter` never touches filesystem paths; follow-up draft in ticket 216) |
| `gcode_add_line_number` | B | host export orchestration (crates/slicer-runtime; GUI post-processor in canonical) — **landed directly, ticket 91** |
| `gcode_comments` | B | crates/slicer-gcode (`DefaultGCodeEmitter`; `HOST_RUNTIME_KEYS`) — **live** (packet `orca-feature-gaps_24`): opt-in `; filament: tool=<n> role=<label>` diagnostics |
| `gcode_flavor` | B | crates/slicer-gcode (`flavor.rs`) — **dropped from packet scope (already live)**; strict unknown-value rejection follow-up in ticket 216 |
| `gcode_label_objects` | B | crates/slicer-gcode (`DefaultGCodeEmitter`; `HOST_RUNTIME_KEYS`) — **live** (packet `orca-feature-gaps_24`): independent `; OBJECT_START/END id=...` labels |
| `gcode_skip_config_block` | B | crates/slicer-gcode (`ThumbnailAwareSerializer`; `HOST_RUNTIME_KEYS`) — **live** (packet `orca-feature-gaps_24`, folded from ticket 165) |
| `reduce_infill_retraction` | B | **owner `path-optimization-default`** (module manifest + `run_path_optimization`) — **live** (packet `orca-feature-gaps_24`); `ORCA_CONFIG_PADDING` twin deleted |

### Others / Post-processing Scripts
| `post_process` | B | host export orchestration (crates/slicer-runtime) — **landed directly, ticket 92** |

### Others / Skirt
| `draft_shield` | A | skirt-brim |
| `min_skirt_length` | A | skirt-brim |
| `single_loop_draft_shield` | A | skirt-brim |
| `skirt_start_angle` | A | skirt-brim |
| `skirt_type` | A | skirt-brim |

### Others / Special mode
| `enable_timelapse` | X | out of scope — dead in canonical (superseded by timelapse_type) |
| `print_sequence` | B | ticket 124 sequential printing (object ordering, Print.cpp; folded from P69 at claim time) |
| `slicing_mode` | B | slicer-core prepass (PrintObjectSlice.cpp; owner corrected from layer-planner; packet `296-slicing-mode`) |
| `spiral_finishing_flow_ratio` | B | crates/slicer-gcode (SpiralVase.cpp) |
| `spiral_mode` | B | print/orchestration + crates/slicer-gcode (cross-cutting: slicing + SpiralVase; adopted canonical spelling, legacy `spiral_vase` routed through `CONFIG_KEY_ALIASES`) |
| `spiral_mode_max_xy_smoothing` | B | crates/slicer-gcode (SpiralVase.cpp) |
| `spiral_mode_smooth` | B | crates/slicer-gcode (SpiralVase.cpp) |
| `spiral_starting_flow_ratio` | B | crates/slicer-gcode (SpiralVase.cpp) |
| `timelapse_type` | B | wipe-tower (primary) + crates/slicer-gcode |

### Printer / Machine / Bed mesh
| `adaptive_bed_mesh_margin` | B | machine-gcode-emit (adaptive bed-mesh bounds/margin placeholder derivation; packet `orca-feature-gaps_26_bed-mesh-adaptive-placeholders` / 280) — **live** |
| `bed_mesh_max` | B | machine-gcode-emit (adaptive bed-mesh upper clamp placeholder derivation; packet `orca-feature-gaps_26_bed-mesh-adaptive-placeholders` / 280) — **live** |
| `bed_mesh_min` | B | machine-gcode-emit (adaptive bed-mesh lower clamp placeholder derivation; packet `orca-feature-gaps_26_bed-mesh-adaptive-placeholders` / 280) — **live** |
| `bed_mesh_probe_distance` | B | machine-gcode-emit (adaptive bed-mesh probe count placeholder derivation; packet `orca-feature-gaps_26_bed-mesh-adaptive-placeholders` / 280) — **live** |

### Printer / Machine / Motion limits
| `machine_max_acceleration_extruding` | B | crates/slicer-gcode (M201/M203 emission) |
| `machine_max_acceleration_retracting` | B | crates/slicer-gcode (M201/M203 emission) |
| `machine_max_acceleration_travel` | B | crates/slicer-gcode (M201/M203 emission) |
| `machine_max_acceleration_x/y/z/e` | B | crates/slicer-gcode (M201/M203 emission) |
| `machine_max_jerk_x/y/z/e` | B | crates/slicer-gcode (M201/M203 emission) |
| `machine_max_junction_deviation` | B | crates/slicer-gcode (M201/M203 emission) |
| `machine_max_speed_x/y/z/e` | B | crates/slicer-gcode (M201/M203 emission) |
| `machine_min_extruding_rate` | B | crates/slicer-gcode (M201/M203 emission) |
| `machine_min_travel_rate` | B | crates/slicer-gcode (M201/M203 emission) |

### Printer / Machine / Power / recovery
| `disable_m73` | A | crates/slicer-gcode (consumed in emit.rs) + declare in machine-gcode-emit manifest | (packet 267: declared in machine-gcode-emit.toml; gate already live) |
| `emit_machine_limits_to_gcode` | B | crates/slicer-gcode (envelope emission) | (packet 267 re-tier: new emitter logic — canonical `GCode::print_machine_envelope`) |
| `enable_power_loss_recovery` | B | crates/slicer-gcode (recovery emission) | (packet 267 re-tier: new emitter logic — canonical `GCodeWriter::enable_power_loss_recovery`) |
| `silent_mode` | B | crates/slicer-gcode (estimator variant selection) | **live** (ticket 117, direct implementation, 2026-09-11): `ResolvedConfig::silent_mode` (canonical default false) selects the stealth entry of every `machine_max_*` pair in `EstimatorLimits::from_config`; the ten fields are now `Option<MachineLimitPair>` keeping both stride-2 entries. Envelope keeps the normal entry (canonical parity; forward-dep on draft packet 267). Flavor-agnostic selection is DEV-207 (canonical gates on Marlin flavors). |

### Printer / Machine / Print volume
| `bed_exclude_area` | A | wipe-tower (bed_shape) + crates/slicer-gcode (printable_height) |
| `extruder_clearance_height_to_lid` | B | — **folded into ticket 124** by ticket 86: validator input (`sequential_print_clearance_valid`, `Print.cpp`; canonical default 120, min 0), zero-occurrence in tree; the TimelapsePosPicker rod/radius reads are a separable non-borrow (no picker seam in this tree) |
| `extruder_clearance_height_to_rod` | B | — **folded into ticket 124** by ticket 86: validator input (`sequential_print_clearance_valid`; canonical default 40, min 0), zero-occurrence in tree; the TimelapsePosPicker rod/radius reads are a separable non-borrow |
| `extruder_clearance_radius` | B | — **folded into ticket 124** by ticket 86: validator input (horizontal hull-inflation arm + `extruder_clearance_max_radius` legacy alias; canonical default 40, min 0), zero-occurrence in tree; the TimelapsePosPicker radius read is a separable non-borrow |
| `extruder_printable_area` | B | wipe-tower (multi-extruder shared print bed) — **returned to queue, unimplemented** by ticket 26: per-extruder polygon group, inert single-extruder; canonical's only behaviour path is `Print::get_extruder_shared_printable_polygon` → `WipeTower::set_shared_print_bed`; **adopted by ticket 119** (ticket 28), blocked on ticket 118 — `nozzle_diameter` is a scalar `f32` in `ResolvedConfig`, this port has no per-extruder vector model |
| `extruder_printable_height` | B | wipe-tower (multi-extruder last-layer validity) — **returned to queue, unimplemented** by ticket 26: per-extruder float vector, inert single-extruder; canonical's only behaviour path is `WipeTower::is_valid_last_layer`, gated on `m_is_multi_extruder`; **adopted by ticket 119** (ticket 28), blocked on ticket 118 — no per-extruder vector model in this port |
| `printable_height` | A | **implemented** by ticket 26 (2026-09-03): `ResolvedConfig::printable_height` → `validate_printable_height` (`crates/slicer-model-io/src/loader.rs`), called from `run_slice`; emitted from resolved config, shadowing the padding literal. Default 250.0 is a recorded deviation from canonical's 100.0 |

### Printer / Machine / Printer identity
| `allow_mix_temp` | X | out of scope — dead in canonical |
| `printer_model` | A | crates/slicer-gcode — **closed by ticket 27, no code change**: already live through `serialize_config_block`'s `raw_config.contains_key` synthesis guard; canonical's other pipeline reads are vendor-proprietary (out-of-scope class) |
| `printer_structure` | A | **owner corrected by ticket 27: machine-gcode-emit, not crates/slicer-gcode** — its only non-GUI canonical behaviour is the time-lapse injection gate in `GCode::process_layer`; implemented directly, divergences in `DEV-168` |
| `printer_technology` | X | out of scope — preset-management (03 class) |
| `printer_variant` | X | out of scope — preset-management (03 class; SLA-only metadata consumer in Format/SL1.cpp) |

### Printer / Machine / Resonance
| `max_resonance_avoidance_speed` | B | crates/slicer-gcode — **implemented in packet `orca-feature-gaps_28_resonance-avoidance-emitter`** (2026-12-29): `HOST_RUNTIME_KEYS` float default `120.0` (min `0`, scalar-global), `GCode::_extrude` OuterWall half-range boost-to-max feedrate adjustment; `DEV-260` |
| `min_resonance_avoidance_speed` | B | crates/slicer-gcode — **implemented in packet `orca-feature-gaps_28_resonance-avoidance-emitter`** (2026-12-29): `HOST_RUNTIME_KEYS` float default `70.0` (min `0`, scalar-global), lower-half `min(speed, min)` clamp; `DEV-260` |
| `resonance_avoidance` | B | crates/slicer-gcode — **implemented in packet `orca-feature-gaps_28_resonance-avoidance-emitter`** (2026-12-29): `HOST_RUNTIME_KEYS` bool default `false`, `GCode::_extrude` external-perimeter gate; false is byte-identical; `DEV-260` |

### Printer / Machine / Timing
| `machine_load_filament_time` | B | crates/slicer-gcode (estimator.rs) |
| `machine_tool_change_time` | B | crates/slicer-gcode (estimator.rs) |
| `machine_unload_filament_time` | B | crates/slicer-gcode (estimator.rs) |
| `time_cost` | B | crates/slicer-gcode (estimator.rs) |

### Quality / Bridging
| `bridge_angle` | B | classic-perimeters + arachne-perimeters (LayerRegion.cpp + PerimeterGenerator.cpp) — **split to ticket 221** (`_48(a)`; packet `orca-feature-gaps_48` owns `_48(b)` only) |
| `bridge_density` | B | infill modules — **live** (ticket 34, direct implementation): divides bridge line spacing in `RectilinearInfill::run_infill` and `wave-overhangs`' fallback fill. `max` corrected 120→125 against the oracle. Not read by `gyroid-infill` (ticket 127); bare-number spelling misread (ticket 128) |
| `counterbore_hole_bridging` | B | **implemented** by packet `orca-feature-gaps_48` (`_48(b)`, 2026-12-28): `HOST_RUNTIME_KEYS` + host prepass `PrePass::ShellClassification` (`classify_counterbore_bridges_in_slices`, porting `PerimeterGenerator::process_no_bridge`'s `chbFilled`/`chbBridges` branches + `BridgeDetector` coverage subset); defaults to `none` byte-identically; `DEV-241` records the `detect_surfaces_type` / `Layer::make_perimeters` deferrals (issue 277) |
| `dont_filter_internal_bridges` | B | bridge-over-infill (host prepass qualification + InfillPostProcess construction seam, PrintObject.cpp) — **live** (ticket 82, no packet: multiplier 3/1 + partial-gate bypass in `gate_internal_bridge_sites` + short-line filter in the construction arm; bool `false` = canonical `ibfDisabled`) |
| `enable_extra_bridge_layer` | B | bridge-over-infill (host prepass qualification + InfillPostProcess construction seam, PrintObject.cpp) — **live** (ticket 82, no packet: carrier-free duplicate pass in `gate_internal_bridge_sites`; bool `false` = canonical `eblDisabled`) |
| `internal_bridge_angle` | B | bridge-over-infill (host prepass qualification + InfillPostProcess construction seam, PrintObject.cpp) — **live** (ticket 82, no packet: `angle_override` into `determine_bridging_angle`; default 0.0 = canonical automatic; range [0, 180] matches) |
| `internal_bridge_density` | B | infill modules — **live** (ticket 34, direct implementation): internal-bridge twin of `bridge_density`, selected off `is_internal_bridge` in both bridge-fill holders. Not read by `gyroid-infill` (ticket 127) |
| `internal_bridge_flow` | B | infill modules — **live** (ticket 57, no packet: already landed by ticket 34's direct implementation in both bridge-fill holders + host harvest; owner corrected from `crates/slicer-gcode` — the emitter must not scale, `flow_factor` already carries it) |
| `thick_internal_bridges` | B | infill modules — **live** (ticket 34, direct implementation): selects `canonical_bridging_flow`'s round-thread spacing for internal bridges in both bridge-fill holders. Canonical's second read site (`Print::validate`'s `allow_thin_bridge_width`) is config-range validation, deferred to ticket 113 |

### Quality / Ironing
| `ironing_angle` | A | top-surface-ironing + support-surface-ironing |
| `ironing_angle_fixed` | A | top-surface-ironing + support-surface-ironing |
| `ironing_inset` | A | top-surface-ironing + support-surface-ironing |
| `ironing_type` | B | top-surface-ironing + support-surface-ironing | (ticket 07 reclassification — enum modes unexpressible via the shared `ironing_enabled` bool; mode-selection logic) |

### Quality / Layer height
| `first_layer_print_sequence` | B | **implemented** by packet `orca-feature-gaps_41` (P66, 2026-12-29, `295-print-sequence-tool-ordering`): `crates/slicer-gcode` emission stage `DefaultGCodeEmitter` post-rotation stable re-sort (`HOST_RUNTIME_KEYS` `float-list` extension carrier; `DEV-258(a)-(e)`) |
| `first_layer_sequence_choice` | X | out of scope — dead alternate spelling |
| `other_layers_print_sequence` | B | **implemented** by packet `orca-feature-gaps_41` (P66, 2026-12-29, `295-print-sequence-tool-ordering`): `crates/slicer-gcode` emission stage `DefaultGCodeEmitter` post-rotation stable re-sort (`HOST_RUNTIME_KEYS` `float-list` extension carrier; `DEV-258(a)-(e)`) |
| `other_layers_print_sequence_nums` | B | **implemented** by packet `orca-feature-gaps_41` (P66, 2026-12-29, `295-print-sequence-tool-ordering`): `crates/slicer-gcode` emission stage cycle-coverage gate (`HOST_RUNTIME_KEYS` `int` extension carrier; `DEV-258(b)`) |
| `other_layers_sequence_choice` | X | out of scope — dead alternate spelling |

### Quality / Line width
| `support_line_width` | B | support-planner (support flow) |

### Quality / Overhangs
| `make_overhang_printable` | B | `com.core.conical-overhang` (`PrePass::SliceTransform`) |
| `make_overhang_printable_angle` | B | `com.core.conical-overhang` (`PrePass::SliceTransform`) |
| `make_overhang_printable_hole_size` | B | `com.core.conical-overhang` (`PrePass::SliceTransform`) |

### Quality / Precision
| `elefant_foot_compensation` | C | `com.core.slice-compensation` (`PrePass::SliceTransform`) |
| `elefant_foot_compensation_layers` | C | `com.core.slice-compensation` (`PrePass::SliceTransform`) |
| `enable_arc_fitting` | B | crates/slicer-gcode (G2/G3 emission) + `classic-perimeters` + `arachne-perimeters` (`0.2 × resolution` contour tightening) |
| `hole_to_polyhole` | C | `com.core.polyhole` (`PrePass::SliceTransform`) |
| `hole_to_polyhole_threshold` | C | `com.core.polyhole` (`PrePass::SliceTransform`) |
| `hole_to_polyhole_twisted` | C | `com.core.polyhole` (`PrePass::SliceTransform`) |
| `precise_z_height` | B | layer-planner (Slicing.cpp generate_object_layers) — **blocked, unimplemented** by ticket 77: live coBool (default false, per-object) whose last-5-layer redistribution clamps every adjusted height to the min/max envelope the port lacks (no ticket-27 hazard — `layer-planner-default`'s `generate_object_layers` is the direct analog); user ruling (grilled 2026-09-09) waits for the real envelope rather than a substitute clamp; re-filed as ticket 145, blocked on 141 + 144 |
| `resolution` | B | **dissolved (already live)** — `ResolvedConfig::resolution()`, `RESOLUTION_FLOOR_MM`, `slicer-sdk::contour_resolution::tolerance_units`, consumed by both perimeter modules; `gcode_resolution` / `infill_resolution` / `support_resolution` stay as PnP-specific emit-time per-role tolerances (ticket 105) |
| `xy_contour_compensation` | C | `com.core.slice-compensation` (`PrePass::SliceTransform`) |
| `xy_hole_compensation` | C | `com.core.slice-compensation` (`PrePass::SliceTransform`) |

### Quality / Seam
| `has_scarf_joint_seam` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `role_based_wipe_speed` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `scarf_angle_threshold` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `scarf_joint_flow_ratio` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `scarf_joint_speed` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `scarf_overhang_threshold` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `seam_gap` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `seam_slope_conditional` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `seam_slope_entire_loop` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `seam_slope_inner_walls` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `seam_slope_min_length` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `seam_slope_start_height` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `seam_slope_steps` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `seam_slope_type` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `staggered_inner_seams` | A | seam-placer (SeamPlacer.cpp) |
| `wipe_before_external_loop` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |
| `wipe_on_loops` | B | crates/slicer-gcode (GCode::extrude_loop clipping) |

### Quality / Wall generator — Arachne
| `min_feature_size` | A | arachne-perimeters |

### Quality / Walls and surfaces
| `bottom_solid_infill_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 287) |
| `extruder` | B | — **P80 dissolved, folded into ticket 124** by ticket 87 (2026-09-10): canonical's `extruder` (coInt, 0 = inherit) assigns objects/volumes to tools and normalises onto the six `*_filament_id` selectors (`apply_to_print_region_config`, `PrintObject.cpp`, plus `normalize_fdm` / `auto_assign_extruders` / 3MF/Model bookkeeping); this port already resolves those six per entity at runtime (ticket 46) and carries per-object `extruder` metadata only as `ResolvedConfig.extensions` — a standalone packet would be declaration-only (rule 1); the per-object identity the assignment needs is 124's sequential-printing feature |
| `first_layer_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 287) |
| `gap_fill_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 287) |
| `inner_wall_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 287) |
| `internal_solid_infill_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 287) |
| `is_infill_first` | B | — **returned to the queue, unimplemented** by ticket 61: per-region walls-vs-infill order (+ first-layer-always-walls exception) lives in runtime orchestration (`assemble_ordered_entities_with_support_identities`), not emission — the emitter preserves `ordered_entities` and must not reorder; wiring it in the emitter would be the wrong seam (ticket-27 hazard) |
| `max_travel_detour_distance` | B | — **returned to the queue, unimplemented** by ticket 61: zero-disables detour cap over a perimeter-avoiding planner the port does not have (path-optimization emits direct inter-region travel; the emitter consumes precomputed travels) — a limit with no planner would be declaration-only (rule 1); missing feature: avoid-crossing-perimeters planner |
| `outer_wall_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 287) |
| `overhang_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 287) (overhang selection via point-level `overhang_quartile` marking; port has no `OverhangPerimeter` role) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** |
| `print_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 288) |
| `reduce_crossing_wall` | B | — **returned to the queue, unimplemented** by ticket 62: the enable for perimeter-avoiding travel (`AvoidCrossingPerimeters::travel_to` + `init_layer`, `GCode.cpp`) over a planner the port does not have (path-optimization emits direct inter-region travel; the emitter consumes precomputed travels — ticket-61's detour precedent); wiring the bool alone would be declaration-only (rule 1); missing feature: avoid-crossing-perimeters planner (shared with `max_travel_detour_distance`) |
| `set_other_flow_ratios` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (adopted from 287/288; the gate arms the nine gated ratios) |
| `small_area_infill_flow_compensation` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 288) |
| `small_area_infill_flow_compensation_model` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 288) |
| `sparse_infill_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 288) |
| `support_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 288) |
| `support_interface_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 288) |
| `top_solid_infill_flow_ratio` | B | crates/slicer-gcode (emission flow scaling) — **implemented 2026-12-28 in packet `orca-feature-gaps_33`** (re-authored from 288) |

### Speed / Acceleration
| `accel_to_decel_enable` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `accel_to_decel_factor` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `bridge_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `default_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `initial_layer_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `inner_wall_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `internal_solid_infill_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `outer_wall_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `sparse_infill_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `top_surface_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `travel_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, per-extruder `VectorScope::Extruder`; packet 289 legacy id) |
| `initial_layer_travel_acceleration` | B | crates/slicer-gcode (per-entity accel selection + flavor M204/SET_VELOCITY_LIMIT) — **implemented in packet 35** (`orca-feature-gaps_35_speed-acceleration-emitter`, ticket 166 fold, `base_key = travel_acceleration`) |

### Speed / Advanced (Speed)
| `extrusion_rate_smoothing_external_perimeter_only` | B | `com.core.pressure-equalizer` (`PostPass::GCodePostProcess` / `gcode-postprocess-plugin`, module-owned `pressure-equalizer.toml`) — **implemented in packet 36** (`orca-feature-gaps_36_speed-advanced-emitter`; packet 290 legacy id) |
| `max_volumetric_extrusion_rate_slope` | B | `com.core.pressure-equalizer` (`PostPass::GCodePostProcess` / `gcode-postprocess-plugin`, module-owned `pressure-equalizer.toml`) — **implemented in packet 36** (`orca-feature-gaps_36_speed-advanced-emitter`; packet 290 legacy id) |
| `max_volumetric_extrusion_rate_slope_segment_length` | B | `com.core.pressure-equalizer` (`PostPass::GCodePostProcess` / `gcode-postprocess-plugin`, module-owned `pressure-equalizer.toml`) — **implemented in packet 36** (`orca-feature-gaps_36_speed-advanced-emitter`; packet 290 legacy id) |

### Speed / Initial layer speed
| `slow_down_layers` | B | crates/slicer-gcode (per-entity slow-down blend in emit.rs over the feedrate.rs table, plus absorbed ticket 208's live `initial_layer_speed` / `initial_layer_infill_speed` / `initial_layer_travel_speed` wiring) — **implemented in packet `orca-feature-gaps_37_slow-down-layers-initial-layer-speed`** (legacy packet 291, ticket 65 + ticket 208/219) |

### Speed / Jerk (XY)
| `default_jerk` | B | crates/slicer-gcode (per-entity jerk-selection stage in emit.rs) — **in packet 292** by ticket 66 |
| `default_junction_deviation` | B | crates/slicer-gcode (per-entity jerk-selection stage in emit.rs) — **in packet 292** by ticket 66 |
| `infill_jerk` | B | crates/slicer-gcode (per-entity jerk-selection stage in emit.rs) — **in packet 292** by ticket 66 |
| `initial_layer_jerk` | B | crates/slicer-gcode (per-entity jerk-selection stage in emit.rs) — **in packet 292** by ticket 66 |
| `inner_wall_jerk` | B | crates/slicer-gcode (per-entity jerk-selection stage in emit.rs) — **in packet 292** by ticket 66 |
| `outer_wall_jerk` | B | crates/slicer-gcode (per-entity jerk-selection stage in emit.rs) — **in packet 292** by ticket 66 |
| `top_surface_jerk` | B | crates/slicer-gcode (per-entity jerk-selection stage in emit.rs) — **in packet 292** by ticket 66 |
| `travel_jerk` | B | crates/slicer-gcode (per-entity jerk-selection stage in emit.rs) — **in packet 292** by ticket 66 |

### Speed / Other layers speed
| `internal_solid_infill_speed` | B | **implemented** by packet `orca-feature-gaps_39` (P60, 2026-12-28): `SPEED_KEYS` row (`FeedrateConfig`, default 100, min 1, resolved-config twin through registry seeding) driving the `InternalSolidInfill` role arm in `role_base_speed_mm_per_s`; `DEV-258` records bounds-as-divergence, scalar-global vs per-nozzle vectors, and the small-perimeter gate notes |
| `small_perimeter_speed` | B | **implemented** by packet `orca-feature-gaps_39` (P60, 2026-12-28): `HOST_RUNTIME_KEYS` `float_or_percent` default `50%` over live `outer_wall_speed` (min 0, host-only omitted) plus `small_perimeter_threshold` host row; loop-length-gated small-loop `F` override at the per-entity emitter seam (closed `OuterWall`/`InnerWall`/`ThinWall` loops at or under `threshold * 2 * PI`); `DEV-258` records the reconciliation |

### Strength / Advanced (Strength)
| `align_infill_direction_to_model` | B | infill modules |
| `detect_narrow_internal_solid_infill` | B | infill modules |
| `ensure_vertical_shell_thickness` | B | object-level solid-fill planning (PrintObject.cpp) — **in packet 299** by ticket 80 |
| `extra_solid_infills` | B | object-level solid-fill planning (PrintObject.cpp) — **in packet 299** by ticket 80 |
| `infill_combination` | B | object-level infill planning (PrintObject.cpp) — **in packet 299** by ticket 80 |
| `infill_combination_max_layer_height` | B | object-level infill planning (PrintObject.cpp) — **in packet 299** by ticket 80 |
| `minimum_sparse_infill_area` | B | infill modules — **live** (ticket 35, direct implementation): small sparse islands convert to internal solid fill in the host `PrePass::ShellClassification` prepass, measured pre-wall-inset (strictly conservative). Islands land in the dedicated `internal_solid_fill` bucket (five-way fill partition; emitted as `InternalSolidInfill` by the `claim:top-fill` holders) |

### Strength / Infill
| `fill_multiline` | A | infill modules |
| `gap_fill_target` | A | infill modules |
| `internal_solid_infill_pattern` | A | infill modules |
| `solid_infill_direction` | A | infill modules |
| `solid_infill_rotate_template` | A | infill modules |
| `sparse_infill_pattern` | A | infill modules |
| `sparse_infill_rotate_template` | A | infill modules |

### Strength / Infill pattern-specific
| `infill_lock_depth` | A | infill modules |
| `infill_overhang_angle` | A | infill modules |
| `lateral_lattice_angle_1` | A | infill modules |
| `lateral_lattice_angle_2` | A | infill modules |
| `skeleton_infill_density` | A | infill modules |
| `skeleton_infill_line_width` | A | infill modules |
| `skin_infill_density` | A | infill modules |
| `skin_infill_depth` | A | infill modules |
| `skin_infill_line_width` | A | infill modules |
| `symmetric_infill_y_axis` | A | infill modules |

### Strength / Top/bottom shells
| `bottom_shell_thickness` | B | object-level solid-fill planning (PrintObject.cpp); wired in packet orca-feature-gaps_46 via host ShellClassification prepass |
| `bottom_surface_density` | A | infill modules |
| `bottom_surface_pattern` | A | infill modules |
| `top_shell_thickness` | B | object-level solid-fill planning (PrintObject.cpp); wired in packet orca-feature-gaps_46 via host ShellClassification prepass |
| `top_surface_density` | A | infill modules |
| `top_surface_pattern` | A | infill modules |

### Support / Advanced (Support)
| `bridge_no_support` | B | support-planner |
| `independent_support_layer_height` | B | support-planner |
| `max_bridge_length` | B | support-planner |
| `support_base_pattern` | B | support-planner |
| `support_base_pattern_spacing` | B | support-planner |

### Support / Interface
| `support_bottom_interface_spacing` | A | support-planner |
| `support_interface_loop_pattern` | A | support-planner |
| `support_interface_pattern` | A | support-planner |
| `support_interface_spacing` | A | support-planner |

### Support / Raft
| `raft_contact_distance` | A | support-planner |
| `raft_expansion` | A | support-planner |

### Support / Support
| `enforce_support_layers` | A | support-planner |
| `raft_first_layer_expansion` | A | support-planner |
| `support_bottom_z_distance` | A | support-planner |
| `support_critical_regions_only` | A | support-planner |
| `support_expansion` | A | support-planner |
| `support_object_first_layer_gap` | A | support-planner |
| `support_object_xy_distance` | A | support-planner |
| `support_remove_small_overhang` | A | support-planner |
| `support_style` | A | support-planner |
| `support_threshold_angle` | A | support-planner |
| `support_threshold_overlap` | A | support-planner |
| `support_type` | A | support-planner |

### Support / Support filament
| `support_filament` | B | support-planner |
| `support_interface_filament` | B | support-planner |
| `support_interface_not_for_body` | B | slicer-runtime entity assembly (`assemble_ordered_entities_with_support_identities` over `SupportToolSelection`) — **live** (ticket 74, direct implementation): tier-table `tool-ordering` owner corrected — no `ToolOrdering` module exists here; canonical's `ToolOrdering::collect_extruders` + `GCode::process_layer` fallback maps to the runtime's support/interface tool resolution (ticket-38 seam). Scalar coBool default true; `WipingExtrusions::mark_wiping_extrusions` arm named non-borrow (no port analogue) |

### Support / Support ironing
| `support_air_filtration` | B | machine-gcode-emit (printer-level master enable on packet 253's header/footer exhaust emission) — **folded into packet 253** by ticket 68 (ticket-35 precedent: operator on a decision another packet builds; owner corrected — canonical's reads are `_do_export` header/footer, not a host-emitter speed) |
| `support_ironing_pattern` | ~~A~~ → **returned to queue, unimplemented** | support-surface-ironing (holder seam absent) | (ticket 22: algorithm-selecting enum over `InfillPattern` — canonical `Fill::new_from_type(support_params.ironing_pattern)`. Holder-only under Authoring rule 4 / grilling Q3(a), so it is never declared as an input key. This port has no support-ironing claim, no holder key, and no concentric filler; standing that seam up is Tier C, not the Tier A this row assumed. Missing feature: **support-ironing filler selection through a claim seam, shipping at least canonical's default `rectilinear` as a holder**. Scope it with packet `orca-feature-gaps_16_support-interface-fill-claim-holders`.) |
| `support_ironing` | A | support-surface-ironing | (ticket 07 reclassification — independent bool so support ironing no longer rides the shared `ironing_enabled`) |

### Support / Tree supports
| `tree_support_angle_slow` | B | tree-support |
| `tree_support_auto_brim` | B | tree-support |
| `tree_support_branch_angle_organic` | B | tree-support |
| `tree_support_branch_diameter_organic` | B | tree-support |
| `tree_support_branch_distance_organic` | B | tree-support |
| `tree_support_brim_width` | B | tree-support |
| `tree_support_tip_diameter` | B | tree-support |
| `tree_support_top_rate` | B | tree-support |
| `tree_support_with_infill` | X | out of scope — obsolete in canonical (IGNORE set) |
