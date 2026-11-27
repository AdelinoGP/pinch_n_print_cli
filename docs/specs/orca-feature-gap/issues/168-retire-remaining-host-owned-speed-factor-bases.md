# 168 — Retire the remaining host-owned `BASE_SPEED` factors (support + top-surface ironing)

Type: task
Status: resolved
Assignee: wayfinder session (ses_de15c16c1ffeINkahW69hEYZm6) — claimed 2026-11-27, resolved 2026-11-27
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

**Resolved 2026-11-27 by direct implementation — no packet** (a defaults /
plumbing correction, not a gap, so the map's "Packets are for complex
implementation only" rule applies).

**All three private factor bases are retired.** Every role these modules emit
is host-owned in `DefaultGCodeEmitter::role_base_speed_mm_per_s`
(`crates/slicer-gcode/src/emit.rs`):

- `SupportMaterial` → `support_speed`
- `SupportInterface` / `SupportBaseInterface` → `support_interface_speed`
- `Ironing` → `filament_ironing_speed` when non-zero, else `ironing_speed`

One neutral factor (`1.0`) is therefore correct for every path in both support
renderers, and one for top-surface ironing. No per-role ratio is needed: no
module wants a second key's base. `support-surface-ironing` keeps its
`BASE_SPEED` factor on purpose — `support_ironing_speed` is module-owned and
absent from `SPEED_KEYS` (ticket 109), so that factor is its only mechanism.

### Measured behaviour

Real slice of `resources/support_test_modifier_normal_in_tree.3mf` with
`support_speed = 25`, `support_interface_speed = 40`, `ironing_speed = 30`,
run through both `tree(auto)` and `normal(auto)`. Emitted `F` words, grouped by
the `;TYPE:` role that precedes them:

| role | before | after |
|---|---:|---:|
| `Support` | F750 | **F1500** |
| `Support interface` | F1200 | **F2400** |
| `Ironing` | F1080 | **F1800** |

The pre-fix values are the double-count: `25 × 60 × (25/50)`,
`40 × 60 × (25/50)`, `30 × 60 × (30/50)`. The interface arm is the decisive
one: the module divided by the *body* `support_speed` while the host base was
`support_interface_speed`, so a single-key explanation cannot cover it. The
default ironing path was also wrong at its manifest default 20 mm/s (F480, now
F1200); the support families are unchanged at defaults because 50/50 gives
factor 1.0. Both families produced identical role/`F` sets, confirming the fix
is renderer-independent.

### Changes

1. `modules/core-modules/tree-support/src/lib.rs` — deleted the private
   `BASE_SPEED`, the `support_speed` field and its `from_config` read; the
   module emits support paths at factor `1.0`.
2. `modules/core-modules/traditional-support/src/lib.rs` — the same retirement.
3. `modules/core-modules/top-surface-ironing/src/lib.rs` — deleted the private
   `BASE_SPEED`, the `ironing_speed` field, its read, and the now-unused
   `ironing_speed()` accessor; ironing paths carry factor `1.0`.
4. Module tests — `traditional_support_tdd`'s pinned `80/50 = 1.6` contract
   became `speed_factor_is_neutral_for_host_owned_speed` at `1.0`;
   `tree-support/src/property_tests.rs` re-pinned its factor oracle at `1.0`
   and still varies the configured speed, so a reintroduced division fails.
5. New end-to-end pins (one per module) feed the live paths through
   `DefaultGCodeEmitter` and assert the exact `F`: tree `25/40 → F1500/F2400`,
   traditional `25/40 → F1500/F2400`, ironing `30 → F1800` plus
   `filament_ironing_speed = 40 → F2400`. `slicer-gcode` is a dev-dependency
   only for these three module crates.

No deviation row: the configured speed is now emitted exactly. Queue count is
unchanged (these are host-owned plumbing keys, not queue keys).

### Verification

- `cargo test -p tree-support -p traditional-support -p top-surface-ironing`
  — all module binaries green (including the three new `F` tests and the
  re-pinned factor tests).
- `cargo xtask test --properties --tier routine --property M-TREE-SCAN
  --property M-TREE-RENDER` — both registered properties green, 64 accepted
  cases each. A bare `--features property_testing` run still panics on the
  registry context; that is the documented harness requirement, not a failure.
- `cargo test -p slicer-runtime --test contract integrated_parity_top_surface_ironing`,
  `integrated_parity_tree_support`, `integrated_parity_traditional_support` —
  green (native/wasm parity after the guest rebuild).
- `cargo test -p slicer-runtime --test integration support_family_closure`,
  `--test e2e slicing_promotion_e2e_dispatch_regression`,
  `wedge_gcode_contains_ironing_evidence`,
  `wedge_top_surface_precedes_ironing`, `--test executor
  cube_4color_ironing_per_painted_top_color` — green.
- Real slice re-run after the final guest rebuild: F1500 / F2400 / F1800 as
  tabulated above.
- Gates: `cargo build --workspace`; `cargo clippy --workspace --all-targets --
  -D warnings`; `cargo xtask check-fmt` (62 clean); `cargo xtask
  check-literals` (0); `cargo xtask check-test-quality --report` (0);
  `cargo xtask build-guests --check` exit 0 after the final guest rebuild.
