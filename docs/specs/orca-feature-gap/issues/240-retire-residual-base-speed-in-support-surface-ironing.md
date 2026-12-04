# 240 — Retire residual `BASE_SPEED = 50.0` in `support-surface-ironing`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [182](./182-audit-direct-implemented-tickets-for-canonical-equivalence.md) under Authoring Rule 9 (auditing direct-impl tickets [22](./22-author-packet-p15-support-ironing.md) & [168](./168-retire-remaining-host-owned-base-speed-factors.md); see [182 asset](./182-asset-direct-impl-canonical-equivalence-audit.md) T10-C).

### Confirmed Divergence (Rule 8 Live Differential, `pnp_cli`)

- **Current port (`modules/core-modules/support-surface-ironing/src/lib.rs`):**
  - Ticket `#168` retired private `BASE_SPEED = 50.0` divisors in `traditional-support`, `tree-support`, and `top-surface-ironing`, but missed `support-surface-ironing`.
  - `support-surface-ironing` still emits `speed_factor = support_ironing_speed / 50.0` (`30.0 / 50.0 = 0.6`), while `DefaultGCodeEmitter::role_base_speed_mm_per_s` (`crates/slicer-gcode/src/emit.rs`) multiplies `speed_factor` by `ironing_speed = 20.0` for `ExtrusionRole::Ironing`.
- **Live differential (`overhang_t.stl`, `enable_support=1`, `support_ironing=1`, `support_ironing_speed=30`, `ironing_speed=20`):**
  - **Expected (`30 mm/s`):** `F1800`.
  - **Pinch 'n Print:** emitted **`F720.0`** (`12 mm/s` — 2.5× too slow!).

### Fix & Acceptance

- Retire `BASE_SPEED = 50.0` in `modules/core-modules/support-surface-ironing/src/lib.rs` and route `support_ironing_speed` cleanly (matching `#168`'s pattern in `top-surface-ironing` / `DefaultGCodeEmitter`), ensuring `support_ironing_speed = 30.0` emits `F1800` regardless of `ironing_speed`.
- Add a non-default speed test (`support_ironing_speed = 30`, `ironing_speed = 20` → `F1800`).

## Answer
