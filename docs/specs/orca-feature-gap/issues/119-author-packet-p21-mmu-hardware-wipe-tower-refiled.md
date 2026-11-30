# 119 — Author packet P21 — Extruder / Nozzle / MMU Hardware — wipe-tower (re-filed)

Type: task
Status: open
Assignee: —
Blocked by: 171 (125 resolved 2026-11-27 as ADR-0075; 06/100/118 resolved)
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
