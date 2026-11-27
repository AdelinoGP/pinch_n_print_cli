# 166 — Queue the pre-snapshot source omissions surfaced by ticket 123

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

**Tier, packetize, and queue the 21 confirmed pre-snapshot FFF keys that
`docs/ORCA_CONFIG_REFERENCE.md` never listed, and update the three existing
tickets that already carry five more.**

Filed by [123](./123-audit-gap-source-key-set-completeness.md). Its
[asset](./123-asset-gap-source-key-set-completeness.md) Table A lists 39 keys
that existed before the snapshot's recorded 2026-05-19 date and are absent from
both its feature tables and its cross-reference index. Of those:

- **16 clear gaps, no owner anywhere in the tree** — the queue work.
- **5 carried keys that the source never counted** — add them to the owning
  ticket's key list rather than opening parallel work:
  - `fuzzy_skin_ripples_per_layer`, `fuzzy_skin_ripple_offset`,
    `fuzzy_skin_layers_between_ripple_offset` → ticket
    [14](./14-author-packet-p07-others-fuzzy-skin-fuzzy-skin.md); packet 259b
    already declares and wires them, and its own task-map says ticket 14's list
    must gain them.
  - `part_cooling_fan_min_pwm` → ticket
    [161](./161-canonical-part-cooling-model.md).
  - `has_filament_switcher` → ticket
    [142](./142-author-packet-p63-extruder-ams-count-refiled.md) (P63).
- **6 input-shaping keys** — wait on
  [167](./167-rule-on-input-shaping-divergence.md); do not tier them until that
  ruling lands.

The 36 also contain 5 already-live keys, 3 recorded divergences, and 2
dead-in-canonical keys. The asset records why each is not work; do not re-open
them.

### The 16 clear gaps, by cluster

| cluster | keys | likely owner / packet |
|---|---|---|
| infill / elephant foot | `elefant_foot_layers_density` | infill/elephant-foot; ticket 93's known missing key. Read by `Fill/Fill.cpp`'s solid-layer density path |
| brim | `combine_brims`, `brim_flow_ratio` | `skirt-brim`; check whether the brim packets (257a/b, 258) can take them as a fold |
| wipe tower | `filament_cooling_before_tower`, `filament_prime_volume`, `tool_change_on_wipe_tower` | `wipe-tower`; check the prime-tower body packet 307 and packets 254a/b/255 for folds. The two `filament_*` vectors are per-filament and may be blocked on [125](./125-rule-per-tool-config-model.md) |
| travel acceleration/jerk | `initial_layer_travel_acceleration`, `initial_layer_travel_jerk` | speed/acceleration emitter; `initial_layer_travel_jerk` is already a named non-borrow in packet 292's `DEV-184(d)` and has a `[FWD]` hook |
| additional-fan placeholders | `additional_fan_full_speed_layer`, `close_additional_fan_first_x_layers`, `first_x_layer_fan_speed` | `machine-gcode-emit`'s placeholder seam; per-filament vectors may be blocked on 125. Canonical publishes them for custom G-code, not as a fan schedule — do not invent a consumer |
| dynamic filament map | `enable_filament_dynamic_map` | multimaterial / [147](./147-author-packet-p83-filament-map-refiled.md); only meaningful with `filament_map_mode == fmmAutoForFlush` and multi-nozzle, so it may be blocked on 125 |
| Z anti-aliasing (ZAA) | `zaa_enabled`, `zaa_min_z`, `zaa_minimize_perimeter_height`, `zaa_dont_alternate_fill_direction` | new feature; canonical `PrintObjectSlice.cpp::compute_slice_z`, `ContourZ.cpp::contour_extrusion_path`, `Fill/Fill.cpp::make_fills`. Needs a packet (new geometry, per authoring rule 4), not a direct config wire |

### What to do

1. Verify each key still has a live pipeline read site in canonical at the
   audit pin; the asset names the file/function. If a key's decision point does
   not exist in this tree, the packet builds it — the key is never
   declaration-only (authoring rules 1–6).
2. Tier the 16 per [04's rubric](./04-cost-tiering-rubric.md) and either fold
   them into an existing draft packet or file the new packet tickets. The ZAA
   cluster is the one that clearly needs its own packet.
3. Add the 5 carried keys to the owning tickets' lists; do not open a second
   packet for a decision another packet already owns.
4. Update [04](./04-asset-tier-assignment.md) and
   [05](./05-asset-packet-list.md), then **re-derive the scoped queue target**
   from those files. Ticket 123 invalidated the old 407: the confirmed delta is
   21 keys (16 clear + 5 carried), plus 6 more if ticket 167 queues input
   shaping. Do not quote 407 or a "new 407" without re-deriving it.
5. Do not absorb ticket [165's](./165-audit-post-snapshot-upstream-additions.md)
   95 post-snapshot keys here; they are a separate population with their own
   rule-3 triage.

### Scoping

This is a queue-segment ticket, not an implementation ticket. It resolves when
the 16 are tiered and packetized, the 5 are added to their owners, the queue
target is re-derived, and the new packet tickets are filed. The input-shaping
six stay out until 167 rules.
