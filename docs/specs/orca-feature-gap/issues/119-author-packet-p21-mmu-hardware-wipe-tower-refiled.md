# 119 — Author packet P21 — Extruder / Nozzle / MMU Hardware — wipe-tower (re-filed)

Type: task
Status: resolved
Assignee: design sub-agent
Blocked by: 171 (125 resolved 2026-11-27 as ADR-0075; packet 54 implemented; 06/100/118 resolved)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6 + `docs/22_test_quality.md` — do not author a legacy 5-file packet (map Notes ruling 2).
Map: ../map.md

## Question

Re-filed from [ticket 28](./28-author-packet-p21-extruder-nozzle-mmu-hardware-wipe-tower.md),
which adjudicated P21 unauthorable until the per-tool config model is settled.
**Read ticket 28's answer before starting** — it holds the canonical grounding,
the Tier D fusion table, and the seam analysis, and is not restated here.

Keys (5 from P21, plus 2 adopted from ticket 26 via ticket 28, plus the 16
Tier D values adopted by [ticket 172](172-triage-tier-d-per-filament-keys-into-packets.md)
on 2026-11-27):

`cooling_tube_length`, `cooling_tube_retraction`, `extra_loading_move`,
`high_current_on_filament_swap`, `parking_pos_retraction`,
`extruder_printable_area`, `extruder_printable_height`,
`filament_change_length`, `filament_cooling_final_speed`,
`filament_cooling_initial_speed`, `filament_cooling_moves`,
`filament_loading_speed`, `filament_loading_speed_start`,
`filament_minimal_purge_on_wipe_tower`, `filament_multitool_ramming`,
`filament_multitool_ramming_flow`, `filament_multitool_ramming_volume`,
`filament_ramming_parameters`, `filament_stamping_distance`,
`filament_stamping_loading_speed`, `filament_toolchange_delay`,
`filament_unloading_speed`, `filament_unloading_speed_start`

The 16 adopted values are the Tier D family ticket 28's fusion table named —
the loading/unloading ladders, cooling shuttle, stamping, ramming family,
toolchange dwell, minimal-purge clamp, and `filament_change_length`. They are
`vector_scope = tool` under packet 54 (171) and are read in
`WipeTower2::set_extruder` then consumed in `toolchange_Unload` /
`toolchange_Change` / `toolchange_Load` / `tool_change`; `filament_change_length`
is Type1/estimate-side and its consumer must be re-derived at authoring under
rule 3.

Scope, as ticket 28 sized it: this is **Tier B+ feature work**, not key
plumbing — "SEMM filament unload/load choreography on the Type2 tower", plus
multi-extruder shared-print-bed clamping. Expect it to need
`single_extruder_multi_material` and `enable_filament_ramming` (neither exists
in the tree), the Tier D per-filament ramming family, and a G-code seam for
choreography interleaved with tower geometry — the port's wipe-tower module is
a `PostPass::LayerFinalization` geometry producer, not a writer.

Authoring obligations:
- Do not start until ticket 118's inventory and the ruling it feeds have
  landed (both are now resolved — 118's asset and ADR-0075/125 — and the live
  gate is 171's packet 54; ticket 172 added the 16 Tier D values to this
  packet's scope on 2026-11-27). If a later ruling defers the per-filament
  family again, the honest outcome is to defer this packet again — not to
  declare the keys.
- Authoring rule 1 binds: a packet that declares any of these keys (23 after
  ticket 172's fold) without a behaviour-changing decision point is not
  authorable. Re-size at claim time from the tree, per the *Packets are for
  complex implementation only* rule.
- Re-derive the **owner** as well as the size (ticket 27's hazard): ticket 28
  found the feature is wipe-tower's but the seam is not.
- Use `/spec-packet-generator`; gate is `/spec-review <packet> --preflight`.
- Apply ticket 02's parity-evidence standard; `OrcaSlicerDocumented/` is
  readable, not runnable.
- Packet number and status derived from disk at authoring time (ticket 06).

Resolved when the packet is authored, preflighted, and its directory linked
here — or when a later ruling rules the Type2 SEMM path out of scope.

## Answer

Authored two-file SOTA spec packet [`orca-feature-gaps_67_mmu-hardware-wipe-tower`](../../../spec_packets/orca-feature-gaps_67_mmu-hardware-wipe-tower/packet.spec.md) (`status: draft`) with [`implementation-plan.md`](../../../spec_packets/orca-feature-gaps_67_mmu-hardware-wipe-tower/implementation-plan.md), grounded against implemented packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../../../spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (ADR-0075), the re-authored prime-tower stack from ticket [209](./209-reauthor-prime-tower-stack.md) (`_20`, `_03`, `_04`), and `OrcaSlicerDocumented`. Zero new core modules, zero WIT changes, zero typed `ResolvedConfig` fields, zero `ORCA_CONFIG_PADDING` edits, and zero declaration-only keys (Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`).

### Key dispositions (23 ticket-119 keys + 2 gate keys)

- **SEMM Type2 choreography re-seamed onto `modules/core-modules/machine-gcode-emit`** (`PostPass::GCodePostProcess`, matching ticket 209's `_03` precedent — `FinalizationOutputBuilder` in `crates/slicer-sdk/src/traits.rs` emits geometry only and cannot emit `M907`/`M906`, `M900`/`SET_PRESSURE_ADVANCE`/`M572`, `G4`/`M400`, or stationary/preview-suppressed unload/park/load moves):
  - 5 P21 hardware keys (`vector_scope = "none"`, `WHOLE_PRINT_ONLY`): `cooling_tube_retraction` (`91.5`), `cooling_tube_length` (`5.0`), `parking_pos_retraction` (`92.0`), `extra_loading_move` (`-2.0`, negatives valid), `high_current_on_filament_swap` (`false`).
  - 10 Tier D per-tool SEMM keys (`vector_scope = "tool"`, `TOOL_CAPABLE`): `filament_unloading_speed_start` (`100.0`), `filament_unloading_speed` (`90.0`), `filament_loading_speed_start` (`3.0`), `filament_loading_speed` (`28.0`), `filament_cooling_moves` (`4`, `[0, 20]`), `filament_cooling_initial_speed` (`2.2`), `filament_cooling_final_speed` (`3.4`), `filament_stamping_distance` (`0.0`), `filament_stamping_loading_speed` (`0.0`), `filament_toolchange_delay` (`0.0`).
  - Co-declares `enable_filament_ramming` (owned by `_03`), `wipe_tower_x`, `prime_tower_width`, and **no-`default`** host keys `line_width` (`ResolvedConfig`) and `travel_speed` (`SPEED_KEYS`, `crates/slicer-ir/src/feedrate.rs`) to avoid `RegistryWarning::ModuleDefaultForHostKey` (`enable_prime_tower` is already co-declared by `_20`).
  - Closes `_20`'s temporary divergence by gating `wait_for_temp_on_wipe_tower` with `!single_extruder_multi_material` (`WipeTower2.cpp::wait_for_temp_enabled`).
- **Ramming, minimal-purge migration, and multi-extruder bounds on `modules/core-modules/wipe-tower`** (`PostPass::LayerFinalization`):
  - `single_extruder_multi_material` (`bool`, default `true`, `WHOLE_PRINT_ONLY`, newly owned on `wipe-tower.toml` and co-declared identically on `machine-gcode-emit.toml`). Confirmed absent from `ORCA_CONFIG_PADDING` and `ORCA_CONFIG_REJECTED_KEYS` (`crates/slicer-gcode/src/serialize.rs`); appears only in the `viewer_consumed` test pin forbidding *padding* from fabricating it.
  - 4 Tier D ramming keys (`vector_scope = "tool"`, `TOOL_CAPABLE`): `filament_ramming_parameters` (`string`), `filament_multitool_ramming` (`bool`), `filament_multitool_ramming_volume` (`float`, `10.0`), `filament_multitool_ramming_flow` (`float`, `10.0`). Upgrades `_03`'s fixed `y_step` band with canonical `ramming_depth` / `ram_y_step` / `tool_ramming_enabled` (`WipeTower2.cpp::set_extruder`, `set_toolchange`; `WipeTower2.hpp::tool_ramming_enabled`).
  - `filament_minimal_purge_on_wipe_tower` (**drift found & repaired**): already live in `modules/core-modules/wipe-tower/wipe-tower.toml` as `float-list` (contradicting the stale `04-asset-tier-assignment.md` row); migrated to scalar `float` (`default = 15.0`, `min = 0.0`, `vector_scope = "tool"`).
  - 2 inherited multi-extruder keys (`vector_scope = "extruder"`, `EXTRUDER_CAPABLE`): `extruder_printable_area` (`string`, canonical `Config.hpp::ConfigOptionPointsGroups` `x0xy0,...` / `#`-delimited format → `Print.cpp::get_extruder_shared_printable_polygon` corner containment across all extruders when `extruder_count() >= 2`) and `extruder_printable_height` (`float`, default `0.0` = unset sentinel, `[0.0, 1000.0]` → `WipeTower.cpp::is_valid_last_layer` via `slicer_sdk::host::extruder_for_tool`).
- **1 key excluded (Authoring Rules 1 & 3):** `filament_change_length` — verified zero read sites in `WipeTower2.cpp`; only slicing-pipeline read sites are Type1/BBS `WipeTower.cpp::set_toolchange` / `plan_toolchange` (gated on `is_need_ramming` = `!are_filaments_same_nozzle`) and `WipeTowerEstimate.cpp::estimate_wipe_tower_footprint` (`dual_nozzle`). Deferred via Rule 9 ticket draft returned in the orchestrator handback.

### Recommended landing order

`66` → `20` → `03` → `04` → `67`.

### Rule 9 deferral ticket drafts (returned for sequential numbering)

1. **`filament_change_length` (Type1 / dual-nozzle tower ramming length):** excluded from packet 67 (`WipeTower2.cpp` has zero read sites; only `WipeTower.cpp::set_toolchange` / `plan_toolchange` and `WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`). Blocked on `wipe_tower_type` (ticket 209 deferral draft) and multi-nozzle grouping (`136`, `142`, `143`, `146`, `147`).
2. **`single_extruder_multi_material_priming` (`WipeTower2::prime` front-edge priming lines):** packet 67 covers toolchange unload/load choreography on the tower only; front-edge priming lines and `has_single_extruder_multi_material_priming` placeholder (`GCode.cpp`) are separate work.
3. **`filament_multitool_ramming` travel-to-tower gating & `boundary_wipe_start`:** `GCode.cpp::WipeTowerIntegration::append_tcr2`'s `is_ramming` travel trigger and `WipeTower2.hpp::boundary_wipe_start_enabled`'s wipe-row phase alignment beyond the quantized ramming band.
4. **MK4 MMU3 cold-ramming & filament-monitoring branches (`m_is_mk4mmu3`):** `M591 S0`/`M591 R` and `old_temperature - 20` cold ramming in `WipeTower2.cpp::toolchange_Unload` / `toolchange_Change` depend on `printer_notes` sniffing (`PRINTER_MODEL_MK4` + `MMU`), which PnP does not model.
5. **Lift SEMM raw commands into typed `GCodeCommand` / `GcodeFlavor` methods:** packet 67 emits `M907`/`M906`, `M900`/`SET_PRESSURE_ADVANCE`/`M572`, `G4`/`M400` as flavor-branched `Raw` commands inside `machine-gcode-emit` to avoid a WIT/IR bump; lift into `crates/slicer-ir` + `crates/slicer-gcode/src/flavor.rs` in a dedicated refactor.

