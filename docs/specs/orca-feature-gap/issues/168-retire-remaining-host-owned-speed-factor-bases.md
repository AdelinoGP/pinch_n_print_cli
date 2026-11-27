# 168 — Retire the remaining host-owned `BASE_SPEED` factors (support + top-surface ironing)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

**Three modules still divide a host-read speed key by a private `BASE_SPEED`
before handing the result to the emitter, so a non-default configured speed is
multiplied twice — the same defect ticket 134 retired from
`classic-perimeters`.**

Filed by [134](./134-retire-classic-perimeters-speed-factor-bases.md), which
found the surviving instances while re-grounding its own "one same-shape
survivor" premise. [152's audit](./152-asset-branch-behaviour-audit.md) had
already listed them as pre-existing (`c25b200b` retired gyroid + lightning
only):

- `tree-support` — `run_support` computes
  `speed_factor = self.support_speed / BASE_SPEED` and applies it to
  `ExtrusionRole::SupportMaterial` paths
  (`modules/core-modules/tree-support/src/lib.rs`).
- `traditional-support` — the same shape at the same role
  (`modules/core-modules/traditional-support/src/lib.rs`).
- `top-surface-ironing` — `run_infill` computes
  `speed_factor = self.ironing_speed / BASE_SPEED` on
  `ExtrusionRole::Ironing` paths
  (`modules/core-modules/top-surface-ironing/src/lib.rs`).

All three keys are in `SPEED_KEYS` (`crates/slicer-ir/src/feedrate.rs`), and
`role_base_speed_mm_per_s` (`crates/slicer-gcode/src/emit.rs`) selects the same
key's value as the base: `SupportMaterial` → `support_speed`, `Ironing` →
`ironing_speed`/`filament_ironing_speed`. At the 50/50 coincidence the factor is
1.0 and the defect is invisible; a configured `support_speed = 25` would emit
`25 × 60 × 0.5 = F750` (12.5 mm/s) instead of F1500.

`support-surface-ironing` is **not** in this set: its `support_ironing_speed`
is deliberately module-owned and not in `SPEED_KEYS` (ticket
[109](./109-rename-support-ironing-speed-and-decide-speed-keys-membership.md)'s
ruling), so its factor is the only mechanism for that quantity.

### What to do

1. **Measure first**, per module, on a real fixture at a non-default speed:
   record the emitted `F` word and its `;TYPE:` role. The source-derived chain
   above is not a byte-level observation.
2. Decide the per-role contract before deleting the division. Each module
   applies one factor to more than one role (`SupportMaterial` and
   `SupportInterface` in the support modules; `Ironing` and possibly
   `filament_ironing_speed` in top-surface ironing), and the host uses a
   different base per role. A single 1.0 factor may change the interface arm,
   so the honest fix may be per-role factors — `1.0` for the host-owned role,
   a ratio of two host keys only where the module genuinely wants the second
   key's base. Ticket 114's ruling permits ratio-of-two-keys factors; a
   module-private constant is what it forbids.
3. Delete the private `BASE_SPEED` only when nothing else in the module
   consumes it; the shared `slicer_core::perimeter_utils::BASE_SPEED` was
   deleted by ticket 134.
4. Re-pin module tests at the chosen factors and add one non-default
   end-to-end `F` assertion per module (configured speed → exact `F`), as
   ticket 134 did for classic perimeters.
5. Rebuild guests (module sources) and run the module suites plus the
   integrated parity tests.

Not a queue key: a defaults/plumbing correction, so the queue count is
unchanged. No deviation row is expected if the fix emits the configured speed.

## Answer
