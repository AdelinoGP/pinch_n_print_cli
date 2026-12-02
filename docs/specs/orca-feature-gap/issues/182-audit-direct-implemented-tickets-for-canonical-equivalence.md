# 182 — Audit direct-implemented tickets for canonical equivalence (Rule 8)

Type: research
Status: open
Assignee: —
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
