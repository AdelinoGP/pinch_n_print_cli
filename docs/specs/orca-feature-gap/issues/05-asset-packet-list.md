# Asset — Packet list for the FFF gap queue (ticket 05)

Derived from ticket 04's per-key tier assignment by applying the grouping rule
below. **92 packets, 392 keys** (Tier A 114, Tier B 263, Tier C 15 — plus 2
formerly fog-blocked Tier A keys, engaged by packet 54; **Tier D emptied
2026-11-27 by [ticket 172](./172-triage-tier-d-per-filament-keys-into-packets.md)**:
29 keys folded into P21/P38/P42 and 3 into new P92, the other 14 carried by
direct-implementation tickets 174–179, and `filament_max_volumetric_speed`
already live). Packet order is the queue order: **tier-major (A, B, C), then
owning module, then Orca UI section**.
(Amended by ticket 07: P14 +`ironing_type` [B], P15 +`support_ironing` [A];
amended by ticket 99: P01 +`fan_max_speed`/`fan_min_speed` [B]. P01 and P14
become mixed A/B packets — packet counts are now 18 A, 67 B, 6 C. Amended by
ticket 25: P18 becomes mixed A/B and sheds `silent_mode` (returned to the
queue) — packet counts are now 17 A, 68 B, 6 C. Amended by ticket 172: P21
+16 Tier D keys, P38 +12, P42 +1, new P92 +3.
**Amended 2026-12-04 by tickets [167](./167-rule-on-input-shaping-divergence.md),
[166](./166-queue-pre-snapshot-source-omissions.md), and
[165](./165-audit-post-snapshot-upstream-additions.md):** **97 packets**
(+5 new packets: **P93** Z Anti-Aliasing [`#228`, 4 C], **P94** top-surface
expansion [`#231`, 3 B], **P95** fast-purge `prime_volume_mode` [`#233`, 3 B],
**P96** virtual mixed-color `FilamentMixer` [`#234`, 8 C], **P97** 3-tier
multi-nozzle / hotend-changer engine [`#235`, 20 C/B]) + **11 direct graduates**
(`174`–`179`, `226`, `227`, `229`, `230`, `232`) + folds into existing packets/batches
(`142`, `147`, `173`, `181`, `209`, `210`, `211`, `212`, `214`, `215`, `216`, `217`,
`220`, `221`, `222`). Total scoped queue target: **493 keys** — full per-packet
deltas recorded in [166-asset-pre-snapshot-queue-plan.md](./166-asset-pre-snapshot-queue-plan.md) §6
and [165-asset-post-snapshot-upstream-additions.md](./165-asset-post-snapshot-upstream-additions.md).)

## The grouping rule (all rulings confirmed with the human, ticket 05 session)

- **Primary axis: owning module.** A packet's keys all belong to one owner at
  one decision-point seam (04's verified owner map).
- **Secondary axis: Orca UI section.** The section names the theme; keys are
  listed in 04's per-key table order (Orca UI order).
- **Tier is a purity check, not an axis.** In practice the owner split already
  separates tiers almost everywhere (e.g. Prime tower's 26 A keys are all
  wipe-tower, its 2 B keys are emitter). Where a group does mix tiers, split by
  tier. Tier is also the queue-order key: all-A packets first, then B, then C —
  which is the destination's cheapest-first ordering.
- **Size ceilings:** A ≤ 25 keys, B ≤ 12 keys, C ≤ 4 keys. A group over its
  ceiling splits by sub-theme (semantic cluster), split points recorded below.
  Grounded in step size: A keys are S-steps (declare + wire), B keys are M-steps
  (new logic + tests), C keys are new modules (ADR + guest rebuild).
- **Tier C:** one feature = one module, split above 4 keys by feature cluster.
  interlocking (6 keys) splits into two packets: beam definition (3) and
  structure & boundary (3). The first interlocking packet authors the module
  scaffold + its ADR; the second conforms to it. No other C feature is split.
- **ADR:** only interlocking and mmu-segmented-region packets author an ADR
  (algorithm port with port-strategy/seam decisions; undecided seam with
  host-bridge risk per ADR-0033). elefant-foot, polyhole, contour-compensation
  are routine `pnp_cli module new` scaffolds with parity-dictated behavior —
  no ADR (same class as skirt-brim, part-cooling, top-surface-ironing, which
  have zero ADR refs). ADRs are authored inside the packet-authoring ticket,
  number re-derived from disk at authoring time.
- **No merging.** Every (owner, section) group is its own packet even at 1–3
  keys — theme and fine-grained ordering win; 2-key packets are normal
  precedent (packet 212). Merged owner-level "misc" packets would exceed the B
  ceiling immediately (an emitter misc alone would be 15 B keys).
- **Shared-owner keys** go to the owner with the decision point:
  `printable_height`/`extruder_printable_area`/`extruder_printable_height` →
  emitter; `bed_exclude_area` → wipe-tower; `timelapse_type` → wipe-tower
  (primary); `spiral_mode` → emitter (cross-cutting with print/orchestration —
  noted in the packet); ironing keys → top-surface-ironing (shared with
  support-surface-ironing).

## Split points (groups over their ceiling)

| Packet | keys | split |
|---|---|---|
| P02/P03 — Prime tower (A) | 26 | 13+13: interface/tower-feature keys, then purge/geometry keys |
| P36/P37 — Retraction (B) | 19 | 8+11: lift/toolchange/restart keys, then wipe/travel/cut keys incl. `retract_before_wipe` from P36 (`long_retractions_when_ec` returned to the queue by ticket 43) |
| P52/P53 — Seam (B) | 16 | 8+8: scarf/slope keys, then slope-variant/wipe keys |
| P54/P55 — Walls and surfaces (B) | 17 | 8+7+1: flow-ratio keys + adopted gate, then compensation/remaining-ratio keys, then the returned travel key (re-sized by tickets 61+62: `is_infill_first` + `max_travel_detour_distance` + `reduce_crossing_wall` returned to the queue, `set_other_flow_ratios` adopted P55→P54) |
| P89/P90 — interlocking (C) | 6 | 3+3: beam definition, then structure & boundary |

Split boundaries are proposals; the authoring ticket may adjust the boundary by
sub-theme without changing the packet count. `hole_to_polyhole_max_edges`
(flagged by 04) is still missing from the inventory and not in any packet.

## Formerly deferred (emptied by ticket 172, 2026-11-27)

- **2 formerly fog-blocked Tier A keys** — `filament_density`, `filament_diameter`
  (declare-in-manifest work). The fog cleared with ADR-0075, but their carrier is
  packet 54 (ticket 171), not the Tier D triage: `filament_density` migrates to
  scalar + `Tool` and `filament_diameter` gains `vector_scope = tool` plus the
  per-tool E-axis read. Re-derive any residual declaration work at packet 54's
  implementation.
- **47 Tier D keys** — dispositioned by
  [ticket 172](./172-triage-tier-d-per-filament-keys-into-packets.md): 29 fold
  into existing packets (P21 +16, P38 +12, P42 +1), 3 form new P92,
  `filament_max_volumetric_speed` is already live, and 14 are carried by the
  direct-implementation tickets 174–179 listed below. None remain deferred.
- **Direct-implementation graduates (no packet):** [174](./174-implement-filament-flow-adaptive-volumetric-speed.md)
  (3 flow/speed keys), [175](./175-implement-filament-shrinkage-compensation.md)
  (2 shrinkage keys), [176](./176-implement-filament-soluble-support-classification.md)
  (2 classification keys), [177](./177-implement-multi-filament-compatibility-validation.md)
  (3 validation keys), [178](./178-implement-per-filament-ironing-overrides.md)
  (3 ironing overrides), [179](./179-implement-filament-cost-statistics.md)
  (1 statistics key). None is a packet; each re-sizes at claim time under the
  *packets are for complex implementation only* rule.

---

# Packet list (92)

## Tier A — 20 packets

### P01 — Cooling / Notes — part-cooling (19 keys — 17 Tier A plumbing + 2 Tier B logic)

`activate_air_filtration`, `activate_chamber_temp_control`, `additional_cooling_fan_speed`, `auxiliary_fan`, `complete_print_exhaust_fan_speed`, `dont_slow_down_outer_wall`, `during_print_exhaust_fan_speed`, `fan_cooling_layer_time`, `fan_kickstart`, `fan_max_speed`, `fan_min_speed`, `fan_speedup_overhangs`, `fan_speedup_time`, `full_fan_speed_layer`, `internal_bridge_fan_speed`, `ironing_fan_speed`, `overhang_fan_threshold`, `reduce_fan_stop_start_freq`, `support_material_interface_fan_speed`

(Amended by ticket 99: `fan_max_speed` + `fan_min_speed` reclassified from
false gaps — the rename exposed Orca's percent 0–100 scale vs Pinch's raw
0–255; packet work is scale conversion + wiring `fan_min_speed` to its
consumer via `reduce_fan_stop_start_freq`. P01 becomes a mixed A/B packet.)

### P02 — Multimaterial / Prime tower (1/2) — wipe-tower (13 keys, Tier A)

`enable_filament_ramming`, `enable_tower_interface_cooldown_during_tower`, `enable_tower_interface_features`, `filament_tower_interface_pre_extrusion_dist`, `filament_tower_interface_pre_extrusion_length`, `filament_tower_interface_print_temp`, `filament_tower_interface_purge_volume`, `filament_tower_ironing_area`, `prime_tower_brim_width`, `prime_tower_enable_framework`, `prime_tower_flat_ironing`, `prime_tower_infill_gap`, `prime_tower_skip_points`

### P03 — Multimaterial / Prime tower (2/2) — wipe-tower (13 keys, Tier A)

`purge_in_prime_tower`, `single_extruder_multi_material`, `wipe_tower_bridging`, `wipe_tower_cone_angle`, `wipe_tower_extra_flow`, `wipe_tower_extra_rib_length`, `wipe_tower_extra_spacing`, `wipe_tower_fillet_wall`, `wipe_tower_max_purge_speed`, `wipe_tower_no_sparse_layers`, `wipe_tower_rib_width`, `wipe_tower_rotation_angle`, `wipe_tower_wall_type`

### P04 — Printer / Machine / Print volume — wipe-tower (1 keys, Tier A)

`bed_exclude_area`

### P05 — Others / Brim — skirt-brim (6 keys, Tier A)

`brim_ears`, `brim_ears_detection_length`, `brim_ears_max_angle`, `brim_object_gap`, `brim_type`, `brim_use_efc_outline`

### P06 — Others / Skirt — skirt-brim (5 keys, Tier A)

`draft_shield`, `min_skirt_length`, `single_loop_draft_shield`, `skirt_start_angle`, `skirt_type`

### P07 — Others / Fuzzy Skin — fuzzy-skin (7 keys, Tier A)

`fuzzy_skin`, `fuzzy_skin_first_layer`, `fuzzy_skin_mode`, `fuzzy_skin_noise_type`, `fuzzy_skin_octaves`, `fuzzy_skin_persistence`, `fuzzy_skin_scale`

### P08 — Strength / Infill — infill modules (7 keys, Tier A)

`fill_multiline`, `gap_fill_target`, `internal_solid_infill_pattern`, `solid_infill_direction`, `solid_infill_rotate_template`, `sparse_infill_pattern`, `sparse_infill_rotate_template`

### P09 — Strength / Infill pattern-specific — infill modules (10 keys, Tier A)

`infill_lock_depth`, `infill_overhang_angle`, `lateral_lattice_angle_1`, `lateral_lattice_angle_2`, `skeleton_infill_density`, `skeleton_infill_line_width`, `skin_infill_density`, `skin_infill_depth`, `skin_infill_line_width`, `symmetric_infill_y_axis`

### P10 — Strength / Top/bottom shells — infill modules (4 keys, Tier A)

`bottom_surface_density`, `bottom_surface_pattern`, `top_surface_density`, `top_surface_pattern`

### P11 — Support / Interface — support-planner (4 keys, Tier A)

`support_bottom_interface_spacing`, `support_interface_loop_pattern`, `support_interface_pattern`, `support_interface_spacing`

### P12 — Support / Raft — support-planner (2 keys, Tier A)

`raft_contact_distance`, `raft_expansion`

### P13 — Support / Support — support-planner (12 keys, Tier A)

`enforce_support_layers`, `raft_first_layer_expansion`, `support_bottom_z_distance`, `support_critical_regions_only`, `support_expansion`, `support_object_first_layer_gap`, `support_object_xy_distance`, `support_remove_small_overhang`, `support_style`, `support_threshold_angle`, `support_threshold_overlap`, `support_type`

### P14 — Quality / Ironing — top-surface-ironing (4 keys — 3 Tier A plumbing + 1 Tier B logic)

`ironing_angle`, `ironing_angle_fixed`, `ironing_inset`, `ironing_type`

(Amended by ticket 07: `ironing_type` reclassified from "already implemented
(narrowed)" to a genuine gap — widens the shared `ironing_enabled` bool to
Orca's 4-mode enum.)

### P15 — Support / Support ironing — support-surface-ironing (1 key, Tier A)

`support_ironing`

(Amended by ticket 07: `support_ironing` reclassified from "already
implemented (narrowed)" to a genuine gap — an independent bool so support
ironing no longer rides the shared `ironing_enabled`.)

(Amended by ticket 22, at authoring: **`support_ironing_pattern` is removed
from this packet and returned to the queue as unimplemented.** It is an
algorithm-selecting enum over `InfillPattern`, so Authoring rule 4 / grilling
Q3(a) make it holder-only — never a declared input key — and this port has no
support-ironing claim seam and no concentric filler. P15 is a 1-key change;
the single-key implementation was applied directly under ticket 22. The
holder seam remains a separate follow-up with packet
`orca-feature-gaps_16_support-interface-fill-claim-holders`.)

### P16 — Quality / Wall generator — Arachne — arachne-perimeters (1 keys, Tier A)

`min_feature_size`

### P17 — Quality / Seam — seam-placer (1 keys, Tier A)

`staggered_inner_seams`

### P18 — Printer / Machine / Power / recovery — emitter (3 keys — 1 Tier A plumbing + 2 Tier B logic)

`disable_m73`, `emit_machine_limits_to_gcode`, `enable_power_loss_recovery`

(Amended by ticket 25, at authoring: **`silent_mode` is removed from this packet
and returned to the queue as unimplemented.** Canonical reads every
`machine_max_*` key as a stride-2 normal/stealth variant pair and `silent_mode`
selects the variant; PnP's scalar `Option<f32>` machine-limit fields have no
variant dimension, so the key cannot drive anything — a per-variant
machine-limit model (P47 family) is the missing feature, filed as ticket 117.
`emit_machine_limits_to_gcode` and `enable_power_loss_recovery` are re-tiered
A → B: both build new emitter logic (canonical `GCode::print_machine_envelope`
and `GCodeWriter::enable_power_loss_recovery`). P18 becomes a mixed A/B packet;
packet counts are now 17 A, 68 B, 6 C.)

**`silent_mode` landed directly via [ticket 117](./117-silent-mode-per-variant-machine-limit-model.md)
(2026-09-11, no packet):** the per-variant model it was returned for now
exists — the ten `machine_max_*` fields are `Option<MachineLimitPair>`
keeping both stride-2 entries, and `silent_mode` (canonical default `false`)
selects the stealth entry in `EstimatorLimits::from_config`. P18's packet
stays 3 keys; this key closes alongside it.

### P19 — Printer / Machine / Print volume — emitter (1 key implemented, 2 returned)

`printable_height` — **implemented directly** (no packet) by ticket 26 on
2026-09-03, under the map's "Packets are for complex implementation only" rule.
It now drives a build-volume height rejection (`validate_printable_height`,
`crates/slicer-model-io/src/loader.rs`) and is emitted from the resolved config
rather than from `ORCA_CONFIG_PADDING`. Default deviates from canonical at
250.0 mm (DEVIATION_LOG).

`extruder_printable_area`, `extruder_printable_height` — **returned to the queue
as unimplemented** by ticket 26 under Authoring rule 1. Both are per-extruder
vectors defaulting to empty/`{0}` and are inert on a single-extruder printer;
their only behaviour-changing canonical paths are multi-extruder wipe-tower ones
(`Print::get_extruder_shared_printable_polygon` feeding
`WipeTower::set_shared_print_bed`, and `WipeTower::is_valid_last_layer`), so the
emitter is the wrong owner. Their real home is the wipe-tower packet tickets
(28–31). Everything else canonical does with them is diagnostics or GUI, and
several of those functions have no caller at all.

### P20 — Printer / Machine / Printer identity — emitter (2 keys closed, no packet)

Closed by ticket 27 through **direct implementation**, no packet.

`printer_structure` — **implemented directly**. Declared as an enum
(`undefine`/`corexy`/`i3`/`hbot`/`delta`) on **`machine-gcode-emit`**, not on the
emitter: the tier table's `crates/slicer-gcode` owner was wrong, because the key's
only non-GUI canonical behaviour is the time-lapse injection gate in
`GCode::process_layer` (`need_insert_timelapse_gcode_for_traditional`), and this
port's `time_lapse_gcode` injection site belongs to that module. It now suppresses
time-lapse injection on non-i3 single-tool prints. Three recorded divergences in
`DEV-168` (the `undefine` default does not suppress; the `!spiral_vase` clause is
unwirable here; `is_multi_extruder` stands in as "the print performs a
toolchange").

`printer_model` — **already covered, no code change**. A user-set `printer_model`
already reaches the emitter's live decision point: `serialize_config_block`
(`crates/slicer-gcode/src/serialize.rs`) synthesizes `Generic PNP Printer` only
when `raw_config` lacks the key, so a supplied value wins through the
`emit_config_kv` dedup path. Both arms are pinned by
`config_block_synthesizes_non_bbl_printer_model` and
`config_block_fork_keys_never_shadowed`
(`crates/slicer-runtime/tests/integration/gcode_header_thumbnail_config_blocks_tdd.rs`),
and the contract is documented in `docs/02_ir_schemas.md`. Canonical's remaining
pipeline reads of the key are vendor-proprietary branches —
`is_bambu_x2d_printer` (`GCode.cpp`), `GCodeProcessor::s_IsBBLPrinter`, and the
Elegoo M6211 time estimate (`ElegooGCodeProcessorHelper.cpp`) — which fall in
ticket 03's Bambu-proprietary / vendor-hardware out-of-scope class.

## Tier B — 66 packets

### P21 — Extruder / Nozzle / MMU Hardware — wipe-tower (21 keys, Tier B)

`cooling_tube_length`, `cooling_tube_retraction`, `extra_loading_move`, `high_current_on_filament_swap`, `parking_pos_retraction`, `filament_change_length`, `filament_cooling_final_speed`, `filament_cooling_initial_speed`, `filament_cooling_moves`, `filament_loading_speed`, `filament_loading_speed_start`, `filament_minimal_purge_on_wipe_tower`, `filament_multitool_ramming`, `filament_multitool_ramming_flow`, `filament_multitool_ramming_volume`, `filament_ramming_parameters`, `filament_stamping_distance`, `filament_stamping_loading_speed`, `filament_toolchange_delay`, `filament_unloading_speed`, `filament_unloading_speed_start`

**Blocked and re-filed (ticket 28, 2026-09-03).** Not authorable: all five
original keys are live only in `WipeTower2`'s Type2 SEMM unload/load
choreography, fused with Tier D per-filament ramming values, and gated on
`single_extruder_multi_material` + `enable_filament_ramming` — neither of which
exists in this tree. A packet today would be 100% declaration-only (Authoring
rule 1). Re-filed as ticket 119, which also adopts
`extruder_printable_area` / `extruder_printable_height` (returned to the queue
by ticket 26); both were blocked on ticket 118 at re-file time (118 and 125 are
now resolved, so the live blocker is 171).

**Amended by [ticket 172](172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):** ADR-0075 cleared the fusion fog, so the 16 Tier D values that
ticket 28's table fused with these keys are adopted here rather than re-filed
separately — the loading/unloading ladders, cooling shuttle, stamping,
ramming family (`filament_ramming_parameters` / `filament_multitool_ramming*`),
`filament_toolchange_delay`, the `filament_minimal_purge_on_wipe_tower` clamp,
and `filament_change_length` (Type1/estimate-side; re-derive its consumer at
authoring under rule 3). P21 is now 21 keys; the authoring ticket remains 119
(23 keys including the two adopted from ticket 26), blocked on 171. The
per-filament values are `vector_scope = tool` (packet 54).

### P22 — Multimaterial / Filament for Features — wipe-tower (1 keys, Tier B)

`wipe_tower_filament`

**Dissolved (ticket 29, 2026-09-03).** P22 is not a packet boundary. The key
selects which filament prints the tower's *finish extrusions* (shell, brim,
sparse infill), and this port's tower is **purge-only** — so the key has no
subject, and wiring it to the purge's tool would invert its meaning. Ticket 29's
census found the same absent body under packet 255's ten with-gap keys and P02's
framework / brim-width / infill-gap / flat-ironing keys; the user ruled the body
**in scope at full canonical parity**. `wipe_tower_filament` folds into ticket
122 (prime tower body parity) and is not authored separately.

### P23 — Multimaterial / Flush options — wipe-tower (2 keys closed, no packet)

Closed by ticket 30 through **direct implementation**, no packet. The "Tier B new
logic" sizing did not survive contact with the tree: `WipeTower::generate_purge_paths`
already converted a purge volume into the scan-line box depth and the prime entity's
extruded length — the same arithmetic canonical's `get_wipe_depth` does — and simply
ignored which tool change it was serving. The work was a per-pair lookup in front of
an existing consumer.

`flush_volumes_matrix` — **implemented directly**. A flat row-major `N*N` float list
indexed `[from_tool][to_tool]`, matching canonical `WipeTower2::extract_wipe_volumes`.
`WipeTower::purge_volume_for` selects the entry for each tool change; a non-square
length is rejected rather than truncated. Unset, it falls back to the flat
`prime_volume`, so no existing print's g-code changes.

`flush_multiplier` — **implemented directly**. Scales matrix entries only, never the
fallback. Canonical default `0.3` lives in code, not the manifest, because a plain
`float` manifest default never reaches a module (only `percent` /
`float_or_percent` schema defaults are threaded into `ResolvedConfig`).

Four recorded divergences in `DEV-169`: the fallback (canonical zeroes the matrix
unless `purge_in_prime_tower && single_extruder_multi_material`, neither of which
exists here — both are P02); the multiplier not scaling the fallback; one scalar
multiplier rather than canonical's per-extruder `coFloats` (blocked on ticket 118's
per-tool config mechanism); and no `filament_minimal_purge_on_wipe_tower` clamp
(Tier D per-filament config, not in this tree). `flush_multiplier_fast` and
`prime_volume_mode` are canonical's fast-purge branch and are not in this queue.

Verified by `cargo test -p wipe-tower` (7 new tests) plus narrow no-regression runs
on `gcode_toolchange_wrapping`, the runtime `contract` wipe-tower parity test, and
`finalization_live`.

### P24 — Others / Special mode — wipe-tower (1 keys, Tier B)

`timelapse_type`

### P25 — Extruder / Nozzle / Nozzle — skirt-brim (1 keys, Tier B)

`nozzle_height`

### P26 — Calibration / Flow / Pressure advance calibration — infill modules (1 keys, Tier B)

`calib_flowrate_topinfill_special_order`

### P27 — Quality / Bridging — infill modules (3 keys, Tier B)

`bridge_density`, `internal_bridge_density`, `thick_internal_bridges`

### P28 — Strength / Advanced (Strength) — infill modules (3 keys, Tier B)

`align_infill_direction_to_model`, `detect_narrow_internal_solid_infill`, `minimum_sparse_infill_area`

### P29 — Quality / Line width — support-planner (1 keys, Tier B)

`support_line_width`

### P30 — Support / Advanced (Support) — support-planner (5 keys, Tier B)

`bridge_no_support`, `independent_support_layer_height`, `max_bridge_length`, `support_base_pattern`, `support_base_pattern_spacing`

### P31 — Support / Support filament — support-planner (2 keys, Tier B)

`support_filament`, `support_interface_filament`

### P32 — Extruder / Nozzle / Extruder geometry / mapping — emitter (7 keys, Tier B)

`extruder_colour`, `extruder_offset`, `extruder_type`, `master_extruder_id`, `physical_extruder_map`, `printer_extruder_id`, `printer_extruder_variant`

**Re-sized by ticket 39 (2026-09-05): not authorable as a standalone packet.**
`extruder_colour` is already covered (CONFIG_BLOCK/HEADER alias to
`filament_colour`, canonical's only pipeline read). The other six are
per-extruder-vector or absent-feature keys (extruder offsets, bowden/direct
grouping, master-extruder filament grouping, physical tool map, variant-array
shape) and are **re-filed as
[ticket 136](136-author-packet-p32-per-extruder-keys-refiled.md), blocked on
ticket 125** (the per-tool config model ruling, itself gated on 126). The
authoring ticket for the six is 136, not 39.

### P33 — Extruder / Nozzle / MMU Hardware — emitter (1 key, Tier B)

`grab_length` — **live** (ticket 40, direct implementation): declared on
`wipe-tower.toml`, consumed by `WipeTower::purge_volume_for` (purge reduced by
`grab_length × 2.4`, clamped at 0); scalar-vs-per-extruder divergence in
DEV-170.

`start_end_points` — **returned to the queue as unimplemented** by ticket 40:
canonical's `get_path_of_change_filament` needs `bed_exclude_area` (packet
256, not implemented) + object bounding boxes at a seam reaching the
`change_filament_gcode` substitution. Re-file when packet 256 lands.

### P34 — Extruder / Nozzle / Nozzle — emitter (4 keys, Tier B)

`nozzle_hrc`, `nozzle_type`, `nozzle_volume`, `required_nozzle_HRC`

**Re-sized by ticket 41 (2026-09-05): not authorable as a standalone packet.**
All four keys have zero occurrences in the tree and all canonical read sites
are in `GCodeProcessor` (the HRC trio feeds the non-fatal
`NOZZLE_HRC_CHECKER` post-export warning; `nozzle_volume` feeds only
Elegoo-`M6211` flush attribution) — the tier table's `crates/slicer-gcode`
emitter owner is wrong for this tree, which has no warning-list seam, no
Elegoo seam, and no per-tool vector ingestion. They are **re-filed as
[ticket 137](137-author-packet-p34-nozzle-keys-refiled.md), blocked on
ticket 125** (the per-tool config model ruling, itself gated on 126). The
authoring ticket for the four is 137, not 41.

### P35 — Extruder / Nozzle / Pressure advance — emitter (6 keys, Tier B)

`adaptive_pressure_advance`, `adaptive_pressure_advance_bridges`, `adaptive_pressure_advance_model`, `adaptive_pressure_advance_overhangs`, `enable_pressure_advance`, `pressure_advance`

**Split by ticket 42 (2026-09-05): 2 keys live by direct implementation,
4 returned as unimplemented.** `enable_pressure_advance` + `pressure_advance`
are wired in the host emitter (start prefix + post-toolchange lines,
flavor-specific via `GcodeFlavor::set_pressure_advance`, per-tool via the
`tool_config:<idx>:` axis). The four `adaptive_*` keys need the
AdaptivePAProcessor-style per-feature prediction and are returned to the queue
with that missing feature named (tier-table rows annotated); no packet number
taken for them, no new ticket — the future claim packets them.

### P36 — Extruder / Nozzle / Retraction (1/2) — emitter (8 keys, Tier B; packet 276)

`deretraction_speed`, `long_retractions_when_cut`, `retract_length_toolchange`, `retract_lift_above`, `retract_lift_below`, `retract_lift_enforce`, `retract_restart_extra`, `retract_restart_extra_toolchange`

(`retract_before_wipe` shed to P37 and `long_retractions_when_ec` returned to the queue by ticket 43.)

### P37 — Extruder / Nozzle / Retraction (2/2) — emitter (11 keys, Tier B; packet 277)

`retract_before_wipe`, `retract_when_changing_layer`, `retraction_distances_when_cut`, `retraction_distances_when_ec`, `retraction_minimum_travel`, `travel_slope`, `use_firmware_retraction`, `wipe`, `wipe_distance`, `z_hop_types`, `z_offset`

### P38 — Filament / Bed temperature — emitter (15 keys, Tier B; +P78 gate → 3 keys on ticket 138)

`bed_temperature_formula`, `curr_bed_type`, `cool_plate_temp`, `cool_plate_temp_initial_layer`, `eng_plate_temp`, `eng_plate_temp_initial_layer`, `hot_plate_temp`, `hot_plate_temp_initial_layer`, `supertack_plate_temp`, `supertack_plate_temp_initial_layer`, `textured_cool_plate_temp`, `textured_cool_plate_temp_initial_layer`, `textured_plate_temp`, `textured_plate_temp_initial_layer`, `support_multi_bed_types`

**Re-sized by ticket 45 (2026-09-06): not authorable as a standalone packet.**
Both original keys are selectors over absent data — the formula over per-filament
`bed_temperature` vectors, the bed type over six plate-temperature vector pairs
(all zero-occurrence) — so a packet today would be 100% declaration-only
(rule 1). **Re-filed as
[ticket 138](138-author-packet-p38-bed-temperature-selection-refiled.md),
blocked on ticket 125** (the per-tool config model ruling, itself gated on
126). **Ticket 85 (2026-09-10) folded P78's `support_multi_bed_types` into 138**
(the gate over `curr_bed_type`'s subject — 138 now carries 3 keys). The authoring ticket for all three keys is 138, not 45/85.

**Amended by [ticket 172](172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):** the 12 plate-temperature vectors the selectors read are adopted
here — they were Tier D only because their per-filament carrier was unresolved,
and ADR-0075 supplies it (`vector_scope = tool`, packet 54). Each is read via
`get_bed_temp_key` / `get_bed_temp_1st_layer_key` in `GCode::_do_export`,
`GCode::process_layer`, `GCode::get_highest_bed_temperature`,
`GCode::_print_first_layer_bed_temperature`, and `Print::validate`'s
filament-vs-plate arm. P38 is now 15 keys; the authoring ticket remains 138,
blocked on 171.

### P39 — Multimaterial / Filament for Features — emitter (6 keys, Tier B)

`sparse_infill_filament_id`, `internal_solid_filament_id`, `top_surface_filament_id`, `bottom_surface_filament_id`, `inner_wall_filament_id`, `outer_wall_filament_id`

**Re-sized and closed by direct implementation in ticket 46 (2026-09-06): no
packet.** The 3 queued legacy names are load-time aliases in the oracle
(`PrintConfig.cpp` `handle_legacy`) for the live `*_filament_id` family
(coInt, 0 = Default/inherit); the other 3 family members were never queued
(absent from source, queue, and tree — queue 407 → 410). All 6 are live in
runtime entity assembly; the port's tier-table owner (`crates/slicer-gcode`)
was wrong (ticket-27 hazard — the emitter only emits the `tool_index` the
runtime resolves).

### P40 — Multimaterial / Flush options — emitter (2 keys, Tier B)

`filament_flush_temp`, `filament_flush_volumetric_speed`

**Closed by direct implementation in ticket 47 (2026-09-06): no packet.**
Claim-time re-sizing under the packets-are-for-complex-work rule: both keys
are placeholder-only in canonical (every `GCode.cpp` read publishes the
derived `flush_temperatures` / `flush_volumetric_speeds` placeholders for
custom G-code — no geometry, no IR/WIT, no new module), and this tree's
substitution seam already exists in `machine-gcode-emit` (generic sweep
publishes every declared int/float; int/float render canonically, so no
key-specific arm was needed — unlike 276's word-form-bool guarantee). The
work was two scalar-global `ResolvedConfig` fields + two manifest rows + six
tests. Owner re-derived `crates/slicer-gcode` → `machine-gcode-emit`
(ticket-27 hazard). `DEV-171` records scalar-vs-vector, the missing Tier D
fallback, and the raw-vs-plural name divergence.

### P41 — Multimaterial / Multimaterial advanced — emitter (1 keys, Tier B)

`support_object_skip_flush`

**Returned to the queue by ticket 48 (2026-09-06): not authorable as a
standalone packet.** Both canonical reads are riders on the exclude-object
seam (`m_enable_exclude_object` + `M624` label codes — P44 / ticket 51
scope, still open); wiring the bool alone would be declaration-only
(rule 1). Sequences after (or folds into) P44 when ticket 51 lands
(6→7 keys stays under the B ceiling 12). Packet `orca-feature-gaps_24`
landed the P44 exclude-object seam; `support_object_skip_flush` stays with
ticket 203 (`203-by-object-m624-skip-flush-mask.md`).

### P42 — Multimaterial / Ooze prevention — emitter (5 keys, Tier B)

`ooze_prevention`, `preheat_steps`, `preheat_time`, `standby_temperature_delta`, `idle_temperature`

**Re-sized by ticket 49 (2026-09-06): not authorable as a standalone packet.**
All four original keys are zero-occurrence as behaviour (the one
`ORCA_CONFIG_PADDING` row is not evidence, rule 2). The ooze pair needs
per-filament nozzle-temp vectors the host cannot see (Tier D); the preheat pair
needs a `GCodeProcessor`-style backtrace injector with no port seam. They are
**re-filed as
[ticket 139](139-author-packet-p42-ooze-prevention-refiled.md), blocked on
ticket 125** (the per-tool config model ruling, itself gated on 126). The
authoring ticket for the four is 139, not 49.

**Amended by [ticket 172](172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):** `idle_temperature` (the absolute standby branch of
`OozePrevention::_get_temp`; `standby_temperature_delta` applies when it is 0)
is adopted here — it was deferred only on the per-filament carrier, now
`vector_scope = tool` through packet 54. P42 is now 5 keys, still authored by
139, blocked on 171. 139 also consumes `nozzle_temperature` from P92, so it
sequences after ticket 173's packet.

### P43 — Multimaterial / Prime tower — emitter (1 key live, 1 returned; Tier B)

`manual_filament_change` — **live** (ticket 50, direct implementation):
`ResolvedConfig` bool + serializer tag line + module first-injection skip.

`single_extruder_multi_material_priming` — **returned to the queue as
unimplemented** by ticket 50: all canonical reads are Type2 priming-tower
flows with no port subject (purge-only tower); sequences after ticket 122
(prime tower body parity). P43 now covers 1 key.

### P44 — Others / G-code output — emitter (5 keys implemented; Tier B)

**Implemented by packet `orca-feature-gaps_24_gcode-output-emitter-modes`.**
`exclude_object`, `gcode_comments`, `gcode_label_objects` — live in
`DefaultGCodeEmitter` (`HOST_RUNTIME_KEYS` + extension accessors).
`reduce_infill_retraction` — live in `com.core.path-optimization-default`
(owner re-derived to the module, padding twin deleted).
`gcode_skip_config_block` — added (folded from ticket 165) and live in
`ThumbnailAwareSerializer`.

**Dropped / returned:** `gcode_flavor` is dropped (already live; strict
unknown-value rejection follow-up in ticket 216). `filename_format` is
returned to host-export/CLI (follow-up draft in ticket 216).

### P45 — Others / Special mode — emitter (5 keys, Tier B)

`spiral_finishing_flow_ratio`, `spiral_mode`, `spiral_mode_max_xy_smoothing`, `spiral_mode_smooth`, `spiral_starting_flow_ratio`

`spiral_mode` adopts the canonical OrcaSlicer spelling; legacy `spiral_vase` resolves through `CONFIG_KEY_ALIASES` (packet `orca-feature-gaps_25_spiral-vase-modes`).

### P46 — Printer / Machine / Bed mesh — emitter (4 keys, Tier B) — packet 280

**Implemented by packet `orca-feature-gaps_26_bed-mesh-adaptive-placeholders` (packet 280, `status: implemented`).** All four keys are retained and live in `machine-gcode-emit` (`modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml` + `src/lib.rs`) as typed manifest inputs deriving the scalar site variables `adaptive_bed_mesh_min_x` / `_y`, `adaptive_bed_mesh_max_x` / `_y`, `bed_mesh_probe_count_x` / `_y`, and `bed_mesh_algo` for `machine_start_gcode` substitution; owner corrected from `crates/slicer-gcode` to `machine-gcode-emit`. `adaptive_bed_mesh_margin`, `bed_mesh_max`, `bed_mesh_min`, `bed_mesh_probe_distance`

### P47 — Printer / Machine / Motion limits — emitter (9 keys, Tier B)

`machine_max_acceleration_extruding`, `machine_max_acceleration_retracting`, `machine_max_acceleration_travel`, `machine_max_acceleration_x/y/z/e`, `machine_max_jerk_x/y/z/e`, `machine_max_junction_deviation`, `machine_max_speed_x/y/z/e`, `machine_min_extruding_rate`, `machine_min_travel_rate`

### P48 — Printer / Machine / Resonance — emitter (3 keys, Tier B)

`max_resonance_avoidance_speed`, `min_resonance_avoidance_speed`, `resonance_avoidance`

**Implemented by packet `orca-feature-gaps_28_resonance-avoidance-emitter` (2026-12-29): the 3 keys in, none shed, owner `crates/slicer-gcode` stands.** All three are `HOST_RUNTIME_KEYS` rows carried in `ResolvedConfig::extensions` (`bool` default `false`, `float` defaults `70.0` / `120.0`, min `0`, print-global scalar); `DefaultGCodeEmitter` applies canonical `GCode::_extrude` resonance avoidance to `ExtrusionRole::OuterWall` factored speeds (lower-half `min(speed, min)`, upper-half boost to `max`, above-max bypass, non-OuterWall identity) with emitter preflight rejecting negative/inverted ranges; `DEV-260` records min-0 enforcement, the omitted in-block volumetric re-cap, and the `ref_speed`/`speed` per-point collapse. Rule 8 live differential against OrcaSlicer 2.5.1 matches all 9 cases; no `ORCA_CONFIG_PADDING` edit. No queue-count change.

### P49 — Printer / Machine / Timing — emitter (4 keys, Tier B)

`machine_load_filament_time`, `machine_tool_change_time`, `machine_unload_filament_time`, `time_cost`

### P50 — Quality / Bridging — emitter (1 keys, Tier B)

`internal_bridge_flow`

**Closed without packet (ticket 57):** key already live in both bridge-fill
holders via ticket 34; owner corrected to infill modules. No packet number
consumed.

### P51 — Quality / Precision — emitter (2 keys, Tier B)

`enable_arc_fitting` (owner spans `crates/slicer-gcode` for the XY-plane `G2`/`G3` arc fitter plus `classic-perimeters` and `arachne-perimeters` for the canonical `0.2 × resolution` contour-simplification tightening), `resolution` (**dissolved — already live** via `ResolvedConfig::resolution()`, `RESOLUTION_FLOOR_MM`, `slicer-sdk::contour_resolution::tolerance_units`, and both perimeter modules; re-adjudicated from the rename pool in ticket 105)

### P52 — Quality / Seam (1/2) — emitter (8 keys, Tier B)

`has_scarf_joint_seam`, `role_based_wipe_speed`, `scarf_angle_threshold`, `scarf_joint_flow_ratio`, `scarf_joint_speed`, `scarf_overhang_threshold`, `seam_gap`, `seam_slope_conditional`

### P53 — Quality / Seam (2/2) — emitter (8 keys, Tier B)

`seam_slope_entire_loop`, `seam_slope_inner_walls`, `seam_slope_min_length`, `seam_slope_start_height`, `seam_slope_steps`, `seam_slope_type`, `wipe_before_external_loop`, `wipe_on_loops`

### P54 — Quality / Walls and surfaces (1/2) — emitter (8 keys, Tier B; packet 287; re-authored and implemented as `orca-feature-gaps_33`)

`bottom_solid_infill_flow_ratio`, `first_layer_flow_ratio`, `gap_fill_flow_ratio`, `inner_wall_flow_ratio`, `internal_solid_infill_flow_ratio`, `outer_wall_flow_ratio`, `overhang_flow_ratio`, `set_other_flow_ratios` (adopted from P55 by ticket 61)

**Re-sized by ticket 61 (2026-09-07): 7 ratios + adopted gate in, two keys returned, packet 287 authored.** `is_infill_first` (ordering lives in runtime orchestration, not emission) and `max_travel_detour_distance` (no avoidance planner to clamp) are returned to the queue as unimplemented with missing features named (no new ticket — a future claim packets them). `set_other_flow_ratios` adopted P55→P54 as a split-boundary adjustment (the gate arms this family's ratios). P54 9→8; no queue-count change.

### P55 — Quality / Walls and surfaces (2/2) — emitter (7 keys in, 1 returned; Tier B; packet 288; superseded by `orca-feature-gaps_33`, implemented)

`print_flow_ratio`, `small_area_infill_flow_compensation`, `small_area_infill_flow_compensation_model`, `sparse_infill_flow_ratio`, `support_flow_ratio`, `support_interface_flow_ratio`, `top_solid_infill_flow_ratio`

**Re-sized by ticket 62 (2026-09-07): 5 ratios + small-area pair in, one key returned, packet 288 authored.** `reduce_crossing_wall` (perimeter-avoiding travel enable) is returned to the queue as unimplemented with the missing planner named (no avoidance planner in tree — ticket-61 detour precedent; no new ticket). `set_other_flow_ratios` shed to P54 by ticket 61 — 9→8 there; P55 8→7+1 with a backward FORWARD-DEP on draft packet 287's gate (referenced, never redeclared). No queue-count change.

### P56 — Speed / Acceleration — emitter (12 keys, Tier B; packet 289 / packet 35)

`accel_to_decel_enable`, `accel_to_decel_factor`, `bridge_acceleration`, `default_acceleration`, `initial_layer_acceleration`, `inner_wall_acceleration`, `internal_solid_infill_acceleration`, `outer_wall_acceleration`, `sparse_infill_acceleration`, `top_surface_acceleration`, `travel_acceleration`, `initial_layer_travel_acceleration`

**Authored by ticket 63 (2026-09-07): all 11 keys in, none shed, packet 289.** Tier B held, owner `crates/slicer-gcode` stands (all canonical reads emission-time; unwired `set_acceleration`/`set_travel_acceleration` reused, never forked); scalar-global was the legacy simplification (DEV-181(b)).

**Implemented in `orca-feature-gaps_35_speed-acceleration-emitter` (2026-12-28):** all 11 keys plus `initial_layer_travel_acceleration` folded from ticket 166 are live in `HOST_RUNTIME_KEYS` with `omit_from_config_block: false`; all ten acceleration keys use ADR-0075 `VectorScope::Extruder` + `EXTRUDER_CAPABLE_SCOPES` (scalar-global retired), the four `float_or_percent` keys expand through `HostKeyMeta::base_key`, and Klipper `ACCEL_TO_DECEL` / `set_accel_and_jerk` are live. Short-travel overrides, the calibration-PA `outer_wall_acceleration` arm, `WipeTower::set_accelerations`, and warn-and-cap diagnostics are Rule 9 deferrals recorded in DEV-226.

### P57 — Speed / Advanced (Speed) — emitter (3 keys, Tier B; packet 290)

`extrusion_rate_smoothing_external_perimeter_only`, `max_volumetric_extrusion_rate_slope`, `max_volumetric_extrusion_rate_slope_segment_length`

**Authored by ticket 64 (2026-09-07): all 3 keys in, none shed, packet 290.** Tier B held, owner `crates/slicer-gcode` stands but the seam corrected (estimator.rs does time-math only — the stage is a post-entity-loop retime over `GCodeIR` moves); canonical scalarity IS held (all three scalar in `GCodeConfig` — no ticket-125 vector arm, unlike packets 276/277/279–289); defaults ARE identity (slope `0` = stage does not exist, AC-2 pins it).

**Owner corrected and implemented in `orca-feature-gaps_36_speed-advanced-emitter` (packet 36, 2026-12-28):** the three keys are owned by the new core module `com.core.pressure-equalizer` (`PostPass::GCodePostProcess`, `gcode-postprocess-plugin` world, declared in `pressure-equalizer.toml` with zero `ResolvedConfig` / `HOST_RUNTIME_KEYS` entries), not by `crates/slicer-gcode`. The module ports canonical `PressureEqualizer` as a swappable post-processing module and ships a `slicer:plugin-pages` `"status"` page. `ExtrusionRole::OverhangPerimeter` in the external-perimeter-only gate is a Rule 9 deferral to ticket 189.

### P58 — Speed / Initial layer speed — emitter (1 keys, Tier B; packet 291)

`slow_down_layers`

**Authored by ticket 65 (2026-09-07): 1 key in, none shed, packet 291.** Tier B held, owner `crates/slicer-gcode` stands but the seam corrected (feedrate.rs is the speed table only — the arm is a per-entity blend in emit.rs over that table); canonical scalarity IS held (coInt scalar — no ticket-125 vector arm); defaults ARE identity (`0`/`1` inert by the `> 1` gate, AC-2 pins it).

**Implemented in `orca-feature-gaps_37_slow-down-layers-initial-layer-speed` (2026-12-28, re-authored under ticket 219 absorbing ticket 208):** `slow_down_layers` is live in `HOST_RUNTIME_KEYS` (`int`, default `0`, `min = 0`) on the `ResolvedConfig::extensions` carrier, and the three live-but-unread `FeedrateConfig` keys `initial_layer_speed`, `initial_layer_infill_speed`, and `initial_layer_travel_speed` are wired into `DefaultGCodeEmitter::resolve_extrusion_feedrate` (canonical `GCode.cpp::_extrude` first-layer / over-raft selection and `slow_down_layers` linear ramp, `support_raft_layers`-offset) and `postpass.rs` per-layer `reconcile_finalization_travel` travel feedrate. Recorded divergences and Rule 9 deferrals are in DEV-243.

### P59 — Speed / Jerk (XY) — emitter (8 keys, Tier B; packet 292)

`default_jerk`, `default_junction_deviation`, `infill_jerk`, `initial_layer_jerk`, `inner_wall_jerk`, `outer_wall_jerk`, `top_surface_jerk`, `travel_jerk`

**Authored by ticket 66 (2026-09-08): 8 keys in, none shed, packet 292.** Tier B held, owner `crates/slicer-gcode` stands but the seam corrected (estimator.rs does time-math only — the stage is a per-entity jerk-selection stage in emit.rs reusing the existing `set_jerk_xy` / Marlin2-only `set_junction_deviation` arms); canonical scalarity NOT held (all eight `coFloats` per-nozzle vectors — DEV-184(b) scalar-global with first-wins ingest, ticket-125 future); defaults ARE identity (`default_jerk` 0 master gate, AC-2 pins byte-identical — inverse of 289's emitting default).

### P60 — Speed / Other layers speed — emitter (2 keys, Tier B; packet 293 / `orca-feature-gaps_39`)

`internal_solid_infill_speed`, `small_perimeter_speed`

**Implemented by packet `orca-feature-gaps_39` (2026-12-28): the 2 keys in, none shed, packet 293.** Tier B held, owner `crates/slicer-gcode` stands (all canonical reads emission-side in `GCode` speed selection / `extrude_loop`; machine-gcode-emit sweep is the wrong seam; rectilinear parse is dead input, not a decision point). `internal_solid_infill_speed` is a `SPEED_KEYS` row (default 100, min 1) driving the dedicated `InternalSolidInfill` arm, with its resolved-config twin reaching `to_config_map` and CONFIG_BLOCK through generic non-typed speed seeding (already landed by wayfinder ticket 133; frozen `RegionMapIR` Postcard layout keeps it out of typed fields). `small_perimeter_speed` (`HOST_RUNTIME_KEYS` `float_or_percent`, default `50%` over live `outer_wall_speed`, min 0) and host twin `small_perimeter_threshold` (float default 0, min 0) are host-only omitted from CONFIG_BLOCK and gate closed `OuterWall`/`InnerWall`/`ThinWall` loops at or under `threshold * 2 * PI` at the per-entity emitter seam, with the canonical 0-auto and percent value arms. Canonical scalarity NOT held (both per-nozzle vectors — scalar-global, ticket-125 future); defaults ARE near-identity (internal-solid 100 == shadowed sparse 100, threshold 0 silences the gate — AC-2 pins F-identical + exactly +1 twin config line). `DEV-258` records bounds-as-divergence, the scalar-global subset, the shared `small_perimeter_threshold` namespace with `classic-perimeters`' width-classification input (effective max 10.0 intersects), and the gate porting notes; Rule 8 live differential against OrcaSlicer 2.5.1 is in `docs/spec_packets/orca-feature-gaps_39_speed-other-layers-emitter/packet.spec.md`. No queue-count change.

### P61 — Support / Support ironing — emitter (1 key folded, Tier B)

`support_air_filtration`

**Folded into draft packet 253 by ticket 68 (2026-09-08, ticket-35 precedent): not authored separately.** The key is an operator on exactly the header/footer exhaust emission packet 253 builds (canonical's outer `if (m_config.support_air_filtration.value)` wraps both `M106 P3` writes in `GCode::_do_export`); owner corrected `crates/slicer-gcode` → `machine-gcode-emit` (all canonical reads header/footer-side). Packet 253 gains one declaration + one AC-8 arm + one negative (AC-N1b); no packet number taken, no queue-count change.

### P62 — Cooling / Notes — tool-ordering (1 keys, Tier B)

`max_layer_height`

**Re-sized by ticket 69 (2026-09-08): not authorable as a standalone packet.**
The key is live in canonical (`coFloats` vector, `0` = auto → `0.75 ×
nozzle_diameter[i]`) but every consumer rides a missing subsystem — tower
partitions (sequences after ticket 122's body), skirt intermediate marking,
slicing min/max envelope — and the port has no per-extruder vector model
(ticket 125). **Re-filed as
[ticket 141](141-author-packet-p62-max-layer-height-tool-ordering-refiled.md),
blocked on 122 + 125.** The authoring ticket for the key is 141, not 69.

### P63 — Extruder / Nozzle / Extruder geometry / mapping — tool-ordering (1 keys, Tier B)

`extruder_ams_count`

**Re-sized by ticket 70 (2026-09-08): not authorable as a standalone packet.**
The key is live in canonical (machine-inventory `coStrings`, default `{}`) but
its only slicing consumers feed the absent filament-grouping scorer (same
subject as ticket 136's `master_extruder_id`), and the port has no
per-extruder vector model (ticket 125). **Re-filed as
[ticket 142](142-author-packet-p63-extruder-ams-count-refiled.md), blocked on
06 + 125** (consider folding with 136 at claim time — same subject, same
blocker). The authoring ticket for the key is 142, not 70.

### P64 — Extruder / Nozzle / Nozzle — tool-ordering (1 keys, Tier B)

`nozzle_volume_type`

**Re-sized by ticket 71 (2026-09-08): not authorable as a standalone packet.**
The key is live in canonical (per-extruder `coEnums`, default `nvtStandard`)
but every live slicing consumer feeds the absent multi-nozzle filament-grouping
engine (`build_nozzle_groups` / `build_default_nozzle_list` nozzle list +
`add_volume_type_limits` unprintable marking — same subject as ticket 136's
`master_extruder_id` and ticket 142's `extruder_ams_count`), and the port has
no per-extruder vector model (ticket 125). **Re-filed as
[ticket 143](143-author-packet-p64-nozzle-volume-type-tool-ordering-refiled.md), blocked on
06 + 125** (consider folding with 136 and/or 142 at claim time — same subject,
same blocker; the sibling `default_nozzle_volume_type` ruled out of scope by
ticket 89 / P82 — preset-management, not grouping). The authoring
ticket for the key is 143, not 71.

### P65 — Multimaterial / Flush options — tool-ordering (3 keys, Tier B; packet 294)

`flush_into_infill`, `flush_into_objects`, `flush_into_support`

**Authored by ticket 72 (2026-09-08): 3 keys in, none shed, packet 294 (`294-flush-into`); implemented 2026-12-29 at packet closure.** Tier B held, owner corrected `tool-ordering` → `wipe-tower` (ordering ignores config and owns sequence only; the purge decision point is wipe-tower's — ticket-27/39/40 precedent); canonical per-object shape NOT held (DEV-255(a) scalar-global, object-config axis is the named future, explicitly not ticket 125); filament-assignment vetoes named non-borrow (DEV-255(b)); bridge roles never count and the role table is narrowed to the packet contract (DEV-255(c)); order untouched and entity `tool_index` not reassigned (DEV-255(d)). Live parity defaults infill `false` / objects `false` / support `true` confirmed against OrcaSlicer 2.5.1.

### P66 — Quality / Layer height — tool-ordering (3 keys, Tier B; packet 295)

`first_layer_print_sequence`, `other_layers_print_sequence`, `other_layers_print_sequence_nums`

**Authored by ticket 73 (2026-09-08): 3 keys in, none shed, packet 295.** Tier B held, owner corrected `tool-ordering` → `crates/slicer-gcode` emission stage (no `ToolOrdering` module exists here; per-layer tool order is owned by host emission — ticket-27/39/40 precedent); canonical `coInts` shape NOT held (DEV-187(a) float-list + rounding, explicitly not ticket 125's axis); grouping-record ranges NOT held (DEV-187(b)); area-ordered first-layer base NOT held (DEV-187(c)); bounds enforced (DEV-187(d)); locked entities pinned (ADR-0062 conformance); defaults inert.

**Implemented by packet `orca-feature-gaps_41_print-sequence-tool-ordering` (2026-12-29, legacy `295-print-sequence-tool-ordering`): 3 keys in, none shed.** All three keys ride `HOST_RUNTIME_KEYS` `float-list` / `int` extension carriers (`ResolvedConfig::extensions`, no new typed Postcard field) with print-wide `WHOLE_PRINT_ONLY_SCOPES` denials; `DefaultGCodeEmitter` applies `sort_layer_tools_by_sequence` after `apply_cross_layer_tool_rotation` (layer 0 gated by `len(seq) >= distinct tools`, layers >= 1 gated by `other_layer_covered` cycles), locking `order_lock` entities at authored indices and recomputing `tool_changes`/anchors through `apply_layer_entity_order`; no `ORCA_CONFIG_PADDING` row. `DEV-258(a)-(e)` records float-list rounding, the cycle-coverage model, single-stack by-layer scope without the area base, bounds enforcement, and the measured 1-based canonical vs 0-based port index + post-rotation carry divergences. Defaults inert; Rule 8 live differential and Visual Debugger v2 self-QA clean in the packet closure record. No queue-count change.

### P67 — Support / Support filament — tool-ordering (1 key, Tier B)

`support_interface_not_for_body`

**Closed by ticket 74 (2026-09-08): direct implementation, no packet.** Tier B re-sized to direct at claim time — the decision point already exists (ticket-38 `SupportToolSelection` runtime seam); owner corrected `tool-ordering` → `slicer-runtime` entity assembly (no `ToolOrdering` module exists — ticket-27/39/40 precedent). No packet number taken.

### P68 — Cooling / Notes — layer-planner (1 keys, Tier B)

`min_layer_height`

**Re-sized by ticket 75 (2026-09-09): not authorable as a standalone packet.**
The key is live in canonical (per-nozzle `coFloats`, default `{0.07}`) but its
only live consumer is the variable-layer-height envelope the port lacks
(uniform planner, no per-extruder vector model — the max-side sibling of ticket
69/141, minus the tower consumer). **Re-filed as
[ticket 144](144-author-packet-p68-min-layer-height-refiled.md), blocked on
06 + 125** (fold candidate with 141 at claim time — same envelope). The
authoring ticket for the key is 144, not 75.

### P69 — Others / Special mode — layer-planner → slicer-core prepass (1 key in, Tier B)

**Implemented as packet `296-slicing-mode` / `orca-feature-gaps_42_slicing-mode-prepass`: 1 key in (`slicing_mode`), owner corrected from `layer-planner` to the slicer-core prepass; `print_sequence` folded into ticket 124 (sequential printing).**

`slicing_mode`

### P70 — Quality / Precision — layer-planner (1 keys, Tier B)

`precise_z_height`

**Re-sized by ticket 77 (2026-09-09): not authorable as a standalone packet.**
The key is live in canonical (coBool, default false, per-object) but its
last-5-layer redistribution clamps every adjusted height to the min/max
envelope the port lacks (uniform planner, no min/max keys — the clamp bounds
are the feature's core semantic, so no substitute clamp). **Re-filed as
[ticket 145](145-author-packet-p70-precise-z-height-refiled.md), blocked on
141 + 144.** The authoring ticket for the key is 145, not 77.

### P71 — Quality / Overhangs — `com.core.conical-overhang` (`PrePass::SliceTransform`) (3 keys, Tier B)

Owner: `com.core.conical-overhang` (`PrePass::SliceTransform`).
`make_overhang_printable`, `make_overhang_printable_angle`, `make_overhang_printable_hole_size`

### P72 — Support / Tree supports — tree-support (8 keys, Tier B; packet 298)

**Authored by ticket 79 (2026-09-09): all 8 keys in, none shed, packet 298.** Tier B held, owners stand (planner `PrePass::SupportGeometry` + renderer `Layer::Support`); the six organic params are organic-engine-only reads (DEV-156 substitution preserved) and the two brim keys' classic reader was never built locally. Explicit-organic gate (DEV-189 scoping divergence — default/grid/snug-on-tree keep classic params); canonical scalarity held (no ticket-125 arm); no range rejection (saturate); `Print.cpp` validations ride 124; no padding edits. No queue-count change.

`tree_support_angle_slow`, `tree_support_auto_brim`, `tree_support_branch_angle_organic`, `tree_support_branch_diameter_organic`, `tree_support_branch_distance_organic`, `tree_support_brim_width`, `tree_support_tip_diameter`, `tree_support_top_rate`

### P73 — Strength / Advanced (Strength) — object-level planning (4 keys, Tier B; packet 299)

**Authored by ticket 80 (2026-09-09): all 4 keys in, none shed, packet 299.** Tier B held; the owner is a seam, not a module — host prepass `commit_shell_classification_builtin` (vertical shells, extra-solid layers, sparse grouping) plus the rectilinear sparse emitter (grouped-height arm, walls keep original height). Canonical default `ensure_all` makes vertical shells newly active at default (one intended output change, AC-pinned). Summed height rides a net-new `SlicedRegion.combined_infill_height` field + view accessor; DEV-190 (no `stInternalVoid` tri-typing; `interface_shells` gate is P76's; reslice-invalidation rides 124). No queue-count change.

`ensure_vertical_shell_thickness`, `extra_solid_infills`, `infill_combination`, `infill_combination_max_layer_height`

### P74 — Strength / Top/bottom shells — object-level planning (2 keys, Tier B)

**Implemented (2026-12-28) in packet `orca-feature-gaps_46_top-bottom-shell-thickness`:** all 2 keys in, none shed — both are `HOST_RUNTIME_KEYS` (`ResolvedConfig::extensions`) extension accessors driving the host `PrePass::ShellClassification` shell-projection thickness arms (`discover_horizontal_shells` Pass-2 walks and `discover_vertical_shells` projection); declaration-only keys 0; `DEV-249`; no queue-count change.

`bottom_shell_thickness`, `top_shell_thickness`

### P75 — Quality / Bridging — bridge-over-infill (3 keys, Tier B; already live, no packet)

**Closed by ticket 82 (2026-09-09): all 3 keys live, none shed, no packet.** The feature landed off-map as bridge-parity packets 233/234/234a (`implemented`); the decision points are the host seam (prepass `gate_internal_bridge_sites` qualification + `InfillPostProcess` anchored construction), not a guest module. `dont_filter_internal_bridges` (bool false = `ibfDisabled`) drives the multiplier 3/1 + partial-gate bypass; `internal_bridge_angle` (0.0 = automatic, [0,180]) drives the `determine_bridging_angle` override arm; `enable_extra_bridge_layer` (bool false = `eblDisabled`) drives the carrier-free duplicate pass. No queue-count change.

`dont_filter_internal_bridges`, `enable_extra_bridge_layer`, `internal_bridge_angle`

### P76 — Multimaterial / Multimaterial advanced — classic-perimeters (1 keys, Tier B; packet 301 / `orca-feature-gaps_47`)

**Implemented by packet `orca-feature-gaps_47` (2026-12-28): the 1 key in, none shed, packet 301.** `interface_shells` is a `HOST_RUNTIME_KEYS` bool (canonical default `false`, object-capable, denied at extruder/tool scopes) read per region in `PrePass::ShellClassification` Pass 1 (`compute_region_updates`): `false` subtracts the collective all-regions/objects union at the adjacent layer, `true` subtracts only the same-timeline region neighbour (canonical self-standing bodies + extra non-bridging bottom); canonical `!spiral_mode` conjunct applied. Defaults are identity on single-body prints (one timeline: union equals own polys, AC-pinned); padding twin `interface_shells` deleted from `ORCA_CONFIG_PADDING`; `DEV-249` records the cross-object collective scope, vertical-shell/perimeter-mask/reslice non-borrows, and BASE-timeline scope. No queue-count change.

`interface_shells`

### P77 — Quality / Bridging — classic-perimeters (2 keys, Tier B; split packets)

**Authored by ticket 84 (2026-09-10): the 2 keys in, none shed; split at re-authoring (packet `orca-feature-gaps_48`, 2026-12-28).** `_48(b)` `counterbore_hole_bridging` is **implemented** in packet `orca-feature-gaps_48` (`HOST_RUNTIME_KEYS` enum default `none`, host prepass `PrePass::ShellClassification` `classify_counterbore_bridges_in_slices` porting `PerimeterGenerator::process_no_bridge`'s `chbFilled`/`chbBridges` branches and the `BridgeDetector` coverage subset; defaults byte-identical; `DEV-241` records the `detect_surfaces_type` upper-layer support and `Layer::make_perimeters` extra-fill deferrals, issue 277). `_48(a)` `bridge_angle` (plus `relative_bridge_angle` and deletion of its `ORCA_CONFIG_PADDING` twin) moved to ticket [221](221-direct-config-and-surface-keys.md) and is not part of packet 48's closure.

`bridge_angle`, `counterbore_hole_bridging`

### P78 — Filament / Bed temperature — print-orchestration (1 keys, Tier B)

**Folded by ticket 85 (2026-09-10) into [ticket 138](138-author-packet-p38-bed-temperature-selection-refiled.md)** (now P38+P78, 3 keys): `support_multi_bed_types` is the gate over 138's subject (`curr_bed_type` plate selection) — a standalone packet would be declaration-only (rule 1). The authoring ticket for the key is 138, not 85.

`support_multi_bed_types`

### P79 — Printer / Machine / Print volume — print-orchestration (3 keys, Tier B)

**Dissolved by ticket 86 (2026-09-10); all three keys folded into [ticket 124](124-author-packet-sequential-printing-and-toolhead-clearance.md)** (the ticket-32 note's instruction, confirmed — no "why not"): the keys' only slicing meaning is the sequential validator 124 owns (mode + `nozzle_height` already carried there), so a standalone packet would be declaration-only (rule 1). The TimelapsePosPicker rod/radius reads are a separable non-borrow (no picker seam in this tree). The authoring ticket for the keys is 124, not 86. No queue-count change.

`extruder_clearance_height_to_lid`, `extruder_clearance_height_to_rod`, `extruder_clearance_radius`

### P80 — Quality / Walls and surfaces — print-orchestration (1 key, Tier B)

**Dissolved by ticket 87 (2026-09-10); the single key folded into [ticket 124](124-author-packet-sequential-printing-and-toolhead-clearance.md)** (the ticket-32 note's instruction shape, confirmed — no "why not"): canonical's `extruder` assigns objects/volumes to tools and normalises onto the six `*_filament_id` selectors (`apply_to_print_region_config` + `normalize_fdm`, `PrintObject.cpp` — ticket 46's runtime seam already resolves those here), so a standalone packet would be 100% declaration-only (rule 1). The per-object identity the assignment needs is 124's sequential-printing feature. The authoring ticket for the key is 124, not 87. No queue-count change.

`extruder`

### P81 — Extruder / Nozzle / Extruder geometry / mapping — config-resolution (5 keys, Tier B)

**Re-filed by ticket 88 (2026-09-10) as [ticket 146](146-author-packet-p81-variant-identity-refiled.md), blocked on 125** (the ticket-28/39 shape): all five are per-extruder / per-filament-variant / per-process-variant vector keys whose live consumers (`get_filament_config_indx` / `get_nozzle_config_index` / `update_filament_self_index_cache`, `Print.cpp`) resolve a vector slot onto a printer inventory this port does not have; zero tree occurrences; a packet today would be 100% declaration-only (rule 1). The authoring ticket for the keys is 146, not 88. No queue-count change.

`extruder_variant_list`, `filament_extruder_variant`, `filament_self_index`, `print_extruder_id`, `print_extruder_variant`

### P82 — Extruder / Nozzle / Nozzle — config-resolution (1 keys, Tier B)

**Dissolved by ticket 89 (2026-09-10) as out of scope — preset-management, not slicing config** (the ticket-04 `default_bed_type` precedent under Authoring rule 3): `default_nozzle_volume_type` is the printer-profile side of the default/current pair and every canonical read is `PresetBundle` seeding / GUI-plate volume-map composition, with zero slicing-pipeline decision points. The authoring ticket for nothing — no re-file. Queue target 410 → 409.

`default_nozzle_volume_type`

### P83 — Multimaterial / Filament for Features — config-resolution (2 keys, Tier B)

**Re-filed by ticket 90 (2026-09-10) as [ticket 147](147-author-packet-p83-filament-map-refiled.md), blocked on 125** (the ticket-28/39 shape): both keys are the grouping engine's input (the map) and dispatch selector (the mode), and every live slicing consumer resolves a filament slot onto a per-extruder / nozzle inventory this port does not have (scalar `nozzle_diameter`, no nozzle list, no grouping scorer, no result table); zero tree occurrences; a packet today would be 100% declaration-only (rule 1). The authoring ticket for the keys is 147, not 90. No queue-count change.

`filament_map`, `filament_map_mode`

### P84 — Others / G-code output — host-export (1 keys, Tier B)

**Closed by [ticket 91](91-author-packet-p84-others-g-code-output-host-export.md) (2026-09-10) by direct implementation — no packet** (re-sized at claim time: one host key + a line-prefix rewrite, no new module/IR/WIT/seam). `gcode_add_line_number` is a `[host_runtime]` key read at the `crates/slicer-runtime` export seam and applied as the last export step to `SliceOutcome::gcode_text` (every line of the whole artifact prefixed `N<line> ` from 1); default `false` = byte-identical. Tier-B owner confirmed as written. No queue-count change.

`gcode_add_line_number`

### P85 — Others / Post-processing Scripts — host-export (1 keys, Tier B)

**Closed by [ticket 92](92-author-packet-p85-others-post-processing-scripts-host-export.md) (2026-09-10) by direct implementation — no packet** (re-sized at claim time: one host key + a shell-out at the export seam, no new module/IR/WIT/seam). `post_process` is a `[host_runtime]` `string-list` key read at the `crates/slicer-runtime` export seam; the configured commands run against the `<output>.pp` working copy and the rewritten text is folded back into `SliceOutcome::gcode_text`, before `gcode_add_line_number` (canonical order). Tier-B owner confirmed as written. Model-supplied values are refused (DEV-206 (a)). No queue-count change.

`post_process`

### P92 — Filament / Temperature (Nozzle) — emitter (3 keys, Tier B; ticket 173)

`chamber_temperature`, `nozzle_temperature`, `temperature_vitrification`

**Added by [ticket 172](172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27)** from the emptied Tier D. Grouped as the per-filament thermal
values that share the emitter / `machine-gcode-emit` seam:
`nozzle_temperature` is the "other layers" hotend target
(`GCode::process_layer`'s first-to-second-layer transition,
`GCode::set_extruder`'s toolchange target, `OozePrevention::_get_temp`'s
restore); `chamber_temperature` is the max-over-extruders chamber command
(`GCode::_do_export` → `GCodeWriter::set_chamber_temperature`) plus its
placeholders; `temperature_vitrification` is the
`min_vitrification_temperature` placeholder (`GCode::_do_export`) and the
`GCodeProcessor` statistic. All three are zero-occurrence as behaviour today.
The authoring ticket is [173](173-author-packet-per-filament-nozzle-chamber-temperature.md),
blocked on 171 (packet 54 supplies the per-tool `for-tool` view); the author
may split the hotend-emission arm from the placeholder arm if the seams
diverge at authoring time. Ticket 139's ooze prevention consumes
`nozzle_temperature` and sequences after this packet.

## Tier C — 6 packets

### P86 — Quality / Precision — elefant-foot (`com.core.slice-compensation`, 2 keys, Tier C)

Owner: `com.core.slice-compensation` on `PrePass::SliceTransform` (packet `orca-feature-gaps_49_elefant-foot-slice-postprocess`).

`elefant_foot_compensation`, `elefant_foot_compensation_layers`

### P87 — Quality / Precision — polyhole (new module, 3 keys, Tier C)

Owner: `com.core.polyhole` (`PrePass::SliceTransform`, ADR-0077; packet
`orca-feature-gaps_50_polyhole-slice-prepass`). Supporting non-queue key
`hole_to_polyhole_max_edges` (coInt, default 50) is declared by the same module.

`hole_to_polyhole`, `hole_to_polyhole_threshold`, `hole_to_polyhole_twisted`

### P88 — Quality / Precision — contour-compensation (`com.core.slice-compensation`, 2 keys, Tier C)

Owner: `com.core.slice-compensation` on `PrePass::SliceTransform` (packet `orca-feature-gaps_49_elefant-foot-slice-postprocess`; absorbs `_51`).

`xy_contour_compensation`, `xy_hole_compensation`

### P89 — Multimaterial / Multimaterial advanced (1/2) — interlocking (new module, 3 keys, Tier C)

`interlocking_beam`, `interlocking_beam_layer_count`, `interlocking_beam_width`

### P90 — Multimaterial / Multimaterial advanced (2/2) — interlocking (new module, 3 keys, Tier C)

`interlocking_boundary_avoidance`, `interlocking_depth`, `interlocking_orientation`

### P91 — Multimaterial / Multimaterial advanced — mmu-segmented-region (new module, 2 keys, Tier C)

**Dissolved by ticket 98 (2026-09-10) — both keys were already live; no packet, no module.** They are `cli`-bound `ResolvedConfig` fields driving the host built-in `run_phase5_width_limit` (`crates/slicer-core/src/algos/paint_segmentation/`), this tree's port of canonical `cut_segmented_layers` (`MultiMaterialSegmentation.cpp`), with e2e coverage at non-default values in `crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs` (AC-5/AC-6/AC-7). They landed in `b18c00b3` (2026-06-13) and read `live=no` in ticket 01's asset only because its probe does not scrape `ResolvedConfig` `cli` declarations (ticket 149). Ticket 04's Tier-C rows contradicted its own "ResolvedConfig-only keys" special ruling and are corrected to A. The Tier-A residue — declaration — was implemented directly in ticket 98's session, in `docs/config/host-keys.toml` `[resolved_config]` (host built-in, so **not** a module manifest). A parity defect in the shipped pass — Phase 5 deletes the eroded area instead of returning it to BASE, where canonical falls back to the parent `LayerRegion` — is filed as [ticket 150](150-phase5-width-limit-drops-area-instead-of-returning-it-to-base.md). No re-file for the keys. Queue target 409 → 407.

`mmu_segmented_region_interlocking_depth`, `mmu_segmented_region_max_width`
