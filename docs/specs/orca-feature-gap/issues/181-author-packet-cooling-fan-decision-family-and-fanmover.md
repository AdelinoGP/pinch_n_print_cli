# 181 — Author packet — part-cooling fan-decision family and the FanMover pass

Type: task
Status: open
Assignee: —
Blocked by: 180 (resolved 2026-11-30 by packet `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model`; unblocked)
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Author the packet that finishes canonical `change_extruder_set_fan` and the fan
post-pass. Filed from the review that reopened
[161](./161-canonical-part-cooling-model.md). All keys below are in the designated
oracle (`CoolingBuffer.cpp`, `FanMover.cpp`) **and** in the installed OrcaSlicer
2.5.1 CONFIG_BLOCK — ticket 161's claim that `initial_layer_fan_speed` is a
"post-snapshot addition" is not a reason to defer it.

### Required scope

1. **Per-role fan overrides** in `apply_layer_cooldown`:
   `internal_bridge_fan_speed` (`-1` falls back to the overhang value *and* its
   `>` gate), `support_material_interface_fan_speed`, `ironing_fan_speed`
   (`>= 0` enables), `initial_layer_fan_speed` (layer-0 override, only honoured
   when `close_fan_the_first_x_layers <= 0`, with the anchored ramp branch).
2. **`additional_cooling_fan_speed`** — the separate auxiliary-fan channel
   (zeroed inside the close-layers window, otherwise its configured value).
3. **Overhang-wall fan** — canonical raises the fan on overhanging *perimeters*
   (`overhang_fan_threshold`), not only bridges. This port's only overhang role is
   `BridgeInfill`. Decide where overhang-wall classification lives (Rule 4).
4. **FanMover pass** — `fan_speedup_time`, `fan_speedup_overhangs`,
   `fan_kickstart` (canonical `GCode/FanMover.cpp`): fan commands are moved
   earlier by elapsed time, which needs the layer-time model from ticket 180.

### Authoring obligations

- Implementation plan names the oracle functions to read, the Rule 8 differential
  cases (installed `orca-slicer.exe` on synthetic models; the arch/bridge,
  support-interface, and ironing models are the minimum), and files a ticket for
  every deferral (Rule 9).
- Re-derive the next free `orca-feature-gaps_<NN>_` number at claim time.

- **Notes from [165](./165-audit-post-snapshot-upstream-additions.md) & [166](./166-queue-pre-snapshot-source-omissions.md) (2026-12-04):** `initial_layer_fan_speed` is now formally reconciled in `04`/`05` under this ticket; additionally, FanMover (`GCode/FanMover.cpp`) must forward `part_cooling_fan_min_pwm` (already live from [161](./161-canonical-part-cooling-model.md)) to `set_fan` so moved/kickstarted fan commands honour the PWM floor.
