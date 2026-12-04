# 182 — Audit direct-implemented tickets for canonical equivalence (Rule 8)

Type: research
Status: resolved
Assignee: wayfinder session (ff739845-db9f-4540-a822-81aeff7f9719) — claimed & resolved 2026-12-04
Blocked by: —
Map: ../map.md

## Question

**Which of the tickets closed by "direct implementation" ship behaviour that
differs from canonical OrcaSlicer, and which of those are worth re-verifying
first?**

Ticket [161](./161-canonical-part-cooling-model.md) was resolved with 16/16 green
tests and two parity bugs (the PWM floor compared in the wrong unit; the
interpolation rounded where canonical truncates) that only a comparison against
canonical could expose. The same bar — tests at non-default values, no canonical
comparison — governed every direct-implemented ticket. Re-derive the roster at
claim time (`Status: resolved` tickets whose Answer says direct implementation /
implemented directly; 39 matched a text search on 2026-11-28 — a ledger fact).

### Required output

1. A **risk-ranked table**: ticket, behaviour shipped, what canonical function it
   ports, risk class (formula / threshold / unit conversion / enum mapping vs
   plumbing), and whether it is cheaply differentiable on a synthetic model.
2. For the **top risk tier**: re-verify under Rule 8 (read the designated-oracle
   function; live differential against the installed `orca-slicer.exe`), file one
   ticket per confirmed divergence (Rule 9), and record the evidence in this
   ticket's Answer.
3. The remainder are **listed, not re-verified**, each with the reason.

### Notes

- Presets for the differential come from the perf-vs-orca vendor tree
  (`target/orca-vendor`, `prepare_orca_vendor.ps1`; pass `-RepoRoot` explicitly).
  Overrides go on the CLI (`--slow-down-layer-time 5`, booleans with `=`).
- Orca emits the part-cooling fan for layer N *before* that layer's
  `; CHANGE_LAYER` marker; attribute `M106` accordingly.
- **Added 2026-12-02 (X2 from [158's asset](./158-asset-packet-drift-triage.md),
  routed by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)):**
  `infill_shift_step` is live on `rectilinear-infill` with default 0.0.
  Canonical `Layer::make_fills` (`Fill.cpp`) applies it only to
  CrossZag/LockedZag, with default 0.4. Include it in the roster.

## Answer

**Resolved 2026-12-04 (Rule 8 audit + live differential against installed OrcaSlicer 2.5.1).** Full 41-item risk-ranked roster, in-tree code audit, and remainder dispositions live in [182-asset-direct-impl-canonical-equivalence-audit.md](./182-asset-direct-impl-canonical-equivalence-audit.md).

### 1. Re-Derived Roster (41 items = 40 direct-impl tickets + X2 `infill_shift_step`)

- **High risk:** 16 items (15 in top-tier T1–T10; `#150` deferred as non-synthetic painted-3MF).
- **Medium risk:** 11 items (3 cheapest high-signal `#26`, `#50`, `#91` verified in T10; 8 deferred with reasons).
- **Low risk:** 14 items (deferred; `#161` and `#179` already Rule-8 verified at closure).

### 2. Live Differential Evidence (Rule 8)

- **Installed binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe` (OrcaSlicer **2.5.1**), presets `target/orca-vendor/BBL` (`Bambu Lab X1 0.4 nozzle.json`, `0.20mm Standard @BBL X1C.json`, `Bambu PLA Basic @BBL X1C.json`), `--slice 0` + CLI overrides.
- **Port binary:** `target\debug\pnp_cli.exe slice --module-dir modules/core-modules --no-progress-events` (`cargo xtask build-guests --check` exit `0`).
- **Canonical oracle:** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (`3e1daccd7c567a0a3d2b5721841d30845f21307e`).
- **Synthetic models (`target/tmp/ticket182/`):** `cube_20x20x4.stl`, `pillar_5x5x6.stl`, `arch_bridge.stl`, `overhang_t.stl`, `height_10_05.stl`, `height_10_00.stl`.

| Case | Ticket | Key(s) & Override | Port (`pnp_cli`) | OrcaSlicer 2.5.1 / Oracle (`3e1daccd`) | Verdict | Filed Ticket |
|---|---|---|---|---|---|---|
| T1-B | **X2** | `infill_shift_step=0.4` on rectilinear cube | L5 `xs=[116.084, 133.628]` vs L6 `[116.372, 133.916]` (shifts rectilinear + solid; default `0.0`) | L5 & L7 `xs=[119.858, 121.894, …]` (**0.000 mm** shift; `Fill.cpp::Layer::make_fills` CrossZag/LockedZag only; default `0.4`) | **CONFIRMED DIVERGENCE** | [236](./236-fix-infill-shift-step-default-and-pattern-gate.md) |
| T2-D | **#34** | `nozzle_diameter=0.6`, `thick_bridges=1`, `bridge_flow=1.0` on `arch_bridge.stl` | `0.05224 E/mm` (hardcoded `0.4 mm` nozzle in `RectilinearInfill::from_config`) | `0.11520 E/mm` (`0.6 mm` nozzle — **2.2× under-extruded**) | **CONFIRMED DIVERGENCE** | [239](./239-fix-rectilinear-infill-hardcoded-nozzle-diameter.md) |
| T3-A | **#36** | `support_line_width=0`, `line_width=0.50`, `nozzle_diameter=0.4` on `overhang_t.stl` | `0.03326 E/mm` (`0.40 mm` — `ExpansionResolver::expand_key` overwrote `0` with `nozzle_diameter`) | `0.04166 E/mm` (`0.50 mm` — `Flow.cpp::support_material_flow` falls back to `line_width`) | **CONFIRMED DIVERGENCE** | [237](./237-fix-support-line-width-zero-expansion-bypass.md) |
| T4-A | **#128** | `wipe=1`, `travel_speed=200`, `wipe_speed="50%"` | CONFIG_BLOCK `wipe_speed = 50` (`%` stripped by `ConfigIngestor::coerce_value` because registered as `"float"`) | CONFIG_BLOCK `wipe_speed = 50%` (`PrintConfig.cpp` `coFloatOrPercent`, default `80%` over `travel_speed`) | **CONFIRMED DIVERGENCE** | [238](./238-fix-wipe-speed-and-initial-layer-travel-speed-percent-ingestion.md) |
| T5-A | **#35** | `minimum_sparse_infill_area=15`, 2 walls on `pillar_5x5x6.stl` (L15) | `['Inner wall', 'Outer wall', 'Sparse infill']` (gross pre-wall `25 mm² > 15`) | `['Inner wall', 'Internal solid infill', 'Outer wall']` (`LayerRegion.cpp::prepare_fill_surfaces` post-wall `~11 mm² <= 15`) | **CONFIRMED DIVERGENCE** | [241](./241-fix-minimum-sparse-infill-area-post-wall-inset.md) |
| T10-C | **#22/#168** | `support_ironing=1`, `support_ironing_speed=30`, `ironing_speed=20` on `overhang_t.stl` | `F720.0` (`12 mm/s` — residual `BASE_SPEED = 50.0` divisor in `support-surface-ironing`) | `F1800` (`30 mm/s`) | **CONFIRMED DIVERGENCE** | [240](./240-retire-residual-base-speed-in-support-surface-ironing.md) |
| T7-A/B | **#42** | `pressure_advance=0.04` (`marlin2`, `klipper`, `reprapfirmware`) | `M900 K0.0400` / `SET_PRESSURE_ADVANCE ADVANCE=0.0400` / `M572 D0 S0.0400` | Matches `GCodeWriter.cpp::set_pressure_advance` (canonical itself hardcodes `M572 D0 S` for RRF) | **PARITY CONFIRMED** | — |
| T10-D | **#91** | `gcode_add_line_number=1` | `N1 ; HEADER_BLOCK_START` (prefixes every line incl. comments/blanks) | Matches `src/slic3r/GUI/PostProcessor.cpp::gcode_add_line_number` verbatim (`"N" + n + " " + line`) | **PARITY CONFIRMED** | — |
| T10-E | **#26** | `printable_height=10.0` on `10.05 mm` & `10.00 mm` prisms | Rejects `10.05` (`rc=1`), accepts `10.00` (`rc=0`) | Rejects `10.05` (`rc=-50`), accepts `10.00` (`rc=0`) | **PARITY CONFIRMED** | — |
| T10-F | **#50** | `manual_filament_change=1` | `; MANUAL_TOOL_CHANGE T<n>` | Matches `GCodeWriter.cpp::toolchange_prefix` verbatim | **PARITY CONFIRMED** | — |

### 3. Six Rule-9 Divergence Tickets Filed

- [236](./236-fix-infill-shift-step-default-and-pattern-gate.md) — `infill_shift_step` default (`0.0 → 0.4`) & pattern gate (X2)
- [237](./237-fix-support-line-width-zero-expansion-bypass.md) — `ExpansionResolver::expand_key` bypassing `support_line_width == 0 → line_width` (`#36`)
- [238](./238-fix-wipe-speed-and-initial-layer-travel-speed-percent-ingestion.md) — `wipe_speed` & `initial_layer_travel_speed` `%` coercion stripped at ingestion (`#128`)
- [239](./239-fix-rectilinear-infill-hardcoded-nozzle-diameter.md) — `RectilinearInfill::from_config` hardcoded `nozzle_diameter: 0.4` (`#34`)
- [240](./240-retire-residual-base-speed-in-support-surface-ironing.md) — residual `BASE_SPEED = 50.0` in `support-surface-ironing` (`#22`/`#168`)
- [241](./241-fix-minimum-sparse-infill-area-post-wall-inset.md) — `minimum_sparse_infill_area` evaluated on gross pre-wall-inset area (`#35`)
