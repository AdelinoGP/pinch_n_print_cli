# 134 — Retire classic-perimeters' module-private wall-speed factor bases

Type: task
Status: resolved
Assignee: wayfinder session (ses_de465b392ffeSpyKS67XOu4IG4) — claimed 2026-11-27, resolved 2026-11-27
Blocked by: 155 (resolved 2026-11-26)
Map: ../map.md

## Question

Filed by wayfinder ticket 114 (resolved 2026-09-05), step 5 of which decided:
**retire the `speed_factor = module-key / private-constant` pattern wherever the
host `FeedrateConfig` reads the same key as the factor's absolute base.** Ticket
114 executed the decision for the three infill modules
(`sparse_infill_speed`); this ticket is the one same-shape instance remaining
in the tree, found by the inventory the decision required.

`classic-perimeters` computes wall speed factors against a module-private
base (`BASE_SPEED = 50.0`,
`crates/slicer-core/src/perimeter_utils.rs`), while the emitted feedrate is
`FeedrateConfig::<role>_speed × 60 × factor`
(`DefaultGCodeEmitter::resolve_feedrate`, `crates/slicer-gcode/src/emit.rs`)
— and `FeedrateConfig` reads the **same raw keys** from the same config source
(`FeedrateConfig::from_raw_config`, `crates/slicer-runtime/src/run.rs`).

Measured shape (same defect as ticket 114's gyroid/lightning instance, verified
2026-09-05):

- `from_config` (`modules/core-modules/classic-perimeters/src/lib.rs`) reads
  `outer_wall_speed` / `inner_wall_speed` (fallbacks 30.0 / 45.0) and stores
  `outer_speed_factor = value / 50.0`, `inner_speed_factor = value / 50.0`.
- At defaults the value the module receives is `ResolvedConfig`'s 50.0
  (emitted via `to_config_map`, shadowing any manifest default), so
  `50 / 50 = 1.0` — **right by coincidence against the host base 60.0**
  (`FeedrateConfig::default`), i.e. `F = 60·60·1.0 = 3600` (60 mm/s).
- A user-set `outer_wall_speed = 30` reaches **both** the host base (30.0)
  and the module factor (`30 / 50 = 0.6`), emitting `F = 30·60·0.6 = 1080`
  (18 mm/s) — not the configured 30 mm/s. Same multiplication-through for
  `inner_wall_speed`, and for gap fill at the `gap_infill_speed / BASE_SPEED`
  site in the same module (line ~1145; `gap_infill_speed` is also a
  `FeedrateConfig` key).
- The wrong contract is pinned by a test: `speed_factor_from_config`
  (`modules/core-modules/classic-perimeters/tests/classic_perimeters_tdd.rs`)
  asserts `30/50 = 0.6` and `60/50 = 1.2` as the module's output contract.

**What the fix looks like (ticket 114's precedent):**

1. Wall and gap-fill paths carry factor `1.0`; delete the `BASE_SPEED`
   dependency from `crates/slicer-core/src/perimeter_utils.rs` if nothing else
   consumes it, and re-point the module's `from_config` reads at parse-only or
   drop them per the seam's needs.
2. Align `from_config`'s dead fallbacks (30.0 / 45.0) to the canonical
   defaults the host actually ships (60.0 / 60.0) while the reads exist, or
   drop the reads entirely (the keys' values reach the emitter directly).
3. Re-pin the contract tests at factor 1.0 and add a non-default end-to-end
   assertion (configured wall speed → exact F) since the unit-level factor
   test is what encoded the double-count.

**Care required (DEV-166 precedent):** wall *emission ordering* is delicate and
the classic-perimeters suite (24 tests) is the acceptance gate for anything
touching this module; verify geometry first, and treat a re-baseline as the
last resort. The pattern contrast that makes this a clean retirement: wave
overhangs' `speed_factor = wave_overhang_print_speed / bridge_speed`
(`modules/core-modules/wave-overhangs/src/lib.rs`) is a ratio of **two
different keys** that self-cancels against the bridge base — a legitimate use
that stays. Per-path modifiers (overhang quartiles, per-point profiles) also
stay.

Not a queue key (host-owned plumbing correction, ticket 113/114 class) — like
114 it changes no queue count. The related `support_ironing_speed`
adjudication (ticket 109, kept out of `SPEED_KEYS`, fallback aligned to 30.0)
was separately decided and stays as ruled.

### Premise update (applied by ticket 156, 2026-11-26; source: [155 asset § B4](./155-asset-layer-prep-and-feedrate-regrounding.md))

Defect stands; the arithmetic and one branch were wrong. Corrections:

1. **The default path emits `F3000` (50 mm/s), not `F3600`.** The live emitter base
   is `ResolvedConfig`'s **50.0**, not `FeedrateConfig::default()`'s 60.0 (the
   map's `[speeds]` doc-lock Note / 155 asset § B2). The `50/50 = 1.0` coincidence
   is against the same 50.0 on both sides — which is why no test catches the
   factor bug.
2. **`configured_speed_factor` (`modules/core-modules/classic-perimeters/src/lib.rs`)
   now has an AUTO branch** (`speed == 0.0` ⇒ factor `1.0`) that the fix must
   preserve — deleting the `BASE_SPEED` (`crates/slicer-core/src/perimeter_utils.rs`)
   division entirely satisfies it, and the manifest `min` for these keys must stay
   `0.0` (the three AUTO-sentinel keys, commit `70f00731`).
3. **The "dead fallbacks 30.0 / 45.0" alignment is a trap:** the host ships 50.0,
   not 60.0. The canonical order is a three-part change — **retire `BASE_SPEED`
   first** (factor becomes 1.0 everywhere), **then** align `ResolvedConfig`'s two
   field defaults to 60.0 and the (dead) manifest defaults — and it interacts with
   [164](./164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md)'s
   deviation-row decision.
4. `wave-overhangs`' ratio-of-two-keys factor (`wave_overhang_print_speed /
   bridge_speed`) self-cancels and stays; per-path modifiers stay.

## Answer

**Resolved 2026-11-27 by direct implementation — no packet** (defaults/plumbing
correction, not a gap; the "Packets are for complex implementation only" rule).

**The module-side factor base is retired, not re-based.** The host
`FeedrateConfig` reads the same raw `outer_wall_speed` / `inner_wall_speed` /
`gap_infill_speed` keys and selects their values as the role bases; dividing
them by a private `BASE_SPEED` here multiplied every user-set speed twice. All
classic wall and gap-fill paths now carry `speed_factor = 1.0`, the
ticket-114 contract.

### Changes (6 files)

1. `modules/core-modules/classic-perimeters/src/lib.rs` — deleted the
   `BASE_SPEED` import, the `outer_speed_factor` / `inner_speed_factor` fields
   and their `from_config` reads, the `configured_speed_factor` helper, and the
   per-invocation speed reads. `emit_walls` no longer takes the two factors or
   `gap_infill_speed`; wall paths and the medial-axis gap-fill path set
   `speed_factor = 1.0` with the ticket-134 rationale.
2. `crates/slicer-core/src/perimeter_utils.rs` — deleted the shared
   `pub const BASE_SPEED` (no consumer remained; the support modules define
   their own private constants).
3. `modules/core-modules/classic-perimeters/tests/classic_perimeters_tdd.rs` —
   `speed_factor_from_config` re-pinned from 30/50 and 60/50 to neutral 1.0 at
   configured 30/60; the gap-fill test re-pinned to 1.0 at 0 and 30; the
   absolute-`F` e2e now expects the configured value
   (`30`/`45` → **F1800/F2700**, previously F1080/F2430); the baseline no longer
   seeds the host-owned speed keys.
4. `modules/core-modules/classic-perimeters/src/property_tests.rs` — expected
   factors are 1.0 and no longer derived from `BASE_SPEED`; `classic_module()`
   seeds only the three declared keys the module still reads.
5. `crates/slicer-runtime/tests/integration/manifest_default_reconcile_tdd.rs`
   — the two wall-speed keys and `gap_infill_speed` are classified `Unread`
   (the manifest still declares them; the host owns them), and the behavioral
   leg asserts the neutral emitted factor instead of rescaling it by 50.
6. `crates/slicer-runtime/tests/common/mod.rs` — the classic fixture comment no
   longer claims the speed keys are fail-closed module reads.

The manifest defaults (outer 30, inner 45) and `ResolvedConfig`'s 50/50 are
untouched: the manifest defaults are dead for these host-typed keys, and
[164](./164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md)
owns the canonical-60 alignment plus the doc-lock correction.

### Measured behaviour (real slice, `resources/test_stl/ASCII/20mmbox-LF.stl`)

| run | `;TYPE:Outer wall` F | `;TYPE:Inner wall` F |
|---|---:|---:|
| default (`ResolvedConfig` 50/50) | 3000 | 3000 |
| `{"outer_wall_speed":30,"inner_wall_speed":45}` | **1800** | **2700** |

The default path is unchanged (50/50 gave factor 1.0 before, 1.0 now). Explicit
speeds now emit exactly what was configured; the old contract emitted 18 and
40.5 mm/s. All **5315** motion commands (coordinates + E, F stripped) are
identical between the two runs, so wall geometry and ordering are untouched.
The CONFIG_BLOCK correctly discloses 50/50 and 30/45 respectively.

### Verification

- `cargo test -p classic-perimeters` — 34 tests across 6 binaries, green.
- `cargo xtask test --properties --tier routine --property
  M-CLASSIC-WALL-STRUCTURE --property M-CLASSIC-BAND-SELECTION` — both
  registered properties green (64 accepted cases each). The bare
  `--features property_testing` run's two panics are the registry-context
  guard, not a logic failure.
- `cargo test -p slicer-runtime --test integration
  manifest_default_reconcile_tdd` — 4/4.
- `cargo test -p slicer-runtime --test contract
  integrated_parity_classic_perimeters` — 1/1 (native vs rebuilt wasm).
- `cargo clippy --workspace --all-targets -- -D warnings` — clean.
- `cargo xtask check-fmt` — 62/62 clean; `check-literals` — 0 violations;
  `check-test-quality --report` — 0 findings.
- `cargo xtask build-guests --check` — exit 0; the 49 affected guests were
  rebuilt after the source change.

No deviation rows: the module now emits the configured speed instead of
scaling it twice.

**Follow-up filed:** [168](./168-retire-remaining-host-owned-speed-factor-bases.md)
— implementing this ticket falsified 114's "one same-shape survivor" premise.
`tree-support` and `traditional-support` (`support_speed`) and
`top-surface-ironing` (`ironing_speed`) still divide host-owned `SPEED_KEYS`
values by private `BASE_SPEED` constants; 152's audit had listed them, but no
ticket owned them. `support-surface-ironing` is correctly excluded (its key is
module-owned per ticket 109).
